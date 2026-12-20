param([switch]$LocalEngine, [switch]$Gui, [switch]$Themes)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'rust-env.ps1')
Push-Location $repo
try {
    & ./scripts/prepare-stockfish.ps1
    & ./scripts/prepare-onnx.ps1
    cargo test --release --locked
    if ($LASTEXITCODE) { throw 'FishEyes tests failed.' }
    if ($Themes) {
        cargo test --release --locked -- --ignored --exact vision::tests::catalog --nocapture
        if ($LASTEXITCODE) { throw 'Theme regression failed.' }
    }
    if ($Gui) {
        cargo test --release --locked -- --ignored --exact ui::windows::tests::desktop --nocapture
        if ($LASTEXITCODE) { throw 'Interactive desktop test failed.' }
    }
    if ($LocalEngine) {
        cargo run --release --locked -- --engine-check artifacts/test-results/rust-engine.json
        if ($LASTEXITCODE) { throw 'Stockfish check failed.' }
        Get-Content -LiteralPath artifacts/test-results/rust-engine.json
    }
} finally { Pop-Location }
