@echo off
setlocal
cd /d "%~dp0"

set "EXE_PATH=%~dp0release\spotify-liquid-lyrics.exe"
if not exist "%EXE_PATH%" set "EXE_PATH=%~dp0src-tauri\target\release\spotify-liquid-lyrics.exe"

if exist "%EXE_PATH%" (
    start "" "%EXE_PATH%"
    exit /b 0
)

echo Release binary not found yet. Building Spotify Liquid Lyrics (Rust)...
set "PATH=%USERPROFILE%\.cargo\bin;%LOCALAPPDATA%\Microsoft\WinGet\Links;%PATH%"
cargo build --manifest-path "%~dp0src-tauri\Cargo.toml" --release --features custom-protocol
if exist "%~dp0src-tauri\target\release\spotify-liquid-lyrics.exe" (
    if not exist "%~dp0release" mkdir "%~dp0release"
    copy /Y "%~dp0src-tauri\target\release\spotify-liquid-lyrics.exe" "%~dp0release\spotify-liquid-lyrics.exe" >nul
    start "" "%~dp0release\spotify-liquid-lyrics.exe"
) else (
    echo Build failed. Please check compiler output above.
    pause
)
