param([switch]$DesktopShortcut, [switch]$AutoStart)

$ErrorActionPreference = "Stop"

$root = $PSScriptRoot
foreach ($item in @("wallper-ui.exe", "wallper-core.exe", "wallpapers")) {
    if (-not (Test-Path (Join-Path $root $item))) {
        throw "Missing '$item' in $root. Run this script from the extracted release folder."
    }
}

$shell = New-Object -ComObject WScript.Shell
$ui = Join-Path $root "wallper-ui.exe"

$startMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
New-Item -ItemType Directory -Path $startMenuDir -Force | Out-Null
$lnk = $shell.CreateShortcut((Join-Path $startMenuDir "Wallper.lnk"))
$lnk.TargetPath = $ui
$lnk.WorkingDirectory = $root
$lnk.Save()
Write-Host "Created Start Menu shortcut: $startMenuDir\Wallper.lnk"

if ($DesktopShortcut) {
    $desktopLnk = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "Wallper.lnk"))
    $desktopLnk.TargetPath = $ui
    $desktopLnk.WorkingDirectory = $root
    $desktopLnk.Save()
    Write-Host "Created Desktop shortcut: $([Environment]::GetFolderPath('Desktop'))\Wallper.lnk"
}

if ($AutoStart) {
    $core = Join-Path $root "wallper-core.exe"
    Set-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "Wallper" -Value "`"$core`""
    Write-Host "Enabled Start with Windows (HKCU Run: Wallper)."
}

Write-Host "Wallper installed from $root"
