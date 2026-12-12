# Builds Windows distribution artifacts.
#
#   .\scripts\build-portable.ps1
#       -> dist\NetworkFileCommander-<ver>-x64.exe          (~15 MB, needs system WebView2)
#
#   .\scripts\build-portable.ps1 -Installer
#       -> dist\NetworkFileCommander-<ver>-x64-setup.exe    (~16 MB, installs per-user,
#                                                            downloads WebView2 if missing)
#
#   .\scripts\build-portable.ps1 -WebView2Runtime <dir> [-Installer]
#       -> adds the official Fixed Version runtime next to the exe (portable folder
#          or a self-contained installer, ~400 MB). Optional, for offline machines.
#
# Requires: Rust (MSVC), Node.js, VS Build Tools.

param(
    [switch]$Installer,
    [string]$WebView2Runtime = "",
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$nodeDir = "C:\Program Files\nodejs"

function Get-JsonVersion([string]$path) {
    $text = Get-Content -LiteralPath $path -Raw
    $match = [regex]::Match($text, '"version"\s*:\s*"([^"]+)"')
    if (-not $match.Success) { throw "No version in $path" }
    return $match.Groups[1].Value
}

function Get-CargoVersion {
    $inSection = $false
    foreach ($line in Get-Content -LiteralPath (Join-Path $root "Cargo.toml")) {
        if ($line -match '^\[') {
            $inSection = $line -match '^\[workspace\.package\]'
        } elseif ($inSection -and $line -match '^version\s*=\s*"([^"]+)"') {
            return $matches[1]
        }
    }
    throw "No version in [workspace.package]"
}

Push-Location $root
try {
    $version = Get-JsonVersion ([IO.Path]::Combine($root, "src-tauri", "tauri.conf.json"))
    $cargoVersion = Get-CargoVersion
    $packageVersion = Get-JsonVersion ([IO.Path]::Combine($root, "ui", "package.json"))
    if ($version -ne $cargoVersion -or $version -ne $packageVersion) {
        throw "Version mismatch (Cargo $cargoVersion, tauri $version, ui $packageVersion). Run .\scripts\version.ps1 -Set $cargoVersion"
    }

    $env:PATH = "$nodeDir;$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:CARGO_TERM_COLOR = "never"

    $buildArgs = @("build")
    if ($Installer) { $buildArgs += @("--bundles", "nsis") } else { $buildArgs += "--no-bundle" }

    $windows = [ordered]@{}

    if ($WebView2Runtime) {
        $runtimePath = (Resolve-Path $WebView2Runtime).Path
        if (-not (Test-Path ([IO.Path]::Combine($runtimePath, "msedgewebview2.exe")))) {
            throw "msedgewebview2.exe not found in '$runtimePath'."
        }

        # tauri-build resolves the path relative to src-tauri, Tauri resolves it
        # relative to the exe at runtime. Stage it, then ship it next to the exe.
        $staging = [IO.Path]::Combine($root, "src-tauri", "WebView2Runtime")
        if (Test-Path $staging) { Remove-Item $staging -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $staging | Out-Null
        Copy-Item ([IO.Path]::Combine($runtimePath, "*")) $staging -Recurse -Force

        $windows.webviewInstallMode = [ordered]@{ type = "fixedRuntime"; path = "./WebView2Runtime/" }
        Write-Host "Bundling WebView2 runtime: $(Split-Path -Leaf $runtimePath) (large artifact)"
    } elseif ($Installer) {
        $windows.webviewInstallMode = [ordered]@{ type = "embedBootstrapper" }
        Write-Host "WebView2 bootstrapper is embedded; the runtime is downloaded only if it is missing."
    } else {
        Write-Host "Single exe build (WebView2 is taken from the system)."
    }

    if ($Installer) {
        $windows.nsis = [ordered]@{
            installMode = "currentUser"
            compression = "lzma"
            languages = @("English", "Russian")
        }
    }

    if ($windows.Count -gt 0) {
        $overlay = [ordered]@{ bundle = [ordered]@{ windows = $windows } }
        $overlayPath = [IO.Path]::Combine($root, "target", "distribution-config.json")
        New-Item -ItemType Directory -Force -Path ([IO.Path]::GetDirectoryName($overlayPath)) | Out-Null
        $overlay | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $overlayPath -Encoding utf8
        $buildArgs += @("--config", $overlayPath)
    }

    Write-Host "Building version $version..."
    & ".\ui\node_modules\.bin\tauri.cmd" @buildArgs
    if ($LASTEXITCODE -ne 0) {
        throw "tauri build failed with exit code $LASTEXITCODE"
    }

    $binary = [IO.Path]::Combine($root, "target", "release", "nfc-app.exe")
    if (-not (Test-Path $binary)) { throw "expected binary not found: $binary" }

    $target = [IO.Path]::Combine($root, $OutDir)
    New-Item -ItemType Directory -Force -Path $target | Out-Null

    if ($Installer) {
        $bundleDir = [IO.Path]::Combine($root, "target", "release", "bundle", "nsis")
        $setup = Get-ChildItem -LiteralPath $bundleDir -Filter "*.exe" -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $setup) { throw "NSIS installer not found in $bundleDir" }

        $installerPath = [IO.Path]::Combine($target, "NetworkFileCommander-$version-x64-setup.exe")
        Copy-Item -LiteralPath $setup.FullName -Destination $installerPath -Force
        $mb = [math]::Round((Get-Item -LiteralPath $installerPath).Length / 1MB, 2)
        Write-Host ""
        Write-Host "Installer ready: $installerPath ($mb MB)"
        Write-Host "One file. Installs per-user without admin rights; WebView2 is downloaded if missing."
    } elseif ($WebView2Runtime) {
        $folder = [IO.Path]::Combine($target, "NetworkFileCommander-$version-x64-portable")
        if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $folder | Out-Null
        Copy-Item -LiteralPath $binary -Destination ([IO.Path]::Combine($folder, "NetworkFileCommander.exe")) -Force
        Copy-Item -LiteralPath $staging -Destination ([IO.Path]::Combine($folder, "WebView2Runtime")) -Recurse -Force

        $mb = [math]::Round((Get-ChildItem -LiteralPath $folder -Recurse -File | Measure-Object Length -Sum).Sum / 1MB, 2)
        Write-Host ""
        Write-Host "Portable folder ready: $folder ($mb MB)"
        Write-Host "Copy the whole folder; run NetworkFileCommander.exe."
    } else {
        $portable = [IO.Path]::Combine($target, "NetworkFileCommander-$version-x64.exe")
        Copy-Item -LiteralPath $binary -Destination $portable -Force
        $mb = [math]::Round((Get-Item -LiteralPath $portable).Length / 1MB, 2)
        Write-Host ""
        Write-Host "Single exe ready: $portable ($mb MB)"
        Write-Host "Requires WebView2 on the target machine."
    }

    $kind = if ($Installer) { if ($WebView2Runtime) { "nsis-installer-bundled" } else { "nsis-installer" } }
            elseif ($WebView2Runtime) { "portable-folder" } else { "single-exe" }
    @(
        "name=Network File Commander"
        "version=$version"
        "built=$((Get-Date).ToUniversalTime().ToString('u'))"
        "webview2=$(if ($WebView2Runtime) { Split-Path -Leaf $runtimePath } else { 'system' })"
        "kind=$kind"
    ) | Set-Content -LiteralPath ([IO.Path]::Combine($target, "build-info.txt")) -Encoding utf8
} finally {
    Pop-Location
}
