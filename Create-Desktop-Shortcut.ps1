$ErrorActionPreference = 'Stop'
$exePath = Join-Path $PSScriptRoot 'release\spotify-liquid-lyrics.exe'
if (-not (Test-Path $exePath)) {
  $exePath = Join-Path $PSScriptRoot 'src-tauri\target\release\spotify-liquid-lyrics.exe'
}
$iconPath = Join-Path $PSScriptRoot 'src-tauri\icons\icon.ico'

if (-not (Test-Path $exePath)) {
  Write-Host "Release executable not found at: $exePath" -ForegroundColor Yellow
  Write-Host "Run Start-Lyrics-Widget.bat first to launch or build it."
  exit 1
}

$desktopDir = [Environment]::GetFolderPath('Desktop')
$shortcutPath = Join-Path $desktopDir 'Spotify Liquid Lyrics.lnk'

$wsh = New-Object -ComObject WScript.Shell
$sc = $wsh.CreateShortcut($shortcutPath)
$sc.TargetPath = $exePath
$sc.WorkingDirectory = Split-Path $exePath
$sc.IconLocation = $iconPath
$sc.Description = 'Floating Liquid Glass Spotify Lyrics Widget (Rust)'
$sc.Save()

Write-Host "Created Desktop shortcut: $shortcutPath" -ForegroundColor Green
