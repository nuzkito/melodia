//! The reports of the player page, which replace requests to Spotify.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn music_playing_here_is_followed_from_the_page_without_asking_spotify() {
    let server = MockServer::start().await;
    mount_playing_here(&server, 1000, json!([track("b", "Bohemian Rhapsody")])).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_playing_here(&server, &page, 1000).await;
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if names(&q.next) == ["Bohemian Rhapsody"]))
        .await;
    let asked = state_requests(&server).await;

    // Paused from the phone, as a remote control: the page tells it.
    page.post(r#"{"type":"state","paused":true,"position":5000,"track_uri":"spotify:track:a"}"#);
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if !p.is_playing && p.progress_ms == 5000))
        .await;
    // Resumed here, by the page itself, which confirms it.
    backend.send(Command::Resume);
    page.wait_for_control(PageControl::Resume).await;
    page.post(r#"{"type":"state","paused":false,"position":5000,"track_uri":"spotify:track:a"}"#);
    // The next track, which Melodia knows from Spotify's queue.
    page.post(r#"{"type":"state","paused":false,"position":0,"track_uri":"spotify:track:b"}"#);
    let playing = wait_for_event!(
        backend,
        Event::Playback(p) if p.track_uri() == Some("spotify:track:b") => p
    );
    assert!(playing.is_playing);
    assert_eq!(
        playing.device.map(|d| d.name),
        Some("Melodia".to_owned()),
        "the device is kept"
    );
    // Longer than the time for a command to complete: the backend never asked Spotify.
    let_timers_pass(timings().expectation_ttl * 6 / 5).await;
    assert_eq!(state_requests(&server).await, asked);
    assert!(
        !player_commands(&server)
            .await
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/play"),
        "Spotify was asked to resume"
    );

    // The music goes to a different device: only Spotify knows which.
    page.post(r#"{"type":"inactive"}"#);
    wait_for_state_request(&server, asked).await;

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_volume_of_music_playing_here_is_set_on_the_page_without_asking_spotify() {
    let server = MockServer::start().await;
    mount_playing_here(&server, 1000, json!([])).await;
    let page = ScriptedPage::default();
    let (mut backend, dir) = start_playing_here(&server, &page, 1000).await;

    for percent in [10, 20, 30] {
        backend.send(Command::SetVolume { percent });
    }
    backend
        .wait_for(|e| {
            matches!(e, Event::Playback(p) if p.device.as_ref().and_then(|d| d.volume_percent) == Some(30))
        })
        .await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let saved = AppConfig::from_env(
            |key| (key == "MELODIA_CONFIG_DIR").then(|| dir.path().to_str().unwrap().into()),
            &[],
        )
        .volume;
        if saved == Some(30) {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "saved {saved:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*page.volumes.lock().unwrap(), [10, 20, 30]);

    // A later report of the page keeps the volume set here.
    page.post(r#"{"type":"state","paused":true,"position":5000,"track_uri":"spotify:track:a"}"#);
    let paused = wait_for_event!(
        backend,
        Event::Playback(p) if !p.is_playing && p.progress_ms == 5000 => p
    );
    assert_eq!(paused.device.and_then(|d| d.volume_percent), Some(30));
    assert!(
        !player_commands(&server)
            .await
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/volume"),
        "Spotify was asked to change the volume"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_the_page_reports_that_melodia_does_not_know_is_asked_to_spotify() {
    let server = MockServer::start().await;
    mount_playing_here(&server, 1000, json!([])).await;
    let page = ScriptedPage::default();
    let (backend, _dir) = start_playing_here(&server, &page, 1000).await;
    // The follow-ups of the start are done: the count does not change by itself.
    let_timers_pass(after_follow_ups()).await;
    let asked = state_requests(&server).await;

    // The page did not describe it: only Spotify can tell what it is.
    page.post(r#"{"type":"state","paused":false,"position":0,"track_uri":"spotify:track:z"}"#);
    wait_for_state_request(&server, asked).await;

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn music_sent_here_is_followed_from_the_page_once_it_says_it_plays_here() {
    let server = MockServer::start().await;
    mount_playing_on_phone(&server).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_web_player(&server, "streaming", Some(page.host())).await;
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(Some(_))))
        .await;
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    // The user chose this: the music comes here, and continues to play.
    let transfer = wait_for_request(&server, "PUT", "/v1/me/player").await;
    let body: Value = serde_json::from_slice(&transfer.body).unwrap();
    assert_eq!(body, json!({ "device_ids": ["web-device"], "play": true }));
    let asked = state_requests(&server).await;

    // Spotify still shows the phone: the page tells that the music is here.
    page.post(&here("a", "Under Pressure", true, 2000));
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(None)))
        .await;
    let playing = wait_for_event!(backend, Event::Playback(p) if p.progress_ms == 2000 => p);
    let device = playing.device.unwrap();
    assert_eq!(
        (device.id.as_str(), device.name.as_str()),
        ("web-device", "Melodia")
    );
    // The backend reads its queue again.
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if names(&q.next) == ["Bohemian Rhapsody"]))
        .await;
    // Longer than the wait before the backend asks Spotify, if the page tells nothing.
    let_timers_pass(timings().here_check_after * 3 / 2).await;
    assert_eq!(state_requests(&server).await, asked, "Spotify was asked");
    assert_eq!(
        device_list_requests(&server).await,
        0,
        "the device list was read with the picker closed"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn music_sent_here_from_another_device_is_seen_at_once_and_spotify_says_where_it_went() {
    let server = MockServer::start().await;
    mount_playing_on_phone(&server).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_with_host(&server, page.host(), None);
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(Some(_))))
        .await;
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;
    let_timers_pass(after_follow_ups()).await;
    let asked = state_requests(&server).await;

    // Sent here from the phone: the page tells this, so Spotify does not have to.
    page.post(&here("a", "Under Pressure", true, 7000));
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(None)))
        .await;
    let playing = wait_for_event!(backend, Event::Playback(p) if p.progress_ms == 7000 => p);
    assert_eq!(playing.device.map(|d| d.id), Some("web-device".to_owned()));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if names(&q.next) == ["Bohemian Rhapsody"]))
        .await;
    let_timers_pass(after_follow_ups()).await;
    assert_eq!(state_requests(&server).await, asked, "Spotify was asked");

    // Sent back to the phone: only Spotify knows where the music went.
    page.post(
        r#"{"type":"state","paused":false,"position":9000,"track_uri":"spotify:track:a","here":false}"#,
    );
    wait_for_state_request(&server, asked).await;
    let phone = wait_for_event!(backend, Event::PlayingElsewhere(Some(phone)) => phone);
    assert_eq!(phone.name, "Nuria's phone");

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transfer_to_another_device_shows_it_at_once() {
    let server = MockServer::start().await;
    // Spotify still shows the phone as active for a moment after the transfer.
    mount_get(
        &server,
        "/v1/me/player/devices",
        json!({ "devices": [
            { "id": "phone", "name": "Nuria's phone", "type": "Smartphone", "is_active": true },
            { "id": "speaker", "name": "Kitchen", "type": "Speaker", "is_active": false }
        ] }),
    )
    .await;
    mount_playing_on_phone(&server).await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(Some(_))))
        .await;
    backend.send(Command::RefreshDevices);
    backend
        .wait_for(|e| matches!(e, Event::Devices(d) if d.len() == 2))
        .await;

    let asked = state_requests(&server).await;
    backend.send(Command::TransferPlayback {
        device_id: "speaker".into(),
    });
    let speaker = wait_for_event!(
        backend,
        Event::PlayingElsewhere(Some(d)) if d.id == "speaker" => d
    );
    assert_eq!(speaker.name, "Kitchen");
    let devices = wait_for_event!(backend, Event::Devices(d) if d.len() == 2 => d);
    let active: Vec<&str> = devices
        .iter()
        .filter(|d| d.is_active)
        .map(|d| d.id.as_str())
        .collect();
    assert_eq!(active, ["speaker"]);
    let transfer = wait_for_request(&server, "PUT", "/v1/me/player").await;
    let body: Value = serde_json::from_slice(&transfer.body).unwrap();
    assert_eq!(body, json!({ "device_ids": ["speaker"], "play": true }));

    // The list that the backend read again still shows the phone: it is old.
    backend.send(Command::RefreshDevices);
    let devices = wait_for_event!(backend, Event::Devices(d) if d.len() == 2 => d);
    assert!(
        devices.iter().all(|d| d.is_active == (d.id == "speaker")),
        "{devices:?}"
    );
    assert_eq!(state_requests(&server).await, asked, "Spotify was asked");

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_device_list_is_read_after_a_transfer_only_while_the_picker_shows_it() {
    let server = MockServer::start().await;
    mount_playing_on_phone(&server).await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(Some(_))))
        .await;

    backend.send(Command::TransferPlayback {
        device_id: "speaker".into(),
    });
    wait_for_request(&server, "PUT", "/v1/me/player").await;
    let_timers_pass(after_follow_ups()).await;
    assert_eq!(device_list_requests(&server).await, 0);

    // The picker opens and asks for the list, then the music moves.
    backend.send(Command::RefreshDevices);
    backend.send(Command::TransferPlayback {
        device_id: "phone".into(),
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while device_list_requests(&server).await < 2 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the list was not read again after the transfer"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn player_commands_for_music_playing_here_are_done_by_the_page() {
    let server = MockServer::start().await;
    mount_playing_here(&server, 1000, json!([])).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_playing_here(&server, &page, 1000).await;

    backend.send(Command::Seek {
        position_ms: 60_000,
    });
    page.wait_for_control(PageControl::Seek(60_000)).await;
    page.post(r#"{"type":"state","paused":false,"position":60000,"track_uri":"spotify:track:a"}"#);
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if p.progress_ms == 60_000))
        .await;
    backend.send(Command::Pause);
    page.wait_for_control(PageControl::Pause).await;
    let_timers_pass(after_follow_ups()).await;
    assert!(
        player_commands(&server)
            .await
            .iter()
            .all(|(_, path, _)| path == "/v1/me/player"),
        "only the transfer reaches Spotify: {:?}",
        player_commands(&server).await
    );

    // The SDK could not pause: the Web API does it.
    page.post(r#"{"type":"control_failed","action":"pause","position":null,"message":"no"}"#);
    wait_for_request(&server, "PUT", "/v1/me/player/pause").await;

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_track_playing_here_is_shown_as_the_page_describes_it() {
    let server = MockServer::start().await;
    mount_playing_here(&server, 1000, json!([])).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_playing_here(&server, &page, 1000).await;
    let asked = state_requests(&server).await;

    page.post(
        r#"{"type":"state","paused":false,"position":0,"track_uri":"spotify:track:z",
            "track":{"type":"track","uri":"spotify:track:z","name":"Innuendo","duration_ms":391000,
                "artists":[{"name":"Queen","id":"queen"}],
                "album":{"name":"Innuendo","id":"innuendo","images":[{"url":"cover","width":300}]}}}"#,
    );
    let playing = wait_for_event!(
        backend,
        Event::Playback(p) if p.track_uri() == Some("spotify:track:z") => p
    );
    let track = playing.track.unwrap();
    assert_eq!(track.name, "Innuendo");
    assert_eq!(track.artist_ids, [Some("queen".to_owned())]);
    assert_eq!(track.album_id.as_deref(), Some("innuendo"));
    assert_eq!(track.cover_small.as_deref(), Some("cover"));
    let_timers_pass(after_follow_ups()).await;
    assert_eq!(state_requests(&server).await, asked, "Spotify was asked");

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spotifys_queue_is_followed_from_the_tracks_the_page_says_come_next() {
    let server = MockServer::start().await;
    let queue = json!([
        track("b", "Bicycle Race"),
        track("c", "Killer Queen"),
        track("d", "Radio Ga Ga")
    ]);
    mount_playing_here(&server, 1000, queue).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_playing_here(&server, &page, 1000).await;
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.next.len() == 3))
        .await;
    let read = gets(&server, "/v1/me/player/queue").await;

    // The next track starts, and the page tells what follows: the same as on the screen.
    page.post(
        r#"{"type":"state","paused":false,"position":0,"track_uri":"spotify:track:b",
            "next_uris":["spotify:track:c","spotify:track:d"]}"#,
    );
    backend
        .wait_for(
            |e| matches!(e, Event::Queue(q) if names(&q.next) == ["Killer Queen", "Radio Ga Ga"]),
        )
        .await;
    let_timers_pass(after_follow_ups()).await;
    assert_eq!(gets(&server, "/v1/me/player/queue").await, read);

    // A different track comes next, from a change on a different device: the backend reads the
    // queue.
    page.post(
        r#"{"type":"state","paused":true,"position":1000,"track_uri":"spotify:track:b",
            "next_uris":["spotify:track:y"]}"#,
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while gets(&server, "/v1/me/player/queue").await == read {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the queue was not read"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_page_says_spotify_plays_next_decides_whether_to_queue_the_next_track() {
    let server = MockServer::start().await;
    let queue = json!([
        track("b", "Bicycle Race"),
        track("c", "Killer Queen"),
        track("d", "Radio Ga Ga")
    ]);
    // Near the end: the backend decides Spotify's next track at the first edit.
    mount_playing_here(&server, NEAR_THE_END_MS, queue).await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_playing_here(&server, &page, NEAR_THE_END_MS).await;
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.next.len() == 3))
        .await;
    // Spotify's queue tells Bicycle Race, but the page has newer data.
    page.post(
        &json!({
            "type": "state",
            "paused": false,
            "position": NEAR_THE_END_MS + 300,
            "track_uri": "spotify:track:a",
            "next_uris": ["spotify:track:y"]
        })
        .to_string(),
    );
    // The backend took in the report.
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if p.progress_ms == NEAR_THE_END_MS + 300))
        .await;

    // Bicycle Race stays next: it goes into Spotify's queue.
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 2,
        uri: "spotify:track:d".into(),
    }));
    let queued = wait_for_request(&server, "POST", "/v1/me/player/queue").await;
    assert_eq!(queued.url.query(), Some("uri=spotify%3Atrack%3Ab"));

    backend.stop().await;
}
