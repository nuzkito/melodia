//! The search box and its results.

use crate::prelude::*;

#[test]
fn slash_focuses_the_search_box_without_typing_itself() {
    let mut fixture = Fixture::logged_in();
    // A real key push arrives as a key and as text in the same frame.
    for pressed in [true, false] {
        fixture.harness.event(egui::Event::Key {
            key: Key::Slash,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        if pressed {
            fixture.harness.event(egui::Event::Text("/".into()));
        }
    }
    fixture.harness.run();

    let field = fixture.leftmost("Search");
    assert!(field.is_focused());
    assert_eq!(field.value().as_deref().unwrap_or(""), "");
}

#[test]
fn search_is_debounced_and_results_can_be_played_or_queued() {
    let mut fixture = Fixture::logged_in();
    fixture.click("Search");
    fixture.harness.get_by_label("Search").type_text("queen");
    fixture.harness.step();
    assert!(fixture.commands().is_empty(), "waits until typing stops");

    // In the harness, the time moves forward 0.25 s at each step.
    fixture.run_seconds(0.75);
    assert_eq!(
        fixture.commands(),
        vec![Command::Search {
            query: "queen".into(),
            offset: 0
        }]
    );

    let results = vec![
        bohemian(),
        track("3", "Somebody to Love", "Queen", "A Day at the Races"),
    ];
    fixture.send(Event::SearchResults(SearchPage {
        query: "queen".into(),
        offset: 0,
        tracks: results.clone(),
        total: 25,
        ..Default::default()
    }));
    assert!(fixture.has("Somebody to Love — Queen · A Day at the Races"));

    fixture.click("Add Somebody to Love to the queue");
    fixture.click("Play Somebody to Love");
    fixture.click("Show more results");
    assert_eq!(
        fixture.commands(),
        vec![
            Command::AddToQueue {
                track: results[1].clone()
            },
            Command::PlayTrack {
                track: results[1].clone(),
            },
            Command::Search {
                query: "queen".into(),
                offset: 2
            },
        ]
    );
}

#[test]
fn stale_search_results_are_ignored() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::SearchResults(SearchPage {
        query: "nobody asked".into(),
        offset: 0,
        tracks: vec![bohemian()],
        total: 1,
        ..Default::default()
    }));
    assert!(!fixture.has("Bohemian Rhapsody — Queen · A Night at the Opera"));
}

#[test]
fn search_results_can_be_chosen_with_the_arrow_keys() {
    let mut fixture = Fixture::logged_in();
    let results = vec![bohemian(), somebody(), radio()];
    fixture.search("queen", results.clone());
    fixture.commands();

    fixture.press(Key::ArrowDown);
    fixture.press(Key::ArrowDown);
    assert!(fixture.is_selected(&row(&somebody())));
    assert!(!fixture.is_selected(&row(&bohemian())));
    fixture.press(Key::Enter);
    // The search box keeps the focus, so the highlight can move.
    assert!(fixture.leftmost("Search").is_focused());
    fixture.press(Key::ArrowUp);
    fixture.press(Key::Enter);
    // Up from the first result goes back to the text: Enter plays nothing.
    fixture.press(Key::ArrowUp);
    assert!(!fixture.is_selected(&row(&bohemian())));
    fixture.press(Key::Enter);
    assert_eq!(
        fixture.commands(),
        vec![
            Command::PlayTrack {
                track: results[1].clone(),
            },
            Command::PlayTrack {
                track: results[0].clone(),
            },
        ]
    );
}

#[test]
fn typing_again_drops_the_highlighted_result() {
    let mut fixture = Fixture::logged_in();
    fixture.search("queen", vec![bohemian(), somebody()]);
    fixture.press(Key::ArrowDown);
    assert!(fixture.is_selected(&row(&bohemian())));
    fixture.harness.get_by_label("Search").type_text("s");
    fixture.harness.run();
    assert!(!fixture.is_selected(&row(&bohemian())));
}

#[test]
fn the_arrow_keys_load_more_results_at_the_end() {
    let mut fixture = Fixture::logged_in();
    fixture.click("Search");
    fixture.harness.get_by_label("Search").type_text("queen");
    fixture.run_seconds(0.75);
    fixture.send(Event::SearchResults(SearchPage {
        query: "queen".into(),
        offset: 0,
        tracks: vec![bohemian(), somebody()],
        total: 25,
        ..Default::default()
    }));
    fixture.commands();
    fixture.press(Key::ArrowDown);
    assert!(fixture.commands().is_empty());
    // On the last result, one time: the request for the next page is already sent.
    fixture.press(Key::ArrowDown);
    fixture.press(Key::ArrowDown);
    assert_eq!(
        fixture.commands(),
        vec![Command::Search {
            query: "queen".into(),
            offset: 2
        }]
    );
}

#[test]
fn search_results_fill_the_middle_column() {
    let mut fixture = queue_fixture();
    fixture.search("queen", vec![somebody()]);
    fixture.run_seconds(10.0);
    // In the results and in the queue.
    assert_eq!(fixture.count(&row(&somebody())), 2);
    let results = fixture.leftmost(&row(&somebody())).rect();
    let search = fixture.center_of("Search");
    assert!(results.left() < search.x && results.right() > search.x);
    // The controls stay in the queue card.
    fixture.commands();
    fixture.click("Pause");
    fixture.click("Next");
    assert_eq!(fixture.commands(), vec![Command::Pause, Command::Next]);

    fixture.click("Clear search");
    fixture.run_seconds(10.0);
    assert_eq!(fixture.count(&row(&somebody())), 1);
}

#[test]
fn searching_also_finds_artists_and_albums_that_open_on_a_click() {
    let mut fixture = Fixture::logged_in();
    fixture.click("Search");
    fixture.harness.get_by_label("Search").type_text("queen");
    fixture.run_seconds(0.75);
    fixture.send(Event::SearchResults(SearchPage {
        query: "queen".into(),
        artists: vec![ArtistHit {
            id: "queen".into(),
            name: "Queen".into(),
            cover: None,
        }],
        albums: vec![AlbumHit {
            release: Release {
                id: "opera".into(),
                name: "Queen II".into(),
                kind: ReleaseKind::Album,
                release_date: "1975-11-21".into(),
                total_tracks: 12,
                cover: None,
            },
            artists: vec!["Queen".into()],
        }],
        tracks: vec![bohemian()],
        total: 1,
        ..Default::default()
    }));
    fixture.run_seconds(1.0);
    fixture.commands();
    // Each item tells what it is. The album also tells its artist.
    assert!(fixture.has("Queen — Artist"));
    assert!(fixture.has("Queen II — Album · Queen"));

    fixture.click("Queen II — Album · Queen");
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadAlbum { id: "opera".into() }]
    );
    fixture.run_seconds(1.0);
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    fixture.run_seconds(1.0);
    fixture.commands();

    fixture.click("Queen — Artist");
    assert_eq!(
        fixture.commands(),
        vec![Command::LoadArtist { id: "queen".into() }]
    );

    // The songs still play from their own position in the list.
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    fixture.run_seconds(1.0);
    fixture.commands();
    fixture.click("Play Bohemian Rhapsody");
    assert_eq!(
        fixture.commands(),
        vec![Command::PlayTrack { track: bohemian() }]
    );
}

#[test]
fn the_search_result_that_best_matches_the_query_goes_first() {
    let mut fixture = Fixture::logged_in();
    fixture.click("Search");
    fixture
        .harness
        .get_by_label("Search")
        .type_text("bohemian rhapsody");
    fixture.run_seconds(0.75);
    fixture.send(Event::SearchResults(SearchPage {
        query: "bohemian rhapsody".into(),
        artists: vec![ArtistHit {
            id: "queen".into(),
            name: "Queen".into(),
            cover: None,
        }],
        tracks: vec![bohemian()],
        total: 1,
        ..Default::default()
    }));
    fixture.run_seconds(1.0);
    fixture.commands();
    // The song is the first result, so ↓ + Enter plays it.
    fixture.press(Key::ArrowDown);
    fixture.press(Key::Enter);
    assert_eq!(
        fixture.commands(),
        vec![Command::PlayTrack { track: bohemian() }]
    );
}
