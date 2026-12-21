<p align="center"><img src="docs/images/sirenuse-icon.png" width="96" alt="Sirenuse icon"></p>

<h1 align="center">Sirenuse</h1>

<p align="center">Live synced lyrics in a native Windows Dynamic Island, floating mini player, and full screen stage.</p>

<p align="center">
  <a href="https://github.com/MinhHoag/Sirenuse/releases"><b>Releases</b></a> ·
  <a href="#what-stands-out"><b>What stands out</b></a> ·
  <a href="#screenshots"><b>Screenshots</b></a> ·
  <a href="#get-started"><b>Get started</b></a> ·
  <a href="#for-developers"><b>For developers</b></a>
</p>

<!-- OpenScreen demo recording slot: drop your exported looping GIF at docs/images/sirenuse-demo.gif and swap the src below -->
<p align="center"><img src="docs/images/fullscreen-stage.png" width="840" alt="Sirenuse full screen lyrics stage with aurora backdrop, duet word-by-word highlight, and translated second line"></p>

---

## What stands out

- **A Dynamic Island that stays out of your way:** hovers at the top center with live lyrics, album art, and waveform bars, then smoothly tucks into a thin lip when your pointer gets close or dims to click-through over fullscreen games and videos.
- **Three coordinated native views:** switch seamlessly between the **Island**, a pinnable floating **Mini player** (Poster, Framed, or spinning Vinyl with side-by-side lyrics), and the **Full screen stage** (7 layouts from Split to Captions).
- **Word-by-word lyrics from 7 sources:** checks `lyricsplus`, `paxsenix`, `amll`, `unison`, `musixmatch`, `netease`, and `lrclib` in your chosen order, supports local `.lrc` / `.ttml` imports, per-song timing offsets, duet colors, backing vocals, and optional translation or romanization.
- **Built natively for Windows:** written in Rust with Direct2D, DirectComposition, and hardware-accelerated motion (15 style presets, 12 line transitions, 9 word animations, and 9 bundled open-licensed font families).
- **Works with what you already play:** reads Windows media sessions automatically with zero account login, includes an optional **Ignore web browsers** toggle in **Settings → General** to skip YouTube tabs, and offers an optional Chrome/Edge bridge (`extensions/sirenuse-bridge`) for tighter browser timing on Spotify Web and YouTube Music.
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
- **Network calls:** track metadata is sent to your enabled lyrics providers. Enabling **Translation** sends lyric text to Google Translate.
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
