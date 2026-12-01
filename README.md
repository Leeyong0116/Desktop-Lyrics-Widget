# Spotify Liquid Lyrics (Rust + Tauri v2)

A featherlight, always-on-top **Liquid Glass** desktop floating lyrics widget for Spotify on Windows 10/11 — built natively in **Rust** with zero API keys or login required.

## Highlights
- **Single-File Native Rust Binary**: ~5.2 MB standalone `.exe` (`WebView2Loader` embedded inside — zero external `.dll` files required), ~25–35 MB RAM, near-0% CPU.
- **Zero-Setup Local Detection**: Reads Spotify Desktop (and browser media) directly via Windows WinRT `GlobalSystemMediaTransportControlsSessionManager` + Win32 fallback — no Spotify Developer account or OAuth needed.
- **5-Stage Synced Lyrics Engine**: Automatically fetches time-synced LRC (and word-level enhanced LRC + bilingual subtitles) from LRCLIB with local LRU disk caching.
- **Liquid Glass & Full-Width Album Backdrop**: Translucent frosted glass, specular Fresnel rim lighting, cursor-tracking light sheen, living ambient color aura, and a **one-click full-width HD album cover background** (click the album photo anytime to toggle).
- **Responsive Freeform Resizing & 3 Layouts**:
  - Drag any of the 8 edges/corners to resize smoothly with fluid `@container` typography scaling (and double-click the bottom-right grip to reset size).
  - **Mini Pill (`pill`)**: Ultra-compact 1-line floating capsule.
  - **Sing-Along Card (`compact`)**: 3-line focus stage with spring-animated transitions and real-time karaoke shimmer fill.
  - **Expanded View (`expanded`)**: Full scrollable lyrics list — click any line to seek Spotify directly to that moment.
- **Click-Through Ghost Mode**: Passes all mouse clicks through to apps/games underneath, while keeping a smart hover-to-unlock badge in the top-right corner.

## Quick Start

Double-click **`Start-Lyrics-Widget.bat`** — or run/copy the standalone single-file binary anywhere:

```powershell
.\release\spotify-liquid-lyrics.exe
```

To place a shortcut on your Desktop:

```powershell
powershell -ExecutionPolicy Bypass -File .\Create-Desktop-Shortcut.ps1
```

## Global Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Alt + Shift + L` | Toggle **Click-Through Ghost Mode** (Lock / Unlock) |
| `Alt + Shift + M` | Cycle Widget Size (`Mini Pill` → `3-Line Card` → `Expanded`) |
| `Alt + Shift + S` | Show / Hide Widget |

## Rebuilding from Source

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --release --features custom-protocol
```
