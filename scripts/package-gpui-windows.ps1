# Build a portable zip and a per-user Inno Setup installer for the GPUI client (no Node/npm).
$ErrorActionPreference = 'Stop'
Set-Location (Resolve-Path (Join-Path $PSScriptRoot '..'))

$version = (Select-String -Path 'gpui-app/Cargo.toml' -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
cargo build --release --manifest-path gpui-app/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
$binary = 'gpui-app/target/release/GpuiSVN.exe'
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "missing binary: $binary" }

$dist = 'gpui-app/dist'
if (Test-Path -LiteralPath $dist) { Remove-Item -Recurse -Force $dist }
$stage = Join-Path $dist 'package'
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item $binary (Join-Path $stage 'GpuiSVN.exe')
$zipItems = @(Join-Path $stage 'GpuiSVN.exe')
if (Test-Path -LiteralPath 'gpui-app/assets/icons/icon.ico') {
  $icon = Join-Path $stage 'GpuiSVN.ico'
  Copy-Item 'gpui-app/assets/icons/icon.ico' $icon
  $zipItems += $icon
}
Copy-Item 'LICENSE' (Join-Path $stage 'LICENSE.txt')

$zip = Join-Path $dist "GpuiSVN_${version}_x64.zip"
Compress-Archive -Path $zipItems -DestinationPath $zip -Force
Write-Output "[gpui] zip: $zip"

$iscc = $null
$candidates = @(
  (Get-Command -Name 'ISCC.exe' -ErrorAction SilentlyContinue).Source,
  "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
  "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
)
foreach ($candidate in $candidates) {
  if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) { $iscc = $candidate; break }
}
if (-not $iscc) { throw 'ISCC.exe not found; install Inno Setup 6 to build the Windows installer' }

$iss = Join-Path $PSScriptRoot 'windows\GpuiSVN.iss'
& $iscc "/DVersion=$version" "/DSourceDir=$(Resolve-Path $stage)" "/DOutputDir=$(Resolve-Path $dist)" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }

Remove-Item -Recurse -Force $stage
$installer = Join-Path $dist "GpuiSVN_${version}_x64-setup.exe"
if (-not (Test-Path -LiteralPath $installer -PathType Leaf)) { throw "missing installer: $installer" }
Write-Output "[gpui] installer: $installer"
