//! «Liked Songs» and the covers.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn liked_songs_are_checked_and_changed() {
    let server = MockServer::start().await;
    let (mut backend, _dir) = start_with_library(&server, 200).await;

    backend.send(Command::CheckLiked {
        uris: vec!["spotify:track:a".into(), "spotify:track:e".into()],
    });
    let states = wait_for_event!(backend, Event::LikedStates(states) => states);
    assert_eq!(
        states,
        vec![
            ("spotify:track:a".to_owned(), true),
            ("spotify:track:e".to_owned(), false)
        ]
    );

    backend.send(Command::SetLiked {
        track: innuendo(),
        liked: true,
    });
    backend.send(Command::SetLiked {
        track: innuendo(),
        liked: false,
    });
    wait_for_request(&server, "DELETE", "/v1/me/library").await;
    assert_eq!(library_changes(&server, "PUT").await, ["spotify:track:e"]);
    assert_eq!(
        library_changes(&server, "DELETE").await,
        ["spotify:track:e"]
    );
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_like_that_spotify_rejects_is_undone() {
    let server = MockServer::start().await;
    let (mut backend, _dir) = start_with_library(&server, 500).await;

    backend.send(Command::SetLiked {
        track: innuendo(),
        liked: true,
    });
    let (uri, liked) = wait_for_event!(backend, Event::LikedChanged { uri, liked } => (uri, liked));
    assert_eq!((uri.as_str(), liked), ("spotify:track:e", false));
    let message = wait_for_event!(backend, Event::Toast(Toast { message, .. }) => message);
    assert!(
        message.starts_with("Could not save “Innuendo” to Liked Songs."),
        "{message}"
    );
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn covers_are_downloaded_and_decoded_at_the_size_asked_for() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(640, 640, image::Rgba([200, 30, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    Mock::given(method("GET"))
        .and(path("/covers/opera"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(png))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));

    let url = format!("{}/covers/opera", server.uri());
    backend.send(Command::LoadImage {
        url: url.clone(),
        max_px: 64,
    });
    let Event::ImageLoaded { image, .. } = backend
        .wait_for(|e| matches!(e, Event::ImageLoaded { url: u, .. } if *u == url))
        .await
    else {
        unreachable!()
    };
    assert_eq!((image.width, image.height), (64, 64));
    assert!(image.accent.is_some());

    // A missing cover fails: the UI can ask for it again later.
    let missing = format!("{}/covers/missing", server.uri());
    backend.send(Command::LoadImage {
        url: missing.clone(),
        max_px: 64,
    });
    backend
        .wait_for(|e| matches!(e, Event::ImageFailed { url, max_px: 64 } if *url == missing))
        .await;
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_most_six_covers_download_at_the_same_time() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("^/covers/"))
        .respond_with(ResponseTemplate::new(404).set_delay(Duration::from_secs(1)))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));

    for cover in 0..8 {
        backend.send(Command::LoadImage {
            url: format!("{}/covers/{cover}", server.uri()),
            max_px: 64,
        });
    }
    let covers = || async { gets_with_prefix(&server, "/covers/").await };
    let wait_for_covers = |count: usize| async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while covers().await < count {
            assert!(tokio::time::Instant::now() < deadline, "no {count} covers");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    wait_for_covers(1).await;
    // The window starts at the first request, because the first download ends 1 s after it. On a
    // slow machine, the six requests can arrive over hundreds of milliseconds.
    let window_end = tokio::time::Instant::now() + Duration::from_millis(300);
    wait_for_covers(6).await;
    // The other two wait until a download ends.
    tokio::time::sleep_until(window_end).await;
    assert_eq!(covers().await, 6);
    for _ in 0..8 {
        wait_for_event!(backend, Event::ImageFailed { .. } => ());
    }
    assert_eq!(covers().await, 8);
    backend.stop().await;
}
