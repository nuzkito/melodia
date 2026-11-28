//! The login screen and the window frame.

use crate::prelude::*;

#[test]
fn the_login_screen_sends_the_login() {
    let mut fixture = Fixture::new();
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: Some(CLIENT_ID.into()),
        redirect_uri: REDIRECT_URI.into(),
        error: Some("You cancelled access in Spotify".into()),
    }));

    assert!(fixture.has("Melodia"));
    assert!(fixture.has("You cancelled access in Spotify"));
    fixture.click("Connect to Spotify");
    assert_eq!(fixture.commands(), vec![Command::Login { client_id: None }]);
}

#[test]
fn the_pointer_is_a_hand_over_pill_buttons() {
    let mut fixture = Fixture::new();
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: Some(CLIENT_ID.into()),
        redirect_uri: REDIRECT_URI.into(),
        error: None,
    }));
    let at = fixture.center_of("Connect to Spotify");
    fixture.harness.hover_at(at);
    fixture.harness.run();
    assert_eq!(
        fixture.harness.output().platform_output.cursor_icon,
        egui::CursorIcon::PointingHand
    );

    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.click("Hits — By Spotify");
    let at = fixture.center_of("Open in Spotify");
    fixture.harness.hover_at(at);
    fixture.harness.run();
    assert_eq!(
        fixture.harness.output().platform_output.cursor_icon,
        egui::CursorIcon::PointingHand
    );
}

#[test]
fn the_client_id_is_checked_before_the_login() {
    let mut fixture = Fixture::new();
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: None,
        redirect_uri: REDIRECT_URI.into(),
        error: None,
    }));
    assert!(
        fixture.has(REDIRECT_URI),
        "the redirect URI to register is shown"
    );

    // It is disabled until the user types a valid Client ID.
    fixture.click("Connect to Spotify");
    assert!(fixture.commands().is_empty());

    fixture.click("Client ID");
    fixture
        .harness
        .get_by_label("Client ID")
        .type_text("not-an-id");
    fixture.harness.run();
    assert!(fixture.has("The Client ID is 32 hexadecimal characters."));
    fixture.click("Connect to Spotify");
    assert!(fixture.commands().is_empty());

    fixture.click("Client ID");
    for _ in 0.."not-an-id".len() {
        fixture.harness.key_press(Key::Backspace);
    }
    fixture
        .harness
        .get_by_label("Client ID")
        .type_text(CLIENT_ID);
    fixture.harness.run();
    fixture.click("Connect to Spotify");
    assert_eq!(
        fixture.commands(),
        vec![Command::Login {
            client_id: Some(CLIENT_ID.into())
        }]
    );
}

#[test]
fn waiting_for_the_browser_can_be_cancelled() {
    let mut fixture = Fixture::new();
    fixture.send(Event::Auth(AuthStatus::WaitingForBrowser {
        auth_url: "https://accounts.spotify.com/authorize?client_id=x".into(),
        redirect_uri: REDIRECT_URI.into(),
    }));
    assert!(fixture.has("Waiting for authorization in the browser…"));
    fixture.click("Cancel");
    assert_eq!(fixture.commands(), vec![Command::CancelLogin]);
}

#[test]
fn spotify_s_logo_shows_on_the_login_screen() {
    let mut fixture = Fixture::new();
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: Some(CLIENT_ID.into()),
        redirect_uri: REDIRECT_URI.into(),
        error: None,
    }));

    let logo = fixture.leftmost("Spotify").rect();
    let connect = fixture.leftmost("Connect to Spotify").rect();
    assert!(logo.width() >= 70.0, "logo: {logo:?}");
    assert!(
        logo.top() > connect.bottom(),
        "logo: {logo:?}, button: {connect:?}"
    );
    // It replaces the word in «Playing music requires Spotify Premium.». It is on the footer's
    // line, right of the middle of the window, with «Playing music requires» before it.
    assert!(logo.bottom() > 900.0 - 34.0, "logo: {logo:?}");
    assert!(logo.left() > 1120.0 / 2.0, "logo: {logo:?}");
}

#[test]
fn the_demo_does_not_show_spotify_s_logo() {
    let mut fixture = Fixture::with_demo(true);
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: None,
        redirect_uri: REDIRECT_URI.into(),
        error: None,
    }));

    assert_eq!(fixture.count("Spotify"), 0);
}

#[test]
fn the_demo_badge_sits_next_to_the_device_picker() {
    let mut fixture = Fixture::with_demo(true);
    fixture.send(Event::Auth(AuthStatus::LoggedIn { demo: true }));
    let badge = fixture.harness.get_by_label("DEMO").rect();
    let menu = fixture
        .harness
        .get_by_label("Device: Choose a device")
        .rect();
    assert!(badge.right() < menu.left());
    assert!(menu.left() - badge.right() < 12.0);
    assert!((badge.center().y - menu.center().y).abs() < 1.0);
}

#[test]
fn window_buttons_are_drawn_by_the_app() {
    let mut fixture = Fixture::new();
    fixture.send(Event::Auth(AuthStatus::LoggedOut {
        client_id: Some(CLIENT_ID.into()),
        redirect_uri: REDIRECT_URI.into(),
        error: None,
    }));
    for label in ["Minimize", "Maximize", "Close window"] {
        assert!(fixture.has(label), "no {label} on the login screen");
    }

    let fixture = Fixture::logged_in();
    for label in ["Minimize", "Maximize", "Close window"] {
        assert!(fixture.has(label), "no {label} on the main screen");
    }
    // The ☰ menu goes immediately before the window buttons.
    let menu = fixture.harness.get_by_label("More options").rect();
    let minimize = fixture.harness.get_by_label("Minimize").rect();
    assert!(menu.right() <= minimize.left() + 0.5);
    assert!((menu.top() - minimize.top()).abs() < 0.5);
}
