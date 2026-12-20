# Developing FishEyes

The application is a Windows x64 Rust binary. The C# solution remains available for comparison, theme generation, and documentation image tools. Building or running the Rust application does not require .NET or OpenCV.

## Build and run

Install PowerShell 7 and stable Rust for Windows x64. The default MSVC toolchain needs the Visual Studio C++ build tools and Windows SDK. For the GNU toolchain, put MinGW's `windres` and `dlltool` on PATH. Run from the repository root.

```powershell
.\scripts\build.ps1 -Test
.\FishEyes.exe
```

The script verifies the pinned Stockfish ZIP and ONNX Runtime DLL, fetches any missing dependencies, tests the release profile, builds the executable, and copies it to the root. The distribution folder is `artifacts/publish/rust-win-x64`. Keep its notices and the window-mode launcher with the executable when distributing. The EXE is ignored by Git because it exceeds the GitHub per-file size limit.

For development after the first build, run the following in PowerShell. The environment helper also recognizes a project-local rustup installation under `artifacts/rust-toolchain`. For GNU tools on Windows, it uses a short target path when the source directory contains non-ASCII characters. If the volume has short names disabled, set `CARGO_TARGET_DIR` to an ASCII directory before building.

```powershell
. .\scripts\rust-env.ps1
cargo run --release --locked -- --window
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
```

Close any existing instance first. The normal overlay stays on top and draws click-through arrows over the board. The optional `--window` mode uses a standard title bar, keeps the window visible to screenshot tools, masks the panel inside the recognition image and shows moves only in the preview. The mode resets on exit.

## Tests

```powershell
.\scripts\test.ps1
.\scripts\test.ps1 -LocalEngine
.\scripts\test.ps1 -Gui
.\scripts\test.ps1 -Themes
```

- The default suite checks the supplied screenshots, scaled and flipped boards, live moves, confidence gates, chess legality, UCI parsing, cancellation, cache validation, and off-screen rendering. It writes a sample preview to `artifacts/test-results/rust-panel.png`.
- `-LocalEngine` runs `--engine-check artifacts/test-results/rust-engine.json` on the release executable. It checks the archive hash, analyzes both sides of the starting position at target depth 40, verifies process and cache reuse, and exits with a nonzero code on failure.
- `-Gui` temporarily displays a fixture on an interactive Windows desktop. Leave it unobstructed. The check exercises live capture, depth adjustment, preview, both move suggestions, the arrow layer, and pause in both display modes. The test application uses an isolated cache under `artifacts/test-results/rust`.
- `-Themes` renders two boards per included set from the original sprites in `artifacts/themes`. See [the theme catalog](../assets/themes/README.md) to refresh those optional assets. Normal builds use the checked-in Brotli pack.

## Measuring recognition

```powershell
.\scripts\benchmark.ps1
```

Build the Rust release first. This comparison also needs the .NET 10 SDK to run the C# reference. Both programs decode the same Band Class fixture before timing. The first workload repeats the unmodified board. The second alternates the initial position with a copy showing e2–e4, so the entire board cannot be reused. Each program gets five warm-up scans followed by 31 measured scans per workload. The reports in `artifacts/bench` give median and 95th-percentile elapsed milliseconds. These timings cover grid detection, recognition and their caches. They exclude process startup, image decoding, desktop capture, UI rendering and Stockfish. Run without other CPU-intensive jobs for comparable results.

To inspect a PNG or JPEG, or measure another pair of positions, run the release binary through Cargo. Inspection reports include board bounds, orientation, placement, confidence and per-square template diagnostics. When the fallback classifier is selected, `templateSquares` describes the rejected template attempt.

```powershell
cargo run --release --locked -- --inspect-image --sample board.png --output artifacts/inspection.json
cargo run --release --locked -- --benchmark --sample before.png --alternate after.png --output artifacts/timing.json
```

## Architecture

| Location | Responsibility |
| --- | --- |
| `src/main.rs` | Application modes, inspection and timing reports |
| `src/ui/` | Native Win32 panel, preview, arrows, desktop capture and asynchronous work |
| `src/vision/grid.rs` | Grid candidates, checker colors and native-resolution edge refinement |
| `src/vision/tiles.rs` | Area resampling, Gaussian filtering, background estimation and annotation masks |
| `src/vision/themes.rs` | Theme catalog, coarse ranking, offset search and confidence gates |
| `src/vision/model.rs` | Lazy ONNX inference using model metadata |
| `src/chess.rs` | Position encoding, orientation and move legality |
| `src/engine.rs` | Stockfish process, UCI protocol, cancellation, backoff and persistent cache |
| `src/bundle.rs`, `build.rs` | Embedded Windows resources, verified installation and engine source distribution |

The capture worker reuses a top-down 32-bit bitmap on each display. When the last board rectangle still fits, it compares every row with the previous capture. A byte-for-byte match reuses the recognition. If pixels differ, the scanner verifies the prior grid or searches for seven evenly spaced internal edges on each axis. It scores the alternating square colors, grid alignment and size, then refines the boundaries.

The matcher filters the 40-pixel BGRA templates and board tiles at the same bandwidth. Connected saturated strokes spanning multiple squares are masked. It first tries the last accepted theme. A square result is reusable only when its filtered pixels, background and mask match. Otherwise it compares all pieces and an empty square with small offsets. It stops a comparison once its accumulated error cannot improve the best two candidates. When necessary, a coarse pass ranks all themes and full comparisons select among the best three.

A tile is uncertain if its error exceeds 14, the runner-up margin is too small, or over 45% of its matching region is masked. A rejected annotated board cannot be overridden by the neural classifier. Other unmatched artwork uses the bundled [chessvision model](../assets/models/README.md). ONNX Runtime 1.30.0 is extracted and loaded only when needed. A position needs minimum confidence 0.60, mean confidence 0.95, and at least one valid turn assumption before analysis.

## Local analysis and privacy

Captures stay in memory. Normal operation sends no images or positions over the network. Two consecutive reliable observations of the same position are required. The UI assigns a generation to each search. Pause, changes to the board or depth, and lost confidence cancel outdated work and prevent late results from drawing arrows. A single worker serializes both sides on a reusable, below-normal-priority Stockfish process.

Stockfish uses 1–2 threads, 128 MiB of hash, MultiPV 1, and `go depth <target> movetime 500` for each side separately. Completed principal-variation scores are reported from White's perspective. The 15-second watchdog covers installation, startup and protocol responses. Interrupted searches discard the process and unread output. Failures back off from 15 seconds up to five minutes. See [engine packaging](../assets/engine/README.md).

The cache remains compatible with `%LOCALAPPDATA%\FishEyes\analysis-cache-local-v1.json`. Keys include the engine and protocol revision, threads, hash, time budget, target depth and full FEN. Cached and newly returned moves both pass legality checks.

A full axis-aligned board must be visible on one display. Unusual endgames can confuse orientation. Castling rights, en passant, repetition, and the half-move clock cannot be recovered from a single screenshot.

## Reference tools

The optional C# sources in `src/FishEyes` and `tests/FishEyes.Tests` use the .NET 10 SDK. The original test runner still provides `--analyze-image`, `--readme-image`, `--build-themes` and `--theme-tests`. For example, the following command writes a composed documentation image with the reference UI.

```powershell
dotnet run --project tests/FishEyes.Tests -c Release -- --readme-image --sample tests/FishEyes.Tests/Fixtures/sample-board.png --output artifacts/readme-capture/report.json
```

See [third-party notices](../licenses/README.txt) for model, artwork, libraries and Stockfish credits. No license has been selected for the original application code.
