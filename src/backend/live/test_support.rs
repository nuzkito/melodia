//! The fixture of the unit tests of `live/`. It has a `LiveBackend` with a temporary configuration
//! folder, and the UI side of its event channel. Without a server, a request fails at once.

use std::path::Path;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::mpsc;

use super::LiveBackend;
use super::playlists::PlaylistJob;
use crate::auth::{Session, TokenManager};
use crate::backend::protocol::{self, BackendHandle, Event, Toast, WebPlayerStatus};
use crate::config::AppConfig;
use crate::model::{Device, PlaybackSnapshot, Track};
use crate::spotify::SpotifyClient;

/// No server listens on this port. Thus a request that a test does not expect fails at once.
pub(super) const NO_SERVER: &str = "http://127.0.0.1:9";

/// The device ID of «Play in this app» in these tests.
pub(super) const WEB_DEVICE: &str = "web";

pub(super) struct Fixture {
    pub(super) backend: LiveBackend,
    /// The results of the playlist tasks, which the main loop applies in the app.
    pub(super) jobs: mpsc::UnboundedReceiver<PlaylistJob>,
    handle: BackendHandle,
    dir: tempfile::TempDir,
}

impl Fixture {
    /// A backend with no session. It must start inside a Tokio runtime, because the backend
    /// starts its save tasks.
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().to_str().unwrap().to_owned();
        let mut config = AppConfig::from_env(
            |key| match key {
                "MELODIA_CONFIG_DIR" => Some(config_dir.clone()),
                "SPOTIFY_CLIENT_ID" => Some("0123456789abcdef0123456789abcdef".into()),
                _ => None,
            },
            &[],
        );
        config.api_base = format!("{NO_SERVER}/v1");
        config.accounts_base = NO_SERVER.to_owned();
        let (handle, sink, _commands) = protocol::channel(|| {});
        let (login_tx, _) = mpsc::unbounded_channel();
        let (web_tx, _) = mpsc::unbounded_channel();
        let (playlist_tx, jobs) = mpsc::unbounded_channel();
        Self {
            backend: LiveBackend::new(config, sink, login_tx, web_tx, playlist_tx),
            jobs,
            handle,
            dir,
        }
    }

    /// A backend with a session that has the permissions `scope`.
    pub(super) fn logged_in(scope: &str) -> Self {
        let mut fixture = Self::new();
        fixture.backend.api = Some(client(NO_SERVER, scope));
        fixture
    }

    pub(super) fn config_dir(&self) -> &Path {
        self.dir.path()
    }

    /// The events that the backend sent after the last call.
    pub(super) fn events(&self) -> Vec<Event> {
        std::iter::from_fn(|| self.handle.try_recv()).collect()
    }

    /// The messages of the notices that the backend sent after the last call.
    pub(super) fn toasts(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                Event::Toast(Toast { message, .. }) => Some(message),
                _ => None,
            })
            .collect()
    }

    /// «Play in this app» is ready, and `track` plays there at `progress_ms`.
    pub(super) fn play_here(&mut self, track: Track, progress_ms: u64) {
        self.backend.web_open = true;
        self.backend.web_status = WebPlayerStatus::Ready {
            device_id: WEB_DEVICE.into(),
        };
        self.backend.playback = playing(track, progress_ms, Some(device(WEB_DEVICE)));
    }
}

/// A client for `base` with a session that has `scope`. Its token does not expire during a test.
pub(super) fn client(base: &str, scope: &str) -> SpotifyClient {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let session = Session {
        access_token: "access".into(),
        refresh_token: "refresh".into(),
        expires_at: now.as_secs() + 3600,
        scope: scope.into(),
    };
    let http = reqwest::Client::new();
    let tokens = TokenManager::new(http.clone(), base, "client", session, None);
    SpotifyClient::new(http, format!("{base}/v1"), Arc::new(tokens))
}

pub(super) fn device(id: &str) -> Device {
    Device {
        id: id.into(),
        name: id.to_uppercase(),
        kind: "Computer".into(),
        is_active: true,
        volume_percent: Some(70),
        supports_volume: true,
    }
}

/// `track` plays at `progress_ms` (measured now) on `device`.
pub(super) fn playing(track: Track, progress_ms: u64, device: Option<Device>) -> PlaybackSnapshot {
    PlaybackSnapshot {
        track: Some(track),
        is_playing: true,
        progress_ms,
        measured_at: Instant::now(),
        device,
        shuffle: false,
    }
}
