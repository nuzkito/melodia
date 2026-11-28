//! The top bar: the device picker, the three-dot menu, the update notice and the
//! toasts.

use crate::prelude::*;

/// The age of the device list when the UI reads it again (`REFRESH_EVERY` in
/// `ui/devices.rs`).
const DEVICE_LIST_AGE: f64 = 10.0;

#[test]
fn the_device_picker_sits_just_left_of_the_three_dot_menu_with_the_device_name() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));

    let device = fixture.harness.get_by_label("Device: My PC").rect();
    let menu = fixture.harness.get_by_label("More options").rect();
    assert!((device.right() - menu.left()).abs() < 0.5);
    assert!((device.top() - menu.top()).abs() < 0.5);
    assert!(
        device.width() > menu.width() + 20.0,
        "the button grows to the left to show «My PC»"
    );
    // It is not in the card of the current track now.
    let volume = fixture.harness.get_by_label("Mute").rect();
    assert!(device.bottom() < volume.top());
}

#[test]
fn the_three_dot_menu_shows_the_user_and_the_version_and_logs_out() {
    let mut fixture = Fixture::logged_in();
    let version = concat!("Melodia ", env!("CARGO_PKG_VERSION"));
    for label in ["Nuria", version, "Log out"] {
        assert!(!fixture.has(label), "{label} shows before the menu opens");
    }
    fixture.click("More options");
    for label in ["Nuria", version, "Log out"] {
        assert!(fixture.has(label), "{label} is not in the menu");
    }

    fixture.click("Log out");
    assert_eq!(fixture.commands(), vec![Command::Logout]);
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: Some(CLIENT_ID.into()),
        redirect_uri: REDIRECT_URI.into(),
        error: None,
    }));
    assert!(fixture.has("Connect to Spotify"));
    assert!(!fixture.has("Nuria"));
}

#[test]
fn a_new_version_is_announced_and_downloaded_from_the_three_dot_menu() {
    let mut fixture = Fixture::logged_in();
    fixture.click("More options");
    assert!(!fixture.has("Download Melodia 0.2.0"));
    fixture.click("More options");

    fixture.send(Event::UpdateAvailable(AvailableUpdate {
        version: "0.2.0".into(),
        url: "https://example.com/melodia".into(),
    }));
    let toasts: Vec<String> = fixture
        .harness
        .state()
        .toast_messages()
        .map(str::to_owned)
        .collect();
    assert_eq!(toasts, ["Melodia 0.2.0 is available"]);

    fixture.click("More options");
    // Under the version of the app.
    let version = fixture.center_of(concat!("Melodia ", env!("CARGO_PKG_VERSION")));
    assert!(fixture.center_of("Download Melodia 0.2.0").y > version.y);
    // As small as the version line, not a full menu row.
    assert!(fixture.leftmost("Download Melodia 0.2.0").rect().height() <= 24.0);
    fixture.leftmost("Download Melodia 0.2.0").click();
    assert_eq!(opened_urls(&mut fixture), ["https://example.com/melodia"]);
    // The menu closed.
    assert!(!fixture.has("Log out"));
    // It stays in the menu.
    fixture.click("More options");
    assert!(fixture.has("Download Melodia 0.2.0"));
}

#[test]
fn a_new_version_shows_an_update_button_left_of_the_menu_that_opens_the_download() {
    let mut fixture = Fixture::logged_in();
    assert!(!fixture.has("Update"));

    fixture.send(Event::UpdateAvailable(AvailableUpdate {
        version: "0.2.0".into(),
        url: "https://example.com/melodia".into(),
    }));
    fixture.run_seconds(0.5);
    let update = fixture.leftmost("Update").rect();
    let menu = fixture.leftmost("More options").rect();
    assert!(update.right() <= menu.left());
    assert!((update.center().y - menu.center().y).abs() < 1.0);
    // The device picker moves left to make space.
    let devices = fixture
        .harness
        .get_all_by_label_contains("Device: ")
        .next()
        .expect("the device picker")
        .rect();
    assert!(devices.right() <= update.left());

    fixture.leftmost("Update").click();
    assert_eq!(opened_urls(&mut fixture), ["https://example.com/melodia"]);
}

#[test]
fn the_changelog_opens_from_the_three_dot_menu_and_closes() {
    let mut fixture = Fixture::logged_in();
    assert!(!fixture.has("This is the first published version of Melodia!"));
    fixture.click("More options");
    fixture.click("Changelog");
    fixture.run_seconds(2.5);
    assert!(fixture.has("This is the first published version of Melodia!"));
    assert!(fixture.has("0.1.0 · 2026-11-02"));
    // The menu closed when the dialog opened.
    assert!(!fixture.has("Log out"));
    fixture.click("Close");
    fixture.run_seconds(2.5);
    assert!(!fixture.has("This is the first published version of Melodia!"));
}

#[test]
fn devices_can_be_selected() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.send(Event::Devices(vec![
        device("pc", "My PC", "Computer", true),
        device("phone", "Phone", "Smartphone", false),
    ]));

    fixture.click("Device: My PC");
    assert_eq!(fixture.commands(), vec![Command::RefreshDevices]);
    fixture.click("Phone");
    assert_eq!(
        fixture.commands(),
        vec![Command::TransferPlayback {
            device_id: "phone".into()
        }]
    );
}

#[test]
fn the_device_list_is_read_again_only_while_the_picker_is_open() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.send(Event::Devices(vec![device(
        "pc", "My PC", "Computer", true,
    )]));
    fixture.click("Device: My PC");
    assert_eq!(fixture.commands(), vec![Command::RefreshDevices]);

    fixture.pass_seconds(DEVICE_LIST_AGE + FRAME_SECONDS);
    assert_eq!(fixture.commands(), vec![Command::RefreshDevices]);

    fixture.press(Key::Escape);
    fixture.pass_seconds(DEVICE_LIST_AGE + FRAME_SECONDS);
    assert!(fixture.commands().is_empty());
}

#[test]
fn reopening_the_device_picker_soon_does_not_read_the_list_again() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.send(Event::Devices(vec![device(
        "pc", "My PC", "Computer", true,
    )]));
    fixture.click("Device: My PC");
    assert_eq!(fixture.commands(), vec![Command::RefreshDevices]);

    // Closed and opened again immediately: the list that the UI read still shows.
    fixture.press(Key::Escape);
    fixture.click("Device: My PC");
    assert!(fixture.commands().is_empty());

    // 10 s after the read, the UI reads it again when it opens.
    fixture.press(Key::Escape);
    fixture.pass_seconds(DEVICE_LIST_AGE + FRAME_SECONDS);
    assert!(fixture.commands().is_empty());
    fixture.click("Device: My PC");
    assert_eq!(fixture.commands(), vec![Command::RefreshDevices]);
}

#[test]
fn a_notice_of_the_backend_shows_as_a_toast() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Toast(Toast {
        kind: ToastKind::Success,
        message: "“Bohemian Rhapsody” added to the queue".into(),
    }));
    let toasts: Vec<String> = fixture
        .harness
        .state()
        .toast_messages()
        .map(str::to_owned)
        .collect();
    assert_eq!(toasts, ["“Bohemian Rhapsody” added to the queue"]);
}

#[test]
fn the_in_app_player_is_offered_in_the_device_picker() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));

    fixture.click("Device: My PC");
    fixture.click("Play in this app");
    assert_eq!(
        fixture.commands(),
        vec![Command::RefreshDevices, Command::StartWebPlayer]
    );

    // Old sessions do not have the `streaming` permission.
    fixture.send(Event::WebPlayer(WebPlayerStatus::NeedsReauth));
    fixture.click("Reconnect");
    assert_eq!(fixture.commands(), vec![Command::ReauthorizeWebPlayer]);
}

#[test]
fn the_errors_of_the_in_app_player_are_explained_and_can_be_retried() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.send(Event::WebPlayer(WebPlayerStatus::Failed(
        "Widevine not available.".into(),
    )));

    fixture.click("Device: My PC");
    assert!(fixture.has("Widevine not available. Click to try again."));
    fixture.commands();
    fixture.click("Play in this app");
    assert_eq!(fixture.commands(), vec![Command::StartWebPlayer]);
}

#[test]
fn the_device_picker_shows_no_name_while_playing_in_this_app() {
    let mut fixture = Fixture::logged_in();
    let mut playback = playing(bohemian());
    playback.device = Some(device("web", DEVICE_NAME, "Computer", true));
    fixture.play(playback);

    let device = fixture.harness.get_by_label("Device: This app").rect();
    let menu = fixture.harness.get_by_label("More options").rect();
    assert!((device.width() - menu.width()).abs() < 0.5);
}

#[test]
fn the_active_in_app_player_is_not_listed_two_times() {
    let mut fixture = Fixture::logged_in();
    let web = device("web", DEVICE_NAME, "Computer", true);
    let mut playback = playing(bohemian());
    playback.device = Some(web.clone());
    fixture.play(playback);
    fixture.send(Event::WebPlayer(WebPlayerStatus::Ready {
        device_id: "web".into(),
    }));
    fixture.send(Event::Devices(vec![
        web,
        device("pc", "My PC", "Computer", false),
    ]));

    fixture.click("Device: This app");
    assert!(fixture.has("Play in this app"));
    assert!(fixture.has("My PC"));
    assert!(
        !fixture.has(DEVICE_NAME),
        "the SDK's device is the «Play in this app» row"
    );
}

#[test]
fn a_maximized_window_gives_the_extra_width_to_the_middle_column() {
    let mut fixture = Fixture::logged_in();
    fixture.play(playing(bohemian()));
    fixture.harness.set_size(vec2(1920.0, 1000.0));
    fixture.harness.run();

    let search = fixture.leftmost("Search").rect();
    let volume = fixture.leftmost("Volume").rect();
    // «Back» and «Forward» use a small part of it, on the left.
    assert!(search.width() > 700.0, "search: {search:?}");
    assert!(volume.width() < 600.0, "volume: {volume:?}");
    // The queue goes to the right edge of the window.
    assert!(volume.right() > 1800.0, "volume: {volume:?}");
}

#[test]
fn music_playing_on_another_device_hides_the_player_until_it_is_brought_back() {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::WebPlayer(WebPlayerStatus::Ready {
        device_id: "web".into(),
    }));
    fixture.play(playing(bohemian()));
    assert!(fixture.has("Pause"));

    // The backend clears the queue and tells where the music went.
    fixture.send(Event::Playback(PlaybackSnapshot::idle()));
    fixture.send(Event::Queue(QueueSnapshot::default()));
    fixture.send(Event::PlayingElsewhere(Some(device(
        "phone",
        "Nuria's phone",
        "Smartphone",
        true,
    ))));
    assert!(fixture.has("Playing on Nuria's phone"));
    assert!(fixture.has("Device: Nuria's phone"));
    // There is no player: the app cannot control the music on that device.
    for label in [
        "Play",
        "Pause",
        "Next",
        "Previous",
        "Volume",
        "The queue is empty",
    ] {
        assert!(!fixture.has(label), "{label} is shown");
    }
    let _ = fixture.commands();
    fixture.harness.key_press(Key::Space);
    fixture
        .harness
        .key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::ArrowRight);
    fixture.harness.run();
    assert!(fixture.commands().is_empty());

    // «Play here» brings the music to this app's player.
    fixture.click("Play here");
    assert_eq!(fixture.commands(), vec![Command::StartWebPlayer]);
    fixture.send(Event::PlayingElsewhere(None));
    fixture.play(playing(bohemian()));
    assert!(!fixture.has("Playing on Nuria's phone"));
    assert!(fixture.has("Pause"));
}

#[test]
fn play_here_asks_for_the_permission_or_is_not_offered_if_this_app_cannot_play() {
    let mut fixture = Fixture::logged_in();
    let phone = device("phone", "Nuria's phone", "Smartphone", true);
    fixture.send(Event::PlayingElsewhere(Some(phone)));
    fixture.send(Event::WebPlayer(WebPlayerStatus::NeedsReauth));
    fixture.click("Play here");
    assert_eq!(fixture.commands(), vec![Command::ReauthorizeWebPlayer]);

    fixture.send(Event::WebPlayer(WebPlayerStatus::Unavailable(
        "Only available on Windows.".into(),
    )));
    assert!(fixture.has("Playing on Nuria's phone"));
    assert!(!fixture.has("Play here"));
}

#[test]
fn volume_is_disabled_when_the_device_does_not_allow_it() {
    let mut fixture = Fixture::logged_in();
    let mut playback = playing(bohemian());
    playback.device.as_mut().unwrap().supports_volume = false;
    fixture.play(playback);

    fixture.click("Volume");
    fixture.click("Mute");
    assert!(fixture.commands().is_empty());
}
