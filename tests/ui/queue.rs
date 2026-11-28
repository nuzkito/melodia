//! The queue: its card, its order, drag and drop, and removals.

use crate::prelude::*;

#[test]
fn queue_tracks_play_from_the_button_beside_their_others_not_from_the_cover() {
    let mut fixture = queue_fixture();
    // Nothing covers the artwork: the ▶ is at the right, left of the ♥ and the ✕.
    let row = fixture
        .leftmost("Somebody to Love — Queen · A Day at the Races")
        .rect();
    let play = fixture.center_of("Play Somebody to Love");
    let remove = fixture.center_of("Remove Somebody to Love from the queue");
    assert!(play.x > row.center().x, "play: {play:?}, row: {row:?}");
    assert!(play.x < remove.x, "play: {play:?}, remove: {remove:?}");
    fixture.click("Play Somebody to Love");
    fixture.click("Play Killer Queen");
    assert_eq!(
        fixture.commands(),
        vec![
            Command::PlayFromQueue {
                position: QueuePosition::Next(1),
                uri: somebody().uri,
            },
            Command::PlayFromQueue {
                position: QueuePosition::Previous(0),
                uri: killer_queen().uri,
            },
        ]
    );
}

#[test]
fn the_current_track_card_has_the_controls() {
    let mut fixture = queue_fixture();
    for label in ["Previous", "Next", "Pause", "Volume", "Mute"] {
        assert_eq!(fixture.count(label), 1, "{label} in the card");
    }
    fixture.click_in_queue("Pause");
    assert_eq!(fixture.commands(), vec![Command::Pause]);
    // The button changes immediately, before the backend confirms.
    fixture.click_in_queue("Play");
    assert_eq!(fixture.commands(), vec![Command::Resume]);

    fixture.click_in_queue("Next");
    fixture.click_in_queue("Previous");
    fixture.click_in_queue("Mute");
    let seek = fixture
        .harness
        .get_all_by_label_contains("Position")
        .max_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
        .unwrap();
    assert!(seek.rect().center().x > fixture.center_of("Pause").x);
    seek.click();
    fixture.harness.run();

    let commands = fixture.commands();
    assert_eq!(
        commands[..3],
        [
            Command::Next,
            Command::Previous,
            Command::SetVolume { percent: 0 }
        ]
    );
    assert!(
        matches!(commands[3..], [Command::Seek { .. }]),
        "{commands:?}"
    );
}

#[test]
fn the_current_track_sticks_to_the_edges_while_scrolling() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    let many = |from: usize| -> Vec<Track> {
        (from..from + 20)
            .map(|i| track(&i.to_string(), &format!("Track {i}"), "Queen", "Hits"))
            .collect()
    };
    let (previous, next) = (many(100), many(200));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: previous.clone(),
        current: Some(bohemian()),
        next: next.clone(),
        edits: 0,
        next_locked: false,
    }));
    fixture.run_seconds(10.0);
    let card = row(&bohemian());
    let title_bottom = fixture.center_of("Queue").y + 20.0;

    // Far down the list: the card stays at the top.
    scroll_queue(&mut fixture, -3000.0);
    assert!(fixture.has(&row(next.last().unwrap())));
    assert!(!fixture.has(&row(&next[0])), "scrolled past");
    let pinned = fixture.leftmost(&card).rect();
    assert!(
        pinned.top() > title_bottom && pinned.top() < title_bottom + 20.0,
        "{pinned:?}"
    );
    fixture.click_in_queue("Pause");
    assert_eq!(fixture.commands(), vec![Command::Pause]);

    // At the top again: the card stays at the bottom.
    scroll_queue(&mut fixture, 6000.0);
    assert!(fixture.has(&row(&previous[0])));
    let pinned = fixture.leftmost(&card).rect();
    assert!(
        pinned.bottom() > 860.0 && pinned.bottom() <= 900.0,
        "{pinned:?}"
    );
}

#[test]
fn a_new_current_track_goes_to_the_top_of_the_queue() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    let previous: Vec<Track> = (100..120)
        .map(|i| track(&i.to_string(), &format!("Track {i}"), "Queen", "Hits"))
        .collect();
    let next = vec![best_friend(), somebody()];
    fixture.send(Event::Queue(QueueSnapshot {
        previous: previous.clone(),
        current: Some(bohemian()),
        next: next.clone(),
        edits: 0,
        next_locked: false,
    }));
    fixture.run_seconds(10.0);

    // With a long history and few upcoming tracks, the card is still at the top, under a small
    // part of the last played track. The next tracks show below it.
    let title_bottom = fixture.center_of("Queue").y + 20.0;
    let card = fixture.leftmost(&row(&bohemian())).rect();
    assert!(
        card.top() > title_bottom + 20.0 && card.top() < title_bottom + 60.0,
        "{card:?}"
    );
    assert!(fixture.has(&row(previous.last().unwrap())));
    assert!(!fixture.has(&row(&previous[previous.len() - 2])));
    for track in &next {
        assert!(fixture.center_of(&row(track)).y > card.bottom());
    }
}

#[test]
fn queue_tracks_can_be_reordered_by_dragging() {
    let mut fixture = queue_fixture();
    let from = fixture.center_of(&row(&best_friend()));
    // Below the middle of the last track: it goes to the end.
    let to = fixture.after(&row(&radio()));
    fixture.drag(from, to);
    assert!(
        fixture.has("It will go here"),
        "a slot shows where it will go"
    );

    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        // Positions count the full queue: Killer Queen, then the current track.
        vec![Command::EditQueue(QueueEdit::Move {
            from: 2,
            to: 4,
            uri: best_friend().uri,
        })]
    );
    assert!(!fixture.has("It will go here"));

    // The new order shows immediately, and an older snapshot does not undo it.
    let top = |fixture: &Fixture, track: &Track| fixture.center_of(&row(track)).y;
    let check_order = |fixture: &Fixture| {
        assert!(top(fixture, &somebody()) < top(fixture, &radio()));
        assert!(top(fixture, &radio()) < top(fixture, &best_friend()));
    };
    check_order(&fixture);
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: vec![best_friend(), somebody(), radio()],
        edits: 0,
        next_locked: false,
    }));
    check_order(&fixture);
}

#[test]
fn a_played_track_can_be_dragged_to_come_next_again() {
    let mut fixture = queue_fixture();
    // The played track is fully visible, so the list does not scroll by itself.
    scroll_queue(&mut fixture, 1000.0);
    let from = fixture.center_of(&row(&killer_queen()));
    // Below the middle of the card of the current track: immediately after it.
    let to = fixture.after(&row(&bohemian()));
    fixture.drag(from, to);
    assert!(fixture.has("It will go here"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Move {
            from: 0,
            to: 1,
            uri: killer_queen().uri,
        })]
    );
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&bohemian()) < top(&killer_queen()));
    assert!(top(&killer_queen()) < top(&best_friend()));
}

#[test]
fn an_upcoming_track_can_be_dragged_before_the_current_one() {
    let mut fixture = queue_fixture();
    // The played track is fully visible, so the list does not scroll by itself.
    scroll_queue(&mut fixture, 1000.0);
    let from = fixture.center_of(&row(&somebody()));
    let to = fixture.after(&row(&killer_queen()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Move {
            from: 3,
            to: 1,
            uri: somebody().uri,
        })]
    );
    // It counts as played.
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&killer_queen()) < top(&somebody()));
    assert!(top(&somebody()) < top(&bohemian()));
    fixture
        .harness
        .hover_at(fixture.center_of(&row(&somebody())));
    fixture.harness.run();
    fixture.click("Remove Somebody to Love from the queue");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::RemovePrevious {
            index: 1,
            uri: somebody().uri,
        })],
        "removed as a previous track"
    );
}

#[test]
fn the_current_track_can_be_dragged_past_the_upcoming_ones() {
    let mut fixture = queue_fixture();
    let from = fixture.card_grip(&bohemian());
    let card = fixture.leftmost(&row(&bohemian())).rect();
    fixture.drag(from, from);
    assert!(fixture.has("It will go here"), "it leaves a slot");
    // The same size as the card, not as a row.
    let slot = fixture.harness.get_by_label("It will go here").rect();
    assert!(slot.height() > card.height() - 16.0, "{slot:?} {card:?}");
    // The floating copy has the same size as the card. Two rows down, it passes the first two
    // upcoming tracks.
    let step = fixture.center_of(&row(&somebody())).y - fixture.center_of(&row(&best_friend())).y;
    let to = Pos2::new(from.x, from.y + 2.0 * step);
    fixture.harness.hover_at(to);
    fixture.harness.run();
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Move {
            from: 1,
            to: 3,
            uri: bohemian().uri,
        })]
    );
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&best_friend()) < top(&somebody()));
    assert!(top(&somebody()) < top(&bohemian()));
    assert!(top(&bohemian()) < top(&radio()));
}

#[test]
fn repeated_tracks_can_be_reordered_and_move_on() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![best_friend()],
        current: Some(bohemian()),
        next: vec![best_friend(), somebody(), best_friend()],
        edits: 0,
        next_locked: false,
    }));
    assert_eq!(copies_of(&fixture, &best_friend()).len(), 3);

    // The last copy goes before "Somebody to Love": that copy moves.
    let from = fixture
        .harness
        .get_all_by_label(&row(&best_friend()))
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .rect()
        .center();
    let to = fixture.before(&row(&somebody()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Move {
            from: 4,
            to: 3,
            uri: best_friend().uri,
        })]
    );
    let copies = copies_of(&fixture, &best_friend());
    let somebody_top = fixture.center_of(&row(&somebody())).y;
    assert_eq!(copies.len(), 3);
    assert!(copies[2] < somebody_top, "both upcoming copies come first");

    // The music goes to the next copy: all copies are still there, each in its position.
    fixture.send(Event::Playback(playing(best_friend())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![best_friend(), bohemian()],
        current: Some(best_friend()),
        next: vec![best_friend(), somebody()],
        edits: 1,
        next_locked: false,
    }));
    // The new card goes to the top: scroll up to also see the oldest copy.
    scroll_queue(&mut fixture, 3000.0);
    let copies = copies_of(&fixture, &best_friend());
    let bohemian_top = fixture.center_of(&row(&bohemian())).y;
    let somebody_top = fixture.center_of(&row(&somebody())).y;
    // The player column also shows the current copy.
    assert!(copies.len() >= 3);
    assert!(copies[0] < bohemian_top);
    assert!(copies.iter().filter(|top| **top > bohemian_top).count() >= 2);
    assert!(copies.iter().all(|top| *top < somebody_top));
}

#[test]
fn upcoming_and_previous_tracks_can_be_removed_from_the_queue() {
    let mut fixture = queue_fixture();
    assert!(
        !fixture.has("Remove Bohemian Rhapsody from the queue"),
        "not the current track"
    );

    fixture
        .harness
        .hover_at(fixture.center_of(&row(&somebody())));
    fixture.harness.run();
    fixture.click("Remove Somebody to Love from the queue");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Remove {
            index: 1,
            uri: somebody().uri,
        })]
    );
    // It goes immediately.
    assert!(!fixture.has(&row(&somebody())));
    assert!(fixture.has(&row(&radio())));

    fixture
        .harness
        .hover_at(fixture.center_of(&row(&killer_queen())));
    fixture.harness.run();
    fixture.click("Remove Killer Queen from the queue");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::RemovePrevious {
            index: 0,
            uri: killer_queen().uri,
        })]
    );
    // It goes immediately, and nothing stays before the current track.
    assert!(!fixture.has(&row(&killer_queen())));
    assert!(fixture.has(&row(&best_friend())));
}

#[test]
fn the_whole_queue_can_be_cleared() {
    let mut fixture = queue_fixture();
    fixture.click("Clear the queue");
    assert_eq!(fixture.commands(), vec![Command::ClearQueue]);
    // All tracks go immediately, and the music stops.
    for track in [killer_queen(), bohemian(), best_friend(), radio()] {
        assert!(!fixture.has(&row(&track)), "{} is still there", track.name);
    }
    assert!(fixture.has("The queue is empty"));
    assert!(!fixture.has("Clear the queue"), "nothing left to clear");

    // An older snapshot does not bring it back.
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: vec![best_friend()],
        edits: 0,
        next_locked: false,
    }));
    assert!(fixture.has("The queue is empty"));
}

#[test]
fn search_results_can_be_dropped_into_the_queue() {
    let mut fixture = queue_fixture();
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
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
            track: new.clone(),
        })]
    );
    // When the search closes, only the queued copy stays on the screen.
    fixture.click("Clear search");
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&best_friend()) < top(&new) && top(&new) < top(&somebody()));
}

#[test]
fn a_track_added_out_of_sight_says_where_it_went() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    let mut queue = long_queue();
    fixture.send(Event::Queue(queue.clone()));
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
    fixture.click("Add Innuendo to the queue");
    assert!(!fixture.has("Added below"));

    // It goes at the end, far below the visible tracks.
    queue.next.push(new.clone());
    fixture.send(Event::Queue(queue));
    assert!(fixture.has("Added below"));

    // The notice scrolls the list there, and goes away.
    fixture.click("Added below");
    fixture.harness.run();
    assert!(!fixture.has("Added below"));
    let view = fixture.center_of("Queue").y;
    assert!(fixture.center_of(&row(&new)).y > view);
    assert!(fixture.center_of(&row(&new)).y < 900.0);
}

#[test]
fn tracks_added_in_sight_need_no_notice() {
    let mut fixture = queue_fixture();
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new.clone()]);
    fixture.click("Add Innuendo to the queue");
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: vec![best_friend(), somebody(), radio(), new],
        edits: 0,
        next_locked: false,
    }));
    assert!(!fixture.has("Added below"));
}

#[test]
fn several_tracks_added_out_of_sight_are_counted() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    let mut queue = long_queue();
    fixture.send(Event::Queue(queue.clone()));
    let new = track("9", "Innuendo", "Queen", "Innuendo");
    fixture.search("innuendo", vec![new]);
    fixture.click("Add Innuendo to the queue");
    // As for a playlist in the queue: all its tracks arrive at the same time.
    queue.next.extend([best_friend(), somebody(), radio()]);
    fixture.send(Event::Queue(queue));
    assert!(fixture.has("3 tracks added below"));
}

#[test]
fn a_track_dropped_on_the_empty_queue_plays() {
    let mut fixture = Fixture::logged_in();
    fixture.search("queen", vec![somebody()]);
    fixture.commands();

    let from = fixture.center_of(&row(&somebody()));
    let to = fixture.center_of("The queue is empty");
    fixture.drag(from, to);
    assert!(fixture.has("Drop it here to play it"));
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Insert {
            index: 0,
            track: somebody(),
        })]
    );
}

#[test]
fn dropping_outside_the_queue_changes_nothing() {
    let mut fixture = queue_fixture();
    let from = fixture.center_of(&row(&best_friend()));
    // The middle column, with nothing open in it.
    let outside = fixture.center_of("Search") + vec2(0.0, 200.0);
    fixture.drag(from, outside);
    fixture.drop_at(outside);
    assert!(fixture.commands().is_empty());
    let top = |track: &Track| fixture.center_of(&row(track)).y;
    assert!(top(&best_friend()) < top(&somebody()));
}

#[test]
fn a_track_on_its_way_cannot_be_moved_or_overtaken() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: vec![best_friend(), somebody(), radio()],
        edits: 0,
        next_locked: true,
    }));

    assert!(
        !fixture.has("Remove You're My Best Friend from the queue"),
        "nor can it be removed"
    );
    // The app already sent it to Spotify's queue: it does not move…
    let locked = fixture.center_of(&row(&best_friend()));
    let below = fixture.after(&row(&radio()));
    fixture.drag(locked, below);
    fixture.drop_at(below);
    assert!(fixture.commands().is_empty());

    // …and nothing goes before it: a track dropped at the top goes second.
    let from = fixture.center_of(&row(&radio()));
    let top = fixture.center_of(&row(&best_friend())) - vec2(0.0, 25.0);
    fixture.drag(from, top);
    fixture.drop_at(top);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditQueue(QueueEdit::Move {
            from: 4,
            to: 3,
            uri: radio().uri,
        })]
    );

    // The current track also does not move: the track sent to Spotify must follow it.
    let card = fixture.card_grip(&bohemian());
    let below = fixture.after(&row(&radio()));
    fixture.drag(card, below);
    fixture.drop_at(below);
    assert!(fixture.commands().is_empty());
}
