//! The player controls, the keyboard shortcuts, the volume and the empty states.

use crate::prelude::*;

#[test]
fn explicit_songs_show_the_explicit_badge() {
    let mut fixture = Fixture::logged_in();
    let explicit = Track {
        explicit: true,
        ..track("e", "Fat Bottomed Girls", "Queen", "Jazz")
    };
    fixture.send(Event::Playback(playing(explicit.clone())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![],
        current: Some(explicit),
        next: vec![
            Track {
                explicit: true,
                ..somebody()
            },
            radio(),
        ],
        edits: 0,
        next_locked: false,
    }));

    // The heart of the card and of the explicit row, not of Radio Ga Ga.
    assert_eq!(fixture.count("Explicit"), 2);
}

#[test]
fn the_current_track_shows_in_the_queue_card() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));

    assert!(fixture.has("Bohemian Rhapsody — Queen · A Night at the Opera"));
}

#[test]
fn nothing_playing_shows_a_hint() {
    let fixture = Fixture::logged_in();
    assert!(fixture.has("The queue is empty"));
}

#[test]
fn the_empty_middle_column_shows_a_guide() {
    let mut fixture = Fixture::logged_in();
    fixture.run_seconds(7.5);
    assert!(fixture.has("Keyboard shortcuts"));
    assert!(fixture.has("Play or pause"));
    assert!(fixture.has("Volume, over the slider"));
    assert!(fixture.has("Drag and drop"));

    // Search results replace it.
    fixture.search("queen", vec![bohemian()]);
    fixture.run_seconds(7.5);
    assert!(!fixture.has("Keyboard shortcuts"));

    // The tracks of an open playlist also replace it.
    let mut fixture = open_favorites(vec![bohemian()]);
    fixture.run_seconds(7.5);
    assert!(!fixture.has("Keyboard shortcuts"));
}

#[test]
fn keyboard_shortcuts_control_the_music() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.commands();

    // The music pauses immediately, so the second Space resumes it.
    fixture.press(Key::Space);
    fixture.press(Key::Space);
    let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    fixture.press_with(ctrl_shift, Key::ArrowRight);
    fixture.press_with(ctrl_shift, Key::ArrowLeft);
    // From 70 %, in steps of 10.
    fixture.press_with(Modifiers::COMMAND, Key::ArrowUp);
    fixture.press_with(Modifiers::COMMAND, Key::ArrowDown);
    assert_eq!(
        fixture.commands(),
        vec![
            Command::Pause,
            Command::Resume,
            Command::Next,
            Command::Previous,
            Command::SetVolume { percent: 80 },
            Command::SetVolume { percent: 70 },
        ]
    );

    // Ctrl alone navigates.
    fixture.press_with(Modifiers::COMMAND, Key::ArrowRight);
    fixture.press_with(Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(fixture.commands(), vec![]);

    // Ctrl+F goes to the search box. There, Space is text, not «Pause».
    fixture.press_with(Modifiers::COMMAND, Key::F);
    assert!(fixture.leftmost("Search").is_focused());
    fixture.press(Key::Space);
    assert_eq!(fixture.commands(), vec![]);
}

#[test]
fn the_queue_shows_the_previous_current_and_next_tracks() {
    let mut fixture = Fixture::logged_in();
    let current = bohemian();
    fixture.send(Event::Playback(playing(current.clone())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![track("0", "Killer Queen", "Queen", "Sheer Heart Attack")],
        current: Some(current),
        next: vec![track(
            "2",
            "You're My Best Friend",
            "Queen",
            "A Night at the Opera",
        )],
        edits: 0,
        next_locked: false,
    }));

    for label in [
        "Killer Queen — Queen · Sheer Heart Attack",
        "Bohemian Rhapsody — Queen · A Night at the Opera",
        "You're My Best Friend — Queen · A Night at the Opera",
    ] {
        assert!(fixture.has(label), "missing {label}");
    }
    for label in ["PREVIOUS", "NOW PLAYING", "UP NEXT"] {
        assert!(!fixture.has(label), "unexpected {label}");
    }
}

#[test]
fn a_track_with_the_keyboard_focus_plays_with_enter() {
    let mut fixture = queue_fixture();
    fixture.leftmost(&row(&somebody())).focus();
    fixture.harness.run();
    fixture.press(Key::Enter);
    assert_eq!(
        fixture.commands(),
        vec![Command::PlayFromQueue {
            position: QueuePosition::Next(1),
            uri: somebody().uri,
        }]
    );
}

#[test]
fn a_playlist_with_the_keyboard_focus_opens_with_enter() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.commands();
    fixture.leftmost(&playlist_row(&favorites())).focus();
    fixture.harness.run();
    fixture.press(Key::Enter);
    assert!(fixture.commands().iter().any(
        |c| matches!(c, Command::LoadPlaylistTracks { playlist } if playlist.id == favorites().id)
    ),);
}

#[test]
fn buttons_can_be_pressed_with_the_keyboard() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.commands();
    fixture.leftmost("Pause").focus();
    fixture.harness.run();
    fixture.press(Key::Enter);
    assert_eq!(fixture.commands(), vec![Command::Pause]);
}

#[test]
fn volume_can_be_changed_and_muted() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));

    // The middle of the slider.
    fixture.click("Volume");
    assert_eq!(fixture.commands(), vec![Command::SetVolume { percent: 50 }]);
    fixture.click("Mute");
    assert_eq!(fixture.commands(), vec![Command::SetVolume { percent: 0 }]);
    fixture.click("Unmute");
    assert_eq!(fixture.commands(), vec![Command::SetVolume { percent: 50 }]);
}

#[test]
fn ctrl_and_the_mouse_wheel_change_the_volume() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));

    // From 70 %: two notches up, then one down.
    let slider = fixture.center_of("Volume");
    wheel_at(&mut fixture, slider, 80.0, Modifiers::COMMAND);
    let commands = fixture.commands();
    assert_eq!(commands.last(), Some(&Command::SetVolume { percent: 80 }));
    assert!(
        commands
            .iter()
            .all(|c| matches!(c, Command::SetVolume { .. })),
        "{commands:?}"
    );
    wheel_at(&mut fixture, slider, -40.0, Modifiers::COMMAND);
    assert_eq!(
        fixture.commands().last(),
        Some(&Command::SetVolume { percent: 75 })
    );
}

#[test]
fn the_mouse_wheel_without_ctrl_leaves_the_volume_alone() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.commands();

    let slider = fixture.center_of("Volume");
    wheel_at(&mut fixture, slider, 80.0, Modifiers::NONE);
    let commands = fixture.commands();
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, Command::SetVolume { .. })),
        "{commands:?}"
    );
}

#[test]
fn a_narrow_queue_shows_only_the_speaker_of_the_volume() {
    let mut fixture = Fixture::logged_in();
    fixture.harness.set_size(vec2(880.0, 600.0));
    fixture.send(Event::Playback(playing(bohemian())));
    fixture.send(Event::Queue(QueueSnapshot {
        current: Some(bohemian()),
        next: vec![killer_queen(), somebody()],
        ..QueueSnapshot::default()
    }));

    // There is no slider: the speaker fits after «Next».
    assert_eq!(fixture.count("Volume"), 0);
    let speaker = fixture.harness.get_by_label("Mute").rect();
    let next = fixture.leftmost("Next").rect();
    let pause = fixture.leftmost("Pause").rect();
    for other in [next, pause] {
        assert!(!speaker.intersects(other), "{speaker:?} {other:?}");
    }
    assert!(next.right() < speaker.left());

    // The upcoming tracks show under the card, in the window.
    let upcoming = fixture
        .harness
        .get_by_label("Killer Queen — Queen · Sheer Heart Attack")
        .rect();
    assert!(upcoming.top() > pause.bottom() && upcoming.bottom() < 600.0);

    // Ctrl + wheel over the speaker still changes the volume.
    wheel_at(&mut fixture, speaker.center(), 40.0, Modifiers::COMMAND);
    assert_eq!(
        fixture.commands().last(),
        Some(&Command::SetVolume { percent: 75 })
    );
}

#[test]
fn an_empty_queue_shows_an_empty_card_without_skipping() {
    let mut fixture = Fixture::logged_in();
    let mut idle = PlaybackSnapshot::idle();
    idle.device = Some(device("pc", "My PC", "Computer", true));
    fixture.send(Event::Playback(idle));

    assert!(fixture.has("The queue is empty"));
    assert!(fixture.has("Nothing playing — Pick a song to get started"));
    for label in ["Previous", "Next", "Play"] {
        fixture.click(label);
    }
    assert!(fixture.commands().is_empty());

    // The volume and the device picker still work.
    fixture.click("Volume");
    assert!(matches!(
        fixture.commands().as_slice(),
        [Command::SetVolume { .. }]
    ));
    fixture.click("Device: My PC");
    assert_eq!(fixture.commands(), vec![Command::RefreshDevices]);
}
