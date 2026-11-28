//! The imports of all modules of these tests.

pub(crate) use egui::{Key, Modifiers, Pos2, vec2};
pub(crate) use egui_kittest::Harness;
pub(crate) use egui_kittest::kittest::{NodeT, Queryable};
pub(crate) use melodia::backend::{
    self, AuthStatus, Command, CommandReceiver, Event, EventSink, QueueAt, Toast, ToastKind,
    WebPlayerStatus,
};
pub(crate) use melodia::model::{
    Album, AlbumHit, Artist, ArtistHit, Device, Folder, Library, LibraryEdit, LibraryItem,
    LibraryKey, PlaybackSnapshot, Playlist, PlaylistEdit, PlaylistsStatus, QueueEdit,
    QueuePosition, QueueSnapshot, Release, ReleaseKind, SearchPage, Track, UserProfile,
};
pub(crate) use melodia::ui::MusicApp;
pub(crate) use melodia::update::AvailableUpdate;
pub(crate) use melodia::webplayer::DEVICE_NAME;
pub(crate) use std::time::Instant;

pub(crate) use crate::data::*;
pub(crate) use crate::fixture::*;
