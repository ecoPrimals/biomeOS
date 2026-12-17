# Lower Willis on northGate (Windows).
# eastGate and biomeGate use install.sh.
#
# Builds gaia-ide for this machine and copies it to:
#   %LOCALAPPDATA%\gaia-ide\gaia-ide.exe
#
# Listens on 127.0.0.1:3142. The HUD stays the upper face.
# Nothing is installed system-wide.

$ErrorActionPreference = "Stop"
$biome = Resolve-Path (Join-Path $PSScriptRoot "..\..\..")
Set-Location $biome
cargo build --release -p gaia-ide
$meta = cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
$built = Join-Path $meta.target_directory "release\gaia-ide.exe"
if (-not (Test-Path $built)) {
    throw "build finished without $built"
}
$destDir = Join-Path $env:LOCALAPPDATA "gaia-ide"
New-Item -ItemType Directory -Force -Path $destDir | Out-Null
$dest = Join-Path $destDir "gaia-ide.exe"
if (Test-Path $dest) {
    Copy-Item $dest (Join-Path $destDir "gaia-ide.previous.exe") -Force
}
Copy-Item $built $dest -Force
Write-Output "installed: $dest"
Write-Output "launch:    $dest"
