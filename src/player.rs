use crate::bilibili;
use crate::bilibili::AudioStream;
use crate::playlist::Song;
use rodio::stream::DeviceSinkBuilder;
use rodio::Decoder;
use std::sync::mpsc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub enum PlayerCommand {
    Play(Song),
    Stop,
    PauseResume,
    SeekTo(f64),
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    Buffering(String),
    Started(String, f64),
    Position(Duration),
    Paused,
    Resumed,
    Finished,
    Error(String),
}

pub struct Player {
    cmd_tx: Sender<PlayerCommand>,
    event_rx: Receiver<PlayerEvent>,
}

impl Player {
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();

        thread::spawn(move || {
            player_main(cmd_rx, event_tx);
        });

        Player { cmd_tx, event_rx }
    }

    pub fn send(&self, cmd: PlayerCommand) {
        self.cmd_tx.send(cmd).ok();
    }

    pub fn try_recv(&self) -> Option<PlayerEvent> {
        self.event_rx.try_recv().ok()
    }
}

fn player_main(cmd_rx: Receiver<PlayerCommand>, event_tx: Sender<PlayerEvent>) {
    let (_sink, player) = match DeviceSinkBuilder::open_default_sink() {
        Ok(s) => {
            let mixer = s.mixer();
            let p = rodio::Player::connect_new(&mixer);
            (Some(s), Some(p))
        }
        Err(e) => {
            event_tx
                .send(PlayerEvent::Error(format!(
                    "Audio output unavailable: {}",
                    e
                )))
                .ok();
            (None, None)
        }
    };

    let mut is_playing = false;
    let mut download_error: Option<Arc<Mutex<Option<String>>>> = None;

    loop {
        if let Ok(cmd) = cmd_rx.recv_timeout(Duration::from_millis(500)) {
            match cmd {
                PlayerCommand::Play(song) => {
                    let alias = song.alias.clone();

                    event_tx
                        .send(PlayerEvent::Buffering(alias.clone()))
                        .ok();

                    match bilibili::create_audio_stream(&song.url) {
                        Ok(stream) => {
                            let AudioStream { handle, duration_secs, join_handle, download_error: dl_err } = stream;

                            match Decoder::new(handle) {
                                Ok(source) => {
                                    if let Some(ref p) = player {
                                        p.clear();
                                        p.append(source);
                                        p.play();
                                        is_playing = true;

                                        if song.last_position > 0.0 {
                                            let pos = Duration::from_secs_f64(
                                                song.last_position.min(duration_secs),
                                            );
                                            let _ = p.try_seek(pos);
                                        }

                                        if let Some(err) = dl_err.lock().unwrap().take() {
                                            p.stop();
                                            is_playing = false;
                                            event_tx
                                                .send(PlayerEvent::Error(err))
                                                .ok();
                                        } else {
                                            download_error = Some(dl_err);
                                            event_tx
                                            .send(PlayerEvent::Started(
                                                alias,
                                                duration_secs,
                                            ))
                                            .ok();
                                        }
                                    }
                                }
                                Err(e) => {
                                    let err_msg = dl_err.lock().unwrap().take()
                                        .unwrap_or_else(|| format!("Audio decode error: {}", e));
                                    event_tx
                                        .send(PlayerEvent::Error(err_msg))
                                        .ok();
                                }
                            }

                            drop(join_handle);
                        }
                        Err(e) => {
                            event_tx
                                .send(PlayerEvent::Error(format!(
                                    "Stream error: {}",
                                    e
                                )))
                                .ok();
                        }
                    }
                }
                PlayerCommand::Stop => {
                    if let Some(ref p) = player {
                        p.stop();
                    }
                    is_playing = false;
                    download_error = None;
                }
                PlayerCommand::PauseResume => {
                    if let Some(ref p) = player {
                        if p.is_paused() {
                            p.play();
                            event_tx.send(PlayerEvent::Resumed).ok();
                        } else if is_playing {
                            p.pause();
                            event_tx.send(PlayerEvent::Paused).ok();
                        }
                    }
                }
                PlayerCommand::SeekTo(pos_secs) => {
                    if let Some(ref p) = player {
                        let pos = Duration::from_secs_f64(pos_secs);
                        let _ = p.try_seek(pos);
                    }
                }
            }
        }

        if let Some(ref dl_err) = download_error {
            let err = dl_err.lock().unwrap().take();
            if let Some(msg) = err {
                download_error = None;
                if let Some(ref p) = player {
                    p.stop();
                }
                is_playing = false;
                event_tx.send(PlayerEvent::Error(msg)).ok();
            }
        }

        if let Some(ref p) = player {
            if is_playing {
                let pos = p.get_pos();
                event_tx.send(PlayerEvent::Position(pos)).ok();
            }

            if is_playing && p.empty() && !p.is_paused() {
                is_playing = false;
                event_tx.send(PlayerEvent::Finished).ok();
            }
        }
    }
}
