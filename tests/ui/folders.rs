//! The folders of the sidebar.

use crate::prelude::*;

#[test]
fn the_card_of_a_new_folder_goes_away_with_esc_or_without_a_name() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.commands();
    fixture.click("New folder");
    fixture.run_seconds(0.75);
    assert!(fixture.has("New folder, no name yet"));
    fixture
        .harness
        .get_by_label("Name of the new folder")
        .type_text("Festivals");
    fixture.harness.run();
    fixture.harness.key_press(Key::Escape);
    fixture.run_seconds(0.75);
    assert!(!fixture.has("Festivals — New folder"));

    // Without a name, a click on a different area also removes it.
    fixture.click("New folder");
    fixture.run_seconds(0.75);
    fixture.click(&playlist_row(&favorites()));
    fixture.run_seconds(0.75);
    assert!(!fixture.has("New folder, no name yet"));
    assert!(
        fixture
            .commands()
            .iter()
            .all(|c| !matches!(c, Command::EditLibrary(_)))
    );
}

#[test]
fn folders_are_created_opened_and_left() {
    let mut fixture = with_playlists(Fixture::logged_in());
    fixture.commands();
    assert!(
        fixture.has("Playlists"),
        "the first level has the plain title"
    );
    // Its card shows at the top, with the field on the line of its name.
    fixture.click("New folder");
    fixture.run_seconds(0.75);
    fixture
        .harness
        .get_by_label("Name of the new folder")
        .type_text("Festivals");
    fixture.harness.run();
    let card = "Festivals — New folder";
    assert!(fixture.center_of(card).y < fixture.center_of(&playlist_row(&favorites())).y);
    let field = fixture.center_of("Name of the new folder");
    assert!(field.y < fixture.center_of(card).y);
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert!(!fixture.has(card), "it is the folder now");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::CreateFolder {
            id: "folder-1".into(),
            name: "Festivals".into(),
            parent: None,
        })]
    );
    // It shows immediately, at the top.
    fixture.run_seconds(2.5);
    let row = "Festivals — Folder · Empty";
    assert!(fixture.center_of(row).y < fixture.center_of(&playlist_row(&favorites())).y);

    // In the folder, the title is a breadcrumb.
    fixture.click(row);
    assert!(fixture.has("Back to Playlists"));
    assert!(fixture.has("Festivals"));
    assert!(fixture.has("This folder is empty"));
    assert!(!fixture.has(&playlist_row(&favorites())));

    // New items go in it. The empty folder offers to create one.
    fixture.click("Create a playlist");
    fixture
        .harness
        .get_by_label("Name of the new playlist")
        .type_text("Resurrection Fest");
    fixture.harness.run();
    fixture.click("Create playlist");
    assert_eq!(
        fixture.commands(),
        vec![Command::CreatePlaylist {
            name: "Resurrection Fest".into(),
            folder: Some("folder-1".into()),
        }]
    );
    fixture.click("New folder");
    fixture
        .harness
        .get_by_label("Name of the new folder")
        .type_text("2026");
    fixture.harness.run();
    fixture.click("Create folder");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::CreateFolder {
            id: "folder-2".into(),
            name: "2026".into(),
            parent: Some("folder-1".into()),
        })]
    );

    // Two levels down, the breadcrumb shows the previous level.
    fixture.run_seconds(2.5);
    fixture.click("2026 — Folder · Empty");
    assert!(fixture.has("Back to Festivals"));
    assert!(fixture.has("2026"));
    fixture.click("Back to Festivals");
    assert!(fixture.has("2026 — Folder · Empty"));
    fixture.click("Back to Playlists");
    assert!(fixture.has(&playlist_row(&favorites())));
    assert!(!fixture.has("Back to Playlists"));
}

#[test]
fn playlists_are_dragged_into_folders_and_out_through_the_breadcrumb() {
    let mut fixture = with_festivals(queue_fixture());
    assert!(!fixture.has(&playlist_row(&calm())), "inside its folder");

    // Over a folder, no slot opens between rows: the item goes in.
    let from = fixture.center_of(&playlist_row(&favorites()));
    let to = fixture.center_of(FESTIVALS_ROW);
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::Move {
            item: LibraryKey::Playlist("fav".into()),
            to: Some("folder-1".into()),
            index: None,
        })]
    );
    fixture.run_seconds(7.5);
    assert!(fixture.has("Festivals — Folder · 2 playlists"));
    assert!(!fixture.has(&playlist_row(&favorites())));

    // A library from before the move does not undo it.
    fixture.send(Event::Library {
        library: festivals_library(),
        edits: 0,
    });
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
        calm(),
    ])));
    assert!(fixture.has("Festivals — Folder · 2 playlists"));

    // In the folder, when the test drops the item on the previous level of the breadcrumb, it
    // goes back there, immediately after the folder.
    fixture.click("Festivals — Folder · 2 playlists");
    let from = fixture.center_of(&playlist_row(&favorites()));
    let to = fixture.center_of("Back to Playlists");
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::Move {
            item: LibraryKey::Playlist("fav".into()),
            to: None,
            index: Some(1),
        })]
    );
    fixture.run_seconds(7.5);
    assert!(!fixture.has(&playlist_row(&favorites())));
    fixture.click("Back to Playlists");
    assert!(fixture.has(&playlist_row(&favorites())));
    assert!(fixture.has(FESTIVALS_ROW));
}

#[test]
fn folders_are_put_in_order_but_never_queued() {
    let mut fixture = with_festivals(queue_fixture());
    // Dropped below the other items: it goes last.
    let from = fixture.center_of(FESTIVALS_ROW);
    let to = fixture.center_of(&playlist_row(&hits())) + vec2(0.0, 30.0);
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::Move {
            item: LibraryKey::Folder("folder-1".into()),
            to: None,
            index: Some(2),
        })]
    );
    fixture.run_seconds(7.5);
    assert!(
        fixture.center_of(FESTIVALS_ROW).y > fixture.center_of(&playlist_row(&hits())).y,
        "last"
    );

    // The queue does not accept it.
    let from = fixture.center_of(FESTIVALS_ROW);
    let to = fixture.center_of(&row(&somebody()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert!(fixture.commands().is_empty());
}

#[test]
fn a_folder_is_renamed_and_deleted_from_its_menu() {
    let mut fixture = with_festivals(Fixture::logged_in());
    fixture.leftmost(FESTIVALS_ROW).click_secondary();
    fixture.harness.run();
    fixture.click("Rename folder");
    assert!(!fixture.has("Delete folder"), "the menu closes");
    fixture.run_seconds(0.75);
    let field = fixture.center_of("New name of the folder");
    let row = fixture.center_of(FESTIVALS_ROW);
    assert!(
        field.y < row.y && row.y - field.y < 20.0,
        "the field takes the place of the name, on its line of the row"
    );
    fixture
        .harness
        .key_press_modifiers(Modifiers::COMMAND, Key::A);
    fixture
        .harness
        .get_by_label("New name of the folder")
        .type_text("Fiestas");
    fixture.harness.run();
    fixture.click("Rename folder");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::RenameFolder {
            id: "folder-1".into(),
            name: "Fiestas".into(),
        })]
    );
    fixture.run_seconds(2.5);
    let renamed = "Fiestas — Folder · 1 playlist";
    assert!(fixture.has(renamed));

    // After the delete, its contents go to its position.
    fixture.leftmost(renamed).click_secondary();
    fixture.harness.run();
    fixture.click("Delete folder");
    assert_eq!(
        fixture.commands(),
        vec![Command::EditLibrary(LibraryEdit::DeleteFolder {
            id: "folder-1".into(),
        })]
    );
    fixture.run_seconds(2.5);
    assert!(!fixture.has(renamed));
    assert!(
        fixture.center_of(&playlist_row(&calm())).y
            < fixture.center_of(&playlist_row(&favorites())).y
    );
}

#[test]
fn a_folder_that_is_gone_is_left() {
    let mut fixture = with_festivals(Fixture::logged_in());
    fixture.click(FESTIVALS_ROW);
    assert!(fixture.has(&playlist_row(&calm())));
    fixture.send(Event::Library {
        library: Library::default(),
        edits: 0,
    });
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
        calm(),
    ])));
    assert!(!fixture.has("Back to Playlists"));
    assert!(fixture.has(&playlist_row(&favorites())));
}
