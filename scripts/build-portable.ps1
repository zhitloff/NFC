# Builds a portable (no-installer) Windows executable.
#
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-portable.ps1
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-portable.ps1 `
#       -WebView2Runtime "C:\Microsoft.WebView2.FixedVersionRuntime.140.0.3485.44.x64"
#
# Without -WebView2Runtime the output is a single exe that uses the WebView2
# runtime installed in Windows 10/11.
#
# With -WebView2Runtime the output is a folder (exe + WebView2Runtime\) that
# runs on machines without WebView2, fully offline. Download the "Fixed Version"
# runtime from https://developer.microsoft.com/microsoft-edge/webview2/ and
# extract the .cab (`expand -F:* file.cab .`), then pass the extracted folder.
#
# Requires: Rust (MSVC), Node.js, VS Build Tools.

param(
    [string]$OutDir = "dist\windows",
    [string]$WebView2Runtime = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$nodeDir = "C:\Program Files\nodejs"

Push-Location $root
try {
    $env:PATH = "$nodeDir;$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:CARGO_TERM_COLOR = "never"

    $buildArgs = @("build", "--no-bundle")

    if ($WebView2Runtime) {
        $runtimePath = (Resolve-Path $WebView2Runtime).Path
        if (-not (Test-Path (Join-Path $runtimePath "msedgewebview2.exe"))) {
            throw "msedgewebview2.exe not found in '$runtimePath'. Pass the extracted Fixed Version runtime folder."
        }

        # tauri-build validates the path relative to src-tauri, while at runtime
        # Tauri resolves it relative to the exe. Stage it in src-tauri, then copy
        # it next to the portable exe.
        $staging = Join-Path $root "src-tauri\WebView2Runtime"
        if (Test-Path $staging) {
            Remove-Item $staging -Recurse -Force
        }
        New-Item -ItemType Directory -Force -Path $staging | Out-Null
        Copy-Item (Join-Path $runtimePath "*") $staging -Recurse -Force

        $overlay = Join-Path $root "target\portable-config.json"
        @'
{
  "bundle": {
    "windows": {
      "webviewInstallMode": {
        "type": "fixedRuntime",
        "path": "./WebView2Runtime/"
      }
    }
  }
}
'@ | Set-Content -Path $overlay -Encoding utf8

        $buildArgs += @("--config", $overlay)
        Write-Host "Building with a bundled WebView2 runtime (self-contained folder)."
    } else {
        Write-Host "Building a single exe (requires WebView2 installed in Windows)."
    }

    Write-Host "Building frontend + release binary..."
    & ".\ui\node_modules\.bin\tauri.cmd" @buildArgs
    if ($LASTEXITCODE -ne 0) {
        throw "tauri build failed with exit code $LASTEXITCODE"
    }

    $binary = Join-Path $root "target\release\nfc-app.exe"
    if (-not (Test-Path $binary)) {
        throw "expected binary not found: $binary"
    }

    $target = Join-Path $root $OutDir
    if (Test-Path $target) {
        Remove-Item $target -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $target | Out-Null

    $portable = Join-Path $target "NetworkFileCommander.exe"
    Copy-Item $binary $portable -Force

    if ($WebView2Runtime) {
        $runtimeTarget = Join-Path $target "WebView2Runtime"
        New-Item -ItemType Directory -Force -Path $runtimeTarget | Out-Null
        Copy-Item (Join-Path $staging "*") $runtimeTarget -Recurse -Force
        Write-Host "Bundled WebView2 runtime into $runtimeTarget"
    }

    $size = [math]::Round((Get-Item $portable).Length / 1MB, 2)
    Write-Host ""
    Write-Host "Portable build ready: $portable ($size MB)"
    if ($WebView2Runtime) {
        Write-Host "Ship the whole folder: $target"
    } else {
        Write-Host "Single file: copy the exe anywhere. WebView2 must be present on the machine."
    }
} finally {
    Pop-Location
}
