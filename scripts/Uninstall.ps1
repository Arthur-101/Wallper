param([switch]$RemoveData)

$ErrorActionPreference = "Stop"

foreach ($name in @("wallper-ui", "wallper-core", "wallper-web-host")) {
    Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
}
Write-Host "Stopped running Wallper processes."

$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if (Get-ItemProperty -Path $runKey -Name "Wallper" -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $runKey -Name "Wallper" -ErrorAction SilentlyContinue
    Write-Host "Removed Start with Windows entry."
}

$shortcuts = @(
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Wallper.lnk"),
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Wallper.lnk")
)
foreach ($shortcut in $shortcuts) {
    if (Test-Path $shortcut) {
        Remove-Item -Path $shortcut -Force
        Write-Host "Removed shortcut: $shortcut"
    }
}

if ($RemoveData) {
    $data = Join-Path $env:LOCALAPPDATA "Wallper"
    if (Test-Path $data) {
        Remove-Item -Path $data -Recurse -Force
        Write-Host "Removed user data: $data"
    }
}

Write-Host "Wallper uninstalled."
