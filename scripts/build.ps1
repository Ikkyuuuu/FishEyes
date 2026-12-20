param([switch]$Test)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'rust-env.ps1')
Push-Location $repo
try {
    if ($Test) { & ./scripts/test.ps1 }
    else {
        & ./scripts/prepare-stockfish.ps1
        & ./scripts/prepare-onnx.ps1
    }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'FishEyes build failed.' }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $destination = New-Item -ItemType Directory -Force -Path 'artifacts/publish/rust-win-x64'
    $licenses = New-Item -ItemType Directory -Force -Path (Join-Path $destination 'licenses')
    Copy-Item -LiteralPath (Join-Path $target 'release/FishEyes.exe') -Destination $destination
    Copy-Item -LiteralPath 'docs/START-HERE.txt','FishEyes-Window.cmd' -Destination $destination
    Get-ChildItem licenses -File | Where-Object Name -NotMatch '^(dotnet|OpenCv)' | Copy-Item -Destination $licenses
    & ./scripts/rust-notices.ps1 -Destination (Join-Path $licenses 'Rust-dependencies.txt')
    Copy-Item -LiteralPath (Join-Path $destination 'FishEyes.exe') -Destination 'FishEyes.exe' -Force
    Write-Host "Ready at $destination\FishEyes.exe"
} finally { Pop-Location }
