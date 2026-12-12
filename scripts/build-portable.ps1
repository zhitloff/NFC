# Builds a portable (no-installer) Windows executable.
#
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-portable.ps1
#
# Output: dist\windows\NetworkFileCommander.exe
# Requires: Rust (MSVC), Node.js, VS Build Tools, WebView2 (preinstalled on Win10/11).

param(
    [string]$OutDir = "dist\windows"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$nodeDir = "C:\Program Files\nodejs"

Push-Location $root
try {
    $env:PATH = "$nodeDir;$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:CARGO_TERM_COLOR = "never"

    Write-Host "Building frontend + release binary..."
    & ".\ui\node_modules\.bin\tauri.cmd" build --no-bundle
    if ($LASTEXITCODE -ne 0) {
        throw "tauri build failed with exit code $LASTEXITCODE"
    }

    $binary = Join-Path $root "target\release\nfc-app.exe"
    if (-not (Test-Path $binary)) {
        throw "expected binary not found: $binary"
    }

    $target = Join-Path $root $OutDir
    New-Item -ItemType Directory -Force -Path $target | Out-Null
    $portable = Join-Path $target "NetworkFileCommander.exe"
    Copy-Item $binary $portable -Force

    $size = [math]::Round((Get-Item $portable).Length / 1MB, 2)
    Write-Host ""
    Write-Host "Portable build ready: $portable ($size MB)"
    Write-Host "No installation needed: double-click the exe."
} finally {
    Pop-Location
}
