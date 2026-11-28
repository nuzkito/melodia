//! Demo backend: the full app with a fictional catalog and simulated playback. It needs no
//! Spotify account. The UI tests, the GUI smoke test and the `--demo` mode use it.
//!
//! This file has the loop, the state and the `match` on `Command`. Each submodule adds the
//! methods of one domain to `Demo`.

mod browse;
mod catalog;
mod covers;
mod devices;
mod playback;
mod playlists;
#[cfg(test)]
mod test_support;

use std::collections::HashSet;
use std::time::{Duration, Instant};

pub use self::catalog::{DEMO_COVER_PREFIX, catalog};
use self::catalog::{LIKED, START_QUEUE, START_TRACK};
use self::devices::{LOCAL_DEVICE, PHONE_DEVICE, WEB_PLAYER_DEVICE};
use self::playlists::{DEMO_USER, start_library};
use super::Timings;
use super::playlist_library::PlaylistLibrary;
use super::protocol::{AuthStatus, Command, CommandReceiver, Event, EventSink, WebPlayerStatus};
use crate::config::{DEFAULT_REDIRECT_PORT, redirect_uri_for_port};
use crate::model::{PlaybackSnapshot, Playlist, QueueEdit, Track, UserProfile};
use crate::playback::{PlayHistory, PlayerAction};

/// Runs the demo until the interface drops its end of the channel. Its simulated delays come from
/// `timings` (`demo_*`).
pub async fn run(mut commands: CommandReceiver, sink: EventSink, timings: Timings) {
    let mut demo = Demo::new(sink, timings);
    demo.emit_logged_out();
    let mut ticker = tokio::time::interval(Duration::from_millis(500));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => {
                    demo.handle(command).await;
                    demo.sink.command_done();
                }
                None => break,
            },
            _ = ticker.tick() => demo.tick(),
        }
    }
}

struct Demo {
    sink: EventSink,
    timings: Timings,
    catalog: Vec<Track>,
    logged_in: bool,
    history: PlayHistory,
    current: Option<Track>,
    next: Vec<Track>,
    is_playing: bool,
    progress_ms: u64,
    clock: Instant,
    volume: u8,
    /// The number of queue edits applied (see `QueueSnapshot::edits`). It never goes back to 0.
    queue_edits: u64,
    /// As with Spotify, the next track becomes fixed in the last seconds of the current track
    /// (`QueueSnapshot::next_locked`).
    next_locked: bool,
    /// «Play in this app» started (simulated: the demo has no audio).
    web_player: bool,
    active_device: &'static str,
    /// What the phone plays while the music is there (see [`Away`]).
    away: Option<Away>,
    /// The user's playlists and their tracks.
    playlists: Vec<(Playlist, Vec<Track>)>,
    /// The number of playlist edits received (see `Event::PlaylistTracks`). It never goes back
    /// to 0.
    playlist_edits: u64,
    /// The folders and order that the user gave the playlists, as the live backend keeps them
    /// (here only in memory).
    playlist_order: PlaylistLibrary,
    /// The URIs of the tracks in «Liked Songs». They stay until logout, as the other data.
    liked: HashSet<String>,
}

/// The music went to the phone, as to a different Spotify device. The app shows where it is, with
/// no player and no queue. The demo keeps what the phone plays, and it comes back as Spotify's
/// queue when the music comes back.
struct Away {
    current: Option<Track>,
    next: Vec<Track>,
    progress_ms: u64,
}

impl Demo {
    fn new(sink: EventSink, timings: Timings) -> Self {
        Self {
            sink,
            timings,
            catalog: catalog(),
            logged_in: false,
            history: PlayHistory::new(),
            current: None,
            next: Vec::new(),
            is_playing: false,
            progress_ms: 0,
            clock: Instant::now(),
            volume: 70,
            queue_edits: 0,
            next_locked: false,
            web_player: false,
            active_device: LOCAL_DEVICE,
            away: None,
            playlists: Vec::new(),
            playlist_edits: 0,
            playlist_order: PlaylistLibrary::in_memory(DEMO_USER, start_library()),
            liked: LIKED
                .iter()
                .map(|&i| format!("spotify:track:demo{i:02}"))
                .collect(),
        }
    }

    fn emit_logged_out(&self) {
        self.sink.send(Event::Auth(AuthStatus::LoggedOut {
            client_id: Some("demo".into()),
            redirect_uri: redirect_uri_for_port(DEFAULT_REDIRECT_PORT),
            error: None,
        }));
    }

    async fn handle(&mut self, command: Command) {
        self.sync_clock();
        match command {
            Command::Login { .. } => {
                tokio::time::sleep(self.timings.demo_login).await;
                self.login();
            }
            Command::CancelLogin => self.emit_logged_out(),
            Command::LoadImage { url, max_px } => self.load_image(url, max_px),
            Command::Logout => {
                let queue_edits = self.queue_edits;
                *self = Self::new(self.sink.clone(), self.timings);
                self.queue_edits = queue_edits;
                self.sink.send(Event::Playback(PlaybackSnapshot::idle()));
                self.emit_queue();
                self.sink.send(Event::PlayingElsewhere(None));
                self.sink.send(Event::WebPlayer(WebPlayerStatus::Off));
                self.emit_logged_out();
            }
            _ if !self.logged_in => {}
            // As in the live backend, the app controls nothing on the phone.
            Command::Resume
            | Command::Pause
            | Command::Next
            | Command::Previous
            | Command::Seek { .. }
                if self.away.is_some() => {}
            Command::PlayTrack { .. }
            | Command::AddToQueue { .. }
            | Command::EditQueue(QueueEdit::Insert { .. })
            | Command::QueuePlaylist { .. }
            | Command::QueueAlbum { .. }
                if self.away.is_some() =>
            {
                // The user played it from here: the music comes to this app, from the start.
                self.away = None;
                self.active_device = self.here_device();
                self.sink.send(Event::PlayingElsewhere(None));
                self.emit_devices();
                Box::pin(self.handle(command)).await;
            }
            Command::Search { query, offset } => self.search(query, offset),
            Command::CheckLiked { uris } => {
                let states = uris
                    .into_iter()
                    .map(|uri| {
                        let liked = self.liked.contains(&uri);
                        (uri, liked)
                    })
                    .collect();
                self.sink.send(Event::LikedStates(states));
            }
            Command::SetLiked { track, liked } => {
                if liked {
                    self.liked.insert(track.uri);
                } else {
                    self.liked.remove(&track.uri);
                }
            }
            Command::Resume => {
                self.is_playing = self.current.is_some();
                self.emit_playback();
            }
            Command::Pause => {
                self.is_playing = false;
                self.emit_playback();
            }
            // The user cleared the queue: there is no track to skip to.
            Command::Next | Command::Previous if self.current.is_none() => {}
            Command::Next => {
                self.advance();
                self.emit_all();
            }
            Command::Previous => {
                self.go_back();
                self.emit_all();
            }
            Command::Seek { position_ms } => {
                let duration = self.current.as_ref().map_or(0, |t| t.duration_ms);
                self.progress_ms = position_ms.min(duration);
                self.emit_playback();
            }
            Command::PlayTrack { track } => {
                self.play(PlayerAction::Play {
                    tracks: vec![track],
                    index: 0,
                });
                self.emit_all();
            }
            Command::AddToQueue { track } if self.current.is_none() => {
                self.play(PlayerAction::Play {
                    tracks: vec![track],
                    index: 0,
                });
                self.emit_all();
            }
            Command::AddToQueue { track } => {
                let edit = QueueEdit::Insert {
                    index: self.next.len(),
                    track,
                };
                self.apply_edit(&edit);
                self.emit_queue();
            }
            Command::EditQueue(edit) => {
                self.queue_edits += 1;
                match edit {
                    QueueEdit::Insert { track, .. } if self.current.is_none() => {
                        self.play(PlayerAction::Play {
                            tracks: vec![track],
                            index: 0,
                        });
                    }
                    edit => {
                        self.apply_edit(&edit);
                    }
                }
                self.emit_all();
            }
            Command::ClearQueue => {
                self.queue_edits += 1;
                self.history.clear();
                self.current = None;
                self.next.clear();
                self.is_playing = false;
                self.progress_ms = 0;
                self.next_locked = false;
                self.emit_all();
            }
            Command::QueuePlaylist { playlist, index } => self.queue_playlist(&playlist.id, index),
            Command::EditPlaylist { playlist, edit } => self.edit_playlist(&playlist.id, &edit),
            Command::FindInPlaylist {
                playlist,
                index,
                track,
            } => {
                let found = self.playlists.iter().any(|(p, tracks)| {
                    p.id == playlist.id && tracks.iter().any(|t| t.uri == track.uri)
                });
                self.sink.send(Event::FoundInPlaylist {
                    playlist,
                    index,
                    track,
                    found,
                });
            }
            Command::FindAlbumInPlaylist { playlist, id, name } => {
                let tracks = self.album_tracks(&id);
                let found = self
                    .playlists
                    .iter()
                    .find(|(p, _)| p.id == playlist.id)
                    .map(|(_, listed)| {
                        tracks
                            .iter()
                            .filter(|track| listed.iter().any(|t| t.uri == track.uri))
                            .map(|track| track.uri.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                self.sink.send(Event::FoundAlbumInPlaylist {
                    playlist,
                    name,
                    tracks,
                    found,
                });
            }
            Command::LoadPlaylistTracks { playlist } => self.send_playlist_tracks(&playlist.id),
            Command::LoadAlbum { id } => self.send_album(id),
            Command::LoadArtist { id } => self.send_artist(id),
            Command::QueueAlbum { id, name, at } => self.queue_album(&id, &name, at),
            Command::RefreshPlaylists => self.emit_playlists(),
            Command::CreatePlaylist { name, folder } => {
                tokio::time::sleep(self.timings.demo_create_playlist).await;
                self.create_playlist(name, folder.as_deref());
            }
            Command::RenamePlaylist { playlist, name } => self.rename_playlist(&playlist.id, name),
            Command::EditLibrary(edit) => {
                // The UI already shows it. The demo keeps it for the next lists.
                let _ = self.playlist_order.apply(&edit);
            }
            Command::PlayFromQueue { position, uri } => {
                if let Some(position) = position.resolve(self.history.entries(), &self.next, &uri) {
                    self.play(PlayerAction::Jump(position));
                }
                self.emit_all();
            }
            Command::SetVolume { percent } => {
                self.volume = percent.min(100);
                self.emit_playback();
            }
            Command::TransferPlayback { device_id } => {
                match self.devices().into_iter().find(|d| d.id == device_id) {
                    Some(device) if device.id == PHONE_DEVICE => self.go_to_phone(),
                    Some(device) => {
                        self.active_device = if device.id == WEB_PLAYER_DEVICE {
                            WEB_PLAYER_DEVICE
                        } else {
                            LOCAL_DEVICE
                        };
                        self.come_back();
                        self.emit_devices();
                        self.emit_playback();
                    }
                    None => {}
                }
            }
            Command::RefreshDevices => self.emit_devices(),
            Command::StartWebPlayer => {
                if !self.web_player {
                    self.sink.send(Event::WebPlayer(WebPlayerStatus::Starting));
                    tokio::time::sleep(self.timings.demo_web_player).await;
                    self.web_player = true;
                    self.sink.send(Event::WebPlayer(WebPlayerStatus::Ready {
                        device_id: WEB_PLAYER_DEVICE.into(),
                    }));
                }
                self.active_device = WEB_PLAYER_DEVICE;
                self.come_back();
                self.emit_devices();
                self.emit_playback();
            }
            // Its web player needs no permission.
            Command::ReauthorizeWebPlayer => {}
        }
    }

    fn login(&mut self) {
        let now = Instant::now();
        self.logged_in = true;
        self.history.clear();
        self.current = Some(self.catalog[START_TRACK].clone());
        self.history.observe(self.current.as_ref(), now);
        self.next = START_QUEUE
            .iter()
            .map(|&i| self.catalog[i].clone())
            .collect();
        self.is_playing = true;
        self.progress_ms = 42_000;
        self.clock = now;

        self.sink
            .send(Event::Auth(AuthStatus::LoggedIn { demo: true }));
        self.sink.send(Event::Profile(UserProfile {
            id: "guest".into(),
            display_name: "Guest".into(),
        }));
        self.emit_devices();
        self.emit_all();
        self.create_playlists();
        self.emit_playlists();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::demo::test_support::Fixture;

    #[tokio::test]
    async fn commands_before_the_login_change_nothing() {
        let mut fixture = Fixture::new();
        fixture.demo.handle(Command::Resume).await;
        assert!(fixture.events().is_empty());
        assert!(!fixture.demo.is_playing);
    }

    #[tokio::test]
    async fn a_logout_keeps_the_count_of_queue_edits() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.handle(Command::ClearQueue).await;
        fixture.demo.handle(Command::Logout).await;
        assert!(!fixture.demo.logged_in);
        assert_eq!(fixture.demo.queue_edits, 1);
        assert_eq!(fixture.demo.current, None);
    }

    #[tokio::test]
    async fn the_app_controls_nothing_on_the_phone() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.go_to_phone();
        let _ = fixture.events();
        fixture.demo.handle(Command::Pause).await;
        assert!(fixture.events().is_empty());
    }

    #[tokio::test]
    async fn a_track_played_from_here_brings_the_music_back_from_the_phone() {
        let mut fixture = Fixture::logged_in();
        fixture.demo.go_to_phone();
        let track = fixture.demo.catalog[0].clone();
        fixture.demo.handle(Command::PlayTrack { track }).await;
        assert!(fixture.demo.away.is_none());
        assert_eq!(fixture.demo.active_device, LOCAL_DEVICE);
        assert_eq!(fixture.current(), Some("Tides"));
    }

    #[tokio::test]
    async fn the_changes_to_liked_songs_stay_until_the_logout() {
        let mut fixture = Fixture::logged_in();
        let track = fixture.demo.catalog[0].clone();
        let uri = track.uri.clone();
        let check = || Command::CheckLiked {
            uris: vec![uri.clone()],
        };
        fixture.demo.handle(check()).await;
        assert_eq!(
            fixture.events(),
            [Event::LikedStates(vec![(uri.clone(), true)])]
        );
        let unlike = Command::SetLiked {
            track,
            liked: false,
        };
        fixture.demo.handle(unlike).await;
        fixture.demo.handle(check()).await;
        assert_eq!(
            fixture.events(),
            [Event::LikedStates(vec![(uri.clone(), false)])]
        );
        fixture.demo.handle(Command::Logout).await;
        fixture
            .demo
            .handle(Command::Login { client_id: None })
            .await;
        let _ = fixture.events();
        fixture.demo.handle(check()).await;
        assert_eq!(
            fixture.events(),
            [Event::LikedStates(vec![(uri.clone(), true)])]
        );
    }
}
