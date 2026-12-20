use crate::{
    bundle,
    chess::{Position, START},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct Analysis {
    #[serde(rename = "Move")]
    pub uci: Option<String>,
    pub status: String,
    pub evaluation: Option<f64>,
    pub mate: Option<i32>,
    pub depth: Option<u32>,
}
impl Analysis {
    fn status(text: &str) -> Self {
        Self {
            status: text.into(),
            ..Self::default()
        }
    }
    fn update(&mut self, line: &str, white: bool) -> bool {
        let mut tokens = line.split_whitespace();
        match tokens.next() {
            Some("bestmove") => {
                self.uci = tokens.next().map(str::to_owned);
                return true;
            }
            Some("info") => {}
            _ => return false,
        }
        let mut pv = false;
        let mut depth = None;
        let mut score = None;
        while let Some(token) = tokens.next() {
            match token {
                "depth" => depth = tokens.next().and_then(|s| s.parse().ok()),
                "score" => {
                    score = tokens
                        .next()
                        .zip(tokens.next().and_then(|s| s.parse::<i32>().ok()))
                }
                "lowerbound" | "upperbound" | "string" => return false,
                "pv" => {
                    pv = true;
                    break;
                }
                _ => {}
            }
        }
        if pv {
            if depth.is_some() {
                self.depth = depth;
            }
            if let Some((kind, n)) = score {
                let signed = if white { n } else { n.saturating_neg() };
                self.evaluation = (kind == "cp").then_some(signed as f64 / 100.);
                self.mate = (kind == "mate").then_some(signed);
            }
        }
        false
    }
}

struct Uci {
    child: Child,
    lines: Receiver<String>,
}
impl Drop for Uci {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Uci {
    fn start(
        mut command: Command,
        threads: usize,
        check: &impl Fn() -> Result<()>,
    ) -> Result<Self> {
        check()?;
        let mut child = command
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut uci = Self { child, lines };
        uci.send("uci")?;
        while uci.read(check)? != "uciok" {}
        uci.send(&format!("setoption name Threads value {threads}\nsetoption name Hash value 128\nsetoption name MultiPV value 1\nisready"))?;
        while uci.read(check)? != "readyok" {}
        Ok(uci)
    }
    fn send(&mut self, text: &str) -> Result<()> {
        writeln!(self.child.stdin.as_mut().unwrap(), "{text}")?;
        Ok(())
    }
    fn read(&self, check: &impl Fn() -> Result<()>) -> Result<String> {
        loop {
            check()?;
            match self.lines.recv_timeout(Duration::from_millis(15)) {
                Ok(line) => return Ok(line),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => bail!("Stockfish exited unexpectedly"),
            }
        }
    }
    fn search(
        &mut self,
        fen: &str,
        white: bool,
        depth: u8,
        check: &impl Fn() -> Result<()>,
    ) -> Result<Analysis> {
        self.send(&format!(
            "position fen {fen}\ngo depth {depth} movetime 500"
        ))?;
        let mut result = Analysis::status("Ready");
        while !result.update(&self.read(check)?, white) {}
        Ok(result)
    }
}

pub struct Engine {
    process: Option<Uci>,
    threads: usize,
    path: Option<PathBuf>,
    cache: HashMap<String, Analysis>,
    failures: HashMap<String, (Instant, u32)>,
    pub cache_warning: bool,
    requests: usize,
}
impl Engine {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut cache_warning = false;
        let mut cache = HashMap::new();
        if let Some(file) = path.as_ref().filter(|p| p.exists()) {
            match fs::read(file)
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok())
            {
                Some(values) => cache = values,
                None => cache_warning = true,
            }
        }
        let threads =
            thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 2));
        Self {
            process: None,
            threads,
            path,
            cache,
            failures: HashMap::new(),
            cache_warning,
            requests: 0,
        }
    }

    fn save(&self) -> Result<()> {
        if let Some(path) = &self.path {
            fs::create_dir_all(path.parent().unwrap())?;
            let temp = path.with_added_extension("tmp");
            fs::write(&temp, serde_json::to_vec(&self.cache)?)?;
            fs::rename(temp, path)?;
        }
        Ok(())
    }
    fn key(&self, depth: u8, fen: &str) -> String {
        format!("sf19-uci-v1-t{}-h128-ms500|{depth}|{fen}", self.threads)
    }
    // A single worker owns the engine and cache. Only completed, legal
    // results are shared with later positions or written to disk.
    pub fn analyze(
        &mut self,
        pos: Position,
        white: bool,
        depth: u8,
        cancelled: impl Fn() -> bool,
    ) -> Result<Analysis> {
        ensure!((1..=40).contains(&depth), "Depth outside 1–40");
        ensure!(!cancelled(), "Cancelled");
        if !pos.valid(white) {
            return Ok(Analysis::status("Turn not legal"));
        }
        if !pos.has_move(white) {
            return Ok(Analysis::status("No legal move"));
        }
        let fen = pos.fen(white);
        let key = self.key(depth, &fen);
        if let Some(value) = self.cache.get(&key) {
            if value.uci.as_ref().is_some_and(|m| pos.legal(m, white)) {
                return Ok(value.clone());
            }
            self.cache.remove(&key);
        }
        if let Some((until, _)) = self.failures.get(&key)
            && *until > Instant::now()
        {
            bail!(
                "Retry in {}s",
                until.saturating_duration_since(Instant::now()).as_secs() + 1
            );
        }
        let start = Instant::now();
        let check = || {
            ensure!(!cancelled(), "Cancelled");
            ensure!(
                start.elapsed() < Duration::from_secs(15),
                "Stockfish timed out"
            );
            Ok(())
        };
        self.requests += 1;
        let result = (|| {
            if let Some(uci) = &mut self.process
                && uci.child.try_wait()?.is_some()
            {
                self.process = None;
            }
            if self.process.is_none() {
                let exe = bundle::stockfish(&check)?;
                let mut cmd = Command::new(&exe);
                cmd.current_dir(exe.parent().unwrap());
                self.process = Some(Uci::start(cmd, self.threads, &check)?);
            }
            let result = self
                .process
                .as_mut()
                .unwrap()
                .search(&fen, white, depth, &check)?;
            check()?;
            ensure!(
                result.uci.as_ref().is_some_and(|m| pos.legal(m, white)),
                "Invalid Stockfish move"
            );
            Ok(result)
        })();
        match result {
            Ok(value) => {
                self.failures.remove(&key);
                self.cache.insert(key, value.clone());
                self.cache_warning = self.save().is_err();
                Ok(value)
            }
            Err(e) => {
                // Throw away buffered bestmove lines on cancellation and crash.
                self.process = None;
                if !cancelled() {
                    let count = self.failures.get(&key).map_or(0, |(_, n)| (n + 1).min(5));
                    self.failures.insert(
                        key,
                        (
                            Instant::now() + Duration::from_secs((15 << count).min(300)),
                            count,
                        ),
                    );
                }
                Err(e)
            }
        }
    }
}

pub fn verify() -> Result<serde_json::Value> {
    let hash = bundle::archive_hash()?;
    let now = Instant::now();
    let mut engine = Engine::new(None);
    let pos = Position::parse(START).context("Invalid initial position")?;
    let white = engine.analyze(pos, true, 40, || false)?;
    let pid = engine.process.as_ref().unwrap().child.id();
    let black = engine.analyze(pos, false, 40, || false)?;
    ensure!(
        engine.process.as_ref().unwrap().child.id() == pid,
        "Engine restarted between searches"
    );
    ensure!(
        engine.analyze(pos, true, 40, || false)? == white && engine.requests == 2,
        "Cache did not reuse analysis"
    );
    Ok(
        serde_json::json!({"passed":true,"version":"19","archiveSha256":hash,"white":white,"black":black,"elapsedMs":now.elapsed().as_secs_f64()*1000.}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "child process for the UCI pipe tests"]
    fn uci_fixture() {
        let Ok(mode) = std::env::var("FISHEYES_TEST_UCI") else {
            return;
        };
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.as_str() {
                "uci" => println!("\nuciok"),
                "isready" => println!("readyok"),
                s if s.starts_with("go ") => match mode.as_str() {
                    "crash" => std::process::exit(3),
                    "hang" => thread::sleep(Duration::from_secs(10)),
                    _ => println!("bestmove e1e8"),
                },
                _ => {}
            }
            std::io::stdout().flush().unwrap();
        }
    }
    fn fixture(mode: &str) -> Uci {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.env("FISHEYES_TEST_UCI", mode).args([
            "--exact",
            "engine::tests::uci_fixture",
            "--ignored",
            "--nocapture",
        ]);
        let start = Instant::now();
        Uci::start(command, 1, &|| {
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "Fixture handshake timed out"
            );
            Ok(())
        })
        .unwrap()
    }
    #[test]
    fn cancellation_crash_and_retry() {
        let pos = Position::parse(START).unwrap();
        let mut engine = Engine::new(None);
        engine.process = Some(fixture("hang"));
        let start = Instant::now();
        let result = engine.analyze(pos, true, 12, || {
            start.elapsed() > Duration::from_millis(75)
        });
        assert_eq!(result.unwrap_err().to_string(), "Cancelled");
        assert!(engine.process.is_none() && engine.failures.is_empty());
        assert!(start.elapsed() < Duration::from_secs(3));
        for (depth, mode) in [(13, "crash"), (14, "illegal")] {
            engine.process = Some(fixture(mode));
            assert!(engine.analyze(pos, true, depth, || false).is_err());
            assert!(engine.process.is_none() && engine.cache.is_empty());
            let requests = engine.requests;
            let err = engine.analyze(pos, true, depth, || false).unwrap_err();
            assert!(err.to_string().starts_with("Retry in"));
            assert_eq!(engine.requests, requests);
        }
    }
    #[test]
    fn protocol() {
        let mut a = Analysis::default();
        assert!(!a.update("info depth 9 score cp 125 nodes 100 pv e2e4", false));
        a.update("info depth 10 score cp 999 lowerbound pv e2e4", false);
        assert_eq!((a.depth, a.evaluation), (Some(9), Some(-1.25)));
        a.update("info depth 11 score mate 3 pv e7e5", false);
        assert_eq!((a.mate, a.evaluation), (Some(-3), None));
        assert!(a.update("bestmove e7e5 ponder a2a3", false));
        assert_eq!(a.uci.as_deref(), Some("e7e5"));
    }
    #[test]
    fn cache_and_validation() {
        let mut engine = Engine::new(None);
        let start = Position::parse(START).unwrap();
        for depth in [0, 41] {
            assert!(engine.analyze(start, true, depth, || false).is_err());
        }
        assert!(engine.analyze(start, true, 12, || true).is_err());
        let key = engine.key(12, &start.fen(true));
        let mut hit = Analysis::status("Ready");
        hit.uci = Some("e2e4".into());
        engine.cache.insert(key.clone(), hit.clone());
        assert_eq!(engine.analyze(start, true, 12, || false).unwrap(), hit);
        engine.cache.get_mut(&key).unwrap().uci = Some("e1e8".into());
        engine
            .failures
            .insert(key.clone(), (Instant::now() + Duration::from_secs(15), 1));
        assert!(engine.analyze(start, true, 12, || false).is_err());
        assert!(!engine.cache.contains_key(&key));
        assert_eq!(engine.requests, 0);
    }
}
