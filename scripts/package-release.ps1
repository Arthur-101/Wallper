param([switch]$Build, [string]$Version = "1.0.0")

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root "target\release"
Push-Location $root
try {
    if ($Build) {
        cargo build --release --offline --workspace -j 1
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    }
} finally {
    Pop-Location
}

foreach ($exe in @("wallper-core.exe", "wallper-ui.exe", "wallper-web-host.exe")) {
    if (-not (Test-Path (Join-Path $target $exe))) {
        throw "Missing $target\$exe. Build the workspace first."
    }
}
$wallpapers = Join-Path $root "wallpapers"
if (-not (Test-Path $wallpapers)) {
    throw "Missing $wallpapers."
}

$dist = Join-Path $root "dist"
$name = "Wallper-v$Version-win64"
$stage = Join-Path $dist $name
if (Test-Path $stage) {
    Remove-Item -Path $stage -Recurse -Force
}
New-Item -ItemType Directory -Path $stage -Force | Out-Null

foreach ($exe in @("wallper-core.exe", "wallper-ui.exe", "wallper-web-host.exe")) {
    Copy-Item -Path (Join-Path $target $exe) -Destination $stage
}

$wpDest = Join-Path $stage "wallpapers"
New-Item -ItemType Directory -Path $wpDest -Force | Out-Null
Get-ChildItem -Path $wallpapers -Recurse -File | Where-Object {
    $_.Extension -notin @(".tmp", ".bak")
} | ForEach-Object {
    $rel = $_.FullName.Substring($wallpapers.Length).TrimStart('\')
    $dest = Join-Path $wpDest $rel
    New-Item -ItemType Directory -Path (Split-Path -Parent $dest) -Force | Out-Null
    Copy-Item -Path $_.FullName -Destination $dest
}

Copy-Item -Path (Join-Path $root "README.md") -Destination $stage
Copy-Item -Path (Join-Path $root "LICENSE") -Destination $stage
Copy-Item -Path (Join-Path $root "scripts\Install.ps1") -Destination (Join-Path $stage "Install.ps1")
Copy-Item -Path (Join-Path $root "scripts\Uninstall.ps1") -Destination (Join-Path $stage "Uninstall.ps1")

$zip = Join-Path $dist "$name.zip"
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -Force

$count = (Get-ChildItem -Path $stage -Recurse -File).Count
$sizeMB = [Math]::Round((Get-Item $zip).Length / 1MB, 2)
Write-Host "Staged $count files in $stage"
Write-Host "Created $zip ($sizeMB MB)"
