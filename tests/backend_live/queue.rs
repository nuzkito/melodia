//! Melodia's own queue: its order, its end, and what Spotify plays next.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reordering_never_interrupts_the_music() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;

    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 1,
        uri: "spotify:track:d".into(),
    }));
    backend.send(Command::AddToQueue { track: innuendo() });
    let queue = wait_for_event!(backend, Event::Queue(q) if q.edits == 1 && q.next.len() == 4 => q);
    assert_eq!(
        names(&queue.next),
        ["Radio Ga Ga", "Bicycle Race", "Killer Queen", "Innuendo"]
    );
    assert!(!queue.next_locked);

    // Most of the track must still play, so the backend tells Spotify nothing: nothing restarts.
    let_timers_pass(timings().expectation_ttl).await;
    assert!(player_commands(&server).await.is_empty());
    assert!(page.controls.lock().unwrap().is_empty());

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_the_current_track_changes_what_counts_as_played() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let account = Account {
        progress_ms: NEAR_THE_END_MS,
        ..Account::default()
    };
    let (mut backend, _page, _dir) = start_with_queue(&server, &account).await;

    // "Under Pressure" goes after Bicycle Race, which counts as played. Positions count the full
    // queue: the current track is at 0.
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 0,
        to: 1,
        uri: "spotify:track:a".into(),
    }));
    let queue = wait_for_event!(backend, Event::Queue(q) if q.edits == 1 => q);
    assert_eq!(names(&queue.previous), ["Bicycle Race"]);
    assert_eq!(queue.current.unwrap().name, "Under Pressure");
    assert_eq!(names(&queue.next), ["Killer Queen", "Radio Ga Ga"]);

    // Spotify is about to play Bicycle Race next. Thus Killer Queen goes into its queue, and the
    // music does not stop.
    let queued = wait_for_request(&server, "POST", "/v1/me/player/queue").await;
    assert_eq!(queued.url.query(), Some("uri=spotify%3Atrack%3Ac"));
    assert!(
        !player_commands(&server)
            .await
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/play"),
        "the current track is never restarted"
    );

    // A played track can come next again (immediately after the track sent to Spotify).
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 0,
        to: 1,
        uri: "spotify:track:b".into(),
    }));
    let queue = wait_for_event!(backend, Event::Queue(q) if q.edits == 2 => q);
    assert!(queue.previous.is_empty());
    assert_eq!(
        names(&queue.next),
        ["Killer Queen", "Bicycle Race", "Radio Ga Ga"]
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn near_the_end_the_next_track_is_queued_in_spotify() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let account = Account {
        progress_ms: NEAR_THE_END_MS,
        ..Account::default()
    };
    let (mut backend, _page, _dir) = start_with_queue(&server, &account).await;

    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 1,
        uri: "spotify:track:d".into(),
    }));
    // Spotify is about to play Bicycle Race next: Radio Ga Ga goes into its queue.
    let queued = wait_for_request(&server, "POST", "/v1/me/player/queue").await;
    assert_eq!(queued.url.query(), Some("uri=spotify%3Atrack%3Ad"));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.next_locked))
        .await;
    assert!(
        !player_commands(&server)
            .await
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/play"),
        "the current track is never restarted"
    );

    // The app sent it to Spotify: no track can go before it now.
    backend.send(Command::AddToQueue { track: innuendo() });
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 4,
        to: 1,
        uri: "spotify:track:e".into(),
    }));
    let queue = wait_for_event!(backend, Event::Queue(q) if q.edits == 2 => q);
    assert_eq!(
        names(&queue.next),
        ["Radio Ga Ga", "Innuendo", "Bicycle Race", "Killer Queen"]
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playing_a_queued_track_jumps_to_it() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, _page, _dir) = start_with_queue(&server, &Account::default()).await;

    backend.send(Command::PlayFromQueue {
        position: QueuePosition::Next(1),
        uri: "spotify:track:c".into(),
    });
    let queue = wait_for_event!(
        backend,
        Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Killer Queen") => q
    );
    // The skipped track stays in the history. The other tracks come next.
    assert_eq!(names(&queue.previous), ["Under Pressure", "Bicycle Race"]);
    assert_eq!(names(&queue.next), ["Radio Ga Ga"]);

    let request = wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    assert_eq!(request.url.query(), None, "it plays where it already plays");
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        body,
        json!({ "uris": ["spotify:track:c", "spotify:track:d"], "offset": { "position": 0 } })
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn edits_made_while_paused_wait_for_the_music() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let account = Account {
        playing: false,
        progress_ms: NEAR_THE_END_MS,
        ..Account::default()
    };
    let (mut backend, page, _dir) = start_with_queue(&server, &account).await;

    backend.send(Command::EditQueue(QueueEdit::Insert {
        index: 0,
        track: innuendo(),
    }));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.edits == 1))
        .await;
    let_timers_pass(after_follow_ups()).await;
    assert!(player_commands(&server).await.is_empty());

    // «Play» only resumes on the page (Spotify's list stays full). Immediately, the new next
    // track goes into Spotify's queue.
    backend.send(Command::Resume);
    page.wait_for_control(PageControl::Resume).await;
    page.post(&here("a", "Under Pressure", true, NEAR_THE_END_MS));
    let queued = wait_for_request(&server, "POST", "/v1/me/player/queue").await;
    assert_eq!(queued.url.query(), Some("uri=spotify%3Atrack%3Ae"));
    assert!(
        !player_commands(&server)
            .await
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/play"),
        "a plain resume"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clearing_the_queue_stops_the_music_and_hides_everything() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;

    backend.send(Command::ClearQueue);
    page.wait_for_control(PageControl::Pause).await;
    // After the pause, Spotify still has the track loaded.
    page.post(&here("a", "Under Pressure", false, 30_000));
    let queue = wait_for_event!(backend, Event::Queue(q) if q.edits == 1 => q);
    assert!(queue.previous.is_empty() && queue.current.is_none() && queue.next.is_empty());

    // Later reports still show the paused track. It stays hidden, and «play» brings nothing back.
    // The reports come before the pause expectation expires (`expectation_ttl`), when the
    // backend asks Spotify (here, the mock).
    let_timers_pass(timings().expectation_ttl / 8).await;
    drain(&mut backend);
    backend.log.clear();
    page.post(&here("a", "Under Pressure", false, 30_000));
    backend.send(Command::Resume);
    let_timers_pass(timings().expectation_ttl / 5).await;
    drain(&mut backend);
    shows_nothing(&backend);
    assert_eq!(*page.controls.lock().unwrap(), [PageControl::Pause]);
    let commands = player_commands(&server).await;
    assert!(
        commands.is_empty(),
        "only the pause, on the page: {commands:?}"
    );

    // A different track starts from the beginning.
    backend.send(Command::PlayTrack { track: innuendo() });
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.current.as_ref() == Some(&innuendo())))
        .await;

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_plays_after_the_end_of_the_queue() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let account = Account {
        progress_ms: 236_000, // 4 s left
        ..Account::default()
    };
    let (mut backend, page, _dir) = start_with_queue(&server, &account).await;
    empty_the_upcoming_tracks(&mut backend).await;

    // Spotify continues by itself with a track that is left in its list.
    page.post(&here("b", "Bicycle Race", true, 0));
    page.wait_for_control(PageControl::Pause).await;
    wait_for_the_end(&mut backend).await;
    let commands = player_commands(&server).await;
    assert!(
        !commands
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/queue"),
        "nothing is queued: {commands:?}"
    );

    // Later reports show Bicycle Race paused: it stays hidden. The reports come before the pause
    // expectation expires (`expectation_ttl`), when the backend asks Spotify (here, the mock).
    let_timers_pass(timings().expectation_ttl / 8).await;
    drain(&mut backend);
    backend.log.clear();
    page.post(&here("b", "Bicycle Race", false, 0));
    let_timers_pass(timings().expectation_ttl / 5).await;
    drain(&mut backend);
    shows_nothing(&backend);

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn next_on_the_last_track_ends_the_queue() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;
    empty_the_upcoming_tracks(&mut backend).await;

    backend.send(Command::Next);
    page.wait_for_control(PageControl::Pause).await;
    page.post(&here("a", "Under Pressure", false, 30_000));
    wait_for_the_end(&mut backend).await;
    assert!(
        !page.controls.lock().unwrap().contains(&PageControl::Next),
        "Spotify is not asked for another track"
    );
    assert!(player_commands(&server).await.is_empty());

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn previous_late_in_a_track_restarts_it_on_the_page() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;

    // At 0:30, Spotify's «previous» restarts the track. The page does it.
    backend.send(Command::Previous);
    page.wait_for_control(PageControl::Previous).await;
    let playback = wait_for_event!(backend, Event::Playback(p) if p.progress_ms == 0 => p);
    let current = playback.track.map(|track| track.name);
    assert_eq!(current.as_deref(), Some("Under Pressure"));
    assert!(player_commands(&server).await.is_empty());

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn previous_early_in_a_track_goes_back_to_the_track_before_it() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;
    backend.send(Command::Next);
    page.post(&here("b", "Bicycle Race", true, 1000));
    wait_for_event!(
        backend,
        Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Bicycle Race") => ()
    );

    // At 0:01, «previous» goes back: Under Pressure plays again, and Bicycle Race comes next.
    backend.send(Command::Previous);
    let queue = wait_for_event!(
        backend,
        Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Under Pressure") => q
    );
    assert_eq!(
        names(&queue.next),
        ["Bicycle Race", "Killer Queen", "Radio Ga Ga"]
    );
    assert!(queue.previous.is_empty());

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spotify_queue_padding_is_not_shown() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    // Only Bicycle Race remains: Spotify repeats it (and the current track).
    Mock::given(method("GET"))
        .and(path("/v1/me/player/queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "queue": [track("b", "Bicycle Race"), track("a", "Under Pressure"),
                      track("b", "Bicycle Race"), track("a", "Under Pressure")]
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    let (mut backend, _page, _dir) = start_here(&server, &Account::default()).await;
    let queue = wait_for_event!(backend, Event::Queue(q) if !q.next.is_empty() => q);
    assert_eq!(names(&queue.next), ["Bicycle Race"]);

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shuffle_is_turned_off_to_keep_the_order() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let account = Account {
        shuffle: true,
        ..Account::default()
    };
    let (backend, _page, _dir) = start_with_queue(&server, &account).await;

    backend.send(Command::PlayFromQueue {
        position: QueuePosition::Next(1),
        uri: "spotify:track:c".into(),
    });
    wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    let shuffle = wait_for_request(&server, "PUT", "/v1/me/player/shuffle").await;
    assert_eq!(shuffle.url.query(), Some("state=false"));
    let requests = server.received_requests().await.unwrap();
    let position = |p: &str| requests.iter().position(|r| r.url.path() == p).unwrap();
    assert!(position("/v1/me/player/shuffle") < position("/v1/me/player/play"));

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_this_apps_player_the_volume_goes_to_spotify_and_is_saved() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));
    // Paused on the PC: nothing plays on a different device.
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if p.track.is_some()))
        .await;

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
        let volumes: Vec<String> = player_commands(&server)
            .await
            .into_iter()
            .filter(|(_, path, _)| path == "/v1/me/player/volume")
            .map(|(_, _, query)| query)
            .collect();
        let saved = AppConfig::from_env(
            |key| (key == "MELODIA_CONFIG_DIR").then(|| dir.path().to_str().unwrap().into()),
            &[],
        )
        .volume;
        if volumes.last().map(String::as_str) == Some("volume_percent=30") && saved == Some(30) {
            assert!(volumes.len() <= 3, "{volumes:?}");
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{volumes:?} {saved:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn music_started_on_another_device_hides_the_queue_until_it_plays_here_again() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 1,
        to: 3,
        uri: "spotify:track:b".into(),
    }));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.edits == 1))
        .await;

    // A user starts a different track on the phone. The page is not the device now, and only
    // Spotify knows where the music went.
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(200).set_body_json(playing_on_phone()))
        .with_priority(1)
        .mount(&server)
        .await;
    page.post(r#"{"type":"inactive"}"#);
    let phone = wait_for_event!(backend, Event::PlayingElsewhere(Some(phone)) => phone);
    assert_eq!(phone.name, "Nuria's phone");
    // This app's queue is gone, and the player also.
    backend
        .wait_for(|e| {
            matches!(e, Event::Queue(q) if q.previous.is_empty() && q.current.is_none() && q.next.is_empty())
        })
        .await;
    backend
        .wait_for(|e| matches!(e, Event::Playback(p) if p.track.is_none() && p.device.is_none()))
        .await;

    // The app does not control the phone, and it does not ask Spotify again.
    let asked = state_requests(&server).await;
    let queue_reads = gets(&server, "/v1/me/player/queue").await;
    backend.send(Command::Resume);
    backend.send(Command::Next);
    page.post(
        r#"{"type":"state","paused":false,"position":2000,"track_uri":"spotify:track:z","here":false}"#,
    );
    let_timers_pass(after_follow_ups()).await;
    assert!(player_commands(&server).await.is_empty());
    assert!(page.controls.lock().unwrap().is_empty());
    assert_eq!(state_requests(&server).await, asked);
    assert_eq!(gets(&server, "/v1/me/player/queue").await, queue_reads);

    // Sent here from the phone: the player and Spotify's queue come back.
    Mock::given(method("GET"))
        .and(path("/v1/me/player/queue"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "queue": [track("y", "Spotify's Own")] })),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    page.post(&here("z", "Something Else", true, 3000));
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(None)))
        .await;
    let queue = wait_for_event!(
        backend,
        Event::Queue(q) if names(&q.next) == ["Spotify's Own"] => q
    );
    assert_eq!(queue.current.unwrap().name, "Something Else");

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playing_a_song_while_the_music_is_elsewhere_brings_it_here() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(200).set_body_json(playing_on_phone()))
        .with_priority(1)
        .mount(&server)
        .await;
    let page = ScriptedPage::default();
    let (mut backend, _dir) = start_with_host(&server, page.host(), None);
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(Some(_))))
        .await;
    backend
        .web_status(|s| matches!(s, WebPlayerStatus::Ready { .. }))
        .await;

    backend.send(Command::PlayTrack { track: innuendo() });
    backend
        .wait_for(|e| matches!(e, Event::PlayingElsewhere(None)))
        .await;
    let play = wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    assert_eq!(play.url.query(), Some("device_id=web-device"));
    // The page tells that the music plays here: the backend does not ask Spotify.
    let asked = state_requests(&server).await;
    page.post(&here("e", "Innuendo", true, 0));
    backend
        .wait_for(|e| {
            matches!(e, Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Innuendo"))
        })
        .await;
    let_timers_pass(timings().here_check_after * 5 / 4).await;
    assert_eq!(state_requests(&server).await, asked);
    drain(&mut backend);
    assert!(
        !backend
            .log
            .iter()
            .flatten()
            .any(|e| matches!(e, Event::PlayingElsewhere(Some(_)))),
        "the music stays here"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_queue_moves_on_in_melodias_order() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;

    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 2,
        uri: "spotify:track:d".into(),
    }));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.edits == 1))
        .await;

    // "Under Pressure" ends and Spotify continues with its next track, which is also Melodia's
    // next track. Melodia follows with its own order.
    let reads = gets(&server, "/v1/me/player/queue").await;
    page.post(&here("b", "Bicycle Race", true, 0));
    let queue = wait_for_event!(
        backend,
        Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Bicycle Race") => q
    );
    assert_eq!(names(&queue.next), ["Radio Ga Ga", "Killer Queen"]);
    assert_eq!(names(&queue.previous).last(), Some(&"Under Pressure"));
    assert_eq!(
        gets(&server, "/v1/me/player/queue").await,
        reads,
        "Spotify's queue is not asked"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_played_out_of_order_leaves_the_rest_in_place() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, page, _dir) = start_with_queue(&server, &Account::default()).await;

    // The app's order: Radio Ga Ga, Bicycle Race, Killer Queen. "Next" two times on the phone, as
    // a remote control, makes Spotify play its third track, Killer Queen.
    backend.send(Command::EditQueue(QueueEdit::Move {
        from: 3,
        to: 1,
        uri: "spotify:track:d".into(),
    }));
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.edits == 1))
        .await;
    page.post(&here("c", "Killer Queen", true, 0));
    let queue = wait_for_event!(
        backend,
        Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Killer Queen") => q
    );
    assert_eq!(names(&queue.next), ["Radio Ga Ga", "Bicycle Race"]);

    backend.stop().await;
}
