//! The artist panel of the middle column.

use crate::prelude::*;

#[test]
fn the_artist_in_the_card_opens_with_their_albums_and_singles_by_date() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(by_queen(bohemian())));
    fixture.commands();
    fixture.click(OPEN_QUEEN);
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadArtist { id: "queen".into() }]
    );
    // Their name shows immediately, and their releases show when they load.
    fixture.run_seconds(1.0);
    assert!(fixture.has(QUEEN_RELEASES));
    assert!(!fixture.has("Keyboard shortcuts"));

    fixture.send(Event::Artist(queen()));
    fixture.run_seconds(1.0);
    assert!(fixture.has("1 album · 2 singles"));
    // Albums and singles together, the newest first, without their songs.
    let y = |label: &str| fixture.center_of(label).y;
    let innuendo = y("Innuendo — Single · 1991 · 1 song");
    let opera = y(OPERA_RELEASE);
    let bohemian = y("Bohemian Rhapsody — Single · 1975 · 2 songs");
    assert!(innuendo < opera && opera < bohemian);
    assert!(!fixture.has("Play Bohemian Rhapsody"));

    // A release opens as an album. «Back» goes back to the artist, which shows immediately while
    // it loads again.
    fixture.click(OPERA_RELEASE);
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadAlbum { id: "opera".into() }]
    );
    fixture.run_seconds(1.0);
    assert!(fixture.has(OPERA_SONGS));
    assert!(!fixture.has(QUEEN_RELEASES));
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    fixture.run_seconds(1.0);
    assert!(fixture.has(OPERA_RELEASE));
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadArtist { id: "queen".into() }]
    );

    // Esc closes it.
    fixture.press_with(Modifiers::NONE, Key::Escape);
    fixture.run_seconds(1.0);
    assert!(!fixture.has(QUEEN_RELEASES));
    assert!(fixture.has("Keyboard shortcuts"));
}

#[test]
fn an_album_of_an_artist_dropped_into_the_queue_goes_there_whole() {
    let mut fixture = queue_fixture();
    fixture.search("queen", vec![by_queen(innuendo_track())]);
    fixture.run_seconds(1.0);
    fixture.click(OPEN_QUEEN);
    fixture.send(Event::Artist(queen()));
    fixture.run_seconds(1.0);
    fixture.commands();

    let from = fixture.center_of(OPERA_RELEASE);
    // Just above the middle of the second upcoming track: between the first two.
    let to = fixture.before(&row(&somebody()));
    fixture.drag(from, to);
    assert!(fixture.has("It will go here"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::QueueAlbum {
            id: "opera".into(),
            name: "A Night at the Opera".into(),
            at: QueueAt::Next(1),
        }]
    );
}

#[test]
fn an_album_dropped_on_a_playlist_adds_all_its_songs() {
    let mut fixture = drop_opera_on_favorites(&[]);
    assert!(!fixture.has(ALREADY_THERE));
    assert_eq!(fixture.commands(), appended(opera_songs()));
    fixture.run_seconds(2.5);
    assert!(fixture.has(&playlist_row(&favorites_with(15))));
}

#[test]
fn an_album_with_songs_the_playlist_has_asks_whether_to_skip_them() {
    let mut fixture = drop_opera_on_favorites(&[radio()]);
    assert!(fixture.has(ALREADY_THERE));
    assert!(fixture.has("1 of the 3 songs of “A Night at the Opera” is already in “Favorites”."));
    assert_eq!(fixture.commands(), vec![], "nothing is added yet");
    fixture.click("Skip repeated");
    assert_eq!(fixture.commands(), appended(vec![bohemian(), somebody()]));
    fixture.run_seconds(2.5);
    assert!(!fixture.has(ALREADY_THERE));
    assert!(fixture.has(&playlist_row(&favorites_with(14))));
}

#[test]
fn an_album_with_songs_the_playlist_has_can_be_added_whole() {
    let mut fixture = drop_opera_on_favorites(&[radio(), somebody()]);
    assert!(fixture.has("2 of the 3 songs of “A Night at the Opera” are already in “Favorites”."));
    fixture.click("Add all");
    assert_eq!(fixture.commands(), appended(opera_songs()));

    // Enter skips them. Esc adds nothing.
    let mut fixture = drop_opera_on_favorites(&[radio()]);
    fixture.press_with(Modifiers::NONE, Key::Enter);
    assert_eq!(fixture.commands(), appended(vec![bohemian(), somebody()]));
    let mut fixture = drop_opera_on_favorites(&[radio()]);
    fixture.press_with(Modifiers::NONE, Key::Escape);
    fixture.run_seconds(2.5);
    assert!(!fixture.has(ALREADY_THERE));
    assert_eq!(fixture.commands(), vec![]);
}

#[test]
fn an_album_the_playlist_already_has_whole_is_added_again_only_if_confirmed() {
    let mut fixture = drop_opera_on_favorites(&opera_songs());
    assert!(fixture.has(
        "All the songs of “A Night at the Opera” are already in “Favorites”. Add them again?"
    ));
    assert!(!fixture.has("Skip repeated"));
    fixture.click("Add again");
    assert_eq!(fixture.commands(), appended(opera_songs()));
}

#[test]
fn each_artist_of_a_track_in_a_list_opens_them() {
    let mut fixture = Fixture::logged_in();
    let under_pressure = Track {
        artists: vec!["Queen".into(), "David Bowie".into()],
        artist_ids: vec![Some("queen".into()), Some("bowie".into())],
        ..track("5", "Under Pressure", "Queen", "Hot Space")
    };
    fixture.search("queen", vec![under_pressure]);
    fixture.run_seconds(1.0);
    fixture.commands();
    assert!(fixture.has(OPEN_QUEEN));
    fixture.click("Open artist “David Bowie”");
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadArtist { id: "bowie".into() }]
    );
    fixture.run_seconds(1.0);
    assert!(fixture.has("Albums and singles of “David Bowie”"));
}

#[test]
fn a_track_without_the_ids_of_its_artists_has_no_links_to_them() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    assert!(!fixture.has(OPEN_QUEEN));
}

#[test]
fn an_artist_that_cannot_be_loaded_says_why() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(by_queen(bohemian())));
    fixture.click(OPEN_QUEEN);
    fixture.send(Event::ArtistFailed {
        id: "queen".into(),
        message: "Spotify is not responding.".into(),
    });
    fixture.run_seconds(1.0);
    assert!(fixture.has("The artist can't be shown"));
}
