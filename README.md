# ♪ Terminal Music Player

A lightweight terminal-based music player with in-memory streaming. Play audio from any site yt-dlp supports — YouTube, Bilibili, SoundCloud, and hundreds more — without writing files to disk.

[![Rust](https://img.shields.io/badge/rust-1.85+-de5842?logo=rust)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)

---

## Features

- **In-memory streaming** — yt-dlp pipes audio directly into a shared buffer; rodio decodes and plays progressively. Playback starts before the download finishes.
- **Universal source support** — any URL yt-dlp handles: YouTube, Bilibili, SoundCloud, NicoNico, and hundreds more. Bilibili works with a pure Rust backend (no yt-dlp required).
- **Playlist management** — add, delete, rename, and reorder songs. Persisted as JSON in your platform's standard config directory.
- **Quick jump** — type a number (1–9) then Enter to play any song instantly. Rapid inputs are coalesced; only the last selection plays.
- **Playback modes** — Sequential ↺, Repeat One ↺₁, Shuffle ⇄. Cycle with `m`.
- **Position memory** — automatically resumes from where you left off. Press `r` to restart.
- **Seek** — `←` / `→` to jump ±10 seconds.
- **Error handling** — invalid URLs or download failures show a clear error overlay.

---

## Prerequisites

| Tool | Version | Purpose |
|---|---|---|
| Rust | ≥ 1.85 (edition 2024) | Build & run |
| yt-dlp | latest | Audio download (except Bilibili) |

### Install yt-dlp

```bash
# macOS
brew install yt-dlp

# Linux (Debian/Ubuntu)
sudo apt install yt-dlp

# Windows (scoop)
scoop install yt-dlp
```

---

## Installation

### From crates.io

```bash
cargo install terminal-music-player
```

### From source

```bash
git clone https://github.com/dennislan/terminal-music-player.git
cd terminal-music-player
cargo build --release
```

The binary is at `target/release/music-player`.

---

## Usage

```bash
cargo run
# or
./target/release/music-player
```

The application opens in an alternate screen. Press `q` to quit.

### Keyboard Shortcuts

#### Navigation & Playback

| Key | Action |
|---|---|
| `↑` / `↓` or `k` / `j` | Navigate playlist |
| `Enter` | Play selected song |
| `0`–`9` then `Enter` | Jump to song by number (1-based) |
| `Space` | Pause / Resume |
| `←` / `→` | Seek −10s / +10s |
| `r` | Restart current song |
| `m` | Cycle playback mode |

#### Playlist Management

| Key | Action |
|---|---|
| `a` | Add a song by URL |
| `e` | Edit selected song's alias |
| `d` | Delete selected song (confirmation prompt) |
| `Alt+↑` / `Alt+↓` | Reorder song up / down |

#### Other

| Key | Action |
|---|---|
| `q` | Quit (saves position and playlist) |
| `Esc` | Cancel number input / dismiss dialog |

---

## Architecture

```
src/
├── main.rs        Entry point, terminal setup, event loop, key dispatch
├── lib.rs         Library crate root
├── app.rs         Application state, screen management, input handling
├── ui.rs          ratatui rendering — Playlist, forms, dialogs, progress bar
├── stream.rs      yt-dlp subprocess, streaming buffer (Arc<Mutex<Vec<u8>>> + Condvar)
├── player.rs      Background thread, mpsc channels, rodio playback
├── playlist.rs    Song & Playlist structs, JSON persistence
└── bili.rs        Pure Rust Bilibili API client — WBI signing, audio DASH download
```

### Event flow

The player runs in a dedicated background thread. The TUI communicates via mpsc channels:

```
TUI ──(Play, Stop, PauseResume, SeekTo)──▶ Player (thread)
TUI ◀──(Buffering, Started, Position, Error, Finished)── Player (thread)

Player ──▶ rodio ──▶ DeviceSink (audio output)
```

### Streaming

```
yt-dlp stdout ──▶ Buffer (Arc<Mutex<Vec<u8>>> + Condvar) ──▶ rodio::Decoder ──▶ Speaker
```

yt-dlp downloads audio and writes to stdout. A background thread accumulates bytes into a shared buffer. A `Condvar` signals the decoder on new data. rodio reads progressively — playback begins long before the download completes.

Bilibili URLs bypass yt-dlp entirely: `bili.rs` authenticates with WBI signing, fetches the audio DASH stream, and pipes it through the same buffer pipeline.

---

## Playlist Storage

Playlists are stored as JSON in your platform's config directory:

| Platform | Path |
|---|---|
| macOS | `~/Library/Application Support/music-player/playlist.json` |
| Linux | `~/.config/music-player/playlist.json` |
| Windows | `%APPDATA%\music-player\playlist.json` |

Each song stores: `url`, `alias`, and `last_position` for resume.

---

## Development

```bash
cargo check          # type-check (fastest feedback)
cargo test           # run all tests
cargo clippy         # lint
cargo fmt            # format
```

### Release build

```bash
chmod +x build.sh
./build.sh
```

Tests run first; a failing test aborts the build.

---

## License

MIT

---

## Screenshots

<div align="center">

| Playlist | Add Song | Edit Alias |
|---|---|---|
| ![Playlist](assets/P0.png) | ![Add Song](assets/P1-Add.png) | ![Edit Alias](assets/P2-Edit.png) |

</div>

---

## ☕ Support

If this project is useful to you, consider buying me a coffee!

<div align="center">
  <table>
    <tr>
      <td align="center"><img src="assets/wechat_pay.jpg" alt="WeChat Pay" width="200"/><br>WeChat Pay</td>
      <td align="center"><img src="assets/alipay.jpg" alt="AliPay" width="200"/><br>AliPay</td>
    </tr>
  </table>
</div>

Thank you for your support! 💙
