# Music Player TUI

Terminal-based Bilibili music player built with Rust, ratatui, and rodio. Streams audio directly from Bilibili — no local downloads, no files on disk.

## Features

- **Streaming playback** — yt-dlp pipes audio directly into an in-memory buffer; rodio decodes progressively. No temp files.
- **Bilibili support** — paste any Bilibili video URL, assign a friendly alias, and play the audio track.
- **Playlist management** — add, delete, rename songs. Persisted to `{config_dir}/music-player/playlist.json` (`~/Library/Application Support` on macOS, `~/.config` on Linux, `%APPDATA%` on Windows).
- **Playback modes** — Sequential (↺), Repeat One (↺1), Shuffle (⇄). Cycle with `m`.
- **Position memory** — resumes from where you left off. Press `r` to restart from 00:00.
- **Seek** — ←/→ to jump ±10 seconds.
- **Error dialog** — invalid URLs trigger a clear error overlay.
- **Zero comments** across all source files.

## Dependencies

- Rust ≥ 1.85 (edition 2024)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp) — audio download backend (`brew install yt-dlp`)

## Usage

```bash
cargo run
```

Opens the TUI in an alternate screen. Press `q` to quit.

### Keyboard shortcuts

| Key | Action |
|---|---|
| `↑` / `↓` or `k` / `j` | Navigate playlist |
| `Enter` | Play selected song |
| `Space` | Pause / Resume |
| `←` / `→` | Seek -10s / +10s |
| `r` | Reset current song to 00:00 |
| `m` | Cycle playback mode (Sequential → Repeat One → Shuffle) |
| `a` | Add a Bilibili URL |
| `e` | Edit selected song's alias |
| `d` | Delete selected song (confirmation prompt) |
| `q` | Quit |

## Architecture

```
main.rs         Entry point, terminal setup, event loop, key dispatch
app.rs          App state, screen management, playlist operations
ui.rs           ratatui rendering — Playlist, AddSong, EditAlias, dialogs
bilibili.rs     yt-dlp subprocess, streaming buffer (Arc+Mutex+Condvar)
player.rs       Background thread, mpsc channels, rodio playback
playlist.rs     Song/Playlist structs, JSON persistence
```

The player runs in a dedicated background thread. Communication uses mpsc channels:

- **Commands** (UI → player): `Play`, `Stop`, `PauseResume`, `SeekTo`
- **Events** (player → UI): `Buffering`, `Started`, `Position`, `Paused`, `Resumed`, `Finished`, `Error`

Audio flows from yt-dlp's stdout into a shared `Vec<u8>` buffer. The download thread signals a Condvar when new data arrives. rodio's decoder reads from this buffer progressively, so playback starts before the full download completes.

## License

MIT
