param([string]$Executable = 'target/release/FishEyes.exe')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    $output = New-Item -ItemType Directory -Force -Path 'artifacts/bench'
    $sample = 'tests/FishEyes.Tests/Fixtures/band-class.png'
    # Swap e2 with e4 on the supplied starting board. Both squares are light.
    $board = [System.Drawing.Bitmap]::new((Resolve-Path $sample).Path)
    $move = Join-Path $output 'band-e4.png'
    try {
        $after = $board.Clone()
        $g = [System.Drawing.Graphics]::FromImage($after)
        try {
            $e2 = [System.Drawing.Rectangle]::new(569,873,132,132)
            $e4 = [System.Drawing.Rectangle]::new(569,608,132,132)
            $g.DrawImage($board, $e2, $e4, [System.Drawing.GraphicsUnit]::Pixel)
            $g.DrawImage($board, $e4, $e2, [System.Drawing.GraphicsUnit]::Pixel)
        } finally { $g.Dispose() }
        $after.Save($move, [System.Drawing.Imaging.ImageFormat]::Png)
        $after.Dispose()
    } finally { $board.Dispose() }

    dotnet build tests/FishEyes.Tests -c Release -p:NuGetAudit=false
    if ($LASTEXITCODE) { throw 'C# baseline build failed' }
    $baseline = 'tests/FishEyes.Tests/bin/Release/net10.0-windows/win-x64/FishEyes.Tests.dll'
    $start = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR'
    $moved = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR'
    foreach ($mode in 'unchanged', 'alternating') {
        $options = @('--benchmark','--sample',$sample)
        if ($mode -eq 'alternating') { $options += @('--alternate',$move) }
        foreach ($app in 'CSharp','Rust') {
            $json = Join-Path $output "$app-$mode.json"
            if ($app -eq 'CSharp') { dotnet $baseline @options --output $json | Out-Null }
            else { & $Executable @options --output $json | Out-Null }
            if ($LASTEXITCODE) { throw "$app benchmark failed. See $json" }
            $data = Get-Content -Raw -LiteralPath $json | ConvertFrom-Json
            $expected = if ($mode -eq 'alternating') { $moved } else { $start }
            if ($data.placement -cne $start -or $data.alternatePlacement -cne $expected) {
                throw "$app gave an unexpected position. See $json"
            }
            [pscustomobject]@{ App=$app; Scenario=$mode; Samples=$data.samples; MedianMs=$data.medianMs; P95Ms=$data.p95Ms }
        }
    }
} finally { Pop-Location }
