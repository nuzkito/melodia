//! «Back» and «Forward».

use crate::prelude::*;

#[test]
fn back_and_forward_go_through_the_playlists_opened() {
    let mut fixture = with_three_playlists();
    fixture.run_seconds(1.0);
    assert!(fixture.leftmost("Back").accesskit_node().is_disabled());
    for playlist in [favorites(), calm(), hits()] {
        fixture.click(&playlist_row(&playlist));
    }
    fixture.run_seconds(1.0);
    assert_eq!(fixture.open_playlist(), Some("Hits"));

    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(fixture.open_playlist(), Some("Calm"));
    fixture.click("Back");
    fixture.run_seconds(1.0);
    assert_eq!(fixture.open_playlist(), Some("Favorites"));
    // Before the first view, the guide.
    fixture.mouse_button(egui::PointerButton::Extra1);
    assert_eq!(fixture.open_playlist(), None);
    assert!(fixture.has("Keyboard shortcuts"));

    fixture.press_with(Modifiers::COMMAND, Key::ArrowRight);
    assert_eq!(fixture.open_playlist(), Some("Favorites"));
    fixture.click("Forward");
    fixture.run_seconds(1.0);
    assert_eq!(fixture.open_playlist(), Some("Calm"));
    fixture.mouse_button(egui::PointerButton::Extra2);
    assert_eq!(fixture.open_playlist(), Some("Hits"));
    assert!(fixture.leftmost("Forward").accesskit_node().is_disabled());
}

#[test]
fn going_back_to_a_search_restores_its_last_text() {
    let mut fixture = with_three_playlists();
    fixture.search("queen", vec![bohemian()]);
    fixture.click(&playlist_row(&favorites()));
    fixture.run_seconds(1.0);
    assert!(!fixture.has(&row(&bohemian())));

    // Its results are still there: there is no new search.
    fixture.commands();
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(fixture.open_playlist(), None);
    assert!(fixture.has(&row(&bohemian())));
    assert_eq!(fixture.commands(), vec![]);

    // The text typed last comes back, and the UI searches for it.
    fixture.click("Search");
    fixture.harness.get_by_label("Search").type_text(" live");
    fixture.run_seconds(0.75);
    fixture.click(&playlist_row(&calm()));
    fixture.commands();
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(fixture.open_playlist(), None);
    assert_eq!(
        fixture.commands(),
        vec![Command::Search {
            query: "queen live".into(),
            offset: 0
        }]
    );
    // Forward goes to the playlist again.
    fixture.press_with(Modifiers::COMMAND, Key::ArrowRight);
    assert_eq!(fixture.open_playlist(), Some("Calm"));
}

#[test]
fn playlists_that_are_gone_are_skipped_going_back() {
    let mut fixture = with_three_playlists();
    for playlist in [favorites(), calm(), hits()] {
        fixture.click(&playlist_row(&playlist));
    }
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
    ])));
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(fixture.open_playlist(), Some("Favorites"));
}
