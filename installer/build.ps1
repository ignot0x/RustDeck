# Builds target\installer\RustDeck-Setup-<version>.exe
# Requires Inno Setup 6 (winget install JRSoftware.InnoSetup).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

# build.rs generates the icon into OUT_DIR; reuse it for the setup exe.
$ico = Get-ChildItem target\release\build -Recurse -Filter rustdeck.ico |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
Copy-Item $ico.FullName installer\rustdeck.ico -Force

$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found (winget install JRSoftware.InnoSetup)' }

& $iscc "/DAppVersion=$version" installer\rustdeck.iss
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }
Write-Host "Installer: target\installer\RustDeck-Setup-$version.exe"
