mod capture;
mod draw;
mod windows;
mod workers;

use crate::{engine::Analysis, vision::Frame};
use std::time::Instant;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;
use workers::{Event, Workers};

const UPDATE: u32 = WM_APP + 1;
const RESTORE: u32 = WM_APP + 2;
const RAISE: u32 = WM_APP + 3;
const RESCALE: u32 = WM_APP + 4;
pub use windows::run;

// Logical bounds used for painting, hit testing and the native tooltip.
const TOGGLE_RECT: [i32; 4] = [212, 64, 68, 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Toggle,
    Minus,
    Depth,
    Plus,
    Preview,
    Close,
}
impl Action {
    fn hit(x: i32, y: i32) -> Option<Self> {
        let [left, top, width, height] = TOGGLE_RECT;
        if (left..left + width).contains(&x) && (top..top + height).contains(&y) {
            return Some(Self::Toggle);
        }
        match (x, y) {
            (256..=284, 12..=40) => Some(Self::Close),
            (174..=205, 108..=140) => Some(Self::Minus),
            (206..=247, 108..=140) => Some(Self::Depth),
            (248..=280, 108..=140) => Some(Self::Plus),
            (20..=280, 260..=288) => Some(Self::Preview),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
enum Motion {
    #[default]
    Preview,
    Switch,
}

#[derive(Default)]
struct Slide {
    value: f32,
    open: bool,
    transition: Option<(Instant, f32, f32)>,
    motion: Motion,
}
impl Slide {
    fn toggle(&mut self, animated: bool, motion: Motion) {
        self.tick();
        self.motion = motion;
        self.open = !self.open;
        let distance = (self.target() - self.value).abs();
        if animated {
            let seconds = match motion {
                Motion::Preview => 0.15,
                Motion::Switch => 0.18,
            };
            self.transition = Some((Instant::now(), self.value, (seconds * distance).max(0.06)));
        } else {
            self.value = self.target();
            self.transition = None;
        }
    }
    fn target(&self) -> f32 {
        if self.open { 1. } else { 0. }
    }
    fn tick(&mut self) {
        if let Some((start, from, duration)) = self.transition {
            let t = (start.elapsed().as_secs_f32() / duration).min(1.);
            let progress = match self.motion {
                Motion::Preview => 1. - (1. - t).powi(3),
                Motion::Switch => t * t * (3. - 2. * t),
            };
            self.value = from + (self.target() - from) * progress;
            if t >= 1. {
                self.transition = None;
                self.value = self.target();
            }
        }
    }
}

#[derive(Default)]
struct View {
    running: bool,
    depth: u8,
    capture_id: u64,
    search_id: u64,
    frame: Option<Frame>,
    started: bool,
    results: [Option<Analysis>; 2],
    errors: [Option<String>; 2],
    warning: bool,
    capture_error: bool,
    focus: Option<Action>,
    keyboard_focus: bool,
    hover: Option<Action>,
    edit: Option<String>,
    preview: Slide,
    switch: Slide,
}
impl View {
    fn clear(&mut self, workers: &Workers) {
        self.search_id = workers.cancel();
        self.results = [None, None];
        self.errors = [None, None];
        self.started = false;
    }
    fn restart(&mut self, workers: &Workers) {
        self.clear(workers);
        self.capture_id += 1;
        self.frame = None;
        self.capture_error = false;
        workers.capture(self.running.then_some(self.capture_id));
    }
    fn receive(&mut self, workers: &Workers, event: Event) -> bool {
        if !self.running {
            return false;
        }
        match event {
            Event::Observation(id, frame, stable, error) if id == self.capture_id => {
                let position = frame.filter(|f| f.reliable).map(|f| f.position);
                if position != self.frame.filter(|f| f.reliable).map(|f| f.position)
                    || position.is_none()
                {
                    self.clear(workers);
                }
                self.frame = frame;
                self.capture_error = error;
                if stable
                    && !self.started
                    && let Some(pos) = position
                {
                    self.started = true;
                    workers.analyze(self.search_id, pos, self.depth);
                }
            }
            Event::Move(id, side, result, warning) if id == self.search_id && self.started => {
                self.warning = warning;
                match result {
                    Ok(value) => {
                        self.results[side] = Some(value);
                        self.errors[side] = None;
                    }
                    Err(message) => self.errors[side] = Some(message),
                }
            }
            _ => return false,
        }
        true
    }
    fn set_depth(&mut self, value: u8, workers: &Workers) {
        let depth = value.clamp(1, 40);
        self.edit = None;
        if self.depth != depth {
            self.depth = depth;
            self.restart(workers);
        }
    }
    fn commit(&mut self, workers: &Workers) {
        if let Some(s) = self.edit.take()
            && let Ok(v) = s.parse()
        {
            self.set_depth(v, workers);
        }
    }
    fn labels(&self) -> (&'static str, String) {
        if !self.running {
            return ("Analysis paused", "Turn on to find your board".into());
        }
        if self.capture_error {
            return ("Can't read the board", "Retrying screen capture…".into());
        }
        let Some(f) = self.frame else {
            return ("Finding board…", "Keep the full chessboard visible".into());
        };
        if !f.reliable {
            return (
                "Check detected pieces",
                "Open Detected board to inspect".into(),
            );
        }
        if !self.started {
            return ("Checking position…", "Waiting for a stable board".into());
        }
        if let Some(error) = self.errors.iter().flatten().next() {
            return ("Waiting for engine", error.clone());
        }
        let status = if self.results.iter().all(Option::is_some) {
            "Moves ready"
        } else {
            "Analyzing…"
        };
        let depth = |side: usize| {
            self.results[side]
                .as_ref()
                .and_then(|a| a.depth)
                .map_or_else(|| "—".to_owned(), |d| d.to_string())
        };
        let detail = if self.warning {
            "Using memory cache only".into()
        } else if self.results.iter().flatten().any(|a| a.depth.is_some()) {
            format!(
                "Local · depth reached: White {} · Black {}",
                depth(0),
                depth(1)
            )
        } else {
            "Local Stockfish · up to 500 ms per side".into()
        };
        (status, detail)
    }
    fn summary(&self, side: usize) -> String {
        if self.errors[side].is_some() {
            return "Retrying…".into();
        }
        if let Some(a) = &self.results[side] {
            if let Some(m) = &a.uci {
                let mut s = format!("{} → {}", &m[..2], &m[2..4]);
                if m.len() == 5 {
                    s.push_str(&format!(" ={}", m[4..].to_ascii_uppercase()));
                }
                return s;
            }
            if a.status == "Turn not legal" {
                return "Not this turn".into();
            }
            return a.status.clone();
        }
        if self.started {
            "Thinking…"
        } else if self.frame.is_some_and(|f| f.reliable) {
            "Waiting…"
        } else {
            "—"
        }
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chess::{Position, START},
        vision::Bounds,
    };
    #[test]
    fn render_and_reject_late_results() {
        let workers = Workers::new(std::ptr::null_mut(), std::ptr::null_mut(), false, false);
        let mut view = View {
            running: true,
            depth: 12,
            ..View::default()
        };
        view.switch.toggle(false, Motion::Switch);
        view.preview.toggle(false, Motion::Preview);
        let frame = Frame {
            bounds: Bounds {
                x: 0,
                y: 0,
                w: 640,
                h: 640,
            },
            left: 0,
            top: 0,
            position: Position::parse(START).unwrap(),
            score: 1.,
            reliable: true,
            white_below: true,
        };
        view.receive(&workers, Event::Observation(0, Some(frame), false, false));
        assert!(!view.started);
        view.started = true;
        let id = view.search_id;
        for (i, m) in ["e2e4", "e7e5"].iter().enumerate() {
            let a = Analysis {
                uci: Some(m.to_string()),
                depth: Some(12),
                ..Default::default()
            };
            view.receive(&workers, Event::Move(id, i, Ok(a), false));
        }
        assert_eq!(view.labels().0, "Moves ready");
        assert_eq!(view.summary(0), "e2 → e4");
        assert!(draw::arrows(&view).unwrap().is_some());
        let art = draw::Art::load(1.).unwrap();
        let mut panel = draw::panel(&view, &art, 1., 296).unwrap();
        unsafe {
            windows_sys::Win32::Graphics::Gdi::GdiFlush();
        }
        let mut data = panel.pixels().to_vec();
        for pixel in &mut data {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        std::fs::create_dir_all("artifacts/test-results").unwrap();
        image::save_buffer(
            "artifacts/test-results/rust-panel.png",
            data.as_flattened(),
            300,
            596,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let uncertain = Frame {
            reliable: false,
            ..frame
        };
        view.receive(
            &workers,
            Event::Observation(0, Some(uncertain), false, false),
        );
        assert!(!view.receive(&workers, Event::Move(id, 0, Ok(Analysis::default()), false)));
        assert!(draw::arrows(&view).unwrap().is_none());
        view.running = false;
        view.restart(&workers);
        assert!(view.frame.is_none());
        assert!(!view.receive(&workers, Event::Observation(0, Some(frame), true, false)));
        workers.shutdown();
    }
}
