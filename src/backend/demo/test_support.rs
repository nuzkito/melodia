//! The fixture of the unit tests of `demo/`: a `Demo` and the UI side of its event channel.

use super::Demo;
use crate::backend::Timings;
use crate::backend::protocol::{self, BackendHandle, Event, Toast};

pub(super) struct Fixture {
    pub(super) demo: Demo,
    handle: BackendHandle,
}

impl Fixture {
    /// A demo before the login. Its simulated delays are zero.
    pub(super) fn new() -> Self {
        let (handle, sink, _commands) = protocol::channel(|| {});
        Self {
            demo: Demo::new(sink, Timings::scaled(0.0)),
            handle,
        }
    }

    /// A demo after the login, with the start queue and the playlists. The events of the login
    /// are already read.
    pub(super) fn logged_in() -> Self {
        let mut fixture = Self::new();
        fixture.demo.login();
        let _ = fixture.events();
        fixture
    }

    /// The events that the demo sent after the last call.
    pub(super) fn events(&self) -> Vec<Event> {
        std::iter::from_fn(|| self.handle.try_recv()).collect()
    }

    /// The messages of the notices that the demo sent after the last call.
    pub(super) fn toasts(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                Event::Toast(Toast { message, .. }) => Some(message),
                _ => None,
            })
            .collect()
    }

    /// The name of the current track.
    pub(super) fn current(&self) -> Option<&str> {
        self.demo.current.as_ref().map(|track| track.name.as_str())
    }

    /// The names of the upcoming tracks.
    pub(super) fn next(&self) -> Vec<&str> {
        self.demo
            .next
            .iter()
            .map(|track| track.name.as_str())
            .collect()
    }
}
