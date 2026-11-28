//! The fixture of the interface tests: the real `MusicApp` in egui_kittest, with the
//! channel endpoints in place of the backend.

use crate::prelude::*;

pub(crate) struct Fixture {
    pub(crate) harness: Harness<'static, MusicApp>,
    pub(crate) events: EventSink,
    pub(crate) commands: CommandReceiver,
    /// The tracks in [`Command::CheckLiked`] requests that [`Self::liked_checks`] did not take
    /// yet.
    pub(crate) liked_checks: Vec<String>,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        Self::with_demo(false)
    }

    pub(crate) fn with_demo(demo: bool) -> Self {
        let (handle, events, commands) = backend::channel(|| {});
        let harness = Harness::builder()
            // Sufficiently tall for the full queue of the tests, with the card, to fit without a
            // scroll.
            .with_size([1120.0, 900.0])
            .build_ui_state(
                |ui, app: &mut MusicApp| app.show(ui),
                MusicApp::new(handle, demo),
            );
        Self {
            harness,
            events,
            commands,
            liked_checks: Vec::new(),
        }
    }

    pub(crate) fn logged_in() -> Self {
        let mut fixture = Self::new();
        fixture.send(Event::Auth(AuthStatus::LoggedIn { demo: false }));
        fixture.send(Event::Profile(UserProfile {
            id: "nuria".into(),
            display_name: "Nuria".into(),
        }));
        fixture
    }

    pub(crate) fn send(&mut self, event: Event) {
        self.events.send(event);
        self.harness.run();
    }

    /// `playback` plays, and it is the only track in the queue. Its card has the controls.
    pub(crate) fn play(&mut self, playback: PlaybackSnapshot) {
        let current = playback.track.clone();
        self.send(Event::Playback(playback));
        self.send(Event::Queue(QueueSnapshot {
            current,
            ..QueueSnapshot::default()
        }));
    }

    /// The commands sent after the last call. It ignores image requests and checks of «Liked
    /// Songs» (see [`Self::liked_checks`]).
    pub(crate) fn commands(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        while let Ok(command) = self.commands.try_recv() {
            match command {
                Command::LoadImage { .. } => {}
                Command::CheckLiked { uris } => self.liked_checks.extend(uris),
                command => commands.push(command),
            }
        }
        commands
    }

    /// Answers the only command sent after the last call, a [`Command::FindInPlaylist`], as the
    /// backend does. The playlist has the track if `found` is true.
    pub(crate) fn answer_find(&mut self, found: bool) {
        let commands = self.commands();
        let [
            Command::FindInPlaylist {
                playlist,
                index,
                track,
            },
        ] = commands.as_slice()
        else {
            panic!("expected a FindInPlaylist, got {commands:?}");
        };
        self.send(Event::FoundInPlaylist {
            playlist: playlist.clone(),
            index: *index,
            track: track.clone(),
            found,
        });
    }

    /// The tracks in [`Command::CheckLiked`] requests after the last call.
    pub(crate) fn liked_checks(&mut self) -> Vec<String> {
        let _ = self.commands();
        std::mem::take(&mut self.liked_checks)
    }

    /// Clicks the leftmost match of `label`.
    pub(crate) fn click(&mut self, label: &str) {
        self.leftmost(label).click();
        self.harness.run();
    }

    /// Clicks the rightmost match of `label`, in the queue.
    pub(crate) fn click_in_queue(&mut self, label: &str) {
        self.harness
            .get_all_by_label(label)
            .max_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
            .unwrap_or_else(|| panic!("no {label}"))
            .click();
        self.harness.run();
    }

    pub(crate) fn leftmost<'a>(&'a self, label: &'a str) -> egui_kittest::Node<'a> {
        self.harness
            .get_all_by_label(label)
            .min_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
            .unwrap_or_else(|| panic!("no {label}"))
    }

    pub(crate) fn count(&self, label: &str) -> usize {
        self.harness.query_all_by_label(label).count()
    }

    pub(crate) fn has(&self, label: &str) -> bool {
        self.count(label) > 0
    }

    pub(crate) fn center_of(&self, label: &str) -> Pos2 {
        self.leftmost(label).rect().center()
    }

    /// Pushes at `from`, moves past the drag threshold and then to `to`, but does not release.
    pub(crate) fn drag(&mut self, from: Pos2, to: Pos2) {
        self.harness.hover_at(from);
        self.harness.drag_at(from);
        self.harness.run();
        self.harness.hover_at(from + vec2(0.0, 12.0));
        self.harness.run();
        self.harness.hover_at(to);
        self.harness.run();
    }

    /// The point where the test takes the card of the current track: its cover and title, above
    /// its controls.
    pub(crate) fn card_grip(&self, current: &Track) -> Pos2 {
        let card = self.leftmost(&row(current)).rect();
        Pos2::new(card.center().x, card.top() + 40.0)
    }

    pub(crate) fn drop_at(&mut self, at: Pos2) {
        self.harness.drop_at(at);
        self.harness.run();
    }

    pub(crate) fn search(&mut self, query: &str, results: Vec<Track>) {
        self.click("Search");
        self.harness.get_by_label("Search").type_text(query);
        self.run_seconds(0.75);
        self.send(Event::SearchResults(SearchPage {
            query: query.into(),
            offset: 0,
            total: results.len() as u32,
            tracks: results,
            ..Default::default()
        }));
    }
}

pub(crate) fn opened_urls(fixture: &mut Fixture) -> Vec<String> {
    let mut opened = Vec::new();
    for _ in 0..4 {
        fixture.harness.step();
        for command in &fixture.harness.output().platform_output.commands {
            if let egui::OutputCommand::OpenUrl(open) = command {
                opened.push(open.url.clone());
            }
        }
    }
    opened
}

impl Fixture {
    pub(crate) fn press(&mut self, key: Key) {
        self.harness.key_press(key);
        self.harness.run();
    }

    /// egui shows a selected widget as toggled on.
    pub(crate) fn is_selected(&self, label: &str) -> bool {
        self.leftmost(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    }
}

/// "Bohemian Rhapsody" plays; three tracks come next.
pub(crate) fn queue_fixture() -> Fixture {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playback(playing(bohemian())));
    fixture.send(Event::Queue(QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: vec![best_friend(), somebody(), radio()],
        edits: 0,
        next_locked: false,
    }));
    fixture
}

/// Turns the mouse wheel by `delta` points over `at` (positive is up) while the test holds
/// `modifiers`.
pub(crate) fn wheel_at(fixture: &mut Fixture, at: Pos2, delta: f32, modifiers: Modifiers) {
    fixture.harness.hover_at(at);
    fixture.harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers,
    });
    fixture.run_seconds(10.0);
}

/// Scrolls the queue by `delta` points (positive goes up the list).
pub(crate) fn scroll_queue(fixture: &mut Fixture, delta: f32) {
    let over = fixture.center_of("Queue") + vec2(100.0, 300.0);
    fixture.harness.hover_at(over);
    fixture.harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    fixture.run_seconds(10.0);
}

/// The tops of the rows of `track`, from the top of the queue down (its copies, when it is there
/// more than one time).
pub(crate) fn copies_of(fixture: &Fixture, track: &Track) -> Vec<f32> {
    let mut tops: Vec<f32> = fixture
        .harness
        .query_all_by_label(&row(track))
        .map(|node| node.rect().top())
        .collect();
    tops.sort_by(f32::total_cmp);
    tops
}

pub(crate) fn with_playlists(mut fixture: Fixture) -> Fixture {
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
    ])));
    fixture
}

/// Drops the queue's copy of `track` on the sidebar row of `playlist`.
pub(crate) fn drop_queued_on(fixture: &mut Fixture, track: &Track, playlist: &Playlist) {
    let from = fixture
        .harness
        .get_all_by_label(&row(track))
        .max_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
        .expect("the track is queued")
        .rect()
        .center();
    let to = fixture.center_of(&playlist_row(playlist));
    fixture.drag(from, to);
    fixture.drop_at(to);
}

/// The playlists from top to bottom, as the sidebar shows them.
pub(crate) fn sidebar_order(fixture: &Fixture, playlists: &[Playlist]) -> Vec<String> {
    let mut shown: Vec<_> = playlists
        .iter()
        .map(|p| (fixture.center_of(&playlist_row(p)).y, p.id.clone()))
        .collect();
    shown.sort_by(|a, b| a.0.total_cmp(&b.0));
    shown.into_iter().map(|(_, id)| id).collect()
}

/// Double-clicks the name of the open playlist, `name`.
pub(crate) fn double_click_title(fixture: &mut Fixture, name: &str) {
    let label = format!("Songs in “{name}”");
    // egui accepts one click in each frame, and the test clock moves a quarter of a second in each
    // frame. This is too slow for a double click.
    fixture
        .harness
        .ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    let title = fixture.harness.get_by_label(&label);
    title.click();
    title.click();
    fixture.harness.run();
}

/// "Favorites" open, with `tracks` (and nothing playing).
pub(crate) fn open_favorites(tracks: Vec<Track>) -> Fixture {
    open_favorites_in(Fixture::logged_in(), tracks)
}

/// "Favorites" open in `fixture`, with `tracks`.
pub(crate) fn open_favorites_in(fixture: Fixture, tracks: Vec<Track>) -> Fixture {
    let mut fixture = with_playlists(fixture);
    let mut favorites = favorites();
    favorites.total = tracks.len() as u32;
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites.clone(),
        hits(),
    ])));
    fixture.click(&playlist_row(&favorites));
    fixture.send(Event::PlaylistTracks {
        id: favorites.id,
        tracks,
        total: favorites.total,
        edits: 0,
    });
    fixture.run_seconds(7.5);
    fixture.commands();
    fixture
}

pub(crate) fn with_three_playlists() -> Fixture {
    let mut fixture = Fixture::logged_in();
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
        calm(),
    ])));
    fixture
}

impl Fixture {
    pub(crate) fn press_with(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.run_seconds(1.0);
    }

    pub(crate) fn mouse_button(&mut self, button: egui::PointerButton) {
        for pressed in [true, false] {
            self.harness.event(egui::Event::PointerButton {
                pos: Pos2::new(500.0, 400.0),
                button,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        self.run_seconds(1.0);
    }

    /// The playlist with its tracks on the screen, if there is one.
    pub(crate) fn open_playlist(&self) -> Option<&'static str> {
        ["Favorites", "Hits", "Calm"]
            .into_iter()
            .find(|name| self.has(&format!("Songs in “{name}”")))
    }
}

/// Opens Queen with the playlists listed and drops "A Night at the Opera" on «Favorites». The
/// answer tells that the playlist has the songs in `found`.
pub(crate) fn drop_opera_on_favorites(found: &[Track]) -> Fixture {
    let mut fixture = with_playlists(queue_fixture());
    fixture.search("queen", vec![by_queen(innuendo_track())]);
    fixture.run_seconds(1.0);
    fixture.click(OPEN_QUEEN);
    fixture.send(Event::Artist(queen()));
    fixture.run_seconds(1.0);
    fixture.commands();

    let from = fixture.center_of(OPERA_RELEASE);
    let to = fixture.center_of(&playlist_row(&favorites()));
    fixture.drag(from, to);
    fixture.drop_at(to);
    assert_eq!(
        fixture.commands(),
        vec![Command::FindAlbumInPlaylist {
            playlist: favorites(),
            id: "opera".into(),
            name: "A Night at the Opera".into(),
        }]
    );
    fixture.send(Event::FoundAlbumInPlaylist {
        playlist: favorites(),
        name: "A Night at the Opera".into(),
        tracks: opera_songs(),
        found: found.iter().map(|track| track.uri.clone()).collect(),
    });
    fixture
}

pub(crate) fn with_festivals(mut fixture: Fixture) -> Fixture {
    fixture.send(Event::Library {
        library: festivals_library(),
        edits: 0,
    });
    fixture.send(Event::Playlists(PlaylistsStatus::Loaded(vec![
        favorites(),
        hits(),
        calm(),
    ])));
    fixture.commands();
    fixture
}

impl Fixture {
    /// Opens the menu of the leftmost row labeled `label` with a right click.
    pub(crate) fn open_menu(&mut self, label: &str) {
        self.leftmost(label).click_secondary();
        self.harness.run();
    }
}

impl Fixture {
    /// Opens the menu of the row labeled `label`, clicks «Share» and returns the copied texts.
    pub(crate) fn share(&mut self, label: &str) -> Vec<String> {
        self.open_menu(label);
        self.leftmost("Share").click();
        let mut copied = Vec::new();
        for _ in 0..4 {
            self.harness.step();
            for command in &self.harness.output().platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    copied.push(text.clone());
                }
            }
        }
        copied
    }

    pub(crate) fn toasts(&self) -> Vec<String> {
        self.harness
            .state()
            .toast_messages()
            .map(str::to_owned)
            .collect()
    }
}

impl Fixture {
    /// Selects each of «Play», «Play next» and «Play last» in the menu of the row with the label
    /// `label`.
    pub(crate) fn choose_each_play_option(&mut self, label: &str) {
        for option in ["Play", "Play next", "Play last"] {
            self.open_menu(label);
            self.click(option);
        }
    }
}

/// The harness moves the clock of the app a quarter of a second in each frame.
pub(crate) const FRAME_SECONDS: f64 = 0.25;

fn frames(seconds: f64) -> usize {
    (seconds / FRAME_SECONDS).round() as usize
}

impl Fixture {
    /// Runs the frames of `seconds` of app time. Each frame also runs the repaints that it asks
    /// for.
    pub(crate) fn run_seconds(&mut self, seconds: f64) {
        self.harness.run_steps(frames(seconds));
    }

    /// Runs the frames of `seconds` of app time, one frame at a time, without extra repaints.
    pub(crate) fn pass_seconds(&mut self, seconds: f64) {
        for _ in 0..frames(seconds) {
            self.harness.step();
        }
    }

    /// A point in the lower half of the row `label`. A drop there puts the item after the row.
    pub(crate) fn after(&self, label: &str) -> Pos2 {
        self.center_of(label) + vec2(0.0, 20.0)
    }

    /// A point just above the middle of the row `label`. A drop there puts the item before the
    /// row.
    pub(crate) fn before(&self, label: &str) -> Pos2 {
        self.center_of(label) - vec2(0.0, 10.0)
    }
}
