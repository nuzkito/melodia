//! The fictional catalog of the demo: its tracks, albums, artists and the queue at the start.

use crate::model::{Release, ReleaseKind, Track};
use crate::util::normalize_for_search;

/// Cover URLs of the demo catalog: `demo:cover/<album>`.
pub const DEMO_COVER_PREFIX: &str = "demo:cover/";

/// The songs of [`CATALOG`] marked as explicit content, so the demo shows the «E» badge.
const EXPLICIT: &[&str] = &["Salt and Copper", "Neon"];

/// (title, artist, album, seconds). All names are fictional.
const CATALOG: &[(&str, &str, &str, u64)] = &[
    ("Tides", "Amber Moon", "Tides", 214),
    ("Southern Lighthouse", "Amber Moon", "Tides", 198),
    ("Salt and Copper", "Amber Moon", "Tides", 241),
    ("August Nights", "Amber Moon", "Tides", 263),
    ("Low Orbit", "The Satellites", "Low Orbit", 187),
    ("Zero Gravity", "The Satellites", "Low Orbit", 225),
    ("Lost Signal", "The Satellites", "Low Orbit", 202),
    ("Stardust", "The Satellites", "Low Orbit", 276),
    ("Glass City", "Nora Vega", "Glass City", 233),
    ("Neon", "Nora Vega", "Glass City", 191),
    ("Last Train", "Nora Vega", "Glass City", 248),
    ("Rooftops", "Nora Vega", "Glass City", 205),
    ("Roots", "North Woods", "Roots", 289),
    ("Fog", "North Woods", "Roots", 237),
    ("Pine Heart", "North Woods", "Roots", 254),
    ("Bonfire", "North Woods", "Roots", 219),
    ("Gold in the Cracks", "Kintsugi", "Gold in the Cracks", 268),
    ("Green Tea", "Kintsugi", "Gold in the Cracks", 183),
    ("April Rain", "Kintsugi", "Gold in the Cracks", 242),
    ("Mirage", "South Delta", "Desert", 229),
    ("Dunes", "South Delta", "Desert", 251),
    ("Caravan", "South Delta", "Desert", 216),
    ("Oasis", "South Delta", "Desert", 274),
    ("Endless Summer", "High Tide", "Endless Summer", 196),
    ("Bicycles", "High Tide", "Endless Summer", 178),
    ("Lemon Ice Cream", "High Tide", "Endless Summer", 207),
    ("Aurora", "Glacier", "North", 301),
    ("Slow Burn", "Glacier", "North", 244),
    ("Horizon", "Glacier", "North", 262),
    // More releases of some artists, for their page. New tracks go at the end, because the
    // playlists and the queue refer to the tracks above by index.
    ("First Light", "Amber Moon", "First Light", 226),
    ("Harbor Song", "Amber Moon", "First Light", 248),
    ("Paper Boats", "Amber Moon", "Paper Boats", 201),
    ("Paper Boats (Acoustic)", "Amber Moon", "Paper Boats", 189),
    ("Comet", "The Satellites", "Comet", 214),
    ("Neon (Night Mix)", "Nora Vega", "Neon (Night Mix)", 226),
    ("Morning Tide", "Amber Moon", "First Light", 212),
    ("Lantern", "Amber Moon", "First Light", 195),
    ("Quiet Bay", "Amber Moon", "First Light", 271),
    ("Driftwood", "Amber Moon", "First Light", 233),
    ("Saltwater Letters", "Amber Moon", "First Light", 258),
    ("Blue Hour", "Amber Moon", "First Light", 204),
    ("Seagulls", "Amber Moon", "First Light", 186),
    ("Northern Pier", "Amber Moon", "First Light", 297),
    ("Rust", "Amber Moon", "Rust", 231),
    ("Iron Bridge", "Amber Moon", "Rust", 247),
    ("Red Lanterns", "Amber Moon", "Rust", 219),
];

/// The releases of the catalog that are singles (the other releases are albums).
const SINGLES: &[&str] = &["Paper Boats", "Comet", "Neon (Night Mix)"];

/// The release date of each album of the catalog.
pub(super) const ALBUM_YEARS: &[(&str, u16)] = &[
    ("Tides", 2019),
    ("Low Orbit", 2021),
    ("Glass City", 2023),
    ("Roots", 2016),
    ("Gold in the Cracks", 2024),
    ("Desert", 2018),
    ("Endless Summer", 2022),
    ("North", 2020),
    ("First Light", 2015),
    ("Paper Boats", 2024),
    ("Comet", 2023),
    ("Neon (Night Mix)", 2023),
    ("Rust", 2021),
];

/// Catalog indices of the tracks in «Liked Songs» at the start.
pub(super) const LIKED: &[usize] = &[0, 4, 9, 16, 26, 43];

/// The catalog index of the track that plays at the start («Harbor Song»).
pub(super) const START_TRACK: usize = 30;

/// Catalog indices of the upcoming tracks at the start. Each track is from a different album than
/// the track before it, so that the covers of the queue change at each position.
pub(super) const START_QUEUE: &[usize] = &[43, 9, 13, 5, 20, 17, 1, 26, 24, 10, 33];

/// `name` as a part of an ID or a URL: "Glass City" → `glass-city`.
pub(super) fn slug(name: &str) -> String {
    normalize_for_search(name).replace(' ', "-")
}

/// Album IDs of the demo catalog: `demo-<album>`.
fn album_id(album: &str) -> String {
    format!("demo-{}", slug(album))
}

/// Artist IDs of the demo catalog: `demo-artist-<artist>`.
fn artist_id(artist: &str) -> String {
    format!("demo-artist-{}", slug(artist))
}

/// The albums and singles of the `tracks`, with their track count.
pub(super) fn releases_of(tracks: &[&Track]) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for track in tracks {
        let Some(album_id) = &track.album_id else {
            continue;
        };
        if let Some(release) = releases.iter_mut().find(|r| &r.id == album_id) {
            release.total_tracks += 1;
            continue;
        }
        let year = ALBUM_YEARS
            .iter()
            .find(|(album, _)| *album == track.album)
            .map(|(_, year)| year.to_string())
            .unwrap_or_default();
        releases.push(Release {
            id: album_id.clone(),
            name: track.album.clone(),
            kind: if SINGLES.contains(&track.album.as_str()) {
                ReleaseKind::Single
            } else {
                ReleaseKind::Album
            },
            release_date: year,
            total_tracks: 1,
            cover: track.cover_small.clone(),
        });
    }
    releases
}

/// The fictional catalog of the demo.
pub fn catalog() -> Vec<Track> {
    CATALOG
        .iter()
        .enumerate()
        .map(|(i, (name, artist, album, seconds))| {
            let cover = format!("{DEMO_COVER_PREFIX}{}", slug(album));
            Track {
                uri: format!("spotify:track:demo{i:02}"),
                name: (*name).to_owned(),
                artists: vec![(*artist).to_owned()],
                artist_ids: vec![Some(artist_id(artist))],
                album: (*album).to_owned(),
                album_id: Some(album_id(album)),
                duration_ms: seconds * 1000,
                cover_small: Some(cover.clone()),
                cover_large: Some(cover),
                explicit: EXPLICIT.contains(name),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::backend::demo::covers::style_of;
    use crate::backend::demo::playlists::PLAYLISTS;

    #[test]
    fn the_catalog_is_consistent() {
        let catalog = catalog();
        assert_eq!(catalog.len(), CATALOG.len());
        let uris: HashSet<_> = catalog.iter().map(|t| t.uri.as_str()).collect();
        assert_eq!(uris.len(), catalog.len(), "every URI is unique");
        assert!(catalog.iter().all(|t| {
            t.cover_large
                .as_deref()
                .unwrap()
                .starts_with(DEMO_COVER_PREFIX)
        }));
    }

    #[test]
    fn each_track_of_the_start_queue_has_a_different_album_than_the_track_before_it() {
        let catalog = catalog();
        let albums: Vec<&str> = std::iter::once(START_TRACK)
            .chain(START_QUEUE.iter().copied())
            .map(|i| catalog[i].album.as_str())
            .collect();
        assert!(
            albums.windows(2).all(|pair| pair[0] != pair[1]),
            "{albums:?}"
        );
    }

    #[test]
    fn the_covers_of_the_catalog_have_many_styles() {
        let seeds = CATALOG.iter().map(|(_, _, album, _)| slug(album)).chain(
            PLAYLISTS
                .iter()
                .map(|(name, ..)| format!("playlist-{}", slug(name))),
        );
        let styles: HashSet<_> = seeds.map(|seed| format!("{:?}", style_of(&seed))).collect();
        assert!(styles.len() >= 6, "{styles:?}");
    }
}
