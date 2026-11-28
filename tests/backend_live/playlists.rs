//! The playlists: the list, folders, edits and the tracks that a playlist has.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlists_are_queued_whole_and_receive_tracks() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    mount_get(
        &server,
        "/v1/me/playlists",
        json!({
            "total": 2,
            "items": [
                {
                    "id": "mine", "name": "Favorites", "collaborative": false,
                    "owner": { "id": "nuria", "display_name": "Nuria" },
                    "images": [], "items": { "total": 2 }
                },
                {
                    "id": "theirs", "name": "Hits", "collaborative": false,
                    "owner": { "id": "spotify", "display_name": "Spotify" },
                    "images": [], "items": { "total": 50 }
                }
            ]
        }),
    )
    .await;
    mount_get(
        &server,
        "/v1/playlists/mine/items",
        json!({
            "total": 2,
            "items": [{ "item": track("e", "Innuendo") }, { "item": track("f", "Mustapha") }]
        }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/v1/playlists/mine/items"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "snapshot_id": "s" })))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, PLAYLIST_SCOPES);
    let mut backend = Backend::start(config(&server, dir.path()));
    let playlists = wait_for_event!(
        backend,
        Event::Playlists(PlaylistsStatus::Loaded(playlists)) => playlists
    );
    assert_eq!(playlists.len(), 2);
    assert!(playlists[0].editable && playlists[0].total == 2);
    assert!(!playlists[1].editable);
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if q.next.len() == 3))
        .await;

    // Its tracks go in the queue, after the first upcoming track, and the music does not stop.
    backend.send(Command::QueuePlaylist {
        playlist: playlists[0].clone(),
        index: 1,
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

    // A track added to it.
    backend.send(Command::EditPlaylist {
        playlist: playlists[0].clone(),
        edit: PlaylistEdit::Insert {
            index: None,
            track: innuendo(),
        },
    });
    let request = wait_for_request(&server, "POST", "/v1/playlists/mine/items").await;
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(body, json!({ "uris": ["spotify:track:e"] }));

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_user_is_read_once_per_session_however_often_the_playlists_are() {
    let server = MockServer::start().await;
    mount_three_playlists(&server).await;
    mount_my_playlist(&server, 200).await;
    let (mut backend, _dir) = start_with_playlist(&server).await;
    loaded_playlists(&mut backend).await;
    let profile = wait_for_event!(backend, Event::Profile(profile) => profile);
    assert_eq!(profile.id, "nuria");

    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Insert {
            index: None,
            track: innuendo(),
        },
    });
    loaded_playlists(&mut backend).await;
    backend.send(Command::RefreshPlaylists);
    loaded_playlists(&mut backend).await;

    let gets = |requests: &[wiremock::Request], url_path: &str| {
        requests
            .iter()
            .filter(|r| r.method.as_str() == "GET" && r.url.path() == url_path)
            .count()
    };
    let requests = server.received_requests().await.unwrap();
    assert_eq!(gets(&requests, "/v1/me/playlists"), 3);
    assert_eq!(gets(&requests, "/v1/me"), 1);
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_playlist_is_listed_even_before_spotify_lists_it() {
    let server = MockServer::start().await;
    mount_three_playlists(&server).await;
    mount_my_playlist(&server, 200).await;
    Mock::given(method("POST"))
        .and(path("/v1/me/playlists"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "trip", "name": "Road Trip", "collaborative": false,
            "owner": { "id": "nuria", "display_name": "Nuria" },
            "images": [], "items": { "total": 0 }
        })))
        .mount(&server)
        .await;
    let (mut backend, _dir) = start_with_playlist(&server).await;
    loaded_playlists(&mut backend).await;

    backend.send(Command::CreatePlaylist {
        name: "Road Trip".into(),
        folder: None,
    });
    let (name, id) = wait_for_event!(backend, Event::PlaylistCreated { name, id } => (name, id));
    assert_eq!((name.as_str(), id.as_deref()), ("Road Trip", Some("trip")));
    // Spotify does not list it yet, but the backend puts it first, one time.
    assert_eq!(
        loaded_playlists(&mut backend).await,
        ["trip", "mine", "run", "calm"]
    );
    backend.send(Command::RefreshPlaylists);
    assert_eq!(
        loaded_playlists(&mut backend).await,
        ["mine", "run", "calm"]
    );
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ui_is_told_when_a_playlist_could_not_be_created() {
    let server = MockServer::start().await;
    mount_three_playlists(&server).await;
    mount_my_playlist(&server, 200).await;
    Mock::given(method("POST"))
        .and(path("/v1/me/playlists"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": { "status": 400, "message": "Bad request" }
        })))
        .mount(&server)
        .await;
    let (mut backend, _dir) = start_with_playlist(&server).await;
    loaded_playlists(&mut backend).await;

    backend.send(Command::CreatePlaylist {
        name: "Road Trip".into(),
        folder: None,
    });
    let (name, id) = wait_for_event!(backend, Event::PlaylistCreated { name, id } => (name, id));
    assert_eq!((name.as_str(), id), ("Road Trip", None));
    assert!(
        backend.log.iter().flatten().any(
            |e| matches!(e, Event::Toast(t) if t.message.contains("Could not create “Road Trip”"))
        ),
        "a toast says why"
    );
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_renamed_playlist_keeps_its_new_name_while_spotify_lists_the_old_one() {
    let server = MockServer::start().await;
    mount_three_playlists(&server).await;
    mount_my_playlist(&server, 200).await;
    Mock::given(method("PUT"))
        .and(path("/v1/playlists/mine"))
        .and(body_json(json!({ "name": "Road Trip" })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let (mut backend, _dir) = start_with_playlist(&server).await;
    assert_eq!(loaded_name_of_mine(&mut backend).await, "Favorites");

    backend.send(Command::RenamePlaylist {
        playlist: my_playlist(),
        name: "Road Trip".into(),
    });
    // The backend keeps the new name when Spotify's answer arrives. A list from before the answer
    // has the old name. Thus the test reads the list until the new name shows.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        backend.send(Command::RefreshPlaylists);
        if loaded_name_of_mine(&mut backend).await == "Road Trip" {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the new name never shows"
        );
    }
    // Later lists show Spotify's name.
    backend.send(Command::RefreshPlaylists);
    assert_eq!(loaded_name_of_mine(&mut backend).await, "Favorites");
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_that_spotify_refuses_says_why_and_lists_the_playlists_again() {
    let server = MockServer::start().await;
    mount_three_playlists(&server).await;
    mount_my_playlist(&server, 200).await;
    Mock::given(method("PUT"))
        .and(path("/v1/playlists/mine"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "error": { "status": 403, "message": "You cannot change this playlist" }
        })))
        .mount(&server)
        .await;
    let (mut backend, _dir) = start_with_playlist(&server).await;
    loaded_name_of_mine(&mut backend).await;

    backend.send(Command::RenamePlaylist {
        playlist: my_playlist(),
        name: "Road Trip".into(),
    });
    let message = wait_for_event!(backend, Event::Toast(Toast { message, .. }) => message);
    assert_eq!(message, "Only the creator of “Favorites” can rename it.");
    // The UI already shows the new name: the list with Spotify's name replaces it.
    assert_eq!(loaded_name_of_mine(&mut backend).await, "Favorites");
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_folders_and_order_of_the_playlists_are_kept_by_the_app() {
    let server = MockServer::start().await;
    mount_three_playlists(&server).await;
    mount_my_playlist(&server, 200).await;
    let (mut backend, dir) = start_with_playlist(&server).await;
    assert_eq!(
        loaded_playlists(&mut backend).await,
        ["mine", "run", "calm"]
    );

    // "Running" goes into a new folder, and "Calm" to the top.
    backend.send(Command::EditLibrary(LibraryEdit::CreateFolder {
        id: "folder-1".into(),
        name: "Entreno".into(),
        parent: None,
    }));
    backend.send(Command::EditLibrary(LibraryEdit::Move {
        item: LibraryKey::Playlist("run".into()),
        to: Some("folder-1".into()),
        index: None,
    }));
    backend.send(Command::EditLibrary(LibraryEdit::Move {
        item: LibraryKey::Playlist("calm".into()),
        to: None,
        index: Some(0),
    }));
    let order = ["calm", "run", "mine"].map(String::from).to_vec();
    let library = json!([
        {"playlist": "calm"},
        {"folder": {"id": "folder-1", "name": "Entreno", "items": [{"playlist": "run"}]}},
        {"playlist": "mine"}
    ]);
    // The backend reads the playlists again after an edit: they are in the new order.
    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Insert {
            index: None,
            track: innuendo(),
        },
    });
    // Each list comes after the library, which tells that it follows the edits.
    let Event::Library {
        library: sent,
        edits,
    } = backend
        .wait_for(|e| matches!(e, Event::Library { edits: 3, .. }))
        .await
    else {
        unreachable!()
    };
    assert_eq!(edits, 3);
    assert_eq!(serde_json::to_value(sent.items()).unwrap(), library);
    assert_eq!(loaded_playlists(&mut backend).await, order);
    backend.send(Command::RefreshPlaylists);
    assert_eq!(loaded_playlists(&mut backend).await, order);
    backend.stop().await;

    // The backend saves it for the account, so it is there the next time the app opens.
    let saved = || {
        let settings = std::fs::read(dir.path().join("settings.json")).unwrap_or_default();
        serde_json::from_slice::<Value>(&settings).unwrap_or_default()["playlist_library"]["nuria"]
            .clone()
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while saved() != library {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the order was not saved"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut backend = Backend::start(config(&server, dir.path()));
    assert_eq!(loaded_playlists(&mut backend).await, order);
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlists_and_liked_songs_need_the_new_permissions() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    // The saved session has no scopes.
    let (mut backend, _page, _dir) = start_with_queue(&server, &Account::default()).await;
    backend
        .wait_for(|e| matches!(e, Event::Playlists(PlaylistsStatus::NeedsReauth)))
        .await;
    backend.send(Command::CheckLiked {
        uris: vec!["spotify:track:a".into()],
    });
    backend
        .wait_for(|e| matches!(e, Event::LikedNeedsReauth))
        .await;
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_playlist_tells_its_current_track_count() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    mount_queue_account(&server).await;
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, PLAYLIST_SCOPES);
    let mut backend = Backend::start(config(&server, dir.path()));
    // The library listed it with fewer tracks: a different app added some.
    let mut outdated = my_playlist();
    outdated.total = 2;
    backend.send(Command::LoadPlaylistTracks { playlist: outdated });
    let total = wait_for_event!(backend, Event::PlaylistTracks { total, .. } => total);
    assert_eq!(total, 4, "every entry, also the one that can't be shown");
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_playlist_is_read_to_tell_whether_it_has_a_track() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    mount_queue_account(&server).await;
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, PLAYLIST_SCOPES);
    let mut backend = Backend::start(config(&server, dir.path()));
    let killer_queen = melodia::model::Track {
        uri: "spotify:track:c".into(),
        name: "Killer Queen".into(),
        ..innuendo()
    };
    for (track, expected) in [(killer_queen, true), (innuendo(), false)] {
        backend.send(Command::FindInPlaylist {
            playlist: my_playlist(),
            index: Some(1),
            track: track.clone(),
        });
        let Event::FoundInPlaylist {
            playlist,
            index,
            found,
            ..
        } = backend
            .wait_for(|e| matches!(e, Event::FoundInPlaylist { track: t, .. } if *t == track))
            .await
        else {
            unreachable!()
        };
        assert_eq!((playlist, index, found), (my_playlist(), Some(1), expected));
    }
    // One read: the second answer comes from the data of the first read.
    let reads = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() == "GET" && r.url.path() == "/v1/playlists/mine/items")
        .count();
    assert_eq!(reads, 1);
    // The backend added nothing.
    assert!(playlist_changes(&server, "POST").await.is_empty());
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_album_dropped_on_a_playlist_tells_which_songs_it_has_and_is_added_at_once() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    mount_queue_account(&server).await;
    mount_get(
        &server,
        "/v1/albums/sheer",
        json!({
            "id": "sheer", "name": "Sheer Heart Attack", "release_date": "1974-11-08",
            "tracks": { "items": [track("c", "Killer Queen"), track("h", "Now I'm Here")], "total": 2 }
        }),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    save_session_with_scope(dir.path(), 3600, PLAYLIST_SCOPES);
    let mut backend = Backend::start(config(&server, dir.path()));

    backend.send(Command::FindAlbumInPlaylist {
        playlist: my_playlist(),
        id: "sheer".into(),
        name: "Sheer Heart Attack".into(),
    });
    let (playlist, name, tracks, found) = wait_for_event!(
        backend,
        Event::FoundAlbumInPlaylist { playlist, name, tracks, found, } => (playlist, name, tracks, found)
    );
    assert_eq!(playlist, my_playlist());
    assert_eq!(name, "Sheer Heart Attack");
    assert_eq!(names(&tracks), ["Killer Queen", "Now I'm Here"]);
    assert_eq!(found, ["spotify:track:c"]);
    assert!(
        playlist_changes(&server, "POST").await.is_empty(),
        "nothing added yet"
    );

    // All of them, in one request.
    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Append { tracks },
    });
    let request = wait_for_request(&server, "POST", "/v1/playlists/mine/items").await;
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        body,
        json!({ "uris": ["spotify:track:c", "spotify:track:h"] })
    );
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlist_tracks_are_reordered_and_removed_by_position() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    let (mut backend, _dir) = start_with_playlist(&server).await;

    // The second Bicycle Race goes first: positions count the hidden entry.
    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Move {
            from: 2,
            to: 0,
            uri: "spotify:track:b".into(),
        },
    });
    let request = wait_for_request(&server, "PUT", "/v1/playlists/mine/items").await;
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        body,
        json!({ "range_start": 3, "insert_before": 0, "range_length": 1, "snapshot_id": "v1" })
    );

    // To remove the first copy, the backend removes all copies (the only method that Spotify
    // allows). Then it puts the other copy back at its position.
    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Remove {
            index: 0,
            uri: "spotify:track:b".into(),
        },
    });
    let request = wait_for_request(&server, "POST", "/v1/playlists/mine/items").await;
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(body, json!({ "uris": ["spotify:track:b"], "position": 0 }));
    assert_eq!(
        playlist_changes(&server, "DELETE").await,
        [json!({ "items": [{ "uri": "spotify:track:b" }] })]
    );

    // The lists read now include the two edits.
    backend.send(Command::LoadPlaylistTracks {
        playlist: my_playlist(),
    });
    backend
        .wait_for(|e| matches!(e, Event::PlaylistTracks { edits: 2, .. }))
        .await;
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_playlist_opened_again_is_read_again_only_after_an_edit() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    let (mut backend, _dir) = start_with_playlist(&server).await;

    backend.send(Command::LoadPlaylistTracks {
        playlist: my_playlist(),
    });
    let (tracks, edits) = wait_for_event!(
        backend,
        Event::PlaylistTracks { tracks, edits, .. } => (tracks, edits)
    );
    assert_eq!(names(&tracks).len(), 3);
    assert_eq!(edits, 0);
    assert_eq!(gets(&server, "/v1/playlists/mine/items").await, 1);

    // Listed with a different count: a different app changed it, so the backend reads it again.
    let mut changed = my_playlist();
    changed.total = 5;
    backend.send(Command::LoadPlaylistTracks { playlist: changed });
    backend
        .wait_for(|e| matches!(e, Event::PlaylistTracks { .. }))
        .await;
    assert_eq!(gets(&server, "/v1/playlists/mine/items").await, 2);

    // Listed with the version of the read ("v1"): the backend uses the read again.
    let version = |snapshot: &str| Playlist {
        snapshot: Some(snapshot.into()),
        ..my_playlist()
    };
    backend.send(Command::LoadPlaylistTracks {
        playlist: version("v1"),
    });
    backend
        .wait_for(|e| matches!(e, Event::PlaylistTracks { .. }))
        .await;
    assert_eq!(gets(&server, "/v1/playlists/mine/items").await, 2);
    // Listed with a different version (new order from a different app, same count): the backend
    // reads it again.
    backend.send(Command::LoadPlaylistTracks {
        playlist: version("v9"),
    });
    backend
        .wait_for(|e| matches!(e, Event::PlaylistTracks { .. }))
        .await;
    assert_eq!(gets(&server, "/v1/playlists/mine/items").await, 3);

    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Move {
            from: 1,
            to: 0,
            uri: "spotify:track:c".into(),
        },
    });
    backend.send(Command::LoadPlaylistTracks {
        playlist: my_playlist(),
    });
    backend
        .wait_for(|e| matches!(e, Event::PlaylistTracks { edits: 1, .. }))
        .await;
    assert_eq!(gets(&server, "/v1/playlists/mine/items").await, 4);
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rejected_playlist_edit_is_undone() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 500).await;
    let (mut backend, _dir) = start_with_playlist(&server).await;

    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Move {
            from: 0,
            to: 1,
            uri: "spotify:track:b".into(),
        },
    });
    backend
        .wait_for(|e| matches!(e, Event::Toast(Toast { .. })))
        .await;
    // The backend reads Spotify's tracks again, so the UI shows them as they are.
    let (tracks, edits) = wait_for_event!(
        backend,
        Event::PlaylistTracks { tracks, edits, .. } => (tracks, edits)
    );
    assert_eq!(edits, 1);
    assert_eq!(
        names(&tracks),
        ["Bicycle Race", "Killer Queen", "Bicycle Race"]
    );
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_dropped_between_two_goes_at_its_position() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    let (backend, _dir) = start_with_playlist(&server).await;

    // Before Killer Queen, the second track shown: the position counts the hidden entry before
    // it.
    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Insert {
            index: Some(1),
            track: innuendo(),
        },
    });
    let request = wait_for_request(&server, "POST", "/v1/playlists/mine/items").await;
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(body, json!({ "uris": ["spotify:track:e"], "position": 2 }));
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_is_not_undone_by_an_old_count() {
    let server = MockServer::start().await;
    mount_my_playlist(&server, 200).await;
    // Spotify still shows the old count immediately after the removal.
    Mock::given(method("GET"))
        .and(path("/v1/me/playlists"))
        .respond_with(LaggingCount {
            reads: Default::default(),
            stale: 2,
        })
        .mount(&server)
        .await;
    let (mut backend, _dir) = start_with_playlist(&server).await;
    assert_eq!(favoritas_total(&mut backend).await, 4);

    backend.send(Command::EditPlaylist {
        playlist: my_playlist(),
        edit: PlaylistEdit::Remove {
            index: 1,
            uri: "spotify:track:c".into(),
        },
    });
    // The list sent after the removal already includes it in the count.
    assert_eq!(favoritas_total(&mut backend).await, 3);
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_added_after_the_last_one_is_queued_while_spotify_has_more() {
    let server = MockServer::start().await;
    mount_queue_account(&server).await;
    let account = Account {
        progress_ms: 236_000, // 4 s left
        ..Account::default()
    };
    let (mut backend, page, _dir) = start_with_queue(&server, &account).await;
    empty_the_upcoming_tracks(&mut backend).await;

    backend.send(Command::AddToQueue { track: innuendo() });
    let queued = wait_for_request(&server, "POST", "/v1/me/player/queue").await;
    assert_eq!(queued.url.query(), Some("uri=spotify%3Atrack%3Ae"));

    page.post(&here("e", "Innuendo", true, 1000));
    backend
        .wait_for(|e| {
            matches!(e, Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Innuendo")
                && q.next.is_empty())
        })
        .await;
    let_timers_pass(after_follow_ups()).await;
    assert!(
        !page.controls.lock().unwrap().contains(&PageControl::Pause),
        "Innuendo is not paused"
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_added_at_the_end_of_spotifys_list_starts_when_spotify_stops() {
    let server = MockServer::start().await;
    // Spotify's list ends with "Under Pressure": nothing comes after it.
    Mock::given(method("GET"))
        .and(path("/v1/me/player/queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "queue": [] })))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_queue_account(&server).await;
    let account = Account {
        progress_ms: 236_000, // 4 s left
        ..Account::default()
    };
    let (mut backend, page, _dir) = start_here(&server, &account).await;
    wait_for_request(&server, "GET", "/v1/me/player/queue").await;

    backend.send(Command::AddToQueue { track: innuendo() });
    backend
        .wait_for(|e| matches!(e, Event::Queue(q) if names(&q.next) == ["Innuendo"]))
        .await;

    // At the end of its list, Spotify stops on the same track.
    page.post(&here("a", "Under Pressure", false, 0));
    let play = wait_for_request(&server, "PUT", "/v1/me/player/play").await;
    let body: Value = serde_json::from_slice(&play.body).unwrap();
    assert_eq!(body["uris"], json!(["spotify:track:e"]));
    backend
        .wait_for(|e| {
            matches!(e, Event::Queue(q) if q.current.as_ref().is_some_and(|t| t.name == "Innuendo")
                && names(&q.previous).last() == Some(&"Under Pressure"))
        })
        .await;
    let commands = player_commands(&server).await;
    assert!(
        !commands
            .iter()
            .any(|(_, path, _)| path == "/v1/me/player/queue" || path == "/v1/me/player/pause"),
        "Spotify would not play a queued track after its list: {commands:?}"
    );
    assert!(page.controls.lock().unwrap().is_empty());

    backend.stop().await;
}
