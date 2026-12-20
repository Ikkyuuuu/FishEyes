use std::{env, path::Path, process::Command};

fn main() -> std::io::Result<()> {
    for file in [
        "assets/branding/FishEyes.ico",
        "assets/engine/stockfish.zip",
        "assets/models/onnxruntime.dll",
    ] {
        println!("cargo:rerun-if-changed={file}");
        assert!(
            Path::new(file).is_file(),
            "Missing {file}. Run scripts/build.ps1 first."
        );
    }
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "FishEyes")
        .set("FileDescription", "FishEyes · live chess")
        .set_icon("assets/branding/FishEyes.ico")
        .append_rc_content("101 RCDATA \"assets/engine/stockfish.zip\"\n102 RCDATA \"assets/models/onnxruntime.dll\"");
    if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "gnu" {
        // windres cannot represent every Windows path on its command line.
        // Prefer paths relative to the project when possible.
        let out = env::var("OUT_DIR").unwrap();
        let dir = Path::new(&out);
        let dir = dir.strip_prefix(env::current_dir()?).unwrap_or(dir);
        let rc = dir.join("fisheyes.rc");
        res.write_resource_file(&rc)?;
        let output = dir.join("fisheyes.o");
        let mut windres = Command::new("windres");
        windres.arg(rc).arg(&output);
        assert!(
            windres.status()?.success(),
            "Failed to compile Windows resources"
        );
        println!("cargo:rustc-link-arg={}", output.display());
        Ok(())
    } else {
        res.compile()
    }
}
