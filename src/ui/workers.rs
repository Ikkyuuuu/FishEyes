use super::capture::Desktop;
use crate::{
    bundle,
    chess::Position,
    engine::{Analysis, Engine},
    vision::Frame,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::PostMessageW};

pub(super) enum Event {
    Observation(u64, Option<Frame>, bool, bool),
    Move(u64, usize, Result<Analysis, String>, bool),
}
#[derive(Clone, Copy)]
struct Job {
    id: u64,
    position: Position,
    depth: u8,
}
pub(super) struct Workers {
    pub events: Receiver<Event>,
    scan: Sender<Option<u64>>,
    search: Sender<Job>,
    generation: Arc<AtomicU64>,
    threads: Vec<JoinHandle<()>>,
}
fn send(events: &Sender<Event>, panel: usize, event: Event) -> bool {
    events.send(event).is_ok() && unsafe { PostMessageW(panel as HWND, super::UPDATE, 0, 0) != 0 }
}

impl Workers {
    pub fn new(panel: HWND, arrows: HWND, mask_panel: bool, hide_arrows: bool) -> Self {
        let (panel, arrows) = (panel as usize, arrows as usize);
        let (tx, events) = mpsc::channel();
        let (scan, commands) = mpsc::channel::<Option<u64>>();
        let (search, jobs) = mpsc::channel::<Job>();
        let generation = Arc::new(AtomicU64::new(0));
        let active = generation.clone();
        let messages = tx.clone();
        let capture = thread::spawn(move || {
            let mut desktop = Desktop::default();
            let mut running = None;
            let mut last = None;
            loop {
                if running.is_none() {
                    let Ok(next) = commands.recv() else {
                        break;
                    };
                    running = next;
                    last = None;
                }
                loop {
                    match commands.try_recv() {
                        Ok(next) => {
                            running = next;
                            last = None;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    }
                }
                let Some(id) = running else {
                    // Drop captured desktop pixels and the model while paused.
                    desktop = Desktop::default();
                    continue;
                };
                let result = desktop.scan(panel as HWND, arrows as HWND, mask_panel, hide_arrows);
                let error = result.is_err();
                let frame = result.unwrap_or(None);
                let key = frame.filter(|f| f.reliable).map(|f| f.position);
                let stable = key.is_some() && last.is_some_and(|(old, _, _, _)| old == key);
                let state = (key, frame, stable, error);
                if last != Some(state)
                    && !send(
                        &messages,
                        panel,
                        Event::Observation(id, frame, stable, error),
                    )
                {
                    break;
                }
                last = Some(state);
                if error {
                    thread::sleep(Duration::from_millis(200));
                }
            }
        });
        let engine = thread::spawn(move || {
            let path = bundle::data_dir()
                .ok()
                .map(|p| p.join("analysis-cache-local-v1.json"));
            let mut engine = Engine::new(path);
            while let Ok(job) = jobs.recv() {
                let cancelled = || active.load(Ordering::Acquire) != job.id;
                let mut pending = [true, true];
                while !cancelled() {
                    for (side, needed) in pending.iter_mut().enumerate() {
                        if !*needed || cancelled() {
                            continue;
                        }
                        let result = engine
                            .analyze(job.position, side == 0, job.depth, cancelled)
                            .map_err(|e| e.to_string());
                        *needed = result.is_err();
                        if !cancelled()
                            && !send(
                                &tx,
                                panel,
                                Event::Move(job.id, side, result, engine.cache_warning),
                            )
                        {
                            return;
                        }
                    }
                    if !pending.contains(&true) {
                        break;
                    }
                    // Retry status is independent of the capture frequency.
                    for _ in 0..50 {
                        if cancelled() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
        });
        Self {
            events,
            scan,
            search,
            generation,
            threads: vec![capture, engine],
        }
    }
    pub fn capture(&self, id: Option<u64>) {
        let _ = self.scan.send(id);
    }
    pub fn cancel(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn analyze(&self, id: u64, position: Position, depth: u8) {
        let _ = self.search.send(Job {
            id,
            position,
            depth,
        });
    }
    pub fn shutdown(self) {
        self.cancel();
        drop(self.scan);
        drop(self.search);
        for handle in self.threads {
            let _ = handle.join();
        }
    }
}
