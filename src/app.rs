pub use crate::playlist::PlayMode;
use crate::playlist::{Playlist, Song};
use crate::player::{Player, PlayerCommand, PlayerEvent};
use rand::RngExt;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Playlist,
    AddSong,
    EditAlias,
    ConfirmDelete,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputField {
    Url,
    Alias,
}

pub struct App {
    pub playlist: Playlist,
    pub player: Player,
    pub screen: Screen,
    pub selected_index: usize,
    pub current_song: Option<String>,
    pub is_paused: bool,
    pub is_buffering: bool,
    pub current_position: f64,
    pub total_duration: f64,
    pub status_message: Option<String>,
    pub input_url: String,
    pub input_alias: String,
    pub input_focus: InputField,
    pub should_quit: bool,
    pub play_mode: PlayMode,
    pub status_restore: Option<(String, Instant)>,
    pub delete_target: usize,
    pub error_message: String,
}

impl App {
    pub fn new() -> anyhow::Result<Self> {
        let playlist = Playlist::load()?;
        let player = Player::new();

        let selected_index = playlist
            .last_played_alias
            .as_ref()
            .and_then(|alias| playlist.songs.iter().position(|s| &s.alias == alias))
            .unwrap_or(0);

        let status_message = if playlist.songs.is_empty() {
            Some("Press [a] to add bilibili music page url".to_string())
        } else {
            Some("Press [Enter] to play".to_string())
        };
        let play_mode = playlist.play_mode;

        Ok(App {
            playlist,
            player,
            screen: Screen::Playlist,
            selected_index,
            current_song: None,
            is_paused: false,
            is_buffering: false,
            current_position: 0.0,
            total_duration: 0.0,
            status_message,
            input_url: String::new(),
            input_alias: String::new(),
            input_focus: InputField::Url,
            should_quit: false,
            play_mode,
            status_restore: None,
            delete_target: 0,
            error_message: String::new(),
        })
    }

    fn save_current_position(&mut self) {
        if let Some(ref alias) = self.current_song {
            let pos = self.current_position;
            if let Some(song) = self.playlist.songs.iter_mut().find(|s| &s.alias == alias) {
                song.last_position = pos;
            }
        }
    }

    pub fn poll_events(&mut self) {
        while let Some(event) = self.player.try_recv() {
            match event {
                PlayerEvent::Buffering(alias) => {
                    self.is_buffering = true;
                    self.current_song = Some(alias.clone());
                    self.status_message = Some(format!("Downloading: {}", alias));
                }
                PlayerEvent::Started(alias, duration) => {
                    self.is_buffering = false;
                    self.current_song = Some(alias.clone());
                    self.is_paused = false;
                    self.total_duration = duration;
                    self.status_message = Some(format!("Now playing: {}", alias));
                }
                PlayerEvent::Position(pos) => {
                    self.current_position = pos.as_secs_f64();
                }
                PlayerEvent::Paused => {
                    self.is_paused = true;
                    self.save_current_position();
                    self.status_message = Some("Paused".to_string());
                }
                PlayerEvent::Resumed => {
                    self.is_paused = false;
                    self.status_message = Some("Resumed".to_string());
                }
                PlayerEvent::Finished => {
                    // Reset last_position to 0 so replay (RepeatOne) doesn't seek to end
                    if let Some(ref alias) = self.current_song {
                        if let Some(song) = self.playlist.songs.iter_mut().find(|s| s.alias == *alias) {
                            song.last_position = 0.0;
                        }
                    }
                    self.save_playlist();
                    self.current_song = None;
                    self.is_paused = false;
                    self.is_buffering = false;
                    self.current_position = 0.0;

                    if self.playlist.songs.is_empty() {
                        self.status_message = Some("No songs. Press [a] to add a Bilibili URL.".to_string());
                        return;
                    }

                    let next = match self.play_mode {
                        PlayMode::RepeatOne => self.selected_index,
                        PlayMode::Sequential => {
                            (self.selected_index + 1) % self.playlist.songs.len()
                        }
                        PlayMode::Shuffle => {
                            let mut rng = rand::rng();
                            let mut idx = rng.random_range(0..self.playlist.songs.len());
                            if self.playlist.songs.len() > 1 && idx == self.selected_index {
                                idx = (idx + 1) % self.playlist.songs.len();
                            }
                            idx
                        }
                    };
                    self.selected_index = next;
                    self.play_selected();
                    self.status_message = Some(format!(
                        "Auto-playing next: {}",
                        self.playlist.songs[next].alias
                    ));
                }
                PlayerEvent::Error(msg) => {
                    self.is_buffering = false;
                    if msg.starts_with("Stream error:") || msg.starts_with("Audio download error:") {
                        self.screen = Screen::Error;
                        self.error_message =
                            "Cannot play. Please confirm if the URL is a Bilibili music page."
                                .to_string();
                        self.status_message = None;
                        self.current_song = None;
                        self.is_paused = false;
                        self.current_position = 0.0;
                        self.total_duration = 0.0;
                    } else {
                        self.status_message = Some(format!("Error: {}", msg));
                    }
                }
            }
        }
    }

    pub fn save_last_played(&mut self) {
        let alias = self
            .current_song
            .clone()
            .or_else(|| self.playlist.songs.get(self.selected_index).map(|s| s.alias.clone()));
        self.playlist.last_played_alias = alias;
    }

    pub fn save_playlist(&self) {
        if let Err(e) = self.playlist.save() {
            eprintln!("Failed to save playlist: {}", e);
        }
    }

    pub fn save_current_position_quiet(&mut self) {
        if let Some(ref alias) = self.current_song.clone() {
            let pos = self.current_position;
            if let Some(song) = self.playlist.songs.iter_mut().find(|s| &s.alias == alias) {
                song.last_position = pos;
            }
        }
    }

    pub fn reset_position(&mut self) {
        let current = self.current_song.clone();
        if let Some(ref alias) = current {
            if let Some(idx) = self.playlist.songs.iter().position(|s| &s.alias == alias) {
                self.selected_index = idx;
            }
            if let Some(song) = self.playlist.songs.iter_mut().find(|s| &s.alias == alias) {
                song.last_position = 0.0;
            }
            self.save_playlist();
            self.current_position = 0.0;
            self.is_paused = false;
            self.play_selected();
            self.status_message = Some("Restarting from beginning".to_string());
        }
    }

    pub fn play_selected(&mut self) {
        self.save_current_position();
        self.save_playlist();
        if let Some(song) = self.playlist.songs.get(self.selected_index) {
            self.player.send(PlayerCommand::Play(song.clone()));
        }
    }

    pub fn toggle_pause(&self) {
        self.player.send(PlayerCommand::PauseResume);
    }

    pub fn add_song(&mut self) {
        let url = self.input_url.trim().to_string();
        let alias = self.input_alias.trim().to_string();

        if url.is_empty() || alias.is_empty() {
            self.status_message = Some("Both URL and alias are required".to_string());
            return;
        }

        if !url.contains("bilibili.com") && !url.contains("b23.tv") {
            self.status_message = Some(
                "URL does not look like a Bilibili link. Proceeding anyway...".to_string(),
            );
        }

        if self.playlist.songs.iter().any(|s| s.alias == alias) {
            self.status_message = Some("Alias already exists".to_string());
            return;
        }

        self.playlist.songs.push(Song { url, alias, last_position: 0.0 });

        if let Err(e) = self.playlist.save() {
            self.status_message = Some(format!("Save error: {}", e));
        } else {
            self.status_message = Some("Song added".to_string());
        }

        self.input_url.clear();
        self.input_alias.clear();
        self.screen = Screen::Playlist;
    }

    pub fn delete_selected(&mut self) {
        if self.selected_index >= self.playlist.songs.len() {
            return;
        }

        if let Some(ref alias) = self.current_song {
            if let Some(song) = self.playlist.songs.get(self.selected_index) {
                if song.alias == *alias {
                    self.player.send(PlayerCommand::Stop);
                    self.current_song = None;
                    self.is_paused = false;
                    self.is_buffering = false;
                    self.current_position = 0.0;
                    self.total_duration = 0.0;
                }
            }
        }

        self.playlist.songs.remove(self.selected_index);
        if self.selected_index > 0 && self.selected_index >= self.playlist.songs.len() {
            self.selected_index = self.playlist.songs.len().saturating_sub(1);
        }
        if let Err(e) = self.playlist.save() {
            self.status_message = Some(format!("Save error: {}", e));
        }
    }

    pub fn edit_selected(&mut self) {
        if let Some(song) = self.playlist.songs.get(self.selected_index) {
            self.input_url = song.url.clone();
            self.input_alias = song.alias.clone();
            self.input_focus = InputField::Alias;
            self.screen = Screen::EditAlias;
            self.status_message = None;
        }
    }

    pub fn move_song_up(&mut self) {
        if self.playlist.songs.len() < 2 || self.selected_index == 0 {
            return;
        }
        let i = self.selected_index;
        self.playlist.songs.swap(i, i - 1);
        self.selected_index -= 1;
        if let Err(e) = self.playlist.save() {
            self.status_message = Some(format!("Save error: {}", e));
        }
    }

    pub fn move_song_down(&mut self) {
        if self.playlist.songs.len() < 2 || self.selected_index >= self.playlist.songs.len() - 1 {
            return;
        }
        let i = self.selected_index;
        self.playlist.songs.swap(i, i + 1);
        self.selected_index += 1;
        if let Err(e) = self.playlist.save() {
            self.status_message = Some(format!("Save error: {}", e));
        }
    }

    pub fn update_alias(&mut self) {
        let new_alias = self.input_alias.trim().to_string();
        if new_alias.is_empty() {
            self.status_message = Some("Alias cannot be empty".to_string());
            return;
        }
        if let Some(song) = self.playlist.songs.get_mut(self.selected_index) {
            song.alias = new_alias;
        }
        if let Err(e) = self.playlist.save() {
            self.status_message = Some(format!("Save error: {}", e));
        } else {
            self.status_message = Some("Alias updated".to_string());
        }
        self.screen = Screen::Playlist;
    }

    pub fn cycle_play_mode(&mut self) {
        self.play_mode = match self.play_mode {
            PlayMode::RepeatOne => PlayMode::Sequential,
            PlayMode::Sequential => PlayMode::Shuffle,
            PlayMode::Shuffle => PlayMode::RepeatOne,
        };
        self.playlist.play_mode = self.play_mode;
        self.save_playlist();
        let name = match self.play_mode {
            PlayMode::RepeatOne => "Repeat One",
            PlayMode::Sequential => "Sequential",
            PlayMode::Shuffle => "Shuffle",
        };
        let prev = self.status_message.clone().unwrap_or_default();
        self.status_restore = Some((prev, Instant::now()));
        self.status_message = Some(format!("Mode: {}", name));
    }

    pub fn check_status_timer(&mut self) {
        if let Some((ref prev, start)) = self.status_restore {
            if start.elapsed() >= std::time::Duration::from_secs(1) {
                self.status_message = if prev.is_empty() { None } else { Some(prev.clone()) };
                self.status_restore = None;
            }
        }
    }

    pub fn seek_relative(&mut self, offset_secs: f64) {
        if self.current_song.is_none() {
            return;
        }
        let new_pos = (self.current_position + offset_secs).clamp(0.0, self.total_duration);
        self.player.send(PlayerCommand::SeekTo(new_pos));
        self.current_position = new_pos;
        if offset_secs < 0.0 {
            self.status_message = Some(format!("Seek: {}s back", offset_secs.abs() as i64));
        } else {
            self.status_message = Some(format!("Seek: {}s forward", offset_secs as i64));
        }
    }

    pub fn select_up(&mut self) {
        if self.selected_index > 0 {
            self.selected_index -= 1;
        }
    }

    pub fn select_down(&mut self) {
        if self.selected_index + 1 < self.playlist.songs.len() {
            self.selected_index += 1;
        }
    }
}
