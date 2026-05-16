# ♪ Music Player TUI

[![Rust](https://img.shields.io/badge/rust-1.85+-de5842?logo=rust)](https://www.rust-lang.org)
[![Crate](https://img.shields.io/badge/version-0.1.1-blue)](https://crates.io/crates/terminal-music-player)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)

**A terminal-based music player powered by yt-dlp** — Rust, [ratatui](https://github.com/ratatui-org/ratatui), [rodio](https://github.com/RustAudio/rodio). Streams audio from any site supported by yt-dlp into an in-memory buffer. No local files, no disk writes.

## Features

- **In-memory streaming** — yt-dlp pipes audio straight to a `Vec<u8>` buffer; rodio decodes and plays progressively. Playback starts before the download finishes.
- **Site-agnostic** — works with any URL yt-dlp supports (YouTube, Bilibili, SoundCloud, NicoNico, and hundreds more).
- **Playlist management** — add, delete, rename songs. Persisted as JSON in the platform-standard config directory.
- **Playback modes** — Sequential ↺, Repeat One ↺₁, Shuffle ⇄. Cycle with `m`.
- **Position memory** — resumes from where you left off. Press `r` to restart.
- **Seek** — ← / → to jump ±10 seconds.
- **Real-time progress** — current / total time displayed with a progress bar.
- **Error dialog** — invalid URLs or download failures show a clear error overlay.
- **Zero comments** across all source files.

## Prerequisites

| Tool | Version | Purpose |
|---|---|---|
| [Rust](https://www.rust-lang.org) | ≥ 1.85 (edition 2024) | Build & run |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | latest | Audio download from any supported site |

```bash
# macOS
brew install yt-dlp

# Linux (Debian/Ubuntu)
sudo apt install yt-dlp

# Windows (scoop)
scoop install yt-dlp
```

> **Note**: `ffmpeg` is **not** required. yt-dlp downloads AAC/m4a natively via `-f bestaudio` and pipes it to stdout without remuxing.

## Quick Start

```bash
cargo run
```

Opens the TUI in an alternate screen. Press `q` to quit.

### Keyboard Shortcuts

| Key | Action |
|---|---|
| `↑` / `↓` or `k` / `j` | Navigate playlist |
| `Enter` | Play selected song |
| `Space` | Pause / Resume |
| `←` / `→` | Seek -10s / +10s |
| `r` | Reset current song to 00:00 |
| `m` | Cycle playback mode (Sequential → Repeat One → Shuffle) |
| `a` | Add a URL |
| `e` | Edit selected song's alias |
| `d` | Delete selected song (with confirmation prompt) |
| `q` | Quit |

## Architecture

```
src/
├── main.rs        Entry point, terminal setup, event loop, key dispatch
├── app.rs         Application state (App), screen management (Screen enum)
├── ui.rs          ratatui rendering — Playlist, AddSong, EditAlias, dialogs
├── stream.rs      yt-dlp subprocess, streaming buffer (Arc<Mutex<Vec<u8>>> + Condvar)
├── player.rs      Background thread, mpsc channels, rodio playback
└── playlist.rs    Song & Playlist structs, JSON persistence
```

The **player** runs in a dedicated background thread. The UI communicates with it via mpsc channels:

```
┌──────────┐  Commands (mpsc)  ┌────────────┐
│   TUI    │ ────────────────▶ │  Player    │
│  Event   │ ◀──────────────── │ (thread)   │
│  Loop    │   Events (mpsc)   │            │
└──────────┘                   └─────┬──────┘
                                     │
                              ┌──────▼──────┐
                              │   rodio     │
                              │  (audio)    │
                              └─────────────┘
```

**Commands** (UI → player): `Play`, `Stop`, `PauseResume`, `SeekTo`
**Events** (player → UI): `Buffering`, `Started`, `Position`, `Paused`, `Resumed`, `Finished`, `Error`

### Audio Flow

```
yt-dlp stdout ──▶ StreamHandle (Arc<Mutex<Vec<u8>>> + Condvar) ──▶ rodio::Decoder ──▶ DeviceSink
```

yt-dlp downloads audio as AAC/m4a and writes it to stdout. The `StreamHandle` accumulates bytes in a shared `Vec<u8>`. A `Condvar` signals the decoder whenever new data arrives. rodio reads progressively — playback begins long before the full download completes.

## Playlist Storage

Playlists are saved as JSON in your platform's config directory:

| Platform | Path |
|---|---|
| macOS | `~/Library/Application Support/music-player/playlist.json` |
| Linux | `~/.config/music-player/playlist.json` |
| Windows | `%APPDATA%\music-player\playlist.json` |

## Development

```bash
cargo build          # debug build
cargo check          # type-check only (fastest)
cargo run            # run the TUI
```

## License

MIT
