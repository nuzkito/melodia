//! The album panel of the middle column.

use crate::prelude::*;

#[test]
fn the_album_in_the_card_opens_it_in_the_middle_column() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(in_opera(bohemian())));
    fixture.commands();
    fixture.click(OPEN_OPERA);
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadAlbum { id: "opera".into() }]
    );
    // Its name shows immediately, and its songs show when they load.
    fixture.run_seconds(1.0);
    assert!(fixture.has(OPERA_SONGS));
    assert!(!fixture.has("Keyboard shortcuts"));

    fixture.send(Event::Album(opera()));
    fixture.run_seconds(1.0);
    // The year it came out and the total duration of its two songs of 3:20.
    assert!(fixture.has("1975 · 7 min"));
    assert!(fixture.has(&row(&in_opera(best_friend()))));

    // A song of the album plays only that song.
    fixture.click("Play You're My Best Friend");
    assert_eq!(
        fixture.commands(),
        vec![Command::PlayTrack {
            track: in_opera(best_friend()),
        }]
    );

    // Esc closes it.
    fixture.press_with(Modifiers::NONE, Key::Escape);
    fixture.run_seconds(1.0);
    assert!(!fixture.has(OPERA_SONGS));
    assert!(fixture.has("Keyboard shortcuts"));
}

#[test]
fn the_album_of_any_track_in_a_list_opens_it() {
    let mut fixture = Fixture::logged_in();
    fixture.search("queen", vec![in_opera(best_friend())]);
    fixture.run_seconds(1.0);
    fixture.commands();
    fixture.click(OPEN_OPERA);
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadAlbum { id: "opera".into() }]
    );
    fixture.run_seconds(1.0);
    assert!(fixture.has(OPERA_SONGS));
}

#[test]
fn a_track_without_an_album_has_no_link_in_the_card() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    assert!(!fixture.has(OPEN_OPERA));
}

#[test]
fn an_album_that_cannot_be_loaded_says_why() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(in_opera(bohemian())));
    fixture.click(OPEN_OPERA);
    fixture.send(Event::AlbumFailed {
        id: "opera".into(),
        message: "Spotify is not responding.".into(),
    });
    fixture.run_seconds(1.0);
    assert!(fixture.has("The album can't be shown"));
}

#[test]
fn an_album_takes_the_place_of_the_playlist_and_back_returns_to_it() {
    let mut fixture = with_three_playlists();
    fixture.play(playing(in_opera(bohemian())));
    fixture.click(&playlist_row(&favorites()));
    fixture.run_seconds(1.0);
    assert_eq!(fixture.open_playlist(), Some("Favorites"));

    fixture.click(OPEN_OPERA);
    fixture.send(Event::Album(opera()));
    fixture.run_seconds(1.0);
    assert_eq!(fixture.open_playlist(), None);
    assert!(fixture.has(OPERA_SONGS));

    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(fixture.open_playlist(), Some("Favorites"));
    assert!(!fixture.has(OPERA_SONGS));

    // Forward opens the album again, and loads it again.
    fixture.commands();
    fixture.press_with(Modifiers::COMMAND, Key::ArrowRight);
    assert!(fixture.has(OPERA_SONGS));
    assert!(fixture.has("1975 · 7 min"));
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadAlbum { id: "opera".into() }]
    );

    // A search replaces it.
    fixture.search("queen", vec![radio()]);
    fixture.run_seconds(1.0);
    assert!(!fixture.has(OPERA_SONGS));
}
