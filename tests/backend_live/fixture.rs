//! The fixture of the live backend tests: the backend with its event log, the mock
//! Spotify server and the scripted player page.

use crate::prelude::*;

/// Waits for the event that matches `pattern` (and the optional guard), and returns `value`, which
/// names the bindings of the pattern: `wait_for_event!(backend, Event::Album(album) => album)`.
macro_rules! wait_for_event {
    ($backend:expr, $pattern:pat $(if $guard:expr)? => $value:expr) => {
        match $backend
            .wait_for(|event| match event {
                $pattern $(if $guard)? => {
                    let _ = &$value;
                    true
                }
                _ => false,
            })
            .await
        {
            $pattern $(if $guard)? => $value,
            _ => unreachable!("the event matched the pattern"),
        }
    };
}
pub(crate) use wait_for_event;

/// Waits longer than a timer of the backend. Then the test can check that the timer sent nothing,
/// or that its work is done. Only a wait can show that something does not happen.
pub(crate) async fn let_timers_pass(duration: Duration) {
    tokio::time::sleep(duration).await;
}

pub(crate) fn config(server: &MockServer, dir: &Path) -> AppConfig {
    let dir = dir.to_str().unwrap().to_owned();
    let mut config = AppConfig::from_env(
        |key| match key {
            "MELODIA_CONFIG_DIR" => Some(dir.clone()),
            "SPOTIFY_CLIENT_ID" => Some("0123456789abcdef0123456789abcdef".into()),
            _ => None,
        },
        &[],
    );
    config.api_base = format!("{}/v1", server.uri());
    config.accounts_base = server.uri();
    config.timings = timings();
    config
}

/// The test's side of a running live backend. It keeps each event. Thus a wait for one event
/// never loses a different event that arrived first (the backend does some work at the same time,
/// so the order is not fixed).
pub(crate) struct Backend {
    pub(crate) handle: BackendHandle,
    pub(crate) task: JoinHandle<()>,
    pub(crate) log: Vec<Option<Event>>,
}

impl Backend {
    pub(crate) fn start(config: AppConfig) -> Self {
        let (handle, sink, commands) = backend::channel(|| {});
        let task = tokio::spawn(backend::run_live(config, commands, sink));
        Self {
            handle,
            task,
            log: Vec::new(),
        }
    }

    pub(crate) fn send(&self, command: Command) {
        self.handle.send(command);
    }

    /// Waits (up to 10 s) for an event that matches `predicate`, oldest first. It returns each
    /// event one time at most.
    pub(crate) async fn wait_for(&mut self, mut predicate: impl FnMut(&Event) -> bool) -> Event {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            while let Some(event) = self.handle.try_recv() {
                self.log.push(Some(event));
            }
            if let Some(slot) = self
                .log
                .iter_mut()
                .find(|slot| slot.as_ref().is_some_and(&mut predicate))
            {
                return slot.take().expect("the slot just matched");
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for an event; received: {:#?}",
                self.log.iter().flatten().collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub(crate) async fn web_status(
        &mut self,
        mut accept: impl FnMut(&WebPlayerStatus) -> bool,
    ) -> WebPlayerStatus {
        let Event::WebPlayer(status) = self
            .wait_for(|e| matches!(e, Event::WebPlayer(s) if accept(s)))
            .await
        else {
            unreachable!()
        };
        status
    }

    /// Closes the command channel and waits for the backend to end.
    pub(crate) async fn stop(self) {
        drop(self.handle);
        self.task.await.unwrap();
    }
}

pub(crate) async fn wait_for_request(
    server: &MockServer,
    http_method: &str,
    url_path: &str,
) -> wiremock::Request {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let requests = server.received_requests().await.unwrap();
        if let Some(request) = requests
            .into_iter()
            .find(|r| r.method.as_str() == http_method && r.url.path() == url_path)
        {
            return request;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no {http_method} {url_path} request"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) async fn mount_get(server: &MockServer, url_path: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(url_path))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// A Spotify that has "Under Pressure" paused on the PC, with `queue` next.
pub(crate) async fn paused_under_pressure(queue: Value) -> MockServer {
    let server = MockServer::start().await;
    mount_get(&server, "/v1/me", json!({ "id": "nuria" })).await;
    mount_get(
        &server,
        "/v1/me/player",
        json!({
            "device": { "id": "pc", "name": "PC", "type": "Computer", "is_active": true },
            "is_playing": false,
            "progress_ms": 30_000,
            "item": track("a", "Under Pressure")
        }),
    )
    .await;
    mount_get(&server, "/v1/me/player/queue", json!({ "queue": queue })).await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    server
}

/// Spotify mocks for a logged-in user listening to "Under Pressure".
pub(crate) async fn mount_playing_account(server: &MockServer) {
    mount_get(server, "/v1/me", json!({ "id": "nuria" })).await;
    mount_get(
        server,
        "/v1/me/player",
        json!({
            "device": { "id": "phone", "name": "Phone", "type": "Smartphone", "is_active": true },
            "is_playing": true,
            "progress_ms": 1000,
            "item": track("a", "Under Pressure")
        }),
    )
    .await;
    mount_get(server, "/v1/me/player/queue", json!({ "queue": [] })).await;
    mount_get(server, "/v1/me/player/devices", json!({ "devices": [] })).await;
}

/// Logs in with a session that has `scope` and selects «Play in this app».
pub(crate) async fn start_web_player(
    server: &MockServer,
    scope: &str,
    host: Option<WebPlayerHost>,
) -> (Backend, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, scope);
    let mut config = config(server, dir.path());
    config.web_player = host;
    let mut backend = Backend::start(config);
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedIn { .. })))
        .await;
    // Spotify first tells what plays. The backend handles the command after that answer.
    wait_for_request(server, "GET", "/v1/me/player").await;
    backend.send(Command::StartWebPlayer);
    (backend, dir)
}

/// The Spotify account of the queue tests: "Under Pressure" (4 minutes) with Bicycle Race, Killer
/// Queen and Radio Ga Ga in Spotify's queue. When the app opens, Spotify shows it paused on the PC.
pub(crate) async fn mount_queue_account(server: &MockServer) {
    mount_get(server, "/v1/me", json!({ "id": "nuria" })).await;
    mount_get(server, "/v1/me/player/devices", json!({ "devices": [] })).await;
    mount_get(server, "/v1/me/player", paused_on_pc()).await;
    mount_get(
        server,
        "/v1/me/player/queue",
        json!({ "queue": [track("b", "Bicycle Race"), track("c", "Killer Queen"), track("d", "Radio Ga Ga")] }),
    )
    .await;
    for (http_method, url_path) in [
        ("PUT", "/v1/me/player"),
        ("PUT", "/v1/me/player/play"),
        ("PUT", "/v1/me/player/pause"),
        ("PUT", "/v1/me/player/shuffle"),
        ("PUT", "/v1/me/player/volume"),
        ("POST", "/v1/me/player/queue"),
    ] {
        Mock::given(method(http_method))
            .and(path(url_path))
            .respond_with(ResponseTemplate::new(204))
            .mount(server)
            .await;
    }
}

/// Starts the backend with a player page, which takes the music when the app opens. Then the page
/// tells that "Under Pressure" plays here, as `account` tells.
pub(crate) async fn start_here(
    server: &MockServer,
    account: &Account,
) -> (Backend, ScriptedPage, tempfile::TempDir) {
    let page = ScriptedPage::default();
    let (mut backend, dir) = start_with_host(server, page.host(), None);
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    wait_for_request(server, "PUT", "/v1/me/player").await;
    let mut report: Value = serde_json::from_str(&here(
        "a",
        "Under Pressure",
        account.playing,
        account.progress_ms,
    ))
    .unwrap();
    report["shuffle"] = json!(account.shuffle);
    page.post(&report.to_string());
    backend
        .wait_for(|e| {
            matches!(e, Event::Playback(p) if p.device.as_ref().is_some_and(|d| d.id == "web-device"))
        })
        .await;
    (backend, page, dir)
}

/// As [`start_here`], and waits until the UI gets Spotify's queue.
pub(crate) async fn start_with_queue(
    server: &MockServer,
    account: &Account,
) -> (Backend, ScriptedPage, tempfile::TempDir) {
    let (mut backend, page, dir) = start_here(server, account).await;
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.next.len() == 3))
        .await;
    (backend, page, dir)
}

/// The `(method, path, query)` of the player commands that Spotify received, but not the moves of
/// the music to a different device.
pub(crate) async fn player_commands(server: &MockServer) -> Vec<(String, String, String)> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() != "GET" && r.url.path() != "/v1/me/player")
        .map(|r| {
            (
                r.method.to_string(),
                r.url.path().to_owned(),
                r.url.query().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// Moves the backend's events into its log.
pub(crate) fn drain(backend: &mut Backend) {
    while let Some(event) = backend.handle.try_recv() {
        backend.log.push(Some(event));
    }
}

/// True if the backend showed nothing playing and nothing in the queue after the log cleared.
pub(crate) fn shows_nothing(backend: &Backend) {
    for event in backend.log.iter().flatten() {
        match event {
            Event::Queue(q) => assert!(q.current.is_none() && q.next.is_empty(), "{q:#?}"),
            Event::Playback(p) => assert!(p.track.is_none() && !p.is_playing, "{p:#?}"),
            _ => {}
        }
    }
}

/// Removes Bicycle Race, Killer Queen and Radio Ga Ga: the queue ends with "Under Pressure". It
/// starts from the end, so Spotify's next track is always the app's next track.
pub(crate) async fn empty_the_upcoming_tracks(backend: &mut Backend) {
    for (index, id) in [(2, "d"), (1, "c"), (0, "b")] {
        backend.send(Command::EditQueue(QueueEdit::Remove {
            index,
            uri: format!("spotify:track:{id}"),
        }));
    }
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.edits == 3 && q.next.is_empty()))
        .await;
}

/// Waits until the queue shows "Under Pressure" as played and nothing more.
pub(crate) async fn wait_for_the_end(backend: &mut Backend) {
    backend
        .wait_for(|e| {
            matches!(e, Event::Queue(q) if q.current.is_none()
                && q.next.is_empty()
                && names(&q.previous).last() == Some(&"Under Pressure"))
        })
        .await;
}

pub(crate) fn start_with_host(
    server: &MockServer,
    host: WebPlayerHost,
    volume: Option<u8>,
) -> (Backend, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, "streaming");
    if let Some(volume) = volume {
        melodia::config::save_volume(dir.path(), volume).unwrap();
    }
    let mut config = config(server, dir.path());
    config.web_player = Some(host);
    (Backend::start(config), dir)
}

/// Mocks a paused "Under Pressure" at 0:30, last played on `device`. Starts the backend with the
/// saved position of this app at 1:35.
pub(crate) async fn reopen_paused_on(
    server: &MockServer,
    device: Value,
    controls: Controls,
) -> (Backend, tempfile::TempDir) {
    reopen_paused_remembering(server, device, Some(95_000), controls).await
}

/// As [`reopen_paused_on`], with the saved position of this app at `saved_ms` (or none). The page
/// keeps the player commands that it gets in `controls`.
pub(crate) async fn reopen_paused_remembering(
    server: &MockServer,
    device: Value,
    saved_ms: Option<u64>,
    controls: Controls,
) -> (Backend, tempfile::TempDir) {
    mount_get(server, "/v1/me", json!({ "id": "nuria" })).await;
    mount_get(server, "/v1/me/player/devices", json!({ "devices": [] })).await;
    mount_get(server, "/v1/me/player/queue", json!({ "queue": [] })).await;
    mount_get(
        server,
        "/v1/me/player",
        json!({
            "device": device,
            "is_playing": false,
            "shuffle_state": false,
            "progress_ms": 30_000,
            "item": track("a", "Under Pressure")
        }),
    )
    .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(204))
        .mount(server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, "streaming");
    melodia::config::save_volume(dir.path(), 35).unwrap();
    if let Some(position_ms) = saved_ms {
        melodia::config::save_resume_point(
            dir.path(),
            Some(&melodia::config::ResumePoint {
                uri: "spotify:track:a".into(),
                position_ms,
            }),
        )
        .unwrap();
    }
    let mut config = config(server, dir.path());
    config.web_player = Some(ready_host_recording(35, controls));
    (Backend::start(config), dir)
}

/// Three playlists of Nuria, in Spotify's order.
pub(crate) async fn mount_three_playlists(server: &MockServer) {
    let playlist = |id: &str, name: &str| {
        json!({
            "id": id, "name": name, "collaborative": false,
            "owner": { "id": "nuria", "display_name": "Nuria" },
            "images": [], "items": { "total": 4 }
        })
    };
    mount_get(
        server,
        "/v1/me/playlists",
        json!({
            "total": 3,
            "items": [
                playlist("mine", "Favorites"),
                playlist("run", "Running"),
                playlist("calm", "Calm")
            ]
        }),
    )
    .await;
}

pub(crate) async fn loaded_playlists(backend: &mut Backend) -> Vec<String> {
    let playlists = wait_for_event!(
        backend,
        Event::Playlists(PlaylistsStatus::Loaded(playlists)) => playlists
    );
    playlists.into_iter().map(|p| p.id).collect()
}

/// The name of "Favorites" (`mine`) in the next list of playlists.
pub(crate) async fn loaded_name_of_mine(backend: &mut Backend) -> String {
    let playlists = wait_for_event!(
        backend,
        Event::Playlists(PlaylistsStatus::Loaded(playlists)) => playlists
    );
    let mine = playlists.into_iter().find(|p| p.id == "mine");
    mine.expect("Favorites is listed").name
}

/// "Favorites": Bicycle Race, an entry that the app cannot show, Killer Queen and Bicycle Race
/// again. Changes answer with `snapshot_id` "v2".
pub(crate) async fn mount_my_playlist(server: &MockServer, edits_status: u16) {
    Mock::given(method("GET"))
        .and(path("/v1/playlists/mine"))
        .and(query_param("fields", "snapshot_id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "snapshot_id": "v1" })))
        .mount(server)
        .await;
    mount_get(
        server,
        "/v1/playlists/mine/items",
        json!({
            "total": 4,
            "items": [
                { "item": track("b", "Bicycle Race") },
                { "item": null },
                { "item": track("c", "Killer Queen") },
                { "item": track("b", "Bicycle Race") }
            ]
        }),
    )
    .await;
    for http_method in ["PUT", "POST", "DELETE"] {
        Mock::given(method(http_method))
            .and(path("/v1/playlists/mine/items"))
            .respond_with(
                ResponseTemplate::new(edits_status).set_body_json(json!({ "snapshot_id": "v2" })),
            )
            .mount(server)
            .await;
    }
}

/// Starts the backend with the playlist permissions and reads "Favorites".
pub(crate) async fn start_with_playlist(server: &MockServer) -> (Backend, tempfile::TempDir) {
    mount_queue_account(server).await;
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, PLAYLIST_SCOPES);
    let mut backend = Backend::start(config(server, dir.path()));
    backend.send(Command::LoadPlaylistTracks {
        playlist: my_playlist(),
    });
    let (tracks, edits) = wait_for_event!(
        backend,
        Event::PlaylistTracks { tracks, edits, .. } => (tracks, edits)
    );
    assert_eq!(
        names(&tracks),
        ["Bicycle Race", "Killer Queen", "Bicycle Race"]
    );
    assert_eq!(edits, 0);
    (backend, dir)
}

/// The bodies of the requests with `http_method` to the tracks of "Favorites".
pub(crate) async fn playlist_changes(server: &MockServer, http_method: &str) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() == http_method && r.url.path() == "/v1/playlists/mine/items")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

pub(crate) async fn favoritas_total(backend: &mut Backend) -> u32 {
    let playlists = wait_for_event!(
        backend,
        Event::Playlists(PlaylistsStatus::Loaded(playlists)) => playlists
    );
    playlists.iter().find(|p| p.id == "mine").unwrap().total
}

/// The number of GET requests for `url_path` that Spotify received.
pub(crate) async fn gets(server: &MockServer, url_path: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "GET" && r.url.path() == url_path)
        .count()
}

pub(crate) async fn gets_with_prefix(server: &MockServer, prefix: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "GET" && r.url.path().starts_with(prefix))
        .count()
}

/// Starts the backend with the «Liked Songs» permissions. Spotify tells that Under Pressure is
/// liked and Innuendo is not, and answers changes with `changes_status`.
pub(crate) async fn start_with_library(
    server: &MockServer,
    changes_status: u16,
) -> (Backend, tempfile::TempDir) {
    mount_queue_account(server).await;
    Mock::given(method("GET"))
        .and(path("/v1/me/library/contains"))
        .and(query_param("uris", "spotify:track:a,spotify:track:e"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([true, false])))
        .mount(server)
        .await;
    for http_method in ["PUT", "DELETE"] {
        Mock::given(method(http_method))
            .and(path("/v1/me/library"))
            .respond_with(ResponseTemplate::new(changes_status))
            .mount(server)
            .await;
    }
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, LIBRARY_SCOPES);
    let backend = Backend::start(config(server, dir.path()));
    (backend, dir)
}

/// The `uris` of the requests with `http_method` to `/me/library`.
pub(crate) async fn library_changes(server: &MockServer, http_method: &str) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() == http_method && r.url.path() == "/v1/me/library")
        .flat_map(|r| {
            r.url
                .query_pairs()
                .filter(|(key, _)| key == "uris")
                .map(|(_, value)| value.into_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A player page that speaks when the test tells it to (with [`ScriptedPage::post`]). It becomes
/// the device "web-device" immediately when it gets a token.
#[derive(Clone, Default)]
pub(crate) struct ScriptedPage {
    pub(crate) open: Arc<std::sync::Mutex<Option<(u64, PlayerEvents)>>>,
    /// Each volume that the backend set on the page.
    pub(crate) volumes: Arc<std::sync::Mutex<Vec<u8>>>,
    /// Each player command that the backend gave the page.
    pub(crate) controls: Arc<std::sync::Mutex<Vec<PageControl>>>,
}

impl ScriptedPage {
    pub(crate) fn host(&self) -> WebPlayerHost {
        let (host, mut requests) = WebPlayerHost::new(|| {});
        let page = self.clone();
        tokio::spawn(async move {
            while let Some(request) = requests.recv().await {
                match request {
                    HostRequest::Start {
                        generation, events, ..
                    } => {
                        *page.open.lock().unwrap() = Some((generation, events));
                        page.post(r#"{"type":"need_token"}"#);
                    }
                    HostRequest::Token(_) => {
                        page.post(r#"{"type":"ready","device_id":"web-device"}"#);
                    }
                    HostRequest::Volume(percent) => page.volumes.lock().unwrap().push(percent),
                    HostRequest::Control(control) => page.controls.lock().unwrap().push(control),
                    HostRequest::Stop => *page.open.lock().unwrap() = None,
                }
            }
        });
        host
    }

    pub(crate) fn post(&self, json: &str) {
        if let Some((generation, events)) = &*self.open.lock().unwrap() {
            let _ = events.send((*generation, page(json)));
        }
    }

    /// Waits until the backend gives the page `control`.
    pub(crate) async fn wait_for_control(&self, control: PageControl) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !self.controls.lock().unwrap().contains(&control) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the page never got {control:?}: {:?}",
                self.controls.lock().unwrap()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// Spotify mocks for "Under Pressure", which plays in this app from `progress_ms` when the test
/// starts, with `queue` in Spotify's queue. When the app opens, Spotify shows it paused at its
/// last position.
pub(crate) async fn mount_playing_here(server: &MockServer, progress_ms: u64, queue: Value) {
    mount_get(server, "/v1/me", json!({ "id": "nuria" })).await;
    mount_get(server, "/v1/me/player/devices", json!({ "devices": [] })).await;
    mount_get(server, "/v1/me/player/queue", json!({ "queue": queue })).await;
    mount_get(
        server,
        "/v1/me/player",
        json!({
            "device": { "id": "web-device", "name": "Melodia", "type": "Computer", "is_active": true },
            "is_playing": false,
            "progress_ms": progress_ms,
            "item": track("a", "Under Pressure")
        }),
    )
    .await;
    for http_method in ["PUT", "POST"] {
        Mock::given(method(http_method))
            .respond_with(ResponseTemplate::new(204))
            .mount(server)
            .await;
    }
}

/// Starts the backend with `page`, which takes the music when the app opens. Then the page tells
/// that "Under Pressure" plays here from `progress_ms`.
pub(crate) async fn start_playing_here(
    server: &MockServer,
    page: &ScriptedPage,
    progress_ms: u64,
) -> (Backend, tempfile::TempDir) {
    let (mut backend, dir) = start_with_host(server, page.host(), None);
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    wait_for_request(server, "PUT", "/v1/me/player").await;
    page.post(&here("a", "Under Pressure", true, progress_ms));
    backend
        .wait_for(|e| {
            matches!(e, Event::Playback(p) if p.is_playing && p.device.as_ref().is_some_and(|d| d.id == "web-device"))
        })
        .await;
    (backend, dir)
}

/// The number of times that the backend asked Spotify what plays.
pub(crate) async fn state_requests(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "GET" && r.url.path() == "/v1/me/player")
        .count()
}

/// Spotify mocks for "Under Pressure", which plays on Nuria's phone, with "Bohemian Rhapsody"
/// next.
pub(crate) async fn mount_playing_on_phone(server: &MockServer) {
    mount_get(server, "/v1/me", json!({ "id": "nuria" })).await;
    mount_get(server, "/v1/me/player/devices", json!({ "devices": [] })).await;
    mount_get(
        server,
        "/v1/me/player/queue",
        json!({ "queue": [track("b", "Bohemian Rhapsody")] }),
    )
    .await;
    mount_get(
        server,
        "/v1/me/player",
        json!({
            "device": {
                "id": "phone", "name": "Nuria's phone", "type": "Smartphone",
                "is_active": true, "volume_percent": 60, "supports_volume": true
            },
            "is_playing": true,
            "shuffle_state": false,
            "progress_ms": 1000,
            "item": track("a", "Under Pressure")
        }),
    )
    .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(204))
        .mount(server)
        .await;
}

/// The number of times that the backend asked Spotify for the device list.
pub(crate) async fn device_list_requests(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "GET" && r.url.path() == "/v1/me/player/devices")
        .count()
}

/// Waits until the backend asks Spotify what plays more than `before` times.
pub(crate) async fn wait_for_state_request(server: &MockServer, before: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while state_requests(server).await <= before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "Spotify was not asked"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
