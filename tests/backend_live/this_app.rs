//! «Play in this app» by default: the device and the position when the app opens.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn this_app_is_the_device_when_nothing_plays_elsewhere() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;

    let (mut backend, _dir) = start_with_host(&server, fake_ready_host(35), Some(35));
    // It started at the volume from last time, without a request.
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    // The music moves here, paused: nothing starts to play by itself.
    let transfer = wait_for_request(&server, "PUT", "/v1/me/player").await;
    let body: Value = serde_json::from_slice(&transfer.body).unwrap();
    assert_eq!(body, json!({ "device_ids": ["web-device"], "play": false }));

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_device_active_the_music_starts_straight_on_this_app() {
    let server = MockServer::start().await;
    mount_get(&server, "/v1/me", json!({ "id": "nuria" })).await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/play"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let (mut backend, _dir) = start_with_host(&server, fake_ready_host(35), Some(35));
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    wait_for_request(&server, "PUT", "/v1/me/player").await;

    backend.send(Command::Resume);
    let play = wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    // The backend does not first try without a device, only to learn that no device is active.
    assert_eq!(play.url.query(), Some("device_id=web-device"));
    let plays = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/v1/me/player/play")
        .count();
    assert_eq!(plays, 1);

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reopening_the_app_goes_back_to_where_the_music_was() {
    let server = MockServer::start().await;
    let this_app = json!({
        "id": "web-device", "name": "Melodia", "type": "Computer",
        "is_active": true, "volume_percent": 100, "supports_volume": true
    });
    let controls = Controls::default();
    let (mut backend, _dir) = reopen_paused_on(&server, this_app, controls.clone()).await;

    // Spotify tells 0:30, but the app was at 1:35 when it closed: the page goes back there.
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if p.progress_ms == 95_000 && !p.is_playing))
        .await;
    assert_eq!(*controls.lock().unwrap(), [PageControl::Seek(95_000)]);

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_position_in_this_app_is_saved_for_next_time() {
    let server = MockServer::start().await;
    let this_app = json!({
        "id": "web-device", "name": "Melodia", "type": "Computer",
        "is_active": true, "volume_percent": 100, "supports_volume": true
    });
    let (backend, dir) =
        reopen_paused_remembering(&server, this_app, None, Controls::default()).await;

    let saved = || {
        let settings = std::fs::read(dir.path().join("settings.json")).unwrap_or_default();
        serde_json::from_slice::<Value>(&settings).unwrap_or_default()["resume"].clone()
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while saved() != json!({ "uri": "spotify:track:a", "position_ms": 30_000 }) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the position was not saved: {}",
            saved()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn music_last_played_elsewhere_keeps_its_position() {
    let server = MockServer::start().await;
    let phone = json!({
        "id": "phone", "name": "Nuria's phone", "type": "Smartphone",
        "is_active": true, "volume_percent": 100, "supports_volume": true
    });
    let (backend, _dir) = reopen_paused_on(&server, phone, Controls::default()).await;

    wait_for_request(&server, "PUT", "/v1/me/player").await;
    let_timers_pass(after_follow_ups()).await;
    assert!(
        !player_commands(&server)
            .await
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/seek"),
        "the position was left as Spotify has it"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn music_playing_elsewhere_is_left_alone() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(200).set_body_json(playing_on_phone()))
        .with_priority(1)
        .mount(&server)
        .await;

    let (mut backend, _dir) = start_with_host(&server, fake_ready_host(100), Some(100));
    let phone = wait_for_event!(backend, Event::PlayingElsewhere(Some(phone)) => phone);
    assert_eq!(phone.id, "phone");
    // This app's player becomes ready, so the user can send the music here. But it does not take
    // the music.
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    let_timers_pass(after_follow_ups()).await;
    drain(&mut backend);
    let requests = server.received_requests().await.unwrap();
    assert!(
        !requests
            .iter()
            .any(|r| r.method.as_str() != "GET" || r.url.path() == "/v1/me/player/queue"),
        "nothing was moved, controlled or read: {:?}",
        requests.iter().map(|r| r.url.path()).collect::<Vec<_>>()
    );
    assert!(
        !backend
            .log
            .iter()
            .flatten()
            .any(|e| matches!(e, Event::Queue(q) if q.current.is_some())),
        "nothing is shown as playing here"
    );

    backend.stop().await;
}
