$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$destination = Join-Path $repo 'assets/models/onnxruntime.dll'
$hash = '7E39E2BDBBA836D98071EF28620735BA36A47C554CF794585269AECC50FAB0DA'
if ((Test-Path -LiteralPath $destination) -and (Get-FileHash -LiteralPath $destination).Hash -eq $hash) { return }

$package = 'microsoft.ml.onnxruntime'
$version = '1.30.0'
$entry = 'runtimes/win-x64/native/onnxruntime.dll'
$cached = Join-Path $HOME ".nuget/packages/$package/$version/$entry"
$temp = "$destination.$([Guid]::NewGuid().ToString('N'))"
try {
    if ((Test-Path -LiteralPath $cached) -and (Get-FileHash -LiteralPath $cached).Hash -eq $hash) {
        Copy-Item -LiteralPath $cached -Destination $temp
    } else {
        Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/$package/$version/$package.$version.nupkg" -OutFile "$temp.zip"
        $archive = [System.IO.Compression.ZipFile]::OpenRead("$temp.zip")
        try { [System.IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry($entry), $temp) }
        finally { $archive.Dispose() }
    }
    if ((Get-FileHash -LiteralPath $temp).Hash -ne $hash) { throw 'ONNX Runtime checksum mismatch.' }
    Move-Item -LiteralPath $temp -Destination $destination -Force
} finally {
    foreach ($file in @($temp, "$temp.zip")) {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
}
