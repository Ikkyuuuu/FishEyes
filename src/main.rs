#![windows_subsystem = "windows"]
mod bundle;
mod chess;
mod engine;
mod ui;
mod vision;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path, process::ExitCode, time::Instant};
use vision::{Scanner, Screen};

fn image_report(input: &Path, benchmark: bool, alternate: Option<&Path>) -> Result<Value> {
    let image = vision::bgra(image::open(input)?.into_rgba8());
    let other = alternate
        .map(image::open)
        .transpose()?
        .map(|im| vision::bgra(im.into_rgba8()));
    let img = Screen::from_image(&image);
    let mut scanner = Scanner::default();
    if benchmark {
        let alt = other.as_ref().map(Screen::from_image).unwrap_or(img);
        let mut timings = Vec::new();
        let mut positions = [None, None];
        for i in -5..31 {
            let pixels = if i % 2 == 0 { img } else { alt };
            let start = Instant::now();
            let frame = scanner.scan(pixels)?.context("No board")?;
            let ms = start.elapsed().as_secs_f64() * 1000.;
            ensure!(frame.reliable, "Uncertain board");
            if i >= 0 {
                timings.push(ms);
            }
            let index = usize::from(i % 2 != 0);
            ensure!(
                positions[index].is_none_or(|p| p == frame.position),
                "Inconsistent recognition"
            );
            positions[index] = Some(frame.position);
        }
        timings.sort_by(f64::total_cmp);
        return Ok(json!({
            "placement":positions[0].unwrap().placement(),
            "alternatePlacement":positions[1].unwrap().placement(),
            "samples":timings.len(),
            "medianMs":timings[15],
            "p95Ms":timings[29]
        }));
    }
    let frame = scanner.scan(img)?.context("No board detected")?;
    let rec = scanner.recognition.unwrap();
    Ok(
        json!({"bounds":frame.bounds,"score":frame.score,"theme":rec.theme,
        "minimum":rec.minimum,"mean":rec.mean,"rawPlacement":rec.raw.placement(),
        "placement":frame.position.placement(),"whiteBottom":frame.white_below,
        "reliable":frame.reliable,"hasAnnotations":rec.annotated(),"templateSquares":rec.squares}),
    )
}

fn report(path: &Path, result: Result<Value>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let value = match &result {
        Ok(json) => json.clone(),
        Err(e) => json!({"passed":false,"error":format!("{e:#}")}),
    };
    fs::write(path, serde_json::to_vec_pretty(&value)?)?;
    result.map(|_| ())
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let has = |arg: &str| args.iter().any(|s| s.eq_ignore_ascii_case(arg));
    let value = |arg: &str| {
        args.iter()
            .position(|s| s == arg)
            .and_then(|i| args.get(i + 1))
            .map(Path::new)
    };
    if has("--engine-check") {
        let path = value("--engine-check").context("Missing report path for --engine-check")?;
        return report(path, engine::verify());
    }
    if has("--benchmark") || has("--inspect-image") {
        let sample = value("--sample").context("Missing --sample")?;
        return report(
            value("--output").context("Missing --output")?,
            image_report(sample, has("--benchmark"), value("--alternate")),
        );
    }
    ui::run(has("--window")).inspect_err(|e| {
        use windows_sys::{
            Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW},
            core::w,
        };
        let message: Vec<_> = format!("{e:#}\0").encode_utf16().collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                w!("FishEyes could not start"),
                MB_ICONERROR,
            );
        }
    })
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}
