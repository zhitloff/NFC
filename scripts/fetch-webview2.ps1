# Downloads the latest official WebView2 "Fixed Version" runtime for x64 and
# extracts it next to the repo tools folder.
#
#   powershell -ExecutionPolicy Bypass -File .\scripts\fetch-webview2.ps1
#
# Prints the extracted runtime folder, which is what build-portable.ps1
# -WebView2Runtime expects.

param(
    [string]$OutDir = ".tools\webview2"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root $OutDir
New-Item -ItemType Directory -Force -Path $target | Out-Null

Write-Host "Resolving the latest fixed runtime from Microsoft..."
$page = Invoke-WebRequest "https://developer.microsoft.com/en-us/microsoft-edge/webview2/" -UseBasicParsing
$match = [regex]::Match(
    $page.Content,
    'x64","(https:[^"]+?FixedVersionRuntime[^"]+?\.x64\.cab)"'
)
if (-not $match.Success) {
    throw "Could not find the x64 fixed runtime URL on the WebView2 page."
}

$url = $match.Groups[1].Value -replace '\\u002F', '/'
$fileName = [System.IO.Path]::GetFileName($url)
$cab = Join-Path $target $fileName

if (-not (Test-Path $cab)) {
    Write-Host "Downloading $fileName ..."
    Invoke-WebRequest $url -OutFile $cab
} else {
    Write-Host "Using cached $fileName"
}

$folderName = [System.IO.Path]::GetFileNameWithoutExtension($fileName)
$folder = Join-Path $target $folderName

if (-not (Test-Path (Join-Path $folder "msedgewebview2.exe"))) {
    Write-Host "Extracting..."
    & expand.exe $cab -F:* $target | Out-Null
}

if (-not (Test-Path (Join-Path $folder "msedgewebview2.exe"))) {
    throw "Extraction failed: msedgewebview2.exe not found in $folder"
}

$size = [math]::Round((Get-ChildItem $folder -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)
Write-Host ""
Write-Host "Fixed runtime ready: $folder ($size MB)"
Write-Host "Use it with: .\scripts\build-portable.ps1 -WebView2Runtime `"$folder`""
