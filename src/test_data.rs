//! Test data for the unit tests. A test changes only the fields that it checks, with
//! `Track { field, ..track(id, name) }`.

use crate::model::{Device, Playlist, Track};

pub fn track(id: &str, name: &str) -> Track {
    Track {
        uri: format!("spotify:track:{id}"),
        name: name.into(),
        artists: vec!["Queen".into()],
        artist_ids: vec![],
        album: String::new(),
        album_id: None,
        duration_ms: 200_000,
        cover_small: None,
        cover_large: None,
        explicit: false,
    }
}

pub fn track_with_uri(uri: &str) -> Track {
    Track {
        uri: uri.into(),
        ..track("", "Under Pressure")
    }
}

/// An empty playlist of the user.
pub fn playlist(id: &str, name: &str) -> Playlist {
    Playlist {
        id: id.into(),
        name: name.into(),
        owner: "Nuria".into(),
        total: 0,
        cover: None,
        editable: true,
        snapshot: None,
    }
}

/// The active device, which accepts volume changes.
pub fn device() -> Device {
    Device {
        id: "device".into(),
        name: "Melodia".into(),
        kind: "Computer".into(),
        is_active: true,
        volume_percent: Some(50),
        supports_volume: true,
    }
}
