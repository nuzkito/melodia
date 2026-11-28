//! The hearts of «Liked Songs».

use crate::prelude::*;

#[test]
fn songs_can_be_saved_to_liked_songs() {
    let mut fixture = open_favorites(vec![bohemian()]);
    // The UI asks one time about each song that shows.
    assert_eq!(fixture.liked_checks(), vec![bohemian().uri]);
    fixture.send(Event::LikedStates(vec![(bohemian().uri, false)]));
    fixture.run_seconds(0.75);
    assert!(fixture.liked_checks().is_empty());

    fixture.click("Save Bohemian Rhapsody to Liked Songs");
    assert_eq!(
        fixture.commands(),
        vec![Command::SetLiked {
            track: bohemian(),
            liked: true
        }]
    );
    // The heart fills immediately, and an older answer does not empty it.
    assert!(fixture.has("Remove Bohemian Rhapsody from Liked Songs"));
    fixture.send(Event::LikedStates(vec![(bohemian().uri, false)]));
    assert!(fixture.has("Remove Bohemian Rhapsody from Liked Songs"));

    fixture.click("Remove Bohemian Rhapsody from Liked Songs");
    assert_eq!(
        fixture.commands(),
        vec![Command::SetLiked {
            track: bohemian(),
            liked: false
        }]
    );
    assert!(fixture.has("Save Bohemian Rhapsody to Liked Songs"));
}

#[test]
fn liked_songs_show_their_heart_in_every_list() {
    let mut fixture = queue_fixture();
    assert!(fixture.has(&format!("Save {} to Liked Songs", best_friend().name)));
    fixture.search("queen", vec![bohemian()]);
    fixture.send(Event::LikedStates(vec![(bohemian().uri, true)]));
    assert!(fixture.has("Remove Bohemian Rhapsody from Liked Songs"));
    // Local files have no heart.
    let mut local = bohemian();
    local.uri = "spotify:local:Queen::Bohemian+Rhapsody:354".into();
    let mut fixture = Fixture::logged_in();
    fixture.search("queen", vec![local]);
    assert!(!fixture.has("Save Bohemian Rhapsody to Liked Songs"));
    assert!(!fixture.has("Remove Bohemian Rhapsody from Liked Songs"));
}

#[test]
fn a_like_that_spotify_rejects_goes_back() {
    let mut fixture = open_favorites(vec![bohemian()]);
    fixture.send(Event::LikedStates(vec![(bohemian().uri, false)]));
    fixture.click("Save Bohemian Rhapsody to Liked Songs");
    fixture.send(Event::LikedChanged {
        uri: bohemian().uri,
        liked: false,
    });
    assert!(fixture.has("Save Bohemian Rhapsody to Liked Songs"));
}

#[test]
fn without_the_permission_the_heart_waits_for_the_new_login() {
    let mut fixture = open_favorites(vec![bohemian()]);
    fixture.send(Event::LikedNeedsReauth);
    fixture.click("Save Bohemian Rhapsody to Liked Songs");
    assert_eq!(
        fixture.commands(),
        vec![Command::SetLiked {
            track: bohemian(),
            liked: true
        }]
    );
    assert!(fixture.has("Save Bohemian Rhapsody to Liked Songs"));
    // The backend saves it when the account is connected again.
    fixture.send(Event::LikedChanged {
        uri: bohemian().uri,
        liked: true,
    });
    assert!(fixture.has("Remove Bohemian Rhapsody from Liked Songs"));
}

#[test]
fn the_song_playing_can_be_saved_to_liked_songs_from_its_card() {
    // Bohemian Rhapsody plays: it is only in the card, not in a row.
    let mut fixture = queue_fixture();
    fixture.send(Event::LikedStates(vec![(bohemian().uri, false)]));
    assert_eq!(fixture.count("Save Bohemian Rhapsody to Liked Songs"), 1);
    fixture.click("Save Bohemian Rhapsody to Liked Songs");
    assert_eq!(
        fixture.commands(),
        vec![Command::SetLiked {
            track: bohemian(),
            liked: true
        }]
    );
    assert!(fixture.has("Remove Bohemian Rhapsody from Liked Songs"));
}
