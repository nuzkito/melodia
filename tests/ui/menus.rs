//! The right-click menus and «Share».

use crate::prelude::*;

#[test]
fn a_search_result_has_a_menu_to_play_queue_and_like_it() {
    let mut fixture = queue_fixture();
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
    fixture.send(Event::LikedStates(vec![(new.uri.clone(), false)]));
    fixture.commands();

    fixture.open_menu(&row(&new));
    assert!(fixture.has("Play next"));
    assert!(fixture.has("Play last"));
    assert!(
        !fixture.has("Remove from playlist"),
        "search results are in no playlist"
    );
    fixture.click("Play next");
    assert!(!fixture.has("Play next"), "the menu closes");
    fixture.open_menu(&row(&new));
    fixture.click("Play last");
    fixture.open_menu(&row(&new));
    fixture.click("Play");
    fixture.open_menu(&row(&new));
    fixture.click("Like");
    assert_eq!(
        fixture.commands(),
        vec![
            Command::EditQueue(QueueEdit::Insert {
                index: 0,
                track: new.clone(),
            }),
            Command::AddToQueue { track: new.clone() },
            Command::PlayTrack { track: new.clone() },
            Command::SetLiked {
                track: new.clone(),
                liked: true,
            },
        ]
    );
    // Now it offers to remove the like.
    fixture.open_menu(&row(&new));
    assert!(fixture.has("Unlike"));
    assert!(!fixture.has("Like"));
    fixture.click("Unlike");
    assert_eq!(
        fixture.commands(),
        vec![Command::SetLiked {
            track: new,
            liked: false,
        }]
    );
}

#[test]
fn play_next_from_the_menu_puts_the_track_first_in_the_queue() {
    let mut fixture = queue_fixture();
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
    fixture.open_menu(&row(&new));
    fixture.click("Play next");
    fixture.run_seconds(7.5);
    // In the results and, immediately under the current track, in the queue.
    let copies = copies_of(&fixture, &new);
    assert_eq!(copies.len(), 2);
    let in_queue = fixture
        .harness
        .get_all_by_label(&row(&new))
        .max_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
        .unwrap()
        .rect()
        .center()
        .y;
    assert!(in_queue < fixture.center_of(&row(&best_friend())).y);
}

#[test]
fn a_playlist_track_can_be_played_or_removed_from_its_menu() {
    let tracks = vec![killer_queen(), best_friend(), somebody()];
    let mut fixture = open_favorites(tracks.clone());
    fixture.open_menu(&row(&best_friend()));
    // «Play» plays only that song, as its ▶ does.
    fixture.click("Play");
    fixture.open_menu(&row(&best_friend()));
    fixture.click("Remove from playlist");
    assert_eq!(
        fixture.commands(),
        vec![
            Command::PlayTrack {
                track: best_friend(),
            },
            Command::EditPlaylist {
                playlist: favorites_with(3),
                edit: PlaylistEdit::Remove {
                    index: 1,
                    uri: best_friend().uri,
                },
            },
        ]
    );
    fixture.run_seconds(7.5);
    assert!(!fixture.has(&row(&best_friend())));
    assert!(fixture.has(&playlist_row(&favorites_with(2))));
}

#[test]
fn escape_closes_the_track_menu_but_not_the_playlist() {
    let mut fixture = open_favorites(vec![killer_queen(), somebody()]);
    fixture.open_menu(&row(&somebody()));
    assert!(fixture.has("Remove from playlist"));
    fixture.press(Key::Escape);
    fixture.run_seconds(1.25);
    assert!(!fixture.has("Remove from playlist"));
    assert!(fixture.has(&row(&somebody())), "the playlist stays open");
    // A click on a different area also closes it, and does nothing.
    fixture.open_menu(&row(&somebody()));
    fixture.click(&row(&killer_queen()));
    fixture.run_seconds(1.25);
    assert!(!fixture.has("Remove from playlist"));
    assert!(fixture.commands().is_empty());
}

#[test]
fn share_copies_the_spotify_link_of_a_song_an_album_or_an_artist() {
    let mut fixture = Fixture::logged_in();
    fixture.click("Search");
    fixture.harness.get_by_label("Search").type_text("queen");
    fixture.run_seconds(0.75);
    let song = track(
        "4u7EnebtmKWzUH433cf5Qv",
        "Bohemian Rhapsody",
        "Queen",
        "Queen II",
    );
    fixture.send(Event::SearchResults(SearchPage {
        query: "queen".into(),
        artists: vec![ArtistHit {
            id: "1dfeR4HaWDbWqFHLkxsg1d".into(),
            name: "Queen".into(),
            cover: None,
        }],
        albums: vec![AlbumHit {
            release: release(
                "4ZdQAB4AbLB8SwVpBe6ywP",
                "Queen II",
                ReleaseKind::Album,
                "1975-11-21",
                12,
            ),
            artists: vec!["Queen".into()],
        }],
        tracks: vec![song.clone()],
        total: 1,
        ..Default::default()
    }));
    fixture.run_seconds(1.0);
    fixture.commands();

    fixture.open_menu("Queen — Artist");
    assert!(fixture.has("Share"));
    assert!(!fixture.has("Play next"), "an artist has only «Share»");
    fixture.press(Key::Escape);
    fixture.run_seconds(1.25);

    let shares = [
        ("Queen — Artist", "artist/1dfeR4HaWDbWqFHLkxsg1d", "Queen"),
        (
            "Queen II — Album · Queen",
            "album/4ZdQAB4AbLB8SwVpBe6ywP",
            "Queen II",
        ),
        (
            &row(&song),
            "track/4u7EnebtmKWzUH433cf5Qv",
            "Bohemian Rhapsody",
        ),
    ];
    for (label, path, name) in shares {
        assert_eq!(
            fixture.share(label),
            [format!("https://open.spotify.com/{path}")]
        );
        assert_eq!(
            fixture.toasts().last(),
            Some(&format!("Copied the link to “{name}”"))
        );
        fixture.run_seconds(1.25);
        assert!(!fixture.has("Share"), "the menu closes");
    }
    assert!(fixture.commands().is_empty());
}

#[test]
fn share_copies_the_spotify_link_of_a_playlist_in_the_sidebar() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.commands();
    assert_eq!(
        fixture.share("Hits — By Spotify"),
        ["https://open.spotify.com/playlist/hits"]
    );
    assert_eq!(fixture.toasts(), ["Copied the link to “Hits”"]);
    assert!(fixture.commands().is_empty(), "the playlist does not open");
}

#[test]
fn a_local_file_has_no_link_to_share() {
    let mut fixture = queue_fixture();
    let mut local = track("x", "Innuendo (demo)", "Queen", "Innuendo");
    local.uri = "spotify:local:Queen:Innuendo:Innuendo+(demo):390".into();
    fixture.search("innuendo", vec![local.clone()]);
    fixture.open_menu(&row(&local));
    assert!(fixture.has("Play next"));
    assert!(!fixture.has("Share"));
}

#[test]
fn an_album_in_the_search_results_has_a_menu_to_play_or_queue_it() {
    let mut fixture = queue_fixture();
    fixture.click("Search");
    fixture
        .harness
        .get_by_label("Search")
        .type_text("a night at the opera");
    fixture.run_seconds(0.75);
    fixture.send(Event::SearchResults(SearchPage {
        query: "a night at the opera".into(),
        albums: vec![AlbumHit {
            release: release(
                "opera",
                "A Night at the Opera",
                ReleaseKind::Album,
                "1975-11-21",
                12,
            ),
            artists: vec!["Queen".into()],
        }],
        ..Default::default()
    }));
    fixture.run_seconds(1.0);
    fixture.commands();

    let album = "A Night at the Opera — Album · Queen";
    fixture.open_menu(album);
    assert!(fixture.has("Play next"));
    assert!(!fixture.has("Like"), "albums have no like");
    assert!(!fixture.has("Remove from playlist"));
    fixture.press(Key::Escape);
    fixture.run_seconds(1.25);
    assert!(fixture.has(album), "Esc closes only the menu");

    fixture.choose_each_play_option(album);
    assert_eq!(fixture.commands(), opera_menu_commands());
}

#[test]
fn an_album_of_an_artist_has_a_menu_to_play_or_queue_it() {
    let mut fixture = queue_fixture();
    fixture.search("queen", vec![by_queen(innuendo_track())]);
    fixture.run_seconds(1.0);
    fixture.click(OPEN_QUEEN);
    fixture.send(Event::Artist(queen()));
    fixture.run_seconds(1.0);
    fixture.commands();

    fixture.choose_each_play_option(OPERA_RELEASE);
    assert_eq!(fixture.commands(), opera_menu_commands());
    assert!(fixture.has(QUEEN_RELEASES), "the artist stays open");
}

#[test]
fn a_song_of_an_album_has_the_same_menu_as_a_search_result() {
    let mut fixture = queue_fixture();
    fixture.search("queen", vec![in_opera(best_friend())]);
    fixture.click(OPEN_OPERA);
    fixture.send(Event::Album(opera()));
    fixture.run_seconds(1.0);
    fixture.send(Event::LikedStates(vec![(best_friend().uri, false)]));
    fixture.commands();

    let song = in_opera(best_friend());
    fixture.open_menu(&row(&song));
    assert!(fixture.has("Like"));
    assert!(!fixture.has("Remove from playlist"));
    fixture.press(Key::Escape);
    fixture.choose_each_play_option(&row(&song));
    fixture.open_menu(&row(&song));
    fixture.click("Like");
    assert_eq!(
        fixture.commands(),
        vec![
            // «Play» plays only that song, as its ▶ does.
            Command::PlayTrack {
                track: song.clone(),
            },
            Command::EditQueue(QueueEdit::Insert {
                index: 0,
                track: song.clone(),
            }),
            Command::AddToQueue {
                track: song.clone(),
            },
            Command::SetLiked {
                track: song,
                liked: true,
            },
        ]
    );
}
