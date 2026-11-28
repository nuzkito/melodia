//! Test data for the unit tests. A test changes only the fields that it checks, with
//! `Track { field, ..track(id, name) }`.

use crate::model::Track;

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
