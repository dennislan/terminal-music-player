use anyhow::{Context, Result};
use std::io::{Read, Seek, SeekFrom};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

pub struct AudioState {
    pub data: Vec<u8>,
    pub finished: bool,
}

pub struct StreamHandle {
    state: Arc<Mutex<AudioState>>,
    cvar: Arc<Condvar>,
    pub pos: usize,
}

impl StreamHandle {
    /// Create a new StreamHandle.
    pub fn new(state: Arc<Mutex<AudioState>>, cvar: Arc<Condvar>, pos: usize) -> Self {
        Self { state, cvar, pos }
    }
}

impl Read for StreamHandle {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut state = self.state.lock().unwrap();
        while self.pos >= state.data.len() && !state.finished {
            state = self.cvar.wait(state).unwrap();
        }
        if self.pos >= state.data.len() {
            return Ok(0);
        }
        let available = state.data.len() - self.pos;
        let to_read = buf.len().min(available);
        buf[..to_read].copy_from_slice(&state.data[self.pos..self.pos + to_read]);
        self.pos += to_read;
        Ok(to_read)
    }
}

impl Seek for StreamHandle {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let mut state = self.state.lock().unwrap();

        let target = match pos {
            SeekFrom::Start(offset) => offset as i64,
            SeekFrom::Current(delta) => self.pos as i64 + delta,
            SeekFrom::End(offset) => {
                // For negative or zero offset from end, return current length
                // without waiting for completion, allowing decoder to start immediately.
                if offset <= 0 {
                    state.data.len() as i64 + offset
                } else {
                    while !state.finished {
                        state = self.cvar.wait(state).unwrap();
                    }
                    state.data.len() as i64 + offset
                }
            }
        };

        let target = target.max(0) as usize;

        while target > state.data.len() && !state.finished {
            state = self.cvar.wait(state).unwrap();
        }

        self.pos = target.min(state.data.len());
        Ok(self.pos as u64)
    }
}

unsafe impl Send for StreamHandle {}
unsafe impl Sync for StreamHandle {}

#[derive(Clone)]
pub struct StreamWriter {
    state: Arc<Mutex<AudioState>>,
    cvar: Arc<Condvar>,
}

impl StreamWriter {
    /// Create a new StreamWriter.
    pub fn new(state: Arc<Mutex<AudioState>>, cvar: Arc<Condvar>) -> Self {
        Self { state, cvar }
    }
}

impl StreamWriter {
    pub fn write(&self, data: &[u8]) {
        let mut state = self.state.lock().unwrap();
        state.data.extend_from_slice(data);
        self.cvar.notify_all();
    }

    pub fn finish(&self) {
        let mut state = self.state.lock().unwrap();
        state.finished = true;
        self.cvar.notify_all();
    }
}

pub struct AudioStream {
    pub handle: StreamHandle,
    /// Duration known at fetch time (may be 0 while metadata is still loading).
    pub duration_secs: f64,
    /// Background metadata updates; written once the duration lookup finishes.
    pub duration_cell: Arc<Mutex<f64>>,
    pub download_error: Arc<Mutex<Option<String>>>
}

// ---------------------------------------------------------------------------
// Duration fetching (uses yt-dlp for all URL types)
// ---------------------------------------------------------------------------

pub fn get_duration(url: &str) -> Result<f64> {
    let output = Command::new("yt-dlp")
        .args([
            "--print", "duration",
            "--skip-download",   // Don't actually download the file
            "--retries", "10",   // Moderate retry for transient network issues
            "--referer", "https://www.bilibili.com/",  // Required for newer BiliBili videos
            url,
        ])
        .output()
        .context("Failed to run yt-dlp")?;

    if !output.status.success() {
        anyhow::bail!(
            "yt-dlp failed to get duration: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Get the last non-empty line (yt-dlp may print duration on each retry)
    let duration_line = stdout.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "NA")
        .last()
        .ok_or_else(|| anyhow::Error::msg("No valid duration output from yt-dlp"))?;
    let duration: f64 = duration_line
        .parse()
        .context("Failed to parse duration from yt-dlp output")?;
    Ok(duration)
}

// ---------------------------------------------------------------------------
// Audio stream creation (uses yt-dlp for all URL types)
// ---------------------------------------------------------------------------

pub fn create_audio_stream(url: &str) -> Result<AudioStream> {
    let state = Arc::new(Mutex::new(AudioState {
        data: Vec::new(),
        finished: false,
    }));
    let cvar = Arc::new(Condvar::new());

    let handle = StreamHandle {
        state: state.clone(),
        cvar: cvar.clone(),
        pos: 0,
    };

    let writer = StreamWriter {
        state: state.clone(),
        cvar: cvar.clone(),
    };

    let download_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let dl_err = download_error.clone();

    let fail_state = state.clone();
    let fail_cvar = cvar.clone();

    let duration_cell: Arc<Mutex<f64>> = Arc::new(Mutex::new(0.0));
    let dur_cell = duration_cell.clone();

    let url = url.to_string();

    // Start the download immediately so playback can begin as soon as enough
    // audio bytes have arrived; metadata lookups must not delay streaming.
    let url_clone = url.clone();
    let _join_handle = thread::Builder::new()
        .name("audio-download".into())
        .spawn(move || {
            let result = download_ytdlp_to_buffer(&url_clone, writer);
            if let Err(e) = result {
                *dl_err.lock().unwrap() = Some(format!("Audio download error: {}", e));
                let mut s = fail_state.lock().unwrap();
                s.finished = true;
                fail_cvar.notify_all();
            }
        })
        .context("Failed to spawn download thread")?;

    // Fetch duration in the background; the result lands in duration_cell.
    let dur_url = url.clone();
    let _ = thread::Builder::new()
        .name("audio-duration".into())
        .spawn(move || {
            if let Ok(d) = get_duration(&dur_url) {
                *dur_cell.lock().unwrap() = d;
            }
        });

    let initial_duration = *duration_cell.lock().unwrap();

    Ok(AudioStream {
        handle,
        duration_secs: initial_duration,
        duration_cell,
        download_error,
    })
}

/// Download audio using yt-dlp and write to the buffer.
fn download_ytdlp_to_buffer(url: &str, writer: StreamWriter) -> Result<()> {
    let mut child = Command::new("yt-dlp")
        .args([
            "-f", "bestaudio/best",
            "-o", "-",
            "--no-playlist",
            "--no-warnings",  // Keep non-fatal yt-dlp chatter off the TUI
            "--referer", "https://www.bilibili.com/",  // Required for newer BiliBili videos
            url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())  // Collect stderr so yt-dlp logs never corrupt the TUI
        .spawn()
        .context("Failed to start yt-dlp")?;

    let mut stdout = child.stdout.take().context("No stdout from yt-dlp")?;
    let mut stderr = child.stderr.take().context("No stderr from yt-dlp")?;

    // Drain stderr on a helper thread so yt-dlp never blocks on a full pipe.
    let stderr_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let stderr_sink = stderr_text.clone();
    let _stderr_thread = thread::Builder::new()
        .name("yt-dlp-stderr".into())
        .spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let chunk = String::from_utf8_lossy(&buf[..n]);
                        stderr_sink.lock().unwrap().push_str(&chunk);
                    }
                }
            }
        });

    let mut buf = vec![0u8; 65536];

    loop {
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => writer.write(&buf[..n]),
            Err(e) => {
                anyhow::bail!("Read error from yt-dlp pipe: {}", e);
            }
        }
    }

    let status = child.wait().context("Failed to wait for yt-dlp")?;
    if !status.success() {
        let stderr_msg = stderr_text.lock().unwrap().trim().to_string();
        let detail = if stderr_msg.is_empty() {
            format!("{:?}", status.code())
        } else {
            stderr_msg
        };
        anyhow::bail!("yt-dlp exited with error: {}", detail);
    }

    writer.finish();
    Ok(())
}
