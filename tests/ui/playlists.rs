//! The playlists in the sidebar and the open playlist.

use crate::prelude::*;

#[test]
fn the_playlists_are_listed() {
    let fixture = with_playlists(Fixture::logged_in());
    assert!(fixture.has("Playlists"));
    assert!(fixture.has(&playlist_row(&favorites())));
    assert!(fixture.has("Hits — By Spotify"));
}

#[test]
fn a_track_the_playlist_already_has_is_added_again_only_if_confirmed() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    fixture.answer_find(true);
    assert!(fixture.has(ALREADY_THERE));
    assert!(fixture.has("“Somebody to Love” is already in “Favorites”. Add it again?"));
    assert_eq!(fixture.commands(), vec![], "nothing is added yet");

    fixture.click("Add again");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: somebody(),
            },
        }]
    );
    fixture.run_seconds(2.5);
    assert!(!fixture.has(ALREADY_THERE));
    assert!(fixture.has(&playlist_row(&favorites_with(13))));
}

#[test]
fn adding_a_track_the_playlist_already_has_can_be_cancelled() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    fixture.answer_find(true);
    fixture.click("Don't add");
    fixture.run_seconds(2.5);
    assert!(!fixture.has(ALREADY_THERE));
    assert_eq!(fixture.commands(), vec![]);
    assert!(fixture.has(&playlist_row(&favorites())));

    // Esc also cancels, and the UI does not use it as a shortcut (for example, to close the
    // search).
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    fixture.answer_find(true);
    fixture.press_with(Modifiers::NONE, Key::Escape);
    fixture.run_seconds(2.5);
    assert!(!fixture.has(ALREADY_THERE));
    assert_eq!(fixture.commands(), vec![]);
}

#[test]
fn enter_confirms_adding_a_track_again() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    fixture.answer_find(true);
    fixture.press_with(Modifiers::NONE, Key::Enter);
    assert!(matches!(
        fixture.commands().as_slice(),
        [Command::EditPlaylist {
            edit: PlaylistEdit::Insert { .. },
            ..
        }]
    ));
}

#[test]
fn the_tracks_of_an_opened_playlist_say_at_once_whether_it_has_a_track() {
    let mut fixture = open_favorites_in(queue_fixture(), vec![somebody(), innuendo()]);
    fixture.commands();
    // It has it: the dialog opens without asking the backend.
    drop_queued_on(&mut fixture, &somebody(), &favorites_with(2));
    assert!(fixture.has(ALREADY_THERE));
    assert_eq!(fixture.commands(), vec![]);
    fixture.click("Don't add");
    fixture.run_seconds(2.5);

    // It does not have it: the UI adds it immediately.
    drop_queued_on(&mut fixture, &radio(), &favorites_with(2));
    assert!(!fixture.has(ALREADY_THERE));
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(2),
            edit: PlaylistEdit::Insert {
                index: None,
                track: radio(),
            },
        }]
    );
}

#[test]
fn a_track_just_added_to_a_playlist_asks_before_being_added_again() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    fixture.answer_find(false);
    assert_eq!(fixture.commands().len(), 1);
    fixture.run_seconds(2.5);

    // The UI never read its tracks, but the user added the track from here.
    drop_queued_on(&mut fixture, &somebody(), &favorites_with(13));
    assert!(fixture.has(ALREADY_THERE));
    assert_eq!(fixture.commands(), vec![]);
}

#[test]
fn a_second_drop_answered_after_the_first_add_still_asks() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    // The two drops ask the backend before the UI adds a track.
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    let first = fixture.commands();
    drop_queued_on(&mut fixture, &somebody(), &favorites());
    let second = fixture.commands();
    for command in [first, second].concat() {
        let Command::FindInPlaylist {
            playlist,
            index,
            track,
        } = command
        else {
            panic!("expected a FindInPlaylist, got {command:?}");
        };
        fixture.send(Event::FoundInPlaylist {
            playlist,
            index,
            track,
            found: false,
        });
    }
    assert_eq!(fixture.commands().len(), 1, "added once");
    assert!(fixture.has(ALREADY_THERE));
}

#[test]
fn queued_tracks_can_be_dropped_on_a_playlist() {
    let mut fixture = with_playlists(queue_fixture());
    let from = fixture.center_of(&row(&somebody()));
    let to = fixture.center_of(&playlist_row(&favorites()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    fixture.answer_find(false);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: somebody(),
            },
        }]
    );
    // The queue stays as it was.
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&best_friend()) < top(&somebody()) && top(&somebody()) < top(&radio()));
}

#[test]
fn playlists_can_be_dropped_into_the_queue() {
    let mut fixture = with_playlists(queue_fixture());
    let from = fixture.center_of(&playlist_row(&favorites()));
    // Just above the middle of the second upcoming track: between the first two.
    let to = fixture.before(&row(&somebody()));
    fixture.drag(from, to);
    assert!(fixture.has("It will go here"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::QueuePlaylist {
            playlist: favorites(),
            index: 1,
        }]
    );
    assert!(!fixture.has("It will go here"));
}

#[test]
fn a_playlist_dropped_on_the_empty_queue_plays() {
    let mut fixture = with_playlists(Fixture::logged_in());
    let from = fixture.center_of(&playlist_row(&favorites()));
    let to = fixture.center_of("The queue is empty");
    fixture.drag(from, to);
    assert!(fixture.has("Drop it here to play it"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::QueuePlaylist {
            playlist: favorites(),
            index: 0,
        }]
    );
}

#[test]
fn playlists_can_be_put_in_a_new_order_by_dragging() {
    let mut fixture = queue_fixture();
    let spotify = vec![favorites(), hits(), calm()];
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(spotify.clone())));
    fixture.commands();

    // Dropped at its old position: nothing changes.
    let from = fixture.center_of(&playlist_row(&favorites()));
    fixture.drag(from, from - vec2(0.0, 6.0));
    assert!(fixture.has("It will go here"));
    fixture.drop_at(from - vec2(0.0, 6.0));
    assert!(fixture.commands().is_empty());

    // When the test lifts it, it leaves a gap and the other items move up. Thus the point just
    // above the old middle of the second item is now between the other two.
    let to = fixture.before(&playlist_row(&hits()));
    fixture.drag(from, to);
    assert!(
        fixture.has("It will go here"),
        "a slot shows where it will go"
    );
    fixture.drop_at(to);
    let rearranged = vec![hits(), favorites(), calm()];
    assert_eq!(fixture.commands(), vec![to_place("fav", 1)]);
    fixture.run_seconds(7.5);
    assert!(!fixture.has("It will go here"));
    assert_eq!(sidebar_order(&fixture, &spotify), playlist_ids(&rearranged));

    // A list that loaded before the backend had the new order does not undo it. A new playlist
    // goes where Spotify puts it, at the top.
    let new = playlist("new", "Nueva", 0, true);
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        new.clone(),
        favorites(),
        hits(),
        calm(),
    ])));
    fixture.run_seconds(7.5);
    assert_eq!(
        sidebar_order(&fixture, &[new, favorites(), hits(), calm()]),
        ["new", "hits", "fav", "calm"]
    );
}

#[test]
fn search_results_can_be_dropped_on_a_playlist() {
    let mut fixture = with_playlists(queue_fixture());
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
    fixture.commands();

    let from = fixture.center_of(&row(&new));
    let to = fixture.center_of(&playlist_row(&favorites()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    fixture.answer_find(false);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: new,
            },
        }]
    );
}

#[test]
fn search_results_are_added_to_playlists_in_a_new_order() {
    let mut fixture = queue_fixture();
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
        calm(),
    ])));
    // "Calm" to the top.
    let from = fixture.center_of(&playlist_row(&calm()));
    let to = fixture.before(&playlist_row(&favorites()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    fixture.run_seconds(7.5);
    assert_eq!(fixture.commands(), vec![to_place("calm", 0)]);

    // A track dragged over a playlist lights it up, but does not open a slot. The track goes at
    // the end of the playlist.
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
    fixture.commands();
    let from = fixture.center_of(&row(&new));
    let to = fixture.center_of(&playlist_row(&calm()));
    fixture.drag(from, to);
    assert!(!fixture.has("It will go here"));
    fixture.drop_at(to);
    fixture.answer_find(false);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: calm(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: new,
            },
        }]
    );
    // The playlists stay at their positions (one has one more track).
    fixture.run_seconds(7.5);
    let filled = playlist("calm", "Calm", 6, true);
    assert_eq!(
        sidebar_order(&fixture, &[favorites(), hits(), filled]),
        ["calm", "fav", "hits"]
    );
}

#[test]
fn playlists_ask_for_permission_or_a_retry() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playlists(PlaylistsStatus::NeedsReauth));
    assert!(fixture.has("No access to your playlists"));
    fixture.click("Reconnect");
    assert_eq!(fixture.commands(), vec![Command::Login { client_id: None }]);

    fixture.send(Event::Playlists(PlaylistsStatus::Failed(
        "Can't connect to Spotify.".into(),
    )));
    fixture.click("Try again");
    assert_eq!(fixture.commands(), vec![Command::RefreshPlaylists]);

    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![])));
    assert!(fixture.has("You have no playlists"));
    fixture.click("Create a playlist");
    assert!(fixture.has("Name of the new playlist"));
}

#[test]
fn a_new_playlist_can_be_created() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.commands();
    // Its card shows at the top, with the field on the line of its name.
    fixture.click("New playlist");
    fixture.run_seconds(0.75);
    assert!(fixture.has("New playlist, no name yet"));

    // Without a name, there is nothing to create.
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert!(fixture.commands().is_empty());

    fixture
        .harness
        .get_by_label("Name of the new playlist")
        .type_text("  Road Trip ");
    fixture.harness.run();
    let card = "  Road Trip  — New playlist";
    assert!(fixture.center_of(card).y < fixture.center_of(&playlist_row(&favorites())).y);
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert_eq!(
        fixture.commands(),
        vec![Command::CreatePlaylist {
            name: "Road Trip".into(),
            folder: None,
        }]
    );
    assert!(!fixture.has("Name of the new playlist"), "the field closes");

    // Its card stays until Spotify creates it…
    let card = "Road Trip — New playlist";
    let top = fixture.center_of(card).y;
    fixture.send(Event::PlaylistCreated {
        name: "Road Trip".into(),
        id: Some("trip".into()),
    });
    assert!(fixture.has(card));
    // …and lists it: its row replaces the card.
    let road_trip = playlist("trip", "Road Trip", 0, true);
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        road_trip.clone(),
        favorites(),
        hits(),
    ])));
    assert!(!fixture.has(card));
    assert_eq!(fixture.center_of(&playlist_row(&road_trip)).y, top);

    // ✓ also creates it.
    fixture.click("New playlist");
    fixture.run_seconds(0.75);
    fixture
        .harness
        .get_by_label("Name of the new playlist")
        .type_text("Viajes");
    fixture.harness.run();
    fixture.click("Create playlist");
    assert_eq!(
        fixture.commands(),
        vec![Command::CreatePlaylist {
            name: "Viajes".into(),
            folder: None,
        }]
    );
    assert!(fixture.has("Viajes — New playlist"));
}

#[test]
fn the_card_of_a_playlist_that_could_not_be_created_leaves() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click("New playlist");
    fixture.run_seconds(0.75);
    fixture
        .harness
        .get_by_label("Name of the new playlist")
        .type_text("Road Trip");
    fixture.harness.run();
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert!(fixture.has("Road Trip — New playlist"));

    fixture.send(Event::PlaylistCreated {
        name: "Road Trip".into(),
        id: None,
    });
    assert!(!fixture.has("Road Trip — New playlist"));
    assert!(fixture.has(&playlist_row(&favorites())));
}

#[test]
fn creating_a_playlist_can_be_cancelled() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click("New playlist");
    fixture.run_seconds(0.75);
    fixture
        .harness
        .get_by_label("Name of the new playlist")
        .type_text("Borrador");
    fixture.harness.run();
    fixture.harness.key_press(Key::Escape);
    fixture.run_seconds(0.75);
    assert!(!fixture.has("Borrador — New playlist"));

    // Without a name, a click on a different area also removes it.
    fixture.click("New playlist");
    fixture.run_seconds(0.75);
    fixture.click(&playlist_row(&favorites()));
    fixture.run_seconds(0.75);
    assert!(!fixture.has("New playlist, no name yet"));
    assert!(
        fixture
            .commands()
            .iter()
            .all(|c| !matches!(c, Command::CreatePlaylist { .. }))
    );
}

#[test]
fn the_card_of_a_new_folder_becomes_one_of_a_new_playlist() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click("New folder");
    fixture.run_seconds(0.75);
    assert!(fixture.has("New folder, no name yet"));
    fixture.click("New playlist");
    fixture.run_seconds(0.75);
    assert!(!fixture.has("New folder, no name yet"));
    assert!(fixture.has("New playlist, no name yet"));
    assert!(fixture.has("Name of the new playlist"));
}

#[test]
fn the_playlist_title_shows_the_total_duration_of_its_songs() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.click(&playlist_row(&favorites()));
    let mut tracks: Vec<Track> = (0..12)
        .map(|i| track(&i.to_string(), "Innuendo", "Queen", "Innuendo"))
        .collect();
    tracks[0].duration_ms = 3_600_000;
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks,
        total: favorites().total,
        edits: 0,
    });
    // One hour and 11 songs of 3:20.
    assert!(fixture.has("1 h 37 min"));

    // Of a playlist of a different user, the owner shows before the duration. The panel shows
    // only part of the songs, so the sum is a minimum.
    fixture.click(&playlist_row(&hits()));
    fixture.send(Event::PlaylistTracks {
        id: hits().id,
        tracks: vec![bohemian()],
        total: 600,
        edits: 0,
    });
    assert!(fixture.has("By Spotify · Over 3 min"));
}

#[test]
fn clicking_a_playlist_shows_its_tracks() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    fixture.click(&playlist_row(&favorites()));
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadPlaylistTracks {
            playlist: favorites()
        }]
    );
    assert!(fixture.has("Songs in “Favorites”"));
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    let other = track("8", "Mustapha", "Queen", "Jazz");
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks: vec![new.clone(), other.clone()],
        total: favorites().total,
        edits: 0,
    });
    assert!(fixture.has(&row(&new)));

    fixture.click("Add Innuendo to the queue");
    fixture.click("Play Mustapha");
    assert_eq!(
        fixture.commands(),
        vec![
            Command::AddToQueue { track: new.clone() },
            // Only that song plays: the songs after it do not go in the queue.
            Command::PlayTrack { track: other },
        ]
    );

    // A second click hides them. There is no close button.
    fixture.click(&playlist_row(&favorites()));
    fixture.run_seconds(1.0);
    assert!(!fixture.has("Songs in “Favorites”"));
    fixture.click(&playlist_row(&favorites()));
    assert!(fixture.has(&row(&new)), "shown at once from the cache");
    assert!(!fixture.has("Close playlist"));
}

#[test]
fn the_open_playlist_is_renamed_with_a_double_click_on_its_name() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click(&playlist_row(&favorites()));
    fixture.commands();
    double_click_title(&mut fixture, "Favorites");
    let field = fixture.harness.get_by_label("New playlist name");
    assert_eq!(field.value().as_deref(), Some("Favorites"));
    assert!(field.is_focused());

    // The name is selected: the typed text replaces it.
    field.type_text("  Road Trip ");
    fixture.harness.run();
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert_eq!(
        fixture.commands(),
        vec![Command::RenamePlaylist {
            playlist: favorites(),
            name: "Road Trip".into(),
        }]
    );
    assert!(!fixture.has("New playlist name"), "the field closes");
    assert!(fixture.has("Songs in “Road Trip”"));
    let renamed = Playlist {
        name: "Road Trip".into(),
        ..favorites()
    };
    assert!(fixture.has(&playlist_row(&renamed)), "the sidebar too");
}

#[test]
fn renaming_a_playlist_can_be_cancelled() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click(&playlist_row(&favorites()));
    fixture.commands();

    // Esc keeps the name as it was, and the playlist open.
    double_click_title(&mut fixture, "Favorites");
    fixture
        .harness
        .get_by_label("New playlist name")
        .type_text("Otra");
    fixture.harness.run();
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    assert!(!fixture.has("New playlist name"));
    assert!(fixture.has("Songs in “Favorites”"));

    // The same name, or no name, changes nothing.
    double_click_title(&mut fixture, "Favorites");
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert!(!fixture.has("New playlist name"));
    double_click_title(&mut fixture, "Favorites");
    fixture.harness.key_press(Key::Backspace);
    fixture.harness.run();
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert!(
        fixture.has("New playlist name"),
        "an empty name keeps the field open"
    );
    assert!(fixture.commands().is_empty());
}

#[test]
fn a_pencil_shows_next_to_the_playlist_name_on_hover_and_renames_it() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click(&playlist_row(&favorites()));
    fixture.commands();
    assert!(!fixture.has("Rename playlist"), "hidden until hovered");

    fixture.harness.get_by_label("Songs in “Favorites”").hover();
    fixture.harness.run();
    assert!(fixture.has("Rename playlist"));

    fixture.click("Rename playlist");
    let field = fixture.harness.get_by_label("New playlist name");
    assert_eq!(field.value().as_deref(), Some("Favorites"));
}

#[test]
fn someone_elses_playlist_cannot_be_renamed() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click("Hits — By Spotify");
    double_click_title(&mut fixture, "Hits");
    assert!(!fixture.has("New playlist name"));
    fixture.harness.get_by_label("Songs in “Hits”").hover();
    fixture.harness.run();
    assert!(!fixture.has("Rename playlist"), "no pencil");
}

#[test]
fn playlist_tracks_can_be_dropped_into_the_queue() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.click(&playlist_row(&favorites()));
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks: vec![new.clone()],
        total: favorites().total,
        edits: 0,
    });
    fixture.run_seconds(1.0);
    fixture.commands();

    let from = fixture.center_of(&row(&new));
    // Just above the middle of the second upcoming track: between the first two.
    let to = fixture.before(&row(&somebody()));
    fixture.drag(from, to);
    assert!(fixture.has("It will go here"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Insert {
            index: 1,
            track: new,
        })]
    );
}

#[test]
fn searching_replaces_the_playlist_tracks() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click(&playlist_row(&favorites()));
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks: vec![killer_queen()],
        total: favorites().total,
        edits: 0,
    });
    fixture.search("queen", vec![somebody()]);
    fixture.run_seconds(1.0);
    assert!(fixture.has(&row(&somebody())));
    assert!(!fixture.has("Songs in “Favorites”"));

    // When a playlist opens, the search also clears.
    fixture.click(&playlist_row(&favorites()));
    fixture.run_seconds(1.0);
    assert!(fixture.has(&row(&killer_queen())));
    assert!(!fixture.has(&row(&somebody())));
}

#[test]
fn tracks_of_someone_elses_playlist_are_not_requested() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.commands();
    fixture.click("Hits — By Spotify");
    assert!(fixture.commands().is_empty());
    assert!(fixture.has("Its songs can't be shown"));
}

#[test]
fn someone_elses_playlist_can_be_opened_in_spotify() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click("Hits — By Spotify");
    fixture.leftmost("Open in Spotify").click();
    assert_eq!(
        opened_urls(&mut fixture),
        ["https://open.spotify.com/playlist/hits"]
    );
}

#[test]
fn a_playlist_that_fails_to_load_has_no_button_to_open_it_in_spotify() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click(&playlist_row(&favorites()));
    fixture.send(Event::PlaylistTracksFailed {
        id: favorites().id,
        message: "no connection".to_owned(),
    });
    fixture.run_seconds(1.0);
    assert!(fixture.has("Its songs can't be shown"));
    assert!(!fixture.has("Open in Spotify"));
}

#[test]
fn the_open_playlist_is_reloaded_when_it_changes() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click(&playlist_row(&favorites()));
    fixture.commands();
    let mut grown = favorites();
    grown.total += 1;
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        grown.clone(),
        hits(),
    ])));
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadPlaylistTracks { playlist: grown }]
    );
}

#[test]
fn opening_a_playlist_updates_its_song_count() {
    // A different app added two songs to it.
    let mut fixture = with_playlists(queue_fixture());
    fixture.click(&playlist_row(&favorites()));
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks: vec![killer_queen()],
        total: 14,
        edits: 0,
    });
    fixture.run_seconds(1.0);
    assert!(fixture.has(&playlist_row(&favorites_with(14))));
    assert!(!fixture.has(&playlist_row(&favorites())));
    // One more add counts from there.
    fixture.commands();
    let from = fixture.center_of(&row(&somebody()));
    let to = fixture.center_of(&playlist_row(&favorites_with(14)));
    fixture.drag(from, to);
    fixture.drop_at(to);
    fixture.answer_find(false);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(14),
            edit: PlaylistEdit::Insert {
                index: None,
                track: somebody(),
            },
        }]
    );
}

#[test]
fn playlist_tracks_can_be_reordered_by_dragging() {
    let tracks = vec![killer_queen(), best_friend(), somebody(), radio()];
    let mut fixture = open_favorites(tracks.clone());
    let from = fixture.center_of(&row(&killer_queen()));
    // When the test lifts it, it leaves a gap and the other tracks move up. Thus the point just
    // above the old third track is now below its middle, before the last track.
    let to = fixture.before(&row(&somebody()));
    fixture.drag(from, to);
    assert!(
        fixture.has("It will go here"),
        "a slot shows where it will go"
    );
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(4),
            edit: PlaylistEdit::Move {
                from: 0,
                to: 2,
                uri: killer_queen().uri,
            },
        }]
    );
    fixture.run_seconds(7.5);
    assert!(!fixture.has("It will go here"));

    // The new order shows immediately, and the list read before the edit does not undo it.
    let top = |fixture: &Fixture, track: &Track| fixture.center_of(&row(track)).y;
    let check_order = |fixture: &Fixture| {
        assert!(top(fixture, &best_friend()) < top(fixture, &somebody()));
        assert!(top(fixture, &somebody()) < top(fixture, &killer_queen()));
        assert!(top(fixture, &killer_queen()) < top(fixture, &radio()));
    };
    check_order(&fixture);
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks: tracks.clone(),
        total: 4,
        edits: 0,
    });
    fixture.run_seconds(7.5);
    check_order(&fixture);
    // When Spotify has it, the UI shows the list that the backend read again.
    fixture.send(Event::PlaylistTracks {
        id: favorites().id,
        tracks,
        total: 4,
        edits: 1,
    });
    fixture.run_seconds(7.5);
    assert!(top(&fixture, &killer_queen()) < top(&fixture, &best_friend()));
}

#[test]
fn dropping_a_playlist_track_elsewhere_leaves_the_playlist_alone() {
    let mut fixture = open_favorites(vec![killer_queen(), best_friend(), somebody()]);
    let from = fixture.center_of(&row(&killer_queen()));
    let to = fixture.center_of("Playlists");
    fixture.drag(from, to);
    // Its position stays open while it is away.
    assert!(fixture.has("It will go here"));
    fixture.drop_at(to);
    assert!(fixture.commands().is_empty());
    fixture.run_seconds(7.5);
    let top = |fixture: &Fixture, track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&fixture, &killer_queen()) < top(&fixture, &best_friend()));
}

#[test]
fn repeated_playlist_tracks_move_the_copy_picked() {
    let tracks = vec![best_friend(), somebody(), best_friend(), radio()];
    let mut fixture = open_favorites(tracks);
    // The second copy goes first.
    let from = fixture
        .harness
        .get_all_by_label(&row(&best_friend()))
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .rect()
        .center();
    let to = fixture.before(&row(&best_friend()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(4),
            edit: PlaylistEdit::Move {
                from: 2,
                to: 0,
                uri: best_friend().uri,
            },
        }]
    );
    fixture.run_seconds(7.5);
    let copies = copies_of(&fixture, &best_friend());
    let somebody_top = fixture.center_of(&row(&somebody())).y;
    assert_eq!(copies.len(), 2);
    assert!(copies[1] < somebody_top, "both copies come first");
}

#[test]
fn playlist_tracks_are_removed_from_their_menu_not_with_a_button() {
    let tracks = vec![best_friend(), somebody(), best_friend()];
    let mut fixture = open_favorites(tracks);
    // The second copy of a repeated track: only that copy goes.
    let second = fixture
        .harness
        .get_all_by_label(&row(&best_friend()))
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .rect()
        .center();
    fixture.harness.hover_at(second);
    fixture.harness.run();
    assert!(
        fixture.has("Add You're My Best Friend to the queue"),
        "the ＋ is still there"
    );
    assert!(
        !fixture.has("Remove You're My Best Friend from the playlist"),
        "no ✕ on hover"
    );
    fixture
        .harness
        .get_all_by_label(&row(&best_friend()))
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .click_secondary();
    fixture.harness.run();
    fixture.click("Remove from playlist");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(3),
            edit: PlaylistEdit::Remove {
                index: 2,
                uri: best_friend().uri,
            },
        }]
    );
    fixture.run_seconds(7.5);
    // It goes immediately, and the count changes.
    assert_eq!(copies_of(&fixture, &best_friend()).len(), 1);
    assert!(fixture.has(&row(&somebody())));
    assert!(fixture.has(&playlist_row(&favorites_with(2))));
}

#[test]
fn tracks_added_to_the_open_playlist_show_at_once() {
    let mut fixture = open_favorites(vec![killer_queen()]);
    fixture.search("queen", vec![radio()]);
    fixture.commands();
    let from = fixture.center_of(&row(&radio()));
    let to = fixture.center_of(&playlist_row(&favorites_with(1)));
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(fixture.commands().len(), 1);
    assert!(fixture.has(&playlist_row(&favorites_with(2))));
    // Back to the playlist: the new track is at its end.
    fixture.click(&playlist_row(&favorites_with(2)));
    fixture.run_seconds(7.5);
    assert!(fixture.has(&row(&radio())));
}

#[test]
fn the_current_track_can_be_dropped_on_a_playlist() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.commands();
    let from = fixture.card_grip(&bohemian());
    let to = fixture.center_of(&playlist_row(&favorites()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    fixture.answer_find(false);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: bohemian(),
            },
        }]
    );
    // It is a copy: the queue stays as it was.
    fixture.run_seconds(7.5);
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&killer_queen()) < top(&bohemian()) && top(&bohemian()) < top(&best_friend()));
}

#[test]
fn tracks_that_cannot_move_can_still_be_added_to_a_playlist() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.send(Event::Playback(playing(bohemian())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: vec![best_friend(), somebody(), radio()],
        edits: 0,
        next_locked: true,
    }));
    fixture.commands();

    // The queue does not accept them: no slot opens there, and their rows stay at their
    // positions.
    let card = fixture.card_grip(&bohemian());
    let below = fixture.after(&row(&radio()));
    fixture.drag(card, below);
    assert!(!fixture.has("It will go here"));
    let to = fixture.center_of(&playlist_row(&favorites()));
    fixture.harness.hover_at(to);
    fixture.harness.run();
    fixture.drop_at(to);
    fixture.answer_find(false);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites(),
            edit: PlaylistEdit::Insert {
                index: None,
                track: bohemian(),
            },
        }]
    );

    let locked = fixture.center_of(&row(&best_friend()));
    let to = fixture.center_of(&playlist_row(&favorites_with(13)));
    fixture.drag(locked, to);
    assert!(!fixture.has("It will go here"));
    fixture.drop_at(to);
    fixture.answer_find(false);
    // The count increased with the first add.
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(13),
            edit: PlaylistEdit::Insert {
                index: None,
                track: best_friend(),
            },
        }]
    );
}

#[test]
fn a_played_track_dropped_in_the_open_playlist_goes_between_its_songs() {
    let mut fixture = open_favorites_in(queue_fixture(), vec![innuendo(), mustapha(), bicycle()]);
    // The played track is fully visible, so the list does not scroll by itself.
    scroll_queue(&mut fixture, 1000.0);
    let from = fixture.center_of(&row(&killer_queen()));
    // Just above the middle of the second track: between the first two.
    let to = fixture.before(&row(&mustapha()));
    fixture.drag(from, to);
    // A slot opens in the playlist (and its position in the queue stays open).
    assert_eq!(fixture.count("It will go here"), 2);
    let slot = fixture.leftmost("It will go here").rect().center().y;
    assert!(slot > fixture.center_of(&row(&innuendo())).y);
    assert!(slot < fixture.center_of(&row(&mustapha())).y);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(3),
            edit: PlaylistEdit::Insert {
                index: Some(1),
                track: killer_queen(),
            },
        }]
    );
    fixture.run_seconds(7.5);
    assert!(!fixture.has("It will go here"));
    // It shows there immediately, and the queue keeps it.
    assert_eq!(fixture.count(&row(&killer_queen())), 2);
    let top = |fixture: &Fixture, track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&fixture, &innuendo()) < top(&fixture, &killer_queen()));
    assert!(top(&fixture, &killer_queen()) < top(&fixture, &mustapha()));
    assert!(fixture.has(&playlist_row(&favorites_with(4))));
}

#[test]
fn the_current_track_dropped_in_the_open_playlist_can_go_last() {
    let mut fixture = open_favorites_in(queue_fixture(), vec![innuendo(), mustapha()]);
    let from = fixture.card_grip(&bohemian());
    let to = fixture.center_of(&row(&mustapha())) + vec2(0.0, 60.0);
    fixture.drag(from, to);
    assert!(fixture.has("It will go here"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(2),
            edit: PlaylistEdit::Insert {
                index: Some(2),
                track: bohemian(),
            },
        }]
    );
}

#[test]
fn an_empty_open_playlist_takes_a_dropped_track() {
    let mut fixture = open_favorites_in(queue_fixture(), vec![]);
    assert!(fixture.has("Empty playlist"));
    let from = fixture.center_of(&row(&somebody()));
    let to = fixture.center_of("Empty playlist");
    fixture.drag(from, to);
    assert!(!fixture.has("Empty playlist"), "the slot shows instead");
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditPlaylist {
            playlist: favorites_with(0),
            edit: PlaylistEdit::Insert {
                index: Some(0),
                track: somebody(),
            },
        }]
    );
    fixture.run_seconds(7.5);
    assert_eq!(fixture.count(&row(&somebody())), 2);
}

#[test]
fn someone_elses_open_playlist_takes_no_tracks() {
    let mut fixture = with_playlists(queue_fixture());
    fixture.click("Hits — By Spotify");
    fixture.run_seconds(7.5);
    fixture.commands();
    // The played track is fully visible, so the list does not scroll by itself.
    scroll_queue(&mut fixture, 1000.0);
    let from = fixture.center_of(&row(&killer_queen()));
    let to = fixture.center_of("Its songs can't be shown");
    fixture.drag(from, to);
    // Only the position that it left in the queue.
    assert_eq!(fixture.count("It will go here"), 1);
    fixture.drop_at(to);
    assert!(fixture.commands().is_empty());
}
