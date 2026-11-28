//! The Spotify data of the live backend tests: tracks, playlists and timings.

use crate::prelude::*;

pub(crate) fn track(id: &str, name: &str) -> Value {
    json!({
        "type": "track",
        "uri": format!("spotify:track:{id}"),
        "name": name,
        "duration_ms": 240_000,
        "artists": [{ "name": "Queen" }],
        "album": { "name": "Greatest Hits", "images": [] }
    })
}

/// The backend's timings in these tests: a fifth of the app's timings. Thus a test that waits for
/// a timer (or for no timer) does not take seconds.
pub(crate) fn timings() -> Timings {
    Timings::scaled(0.2)
}

/// Longer than the backend's short follow-ups (`state_after_command`, `state_after_page_report`,
/// `where_retry_after`). After this time, they have done their work.
pub(crate) fn after_follow_ups() -> Duration {
    timings().where_retry_after * 3 / 2
}

pub(crate) fn save_session(dir: &Path, expires_in: i64) {
    save_session_with_scope(dir, expires_in, "");
}

pub(crate) fn save_session_with_scope(dir: &Path, expires_in: i64, scope: &str) {
    let session = Session {
        access_token: "token-1".into(),
        refresh_token: "refresh-1".into(),
        expires_at: (unix_now() as i64 + expires_in) as u64,
        scope: scope.into(),
    };
    SessionStore::new(dir.join("session.json"))
        .save(&session)
        .unwrap();
}

/// A message posted by the player page.
pub(crate) fn page(json: &str) -> PlayerEvent {
    PlayerEvent::Message(parse_page_message(json).unwrap())
}

/// A replacement for the window of the player page. When it opens (at the volume that it gets),
/// the fake page posts the return value of `on_start`. For each token, it posts the return value
/// of `on_token`.
pub(crate) fn fake_host(
    on_start: impl Fn(Option<u8>) -> Vec<PlayerEvent> + Send + 'static,
    on_token: impl Fn(&str) -> Vec<PlayerEvent> + Send + 'static,
) -> WebPlayerHost {
    recording_host(on_start, on_token, Controls::default())
}

/// The player commands that a fake page received.
pub(crate) type Controls = Arc<std::sync::Mutex<Vec<PageControl>>>;

/// As [`fake_host`], but it keeps the player commands that it gets in `controls`.
pub(crate) fn recording_host(
    on_start: impl Fn(Option<u8>) -> Vec<PlayerEvent> + Send + 'static,
    on_token: impl Fn(&str) -> Vec<PlayerEvent> + Send + 'static,
    controls: Controls,
) -> WebPlayerHost {
    let (host, mut requests) = WebPlayerHost::new(|| {});
    tokio::spawn(async move {
        let mut open: Option<(u64, PlayerEvents)> = None;
        while let Some(request) = requests.recv().await {
            let posted = match request {
                HostRequest::Start {
                    generation,
                    volume,
                    events,
                } => {
                    open = Some((generation, events));
                    on_start(volume)
                }
                HostRequest::Token(token) => on_token(&token),
                HostRequest::Volume(_) => Vec::new(),
                HostRequest::Control(control) => {
                    controls.lock().unwrap().push(control);
                    Vec::new()
                }
                HostRequest::Stop => {
                    open = None;
                    Vec::new()
                }
            };
            if let Some((generation, events)) = &open {
                for event in posted {
                    let _ = events.send((*generation, event));
                }
            }
        }
    });
    host
}

/// A page that does nothing.
pub(crate) fn silent_host() -> WebPlayerHost {
    fake_host(|_| Vec::new(), |_| Vec::new())
}

/// Spotify paused on the PC, "Under Pressure" at 0:30: what it shows when the app opens in the
/// queue tests.
pub(crate) fn paused_on_pc() -> Value {
    json!({
        "device": {
            "id": "pc", "name": "PC", "type": "Computer", "is_active": true,
            "volume_percent": 80, "supports_volume": true
        },
        "is_playing": false,
        "shuffle_state": false,
        "progress_ms": 30_000,
        "item": track("a", "Under Pressure")
    })
}

/// A position near the end of the 4-minute tracks: half a second before the backend checks
/// Spotify's next track (`ENQUEUE_LEAD_MS`). Thus a test does not wait for the real lead time.
pub(crate) const NEAR_THE_END_MS: u64 = 240_000 - ENQUEUE_LEAD_MS - 500;

/// The music that plays here when the queue tests start (see [`start_here`]).
pub(crate) struct Account {
    pub(crate) playing: bool,
    pub(crate) shuffle: bool,
    pub(crate) progress_ms: u64,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            playing: true,
            shuffle: false,
            progress_ms: 30_000,
        }
    }
}

/// The report of the player page when `id` (with the name `name`, 4 minutes) plays here (or is
/// paused here) at `progress_ms`.
pub(crate) fn here(id: &str, name: &str, playing: bool, progress_ms: u64) -> String {
    json!({
        "type": "state",
        "paused": !playing,
        "position": progress_ms,
        "track_uri": format!("spotify:track:{id}"),
        "track": track(id, name),
        "here": true
    })
    .to_string()
}

pub(crate) fn names(tracks: &[melodia::model::Track]) -> Vec<&str> {
    tracks.iter().map(|t| t.name.as_str()).collect()
}

pub(crate) fn innuendo() -> melodia::model::Track {
    melodia::model::Track {
        uri: "spotify:track:e".into(),
        name: "Innuendo".into(),
        artists: vec!["Queen".into()],
        album: "Innuendo".into(),
        duration_ms: 390_000,
        cover_small: None,
        cover_large: None,
        explicit: false,
        album_id: None,
        artist_ids: vec![],
    }
}

/// Nuria's phone plays "Something Else", as Spotify shows it.
pub(crate) fn playing_on_phone() -> Value {
    json!({
        "device": {
            "id": "phone", "name": "Nuria's phone", "type": "Smartphone",
            "is_active": true, "volume_percent": 60, "supports_volume": true
        },
        "is_playing": true,
        "shuffle_state": false,
        "progress_ms": 1000,
        "item": track("z", "Something Else")
    })
}

/// A fake page that becomes the device "web-device" when it gets a token, if it opened at
/// `volume`.
pub(crate) fn fake_ready_host(volume: u8) -> WebPlayerHost {
    ready_host_recording(volume, Controls::default())
}

/// As [`fake_ready_host`], but it keeps the player commands that it gets in `controls`.
pub(crate) fn ready_host_recording(volume: u8, controls: Controls) -> WebPlayerHost {
    recording_host(
        move |opened_at| {
            if opened_at == Some(volume) {
                vec![page(r#"{"type":"need_token"}"#)]
            } else {
                let error = format!(
                    r#"{{"type":"error","kind":"webview","message":"wrong volume: {opened_at:?}"}}"#
                );
                vec![page(&error), PlayerEvent::Closed]
            }
        },
        |_| vec![page(r#"{"type":"ready","device_id":"web-device"}"#)],
        controls,
    )
}

pub(crate) const PLAYLIST_SCOPES: &str = "user-modify-playback-state playlist-read-private \
    playlist-read-collaborative playlist-modify-private playlist-modify-public";

pub(crate) fn my_playlist() -> Playlist {
    Playlist {
        id: "mine".into(),
        name: "Favorites".into(),
        owner: "Nuria".into(),
        total: 4,
        cover: None,
        editable: true,
        snapshot: None,
    }
}

/// `GET /me/playlists` with "Favorites" that has 4 tracks for the first `stale` reads, and 3
/// after them.
pub(crate) struct LaggingCount {
    pub(crate) reads: std::sync::atomic::AtomicUsize,
    pub(crate) stale: usize,
}

impl Respond for LaggingCount {
    fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
        let read = self.reads.fetch_add(1, Ordering::SeqCst);
        let total = if read < self.stale { 4 } else { 3 };
        ResponseTemplate::new(200).set_body_json(json!({
            "total": 1,
            "items": [{
                "id": "mine", "name": "Favorites", "collaborative": false,
                "owner": { "id": "nuria", "display_name": "Nuria" },
                "images": [], "items": { "total": total }
            }]
        }))
    }
}

pub(crate) const LIBRARY_SCOPES: &str = "user-library-read user-library-modify";
