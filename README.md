<p align="center"><img src="docs/images/sirenuse-icon.png" width="96" alt="Sirenuse icon"></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/sirenuse-wordmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/sirenuse-wordmark-light.svg">
    <img src="docs/images/sirenuse-wordmark-light.svg" height="28" alt="Sirenuse">
  </picture>
</p>

<p align="center"><b>Windows' Dynamic Island, built specifically for your music.</b><br>Written entirely in Rust as a lightweight native background app that serves your music and stays out of your way.</p>

<p align="center">
  <a href="https://github.com/MinhHoag/Sirenuse/releases"><b>Releases</b></a> ·
  <a href="#lightweight-by-design"><b>Lightweight</b></a> ·
  <a href="#what-stands-out"><b>What stands out</b></a> ·
  <a href="#screenshots"><b>Screenshots</b></a> ·
  <a href="#get-started"><b>Get started</b></a> ·
  <a href="#for-developers"><b>For developers</b></a>
</p>

<p align="center"><img src="docs/images/sirenuse-demo.webp" width="840" alt="Sirenuse demo showing the Dynamic Island lyrics pill, expanded controls drawer, floating mini player, and full screen lyrics stage"></p>

---

## Lightweight by design

Pure Rust, Win32, Direct2D, and DirectComposition. No Electron, Chromium, or WebView2 runtime. The **Mini player**, **Full screen stage**, and **Settings** run as separate on-demand processes that exit completely when closed, so your everyday background footprint stays tiny.

| Mode / Artifact | CPU (normalized) | RAM (working set) | When closed |
| --- | ---: | ---: | ---: |
| Portable download (`Sirenuse-Windows-x64.zip`) | - | **8.73 MB** | - |
| Standalone binary (`sirenuse.exe`, 9 bundled fonts) | - | **17.76 MB** | - |
| Background island (idle / paused, thin lip) | **0.03%** | **64.6 MiB** | - |
| Background island (active lyrics + waveform, 30 fps) | **0.32%** | **65.4 MiB** | - |
| Mini player (vinyl + side-by-side lyrics) | **1.05%** | **74.4 MiB** | **0 MB** |
| Full screen stage (Aurora scene + word-by-word lyrics) | **1.49%** | **74.0 MiB** | **0 MB** |
| Settings window (native egui / OpenGL) | **0.16%** | **162.5 MiB** | **0 MB** |

<sub>Artifact sizes measured on Sirenuse v0.2.0; runtime CPU and RAM measured on v0.1.1 (`--demo`, steady-state `psutil` over 4 s per active mode, 2.5 s for Settings) on Windows build 10.0.26300 x64, AMD Ryzen 9 6900HS (8 cores / 16 logical threads). CPU is normalized across all 16 logical threads.</sub>

---

## What stands out

- **A Dynamic Island that stays out of your way:** hovers at the top center with live lyrics, album art, and waveform bars, then smoothly tucks into a thin lip when your pointer gets close or dims to click-through over fullscreen games and videos.
- **Three coordinated native views:** switch seamlessly between the **Island**, a pinnable floating **Mini player** (Poster, Framed, or spinning Vinyl with side-by-side lyrics), and the **Full screen stage** (7 layouts from Split to Captions).
- **Word-by-word lyrics from 7 sources:** checks `lyricsplus`, `paxsenix`, `amll`, `unison`, `musixmatch`, `netease`, and `lrclib` in your chosen order, supports local `.lrc` / `.ttml` imports, per-song timing offsets, duet colors, backing vocals, and optional translation or romanization.
- **Built natively for Windows:** written in Rust with Direct2D, DirectComposition, and hardware-accelerated motion (15 style presets, 12 line transitions, 9 word animations, and 9 bundled open-licensed font families).
- **Works with what you already play:** reads Windows media sessions with zero account login, enables curated desktop music apps by default (with web browsers and hybrid video players off until opted in), lets you switch or pin active media sources across the Island, Full screen stage, Mini player, and **Settings → General**, and offers an optional Chrome/Edge bridge (`extensions/sirenuse-bridge`) for tighter browser timing on Spotify Web and YouTube Music.
- **Global shortcuts are off by default:** Sirenuse never steals `Alt`, `Alt+Tab`, or app hotkeys unless you turn them on in **Settings → Shortcuts**, where every key binding is rebindable or clearable.

## Screenshots

| Island lyrics pill | Expanded controls drawer |
| :---: | :---: |
| ![Island pill showing word-by-word lyrics, album art, translation, and waveform](docs/images/island-lyrics.png) | ![Expanded island drawer with seek bar, playback buttons, waveform, and view toggles](docs/images/island-controls.png) |
| **Mini player (Vinyl + side-by-side lyrics)** | **Full screen stage** |
| ![Floating mini player with spinning vinyl artwork and synced translated lyrics](docs/images/mini-player.png) | ![Full screen stage with aurora ambience and duet word-by-word lyrics](docs/images/fullscreen-stage.png) |
| **Styles & visual presets** | **Shortcuts (off by default)** |
| ![Settings Styles tab with visual look presets and live island preview](docs/images/settings-styles.png) | ![Settings Shortcuts tab with global hotkeys toggle off by default and rebindable rows](docs/images/settings-shortcuts.png) |

<sub>Screenshots captured in Sirenuse Demo mode using built-in sample tracks.</sub>

## Get started

<table>
<tr>
<td width="150" align="center"><h1>1</h1><b>Launch</b></td>
<td>

Download the Windows x64 package from [Releases](https://github.com/MinhHoag/Sirenuse/releases), extract the folder, and run **`sirenuse.exe`**. Sirenuse lives in the system tray (click its icon for **Settings**; right-click to switch views, pause, or quit).

</td>
</tr>
<tr>
<td width="150" align="center"><h1>2</h1><b>Play music</b></td>
<td>

Start a song in Spotify, Apple Music, or any Windows media player. Lyrics, artwork, and waveform bars appear automatically. For tighter Spotify Web or YouTube Music timing, load the unpacked **`sirenuse-bridge`** folder in Chrome or Edge extensions.

</td>
</tr>
<tr>
<td width="150" align="center"><h1>3</h1><b>Make it yours</b></td>
<td>

Open **Settings** to pick a **Style**, tune the **Island**, **Mini player**, or **Full screen** stage, reorder **Sources**, or opt into global hotkeys in **Shortcuts**.

</td>
</tr>
</table>

## Privacy & shortcuts

- **Local by default:** settings, per-song offsets, local lyric imports, and cache stay in `%LOCALAPPDATA%\Sirenuse`.
- **No audio recorded:** the waveform reads live speaker output only to animate bars while music plays.
- **Network calls:** track metadata is sent to your enabled lyrics providers. Enabling **Translation** sends lyric text to Google Translate. Once per day (outside `--demo`), Sirenuse checks GitHub Releases for a newer stable version; you can turn this off in **Settings → General**.
- **Clean keyboard behavior:** global hotkeys are off out of the box and `Alt` is unbound. Player window shortcuts (`Space`, `Left`/`Right`, `F11`, `Tab`, `Esc`) only fire when a Sirenuse player window is focused, and every binding can be changed or cleared in **Shortcuts**.

---

<details id="for-developers">
<summary><b>For developers (build from source, architecture, demo mode & tests)</b></summary>

### Prerequisites

- Windows 10 or 11 (x64)
- Rust 1.85+ (edition 2024)
- Windows 10/11 SDK (`rc.exe` is used by `build.rs` to embed the application icon)

### Build, run, and test

```powershell
# Run workspace tests
cargo test --workspace

# Build the release binary
cargo build --release --bin sirenuse

# Launch (or double-click Start Sirenuse.cmd)
.\target\release\sirenuse.exe

# Run offline showcase mode with sample tracks and procedural album art
.\target\release\sirenuse.exe --demo
```

### Workspace layout

| Path | Responsibility |
| --- | --- |
| `src/` | Root daemon loop, local authenticated IPC server, placement, browser bridge, and `--demo` showcase player |
| `crates/sirenuse-core` | Track/lyric models, playback clock, LRC/TTML/JSON parsers, smart island policy, settings, hotkey parser, IPC types |
| `crates/sirenuse-lyrics` | Multi-provider lyric resolver, cache, local imports, translation, and romanization |
| `crates/sirenuse-win` | SMTC media worker, WASAPI audio analyzer & volume popout, fullscreen monitor guard, tray & global hotkeys, bundled fonts |
| `crates/sirenuse-island` | Direct2D / DirectComposition floating pill, cover mode, and expanded controls drawer |
| `crates/sirenuse-fullscreen` | Full screen lyrics stage and pinnable floating mini player with 15 ambience painters |
| `crates/sirenuse-settings` | On-demand native egui/OpenGL Settings UI with live search, previews, per-page reset, and Shortcuts rebinding |
| `extensions/sirenuse-bridge` | Optional Chrome/Edge extension publishing browser playback timing over localhost |

### CLI flags

| Flag | Action |
| --- | --- |
| `--demo` | Run offline with built-in sample tracks, procedural artwork, and synthetic waveform levels |
| `--settings` | Open the Settings window |
| `--toggle-controls` | Toggle the island playback controls drawer |
| `--fullscreen` | Toggle the full screen lyrics stage |
| `--mini` / `--toggle-mini` | Open or toggle the floating mini player |
| `--status` | Print daemon status JSON (track, state, lyrics source, hotkey status) |
| `--shutdown` | Gracefully stop the running daemon |

</details>

---

<sub>Visuals and motion inspired by Aurora Lyrics by J1stDev. Bundled typefaces are licensed under the SIL Open Font License.</sub>
