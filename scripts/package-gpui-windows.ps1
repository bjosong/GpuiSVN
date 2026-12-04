# Build a portable Windows zip for the GPUI client (no Node/npm).
$ErrorActionPreference = 'Stop'
Set-Location (Resolve-Path (Join-Path $PSScriptRoot '..'))

$version = (Select-String -Path 'gpui-app/Cargo.toml' -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
cargo build --release --manifest-path gpui-app/Cargo.toml
$binary = 'gpui-app/target/release/GpuiSVN.exe'
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "missing binary: $binary" }

$dist = 'gpui-app/dist'
if (Test-Path -LiteralPath $dist) { Remove-Item -Recurse -Force $dist }
$stage = Join-Path $dist 'package'
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item $binary (Join-Path $stage 'GpuiSVN.exe')
if (Test-Path -LiteralPath 'gpui-app/assets/icons/icon.ico') {
  Copy-Item 'gpui-app/assets/icons/icon.ico' (Join-Path $stage 'GpuiSVN.ico')
}

$zip = Join-Path $dist "GpuiSVN_${version}_x64.zip"
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
Remove-Item -Recurse -Force $stage
Write-Output "[gpui] zip: $zip"
