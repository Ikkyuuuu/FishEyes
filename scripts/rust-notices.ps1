param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference = 'Stop'
$hostLine = rustc -vV | Where-Object { $_ -like 'host: *' }
$metadata = cargo metadata --locked --format-version 1 --filter-platform $hostLine.Substring(6) | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Could not read Rust dependency metadata.' }
$lines = [System.Collections.Generic.List[string]]::new()
foreach ($package in $metadata.packages | Where-Object source | Sort-Object name, version) {
    $lines.Add('')
    $lines.Add("--- $($package.name) $($package.version) ($($package.license)) ---")
    $lines.Add("https://crates.io/crates/$($package.name)/$($package.version)")
    $root = Split-Path -Parent $package.manifest_path
    if ($package.name -eq 'alloc-stdlib') {
        # The allocator and its stdlib adapter share the same upstream BSD notice.
        $root = Split-Path -Parent ($metadata.packages | Where-Object name -eq 'alloc-no-stdlib').manifest_path
    }
    foreach ($notice in Get-ChildItem -LiteralPath $root -File | Where-Object Name -Match '^(license|copying|unlicense|notice)' | Sort-Object Name) {
        $lines.Add((Get-Content -LiteralPath $notice.FullName -Raw))
    }
}
Set-Content -LiteralPath $Destination -Value $lines -Encoding utf8NoBOM
