//! Albums, artists, searches and the cache of their answers.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_album_is_loaded_to_show_it() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    mount_get(
        &server,
        "/v1/albums/opera",
        json!({
            "id": "opera",
            "name": "A Night at the Opera",
            "release_date": "1975-11-21",
            "images": [],
            "tracks": { "items": [track("b", "Bohemian Rhapsody")], "total": 1 }
        }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/v1/albums/gone"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(
                json!({ "error": { "status": 404, "message": "Resource not found" } }),
            ),
        )
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedIn { .. })))
        .await;

    backend.send(Command::LoadAlbum { id: "opera".into() });
    let album = wait_for_event!(backend, Event::Album(album) => album);
    assert_eq!(album.name, "A Night at the Opera");
    assert_eq!(album.year, Some(1975));
    assert_eq!(names(&album.tracks), ["Bohemian Rhapsody"]);
    assert_eq!(album.tracks[0].album, "A Night at the Opera");

    // The album's panel shows a failure, and the user stays logged in.
    backend.send(Command::LoadAlbum { id: "gone".into() });
    backend
        .wait_for(|e| matches!(e, Event::AlbumFailed { id, .. } if id == "gone"))
        .await;
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn searches_albums_and_artists_read_lately_are_not_asked_for_again() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    mount_get(
        &server,
        "/v1/search",
        json!({ "tracks": { "items": [track("s", "Somebody to Love")], "total": 1 } }),
    )
    .await;
    mount_get(
        &server,
        "/v1/albums/opera",
        json!({
            "id": "opera", "name": "A Night at the Opera", "release_date": "1975-11-21",
            "tracks": { "items": [track("b", "Bohemian Rhapsody")], "total": 1 }
        }),
    )
    .await;
    mount_get(
        &server,
        "/v1/artists/queen",
        json!({ "id": "queen", "name": "Queen" }),
    )
    .await;
    mount_get(
        &server,
        "/v1/artists/queen/albums",
        json!({ "total": 0, "items": [] }),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);
    let mut backend = Backend::start(config(&server, dir.path()));
    backend
        .wait_for(|e| matches!(e, Event::Auth(AuthStatus::LoggedIn { .. })))
        .await;

    for query in ["queen", "Queen "] {
        backend.send(Command::Search {
            query: query.into(),
            offset: 0,
        });
        // The answer has the text as the user typed it.
        backend
            .wait_for(|e| matches!(e, Event::SearchResults(page) if page.query == query && page.tracks.len() == 1))
            .await;
    }
    for _ in 0..2 {
        backend.send(Command::LoadAlbum { id: "opera".into() });
        backend
            .wait_for(|e| matches!(e, Event::Album(album) if album.tracks.len() == 1))
            .await;
        backend.send(Command::LoadArtist { id: "queen".into() });
        backend
            .wait_for(|e| matches!(e, Event::Artist(artist) if artist.name == "Queen"))
            .await;
    }
    assert_eq!(gets(&server, "/v1/search").await, 1);
    assert_eq!(gets(&server, "/v1/albums/opera").await, 1);
    assert_eq!(gets(&server, "/v1/artists/queen").await, 1);
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answers_read_before_closing_are_reused_after_opening_again() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    mount_get(
        &server,
        "/v1/search",
        json!({ "tracks": { "items": [track("s", "Somebody to Love")], "total": 1 } }),
    )
    .await;
    mount_get(
        &server,
        "/v1/albums/opera",
        json!({
            "id": "opera", "name": "A Night at the Opera", "release_date": "1975-11-21",
            "tracks": { "items": [track("b", "Bohemian Rhapsody")], "total": 1 }
        }),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    save_session(dir.path(), 3600);

    let open = |server: &MockServer| Backend::start(config(server, dir.path()));
    let read_both = async |backend: &mut Backend| {
        backend.send(Command::Search {
            query: "queen".into(),
            offset: 0,
        });
        backend
            .wait_for(|e| matches!(e, Event::SearchResults(page) if page.tracks.len() == 1))
            .await;
        backend.send(Command::LoadAlbum { id: "opera".into() });
        backend
            .wait_for(|e| matches!(e, Event::Album(album) if album.tracks.len() == 1))
            .await;
    };
    let mut backend = open(&server);
    backend.wait_for(|e| matches!(e, Event::Profile(_))).await;
    read_both(&mut backend).await;
    backend.stop().await;
    assert!(dir.path().join("cache.json").exists());

    let mut backend = open(&server);
    // The backend uses the saved answers when it knows the account.
    backend.wait_for(|e| matches!(e, Event::Profile(_))).await;
    read_both(&mut backend).await;
    assert_eq!(gets(&server, "/v1/search").await, 1);
    assert_eq!(gets(&server, "/v1/albums/opera").await, 1);
    backend.stop().await;

    // A different account does not use them.
    server.reset().await;
    mount_playing_account(&server).await;
    Mock::given(method("GET"))
        .and(path("/v1/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "pablo" })))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_get(
        &server,
        "/v1/search",
        json!({ "tracks": { "items": [track("s", "Somebody to Love")], "total": 1 } }),
    )
    .await;
    let mut backend = open(&server);
    backend.wait_for(|e| matches!(e, Event::Profile(_))).await;
    backend.send(Command::Search {
        query: "queen".into(),
        offset: 0,
    });
    backend
        .wait_for(|e| matches!(e, Event::SearchResults(page) if page.tracks.len() == 1))
        .await;
    assert_eq!(gets(&server, "/v1/search").await, 1);
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_artist_arrives_with_their_releases_which_can_be_queued_whole() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, _page, _dir) = start_with_queue(&server, &Account::default()).await;
    mount_get(
        &server,
        "/v1/artists/queen",
        json!({ "id": "queen", "name": "Queen" }),
    )
    .await;
    let release = |id: &str, kind: &str, date: &str| json!({ "id": id, "name": id, "album_type": kind, "release_date": date, "total_tracks": 2 });
    mount_get(
        &server,
        "/v1/artists/queen/albums",
        json!({
            "total": 3,
            "items": [
                release("innuendo", "album", "1991-02-04"),
                release("works", "album", "1984"),
                release("headlong", "single", "1991-05-13")
            ]
        }),
    )
    .await;
    mount_get(
        &server,
        "/v1/albums/innuendo",
        json!({
            "id": "innuendo", "name": "Innuendo", "release_date": "1991-02-04",
            "tracks": { "items": [track("e", "Innuendo"), track("f", "Mustapha")], "total": 2 }
        }),
    )
    .await;

    backend.send(Command::LoadArtist { id: "queen".into() });
    let artist = wait_for_event!(backend, Event::Artist(artist) => artist);
    assert_eq!(artist.name, "Queen");
    let ids: Vec<_> = artist.releases.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["headlong", "innuendo", "works"]);
    // The backend reads their songs only when necessary.
    let requests = server.received_requests().await.unwrap();
    assert!(
        !requests
            .iter()
            .any(|r| r.url.path().starts_with("/v1/albums/"))
    );

    // Dropped on the queue, after the first upcoming track: all its songs go there, and the music
    // does not stop.
    backend.send(Command::QueueAlbum {
        id: "innuendo".into(),
        name: "Innuendo".into(),
        at: QueueAt::Next(1),
    });
    let queue = wait_for_event!(backend, Event::Queue(q) if q.next.len() == 5 => q);
    assert_eq!(
        names(&queue.next),
        [
            "Bicycle Race",
            "Innuendo",
            "Mustapha",
            "Killer Queen",
            "Radio Ga Ga"
        ]
    );
    assert!(player_commands(&server).await.is_empty());
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_album_can_be_played_now_or_queued_at_the_end_from_its_menu() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let (mut backend, _page, _dir) = start_with_queue(&server, &Account::default()).await;
    mount_get(
        &server,
        "/v1/albums/innuendo",
        json!({
            "id": "innuendo", "name": "Innuendo", "release_date": "1991-02-04",
            "tracks": { "items": [track("e", "Innuendo"), track("f", "Mustapha")], "total": 2 }
        }),
    )
    .await;
    let album = |at| Command::QueueAlbum {
        id: "innuendo".into(),
        name: "Innuendo".into(),
        at,
    };

    // «Play last»: after the upcoming tracks.
    backend.send(album(QueueAt::End));
    let queue = wait_for_event!(backend, Event::Queue(q) if q.next.len() == 5 => q);
    assert_eq!(
        names(&queue.next),
        [
            "Bicycle Race",
            "Killer Queen",
            "Radio Ga Ga",
            "Innuendo",
            "Mustapha"
        ]
    );

    // «Play»: its first song plays now, and the other songs go first, before the tracks that were
    // there.
    backend.send(album(QueueAt::Now));
    let queue = wait_for_event!(
        backend,
        Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Innuendo") => q
    );
    assert_eq!(
        names(&queue.next),
        [
            "Mustapha",
            "Bicycle Race",
            "Killer Queen",
            "Radio Ga Ga",
            "Innuendo",
            "Mustapha"
        ]
    );
    assert_eq!(names(&queue.previous).last(), Some(&"Under Pressure"));
    backend.stop().await;
}
