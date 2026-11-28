//! The saved session, the login screen and the first requests to Spotify.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_saved_session_is_restored_and_controls_the_music() {
    let server = MockServer::start().await;
    mount_get(
        &server,
        "/v1/me",
        json!({ "id": "nuria", "display_name": "Nuria" }),
    )
    .await;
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
    mount_get(
        &server,
        "/v1/me/player/queue",
        json!({ "queue": [track("d", "Radio Ga Ga")] }),
    )
    .await;
    mount_get(
        &server,
        "/v1/search",
        json!({ "tracks": { "items": [track("e", "Somebody to Love")], "total": 1 } }),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/play"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));

    // The backend uses the saved session again: no login is necessary.
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedIn { demo: false })))
        .await;
    backend
        .wait_for(|e| matches!(e, Event::Profile(p) if p.display_name == "Nuria"))
        .await;
    // Paused on the PC: nothing plays on a different device, so the UI shows it as it is.
    backend
        .wait_for(|e| {
            matches!(e, Event::Playback(p) if !p.is_playing && p.track.as_ref().is_some_and(|t| t.name == "Under Pressure"))
        })
        .await;
    let queue = wait_for_event!(backend, Event::Queue(q) if !q.next.is_empty() => q);
    let names = |tracks: &[melodia::model::Track]| {
        tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>()
    };
    assert!(
        queue.previous.is_empty(),
        "recently played tracks are not shown"
    );
    assert_eq!(queue.current.unwrap().name, "Under Pressure");
    assert_eq!(names(&queue.next), ["Radio Ga Ga"]);

    // «Play» shows immediately (optimistic update) and goes to Spotify. Without this app's
    // player, the music plays on the PC. After that, it is on a different device, and the UI
    // shows only its device.
    backend.send(Command::Resume);
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if p.is_playing))
        .await;
    wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    let pc = wait_for_event!(backend, Event::PlayingElsewhere(Some(pc)) => pc);
    assert_eq!(pc.name, "PC");

    backend.send(Command::Search {
        query: "queen".into(),
        offset: 0,
    });
    backend
        .wait_for(|e| {
            matches!(e, Event::SearchResults(page) if page.query == "queen" && page.tracks[0].name == "Somebody to Love")
        })
        .await;

    backend.send(Command::Logout);
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedOut { error: None, .. })))
        .await;
    assert!(
        SessionStore::new(dir.path().join("session.json"))
            .load()
            .is_none()
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_queue_is_back_when_the_app_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let saved = dir.path().join("queue.json");

    let server = paused_under_pressure(json!([
        track("b", "Radio Ga Ga"),
        track("c", "Bohemian Rhapsody"),
        track("d", "Innuendo")
    ]))
    .await;
    let mut backend = Backend::start(config(&server, dir.path()));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.next.len() == 3))
        .await;
    // «Innuendo» becomes a previous track, and «Bohemian Rhapsody» goes first.
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 0,
        uri: "spotify:track:d".into(),
    }));
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 2,
        uri: "spotify:track:c".into(),
    }));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.edits == 2))
        .await;
    backend.stop().await;
    assert!(saved.exists(), "the queue was saved when the app closed");

    // The backend does not read Spotify's queue again: the app's own order is back.
    let server = paused_under_pressure(json!([track("e", "Somebody to Love")])).await;
    let mut backend = Backend::start(config(&server, dir.path()));
    let queue = wait_for_event!(backend, Event::Queue(q) if q.current.is_some() => q);
    assert_eq!(names(&queue.previous), ["Innuendo"]);
    assert_eq!(queue.current.unwrap().name, "Under Pressure");
    assert_eq!(names(&queue.next), ["Bohemian Rhapsody", "Radio Ga Ga"]);

    // Spotify does not know that order: the resume sends it, from the old position.
    backend.send(Command::Resume);
    let play = wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    let body: Value = serde_json::from_slice(&play.body).unwrap();
    assert_eq!(
        body["uris"],
        json!(["spotify:track:a", "spotify:track:c", "spotify:track:b"])
    );
    assert_eq!(body["position_ms"], 30_000);
    let requests = server.received_requests().await.unwrap();
    assert!(
        !requests
            .iter()
            .any(|r| r.url.path() == "/v1/me/player/queue"),
        "Spotify's queue was read"
    );

    // The logout forgets it.
    backend.send(Command::Logout);
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedOut { .. })))
        .await;
    backend.stop().await;
    assert!(!saved.exists(), "the saved queue is deleted on logout");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playing_without_an_active_device_uses_an_available_one() {
    let server = MockServer::start().await;
    mount_get(&server, "/v1/me", json!({ "id": "nuria" })).await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    mount_get(&server, "/v1/me/player/queue", json!({ "queue": [] })).await;
    mount_get(
        &server,
        "/v1/me/player/devices",
        json!({ "devices": [{ "id": "pc", "name": "Laptop", "type": "Computer", "is_active": false }] }),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/play"))
        .and(query_param("device_id", "pc"))
        .respond_with(ResponseTemplate::new(204))
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/play"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "error": { "status": 404, "message": "Player command failed: No active device found", "reason": "NO_ACTIVE_DEVICE" }
        })))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedIn { .. })))
        .await;

    backend.send(Command::Resume);
    // It plays on the only device.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .any(|r| r.url.path() == "/v1/me/player/play" && r.url.query() == Some("device_id=pc"))
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "no play on the device"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spotify_is_asked_what_plays_once_and_never_polled() {
    let server = MockServer::start().await;
    mount_get(&server, "/v1/me", json!({ "id": "nuria" })).await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    mount_get(&server, "/v1/me/player/queue", json!({ "queue": [] })).await;
    mount_get(&server, "/v1/me/player/devices", json!({ "devices": [] })).await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    // Here, the test only waits for the timers, so they are shorter than in the other tests.
    let mut config = config(&server, dir.path());
    config.timings = Timings::scaled(0.05);
    let tick = config.timings.tick;
    let mut backend = Backend::start(config);
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedIn { .. })))
        .await;

    wait_for_request(&server, "GET", "/v1/me/player").await;
    // Longer than a tick and than all follow-ups: nothing else asks Spotify again.
    let_timers_pass(tick * 6 / 5).await;
    assert_eq!(state_requests(&server).await, 1);
    assert_eq!(gets(&server, "/v1/me/player/queue").await, 0);
    assert_eq!(gets(&server, "/v1/me/player/devices").await, 0);

    // The picker asks for them.
    backend.send(Command::RefreshDevices);
    wait_for_request(&server, "GET", "/v1/me/player/devices").await;

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_session_asks_to_log_in_again() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant", "error_description": "Refresh token revoked"
        })))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), -60);
    let mut backend = Backend::start(config(&server, dir.path()));

    let event = backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedOut { .. })))
        .await;
    let Event::Auth(AuthStatus::LoggedOut {
        error, client_id, ..
    }) = event
    else {
        unreachable!()
    };
    assert!(error.unwrap().contains("expired"));
    assert_eq!(
        client_id.as_deref(),
        Some("0123456789abcdef0123456789abcdef")
    );
    assert!(
        SessionStore::new(dir.path().join("session.json"))
            .load()
            .is_none()
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_session_the_login_screen_is_requested() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut backend = Backend::start(config(&server, dir.path()));

    let event = backend.wait_for(|e| matches!(e, Event::Auth(_))).await;
    assert_eq!(
        event,
        Event::Auth(AuthStatus::LoggedOut {
            client_id: Some("0123456789abcdef0123456789abcdef".into()),
            redirect_uri: "http://127.0.0.1:8898/callback".into(),
            error: None,
        })
    );

    backend.stop().await;
}

/// A backend without a session (or with one, if `logged_in`), with a free port for the login.
fn start_for_login(server: &MockServer, logged_in: bool) -> (Backend, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    if logged_in {
        save_session(dir.path(), 3600);
    }
    let mut config = config(server, dir.path());
    config.redirect_port = 0;
    (Backend::start(config), dir)
}

/// The authorization URL that the backend gives the browser, after the login starts.
async fn waiting_for_browser(backend: &mut Backend) -> url::Url {
    let auth_url = wait_for_event!(
        backend,
        Event::Auth(AuthStatus::WaitingForBrowser { auth_url, .. }) => auth_url
    );
    url::Url::parse(&auth_url).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_login_from_the_app_ends_with_a_saved_session() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "token-1", "token_type": "Bearer", "expires_in": 3600,
            "refresh_token": "refresh-1", "scope": "user-read-playback-state"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let (mut backend, dir) = start_for_login(&server, false);
    wait_for_event!(backend, Event::Auth(AuthStatus::LoggedOut { .. }) => ());

    backend.send(Command::Login { client_id: None });
    let auth_url = waiting_for_browser(&mut backend).await;
    // The browser follows the redirect after the user accepts.
    let param = |key: &str| {
        let pairs = auth_url.query_pairs();
        pairs
            .into_iter()
            .find(|(k, _)| k == key)
            .unwrap()
            .1
            .into_owned()
    };
    let redirect = format!(
        "{}?code=the-code&state={}",
        param("redirect_uri"),
        param("state")
    );
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    assert!(
        http.get(redirect)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );

    wait_for_event!(backend, Event::Auth(AuthStatus::LoggedIn { demo: false }) => ());
    let saved = SessionStore::new(dir.path().join("session.json")).load();
    assert_eq!(saved.map(|s| s.access_token).as_deref(), Some("token-1"));
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_login_shows_the_login_screen_again() {
    let server = MockServer::start().await;
    let (mut backend, _dir) = start_for_login(&server, false);
    wait_for_event!(backend, Event::Auth(AuthStatus::LoggedOut { .. }) => ());

    backend.send(Command::Login { client_id: None });
    waiting_for_browser(&mut backend).await;
    backend.send(Command::CancelLogin);
    wait_for_event!(backend, Event::Auth(AuthStatus::LoggedOut { error: None, .. }) => ());
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_login_for_play_in_this_app_can_be_cancelled_and_keeps_the_session() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    let (mut backend, dir) = start_for_login(&server, true);
    wait_for_event!(backend, Event::Auth(AuthStatus::LoggedIn { .. }) => ());

    // The saved session has no «streaming» permission: the user connects the account again.
    backend.send(Command::ReauthorizeWebPlayer);
    let auth_url = waiting_for_browser(&mut backend).await;
    assert!(auth_url.query().unwrap().contains("streaming"));
    backend.send(Command::CancelLogin);
    wait_for_event!(backend, Event::Auth(AuthStatus::LoggedIn { demo: false }) => ());
    assert!(
        SessionStore::new(dir.path().join("session.json"))
            .load()
            .is_some()
    );
    backend.stop().await;
}
