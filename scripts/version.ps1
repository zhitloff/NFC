# Single source of truth for the app version.
#
#   .\scripts\version.ps1              # show versions and check they match
#   .\scripts\version.ps1 -Set 0.2.0   # bump everywhere
#
# Cargo.toml [workspace.package] is the source; this script keeps
# src-tauri/tauri.conf.json and ui/package.json in sync.

param(
    [string]$Set
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$cargoPath = Join-Path $root "Cargo.toml"
$tauriPath = Join-Path $root "src-tauri\tauri.conf.json"
$packagePath = Join-Path $root "ui\package.json"

function Get-CargoVersion {
    $inSection = $false
    foreach ($line in Get-Content $cargoPath) {
        if ($line -match '^\[') {
            $inSection = $line -match '^\[workspace\.package\]'
        } elseif ($inSection -and $line -match '^version\s*=\s*"([^"]+)"') {
            return $matches[1]
        }
    }
    throw "Could not find version in [workspace.package] of Cargo.toml"
}

function Get-JsonVersion([string]$path) {
    $text = Get-Content $path -Raw
    $match = [regex]::Match($text, '"version"\s*:\s*"([^"]+)"')
    if (-not $match.Success) {
        throw "Could not find a version field in $path"
    }
    return $match.Groups[1].Value
}

function Set-JsonVersion([string]$path, [string]$version) {
    $text = Get-Content $path -Raw
    $regex = [regex]::new('"version"\s*:\s*"[^"]+"')
    $updated = $regex.Replace($text, "`"version`": `"$version`"", 1)
    if ($updated -eq $text) {
        throw "Version was not updated in $path"
    }
    Set-Content -Path $path -Value $updated -NoNewline -Encoding utf8
}

if ($Set) {
    if ($Set -notmatch '^\d+\.\d+\.\d+([-+][0-9A-Za-z.-]+)?$') {
        throw "Version must look like 1.2.3 (got '$Set')"
    }

    $current = Get-CargoVersion
    if ($current -eq $Set) {
        Write-Host "Version is already $Set"
        exit 0
    }

    $text = Get-Content $cargoPath -Raw
    $inSection = $false
    $lines = Get-Content $cargoPath
    $out = foreach ($line in $lines) {
        if ($line -match '^\[') {
            $inSection = $line -match '^\[workspace\.package\]'
            $line
        } elseif ($inSection -and $line -match '^version\s*=\s*"[^"]+"') {
            $line -replace '"[^"]+"', "`"$Set`""
        } else {
            $line
        }
    }
    Set-Content -Path $cargoPath -Value $out -Encoding utf8

    Set-JsonVersion $tauriPath $Set
    Set-JsonVersion $packagePath $Set

    Write-Host "Version set to $Set in Cargo.toml, tauri.conf.json and ui/package.json"
    Write-Host "Run 'cargo check' so Cargo.lock picks up the new workspace version."
    exit 0
}

$cargo = Get-CargoVersion
$tauri = Get-JsonVersion $tauriPath
$package = Get-JsonVersion $packagePath

"{0,-28} {1}" -f "Cargo.toml (workspace)", $cargo
"{0,-28} {1}" -f "src-tauri/tauri.conf.json", $tauri
"{0,-28} {1}" -f "ui/package.json", $package

if ($cargo -ne $tauri -or $cargo -ne $package) {
    Write-Error "Version mismatch. Run .\scripts\version.ps1 -Set $cargo"
    exit 1
}

Write-Host ""
Write-Host "Version $cargo is consistent."
