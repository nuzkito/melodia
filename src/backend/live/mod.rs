//! Backend connected to the real Spotify Web API.
//!
//! One task owns the state. It processes the commands and the reports of the player page in
//! order. Thus two player commands never run at the same time. Slow or independent work runs in
//! separate tasks. Each submodule adds the methods of one domain to `LiveBackend`.
//! `docs/backend.md` tells when the backend asks Spotify what plays, and how music on another
//! device works. `docs/queue.md` tells how the app's own queue works.

mod browse;
mod devices;
mod liked;
mod player;
mod playing;
mod playlist_requests;
mod playlists;
mod queue;
mod resume;
mod saves;
mod session;
#[cfg(test)]
mod test_support;
mod volume;
mod web_player;

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinHandle;

use self::browse::MAX_PARALLEL_IMAGES;
use self::liked::LikedChanges;
use self::player::Request;
use self::playlists::{ExpectedChanges, Mirrors, PlaylistJob};
use self::saves::{CACHE_SAVE_EVERY, spawn_cache_task, spawn_save_task};
use self::session::{LoginResult, SessionProfile};
use self::volume::VolumeChange;
use super::playlist_library::PlaylistLibrary;
use super::protocol::{
    AuthStatus, Command, CommandReceiver, Event, EventSink, ToastKind, WebPlayerStatus,
};
use super::response_cache::ResponseCache;
use super::saved_queue::{self, SavedQueue};
use crate::auth::SessionStore;
use crate::config::{self, AppConfig, ResumePoint};
use crate::model::{Device, PlaybackSnapshot, Track};
use crate::playback::{Expectation, PlayHistory, PlayerAction, SpotifyPlan};
use crate::spotify::{ApiError, SpotifyClient};
use crate::util;
use crate::webplayer::PlayerEvents;

pub async fn run(config: AppConfig, mut commands: CommandReceiver, sink: EventSink) {
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    let (web_tx, mut web_rx) = mpsc::unbounded_channel();
    let (playlist_tx, mut playlist_rx) = mpsc::unbounded_channel();
    let mut backend = LiveBackend::new(config, sink, login_tx, web_tx, playlist_tx);
    util::startup_mark("backend running");
    backend.restore_session();
    util::startup_mark("backend: session restored");

    loop {
        let fetch_at = backend.state_fetch_at.map(tokio::time::Instant::from_std);
        let check_at = backend.queue_check_at.map(tokio::time::Instant::from_std);
        let tick_at = tokio::time::Instant::from_std(backend.tick_at);
        let cache_save_at = tokio::time::Instant::from_std(backend.cache_save_at);
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => backend.handle(command).await,
                None => break,
            },
            Some(result) = login_rx.recv() => backend.finish_login(result).await,
            Some(job) = playlist_rx.recv() => backend.finish_playlist_job(job).await,
            Some((generation, event)) = web_rx.recv() => {
                backend.on_web_player_event(generation, event).await;
            }
            () = tokio::time::sleep_until(fetch_at.unwrap_or(tick_at)),
                if fetch_at.is_some() && backend.api.is_some() =>
            {
                backend.fetch_state().await;
            }
            () = tokio::time::sleep_until(check_at.unwrap_or(tick_at)), if check_at.is_some() => {
                backend.check_queue().await;
            }
            () = tokio::time::sleep_until(tick_at) => backend.tick(),
            () = tokio::time::sleep_until(cache_save_at) => {
                backend.cache_save_at = Instant::now() + CACHE_SAVE_EVERY;
                backend.save_cache();
            }
        }
        backend.save_queue();
    }
    backend.abort_tasks();
    backend.save_cache();
    // The last position, queue and answers can be not yet on the disk.
    let writers = [
        backend.resume_task.take(),
        backend.queue_task.take(),
        backend.cache_task.take(),
    ];
    drop(backend);
    for task in writers.into_iter().flatten() {
        let _ = task.await;
    }
}

struct LiveBackend {
    config: AppConfig,
    sink: EventSink,
    http: reqwest::Client,
    store: SessionStore,
    api: Option<SpotifyClient>,
    login_tx: mpsc::UnboundedSender<LoginResult>,
    login_task: Option<JoinHandle<()>>,
    search_task: Option<JoinHandle<()>>,
    /// Reads the album that the user opens. A newer request replaces it.
    album_task: Option<JoinHandle<()>>,
    /// Reads the artist that the user opens. A newer request replaces it.
    artist_task: Option<JoinHandle<()>>,
    /// Searches, albums, artists and playlist tracks that the backend read recently. The tasks
    /// that read them share it.
    cache: Arc<std::sync::Mutex<ResponseCache>>,
    /// The contents of `cache.json` to write. The cache task writes them, not this task.
    cache_tx: watch::Sender<Option<Arc<Vec<u8>>>>,
    cache_task: Option<JoinHandle<()>>,
    /// The time of the next save of the cache, if something changed.
    cache_save_at: Instant,
    volume_task: Option<JoinHandle<()>>,
    playlists_task: Option<JoinHandle<()>>,
    playlist_tx: mpsc::UnboundedSender<PlaylistJob>,
    /// The last task that reads or edits the tracks of a playlist. Each task waits for the task
    /// before it. Thus edits go to Spotify in order, and the backend reads the lists after the
    /// edits that it sent before.
    playlist_chain: Option<JoinHandle<()>>,
    mirrors: Mirrors,
    /// The reads of the tracks that are in «Liked Songs».
    liked_checks: tokio::task::JoinSet<()>,
    /// The last change to «Liked Songs». Each change waits for the change before it. Thus quick
    /// likes and unlikes go to Spotify in order.
    liked_chain: Option<JoinHandle<()>>,
    liked_changes: LikedChanges,
    /// A change to «Liked Songs» that the user asked for without the permission. The backend
    /// makes it when the user connects the account again.
    liked_after_login: Option<(Track, bool)>,
    /// The number of [`Command::EditPlaylist`]s received (see `Event::PlaylistTracks`).
    playlist_edits: u64,
    /// The user's folders and order of the playlists. Each load of the playlists applies them when
    /// it ends. Thus a load that runs while the user changes the order also shows the new order.
    /// Its disk I/O runs on blocking threads.
    playlist_order: Arc<std::sync::Mutex<PlaylistLibrary>>,
    /// The track count and name that each playlist must have after the edits that succeeded (see
    /// `playlist_requests::fetch_playlists`).
    expected: ExpectedChanges,
    /// The profile of the session's user. The backend reads it one time for each session.
    profile: SessionProfile,
    image_permits: Arc<Semaphore>,

    history: PlayHistory,
    playback: PlaybackSnapshot,
    upcoming: Vec<Track>,
    expectation: Option<Expectation>,

    /// Melodia decides the order of `upcoming`, and Spotify follows it.
    queue_owned: bool,
    /// What Spotify plays next by itself (while Melodia owns the queue).
    plan: SpotifyPlan,
    /// The time to make sure that Spotify's next track is Melodia's.
    queue_check_at: Option<Instant>,
    /// The user cleared the queue, but Spotify keeps this track loaded (paused). The UI does not
    /// show it until something plays again.
    dismissed: Option<String>,
    /// The number of edits applied, which each `QueueSnapshot` includes.
    queue_edits: u64,
    /// The queue that the queue task last received to save, for the next time the app opens (see
    /// [`LiveBackend::save_queue`]).
    saved_queue: Option<SavedQueue>,
    queue_tx: watch::Sender<Option<SavedQueue>>,
    queue_task: Option<JoinHandle<()>>,
    /// The volume that the user set. The UI shows it until Spotify reports it (or for a moment).
    volume_hold: Option<(u8, Instant)>,
    /// The device that the music moved to, until the given time. Spotify can show the previous
    /// device as active for a moment (see `hold_device`).
    moved_to: Option<(Device, Instant)>,
    /// The device list as the backend last read it, to show the result of a transfer immediately.
    devices: Vec<Device>,
    /// The latest volume that the user wants. The volume task sends it (or only saves it).
    volume_tx: watch::Sender<Option<VolumeChange>>,
    /// The volume that the user last set in Melodia (the backend also saves it for next time).
    volume: Option<u8>,

    /// The time to ask Spotify what plays (`GET /me/player`), one time (see
    /// [`LiveBackend::fetch_state`]).
    state_fetch_at: Option<Instant>,
    /// The next request for what plays is the first request of the session.
    startup_fetch: bool,
    /// The page said that the music left this app. The next request for what plays finds where
    /// the music went.
    where_check: bool,
    /// The number of times that the backend sends again a request for what plays. It does this if
    /// the request fails, or if Spotify still shows the music here after the page said it left.
    fetch_retries: u32,
    /// The backend must read Spotify's queue again. The UI can show a queue that is not what
    /// Spotify plays next.
    queue_stale: bool,
    /// The time of the next save of the position of the music that plays here, and of the next
    /// check of the web player's start (see [`LiveBackend::tick`]).
    tick_at: Instant,
    rate_limited_until: Option<Instant>,
    /// The music plays on this other device, not in this app. Melodia shows where, with no queue
    /// and no player, and controls nothing there. The queue and the player come back when the
    /// music plays here again.
    elsewhere: Option<Device>,

    /// «Play in this app».
    web_tx: PlayerEvents,
    /// The player page is open (or opens) in the window.
    web_open: bool,
    /// The backend increments it for each page, to ignore messages from previous pages.
    web_generation: u64,
    web_status: WebPlayerStatus,
    web_started_at: Option<Instant>,
    web_last_error: Option<String>,
    /// Start the web player when the user logs in again.
    web_after_login: bool,
    /// When the app opens: start the web player when Spotify tells what plays, and become the
    /// device if nothing plays on a different device.
    web_autostart: bool,
    /// The music moved to this app, until the given time (or until the page tells that it plays
    /// here). Before that time, reports that it plays on a different device can be from before
    /// the change, and the backend ignores them. If the page tells nothing, the backend asks
    /// Spotify at `Timings::here_check_after`.
    moving_here_until: Option<Instant>,
    /// The device picker is open until this time (see `Timings::devices_shown_for`).
    devices_shown_until: Option<Instant>,
    /// What Spotify plays after the track with this URI, as the page last reported it (the first
    /// two or three tracks). The backend clears it when it sends a command, until the page
    /// reports again.
    page_next: Option<(String, Vec<String>)>,
    /// The page's next tracks that last did not agree with the queue shown, and caused Melodia to
    /// read the queue. If they still do not agree, Melodia does not read it again for them (see
    /// [`Self::follow_queue_from_page`]).
    page_next_mismatch: Option<Vec<String>>,
    /// The backend starts it when the app opens. When it is ready, it becomes the device, paused
    /// and without a notice.
    web_quiet: bool,
    /// A play request that found no device while the web player started. It plays there
    /// immediately when the web player is ready.
    web_pending: Option<Request>,
    /// The position of the music the last time it played in this app (as saved in
    /// `settings.json`), and the time of the save.
    resume: Option<ResumePoint>,
    resume_saved_at: Option<Instant>,
    /// The position to save. The resume task writes it, not this task.
    resume_tx: watch::Sender<Option<ResumePoint>>,
    resume_task: Option<JoinHandle<()>>,
    /// This app became the device when the app opened. The saved position to go back to, and the
    /// time limit for it.
    resume_pending: Option<(ResumePoint, Instant)>,
}

impl LiveBackend {
    fn new(
        config: AppConfig,
        sink: EventSink,
        login_tx: mpsc::UnboundedSender<LoginResult>,
        web_tx: PlayerEvents,
        playlist_tx: mpsc::UnboundedSender<PlaylistJob>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("melodia/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()
            .expect("the HTTP client configuration is valid");
        let store = SessionStore::new(config.session_path());
        let volume = config.volume;
        let resume = config::resume_point(&config.config_dir);
        let playlist_order = PlaylistLibrary::new(Some(config.config_dir.clone()));
        let (resume_tx, resume_rx) = watch::channel(resume.clone());
        let resume_task = spawn_save_task(
            resume_rx,
            config.config_dir.clone(),
            "the playback position",
            config::save_resume_point,
        );
        let saved_queue = saved_queue::read(&config.config_dir);
        let (queue_tx, queue_rx) = watch::channel(saved_queue.clone());
        let queue_task = spawn_save_task(
            queue_rx,
            config.config_dir.clone(),
            "the queue",
            saved_queue::write,
        );
        let (cache_tx, cache_rx) = watch::channel(None);
        let cache_task = spawn_cache_task(cache_rx, config.config_dir.clone());
        let tick_at = Instant::now() + config.timings.tick;
        Self {
            config,
            sink,
            http,
            store,
            api: None,
            login_tx,
            login_task: None,
            search_task: None,
            album_task: None,
            artist_task: None,
            cache: Arc::default(),
            cache_tx,
            cache_task: Some(cache_task),
            cache_save_at: Instant::now() + CACHE_SAVE_EVERY,
            volume_task: None,
            playlists_task: None,
            playlist_tx,
            playlist_chain: None,
            mirrors: Mirrors::default(),
            liked_checks: tokio::task::JoinSet::new(),
            liked_chain: None,
            liked_changes: LikedChanges::default(),
            liked_after_login: None,
            expected: ExpectedChanges::default(),
            profile: SessionProfile::default(),
            playlist_edits: 0,
            playlist_order: Arc::new(std::sync::Mutex::new(playlist_order)),
            image_permits: Arc::new(Semaphore::new(MAX_PARALLEL_IMAGES)),
            history: PlayHistory::new(),
            playback: PlaybackSnapshot::idle(),
            upcoming: Vec::new(),
            expectation: None,
            queue_owned: false,
            plan: SpotifyPlan::default(),
            queue_check_at: None,
            dismissed: None,
            queue_edits: 0,
            saved_queue,
            queue_tx,
            queue_task: Some(queue_task),
            volume_hold: None,
            moved_to: None,
            devices: Vec::new(),
            volume_tx: watch::channel(None).0,
            volume,
            state_fetch_at: None,
            startup_fetch: false,
            where_check: false,
            fetch_retries: 0,
            queue_stale: false,
            tick_at,
            rate_limited_until: None,
            elsewhere: None,
            web_tx,
            web_open: false,
            web_generation: 0,
            web_status: WebPlayerStatus::Off,
            web_started_at: None,
            web_last_error: None,
            web_after_login: false,
            web_autostart: false,
            moving_here_until: None,
            devices_shown_until: None,
            page_next: None,
            page_next_mismatch: None,
            web_quiet: false,
            web_pending: None,
            resume,
            resume_saved_at: None,
            resume_tx,
            resume_task: Some(resume_task),
            resume_pending: None,
        }
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Login { client_id } => self.start_login(client_id),
            Command::CancelLogin => {
                if let Some(task) = self.login_task.take() {
                    task.abort();
                }
                self.web_after_login = false;
                self.liked_after_login = None;
                if self.api.is_some() {
                    // The user logs in again (for a new permission): keep the session.
                    self.sink
                        .send(Event::Auth(AuthStatus::LoggedIn { demo: false }));
                } else {
                    self.emit_logged_out(None);
                }
            }
            Command::Logout => self.logout(None),
            Command::Search { query, offset } => self.search(query, offset),
            Command::LoadImage { url, max_px } => self.load_image(url, max_px),
            Command::CheckLiked { uris } => self.check_liked(uris).await,
            Command::SetLiked { track, liked } => self.set_liked(track, liked).await,
            Command::LoadAlbum { id } => self.load_album(id),
            Command::LoadArtist { id } => self.load_artist(id),
            Command::QueueAlbum { id, name, at } => self.fetch_album(id, name, at),
            Command::RefreshDevices => {
                self.devices_shown_until =
                    Some(Instant::now() + self.config.timings.devices_shown_for);
                self.refresh_devices().await;
            }
            Command::TransferPlayback { device_id } => {
                // From a different device, the backend does not know if the music plays there.
                // The user chose to listen where it goes.
                let play = self.playback.is_playing || self.elsewhere.is_some();
                self.transfer(device_id, play).await;
            }
            Command::StartWebPlayer => {
                // The user chose this: the music comes here (and plays).
                self.web_quiet = false;
                self.start_web_player().await;
            }
            Command::ReauthorizeWebPlayer => {
                self.web_after_login = true;
                self.start_login(None);
            }
            Command::AddToQueue { track } => self.add_to_queue(track).await,
            Command::EditQueue(edit) => self.edit_queue(edit).await,
            Command::ClearQueue => self.clear_queue().await,
            Command::QueuePlaylist { playlist, index } => self.fetch_playlist(playlist, index),
            Command::EditPlaylist { playlist, edit } => self.edit_playlist(playlist, edit),
            Command::FindInPlaylist {
                playlist,
                index,
                track,
            } => self.find_in_playlist(playlist, index, track),
            Command::FindAlbumInPlaylist { playlist, id, name } => {
                self.find_album_in_playlist(playlist, id, name);
            }
            Command::LoadPlaylistTracks { playlist } => self.load_playlist_tracks(playlist),
            Command::RefreshPlaylists => self.load_playlists(),
            Command::CreatePlaylist { name, folder } => self.create_playlist(name, folder),
            Command::RenamePlaylist { playlist, name } => self.rename_playlist(playlist, name),
            Command::EditLibrary(edit) => self.edit_library(&edit),
            Command::PlayFromQueue { position, uri } => self.play_from_queue(position, &uri).await,
            Command::SetVolume { percent } => self.set_volume(percent),
            Command::Resume => self.run_player_action(PlayerAction::Resume).await,
            Command::Pause => self.run_player_action(PlayerAction::Pause).await,
            Command::Next => self.run_player_action(PlayerAction::Next).await,
            Command::Previous => self.run_player_action(PlayerAction::Previous).await,
            Command::Seek { position_ms } => {
                self.run_player_action(PlayerAction::Seek(position_ms))
                    .await;
            }
            Command::PlayTrack { track } => {
                self.run_player_action(PlayerAction::Play {
                    tracks: vec![track],
                    index: 0,
                })
                .await;
            }
        }
    }

    fn report(&mut self, error: ApiError) {
        log::warn!("Spotify request failed: {error}");
        match error {
            error if error.is_auth_failure() => self.logout(Some(error.user_message())),
            ApiError::RateLimited(wait) => {
                self.rate_limited_until = Some(Instant::now() + wait);
                self.sink.toast(ToastKind::Error, error.user_message());
            }
            error => self.sink.toast(ToastKind::Error, error.user_message()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::Fixture;

    #[tokio::test]
    async fn a_rate_limit_shows_a_notice_and_delays_the_requests_for_what_plays() {
        let mut fixture = Fixture::logged_in("");
        fixture
            .backend
            .report(ApiError::RateLimited(Duration::from_secs(30)));
        let until = fixture.backend.rate_limited_until.unwrap();
        assert!(until > Instant::now() + Duration::from_secs(25));
        assert_eq!(
            fixture.toasts(),
            ["Spotify is limiting requests. Try again in 30 s."]
        );
    }

    #[tokio::test]
    async fn an_expired_session_logs_the_user_out_with_the_reason() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.report(ApiError::SessionExpired);
        assert!(fixture.backend.api.is_none());
        let logged_out = Event::Auth(AuthStatus::LoggedOut {
            client_id: fixture.backend.config.client_id.clone(),
            redirect_uri: fixture.backend.config.redirect_uri(),
            error: Some("The session has expired. Reconnect your Spotify account.".into()),
        });
        assert!(fixture.events().contains(&logged_out));
    }

    #[tokio::test]
    async fn any_other_error_only_shows_a_notice() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.report(ApiError::Network("timeout".into()));
        assert!(fixture.backend.api.is_some());
        assert_eq!(
            fixture.toasts(),
            ["Can't connect to Spotify. Check your connection."]
        );
    }
}
