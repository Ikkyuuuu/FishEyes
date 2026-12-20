# Use a project-local rustup installation when the machine has no global Cargo.
$repo = Split-Path -Parent $PSScriptRoot
$buildRoot = $repo
if ($repo -match '[^\x00-\x7F]') {
    # GNU dlltool.exe cannot open some Unicode paths. The short path names
    # the same directory, so the source and build products stay in place.
    $buildRoot = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($repo).ShortPath
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $tools = Join-Path $buildRoot 'artifacts/rust-toolchain'
    if (-not (Test-Path -LiteralPath (Join-Path $tools 'cargo/bin/cargo.exe'))) {
        throw 'Install stable Rust for Windows x64 and the Windows SDK, then run the build again.'
    }
    $env:CARGO_HOME = Join-Path $tools 'cargo'
    $env:RUSTUP_HOME = Join-Path $tools 'rustup'
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
if (-not $env:CARGO_TARGET_DIR -and $buildRoot -ne $repo -and (rustc -vV | Select-String 'host: x86_64-pc-windows-gnu')) {
    $env:CARGO_TARGET_DIR = Join-Path $buildRoot 'target'
}
