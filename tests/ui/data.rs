//! The test data of the interface tests: tracks, playlists, albums and artists.

use crate::prelude::*;

pub(crate) const CLIENT_ID: &str = "0123456789abcdef0123456789abcdef";
pub(crate) const REDIRECT_URI: &str = "http://127.0.0.1:8898/callback";

pub(crate) fn track(id: &str, name: &str, artist: &str, album: &str) -> Track {
    Track {
        uri: format!("spotify:track:{id}"),
        name: name.into(),
        artists: vec![artist.into()],
        album: album.into(),
        duration_ms: 200_000,
        cover_small: None,
        cover_large: None,
        explicit: false,
        album_id: None,
        artist_ids: vec![],
    }
}

pub(crate) fn bohemian() -> Track {
    track("1", "Bohemian Rhapsody", "Queen", "A Night at the Opera")
}

pub(crate) fn device(id: &str, name: &str, kind: &str, is_active: bool) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        is_active,
        volume_percent: Some(70),
        supports_volume: true,
    }
}

pub(crate) fn playing(track: Track) -> PlaybackSnapshot {
    PlaybackSnapshot {
        track: Some(track),
        is_playing: true,
        progress_ms: 60_000,
        measured_at: Instant::now(),
        device: Some(device("pc", "My PC", "Computer", true)),
        shuffle: false,
    }
}

pub(crate) fn killer_queen() -> Track {
    track("0", "Killer Queen", "Queen", "Sheer Heart Attack")
}

pub(crate) fn best_friend() -> Track {
    track(
        "2",
        "You're My Best Friend",
        "Queen",
        "A Night at the Opera",
    )
}

pub(crate) fn somebody() -> Track {
    track("3", "Somebody to Love", "Queen", "A Day at the Races")
}

pub(crate) fn radio() -> Track {
    track("4", "Radio Ga Ga", "Queen", "The Works")
}

pub(crate) fn row(track: &Track) -> String {
    format!("{} — {}", track.name, track.subtitle())
}

/// A queue with upcoming tracks far below the visible part of the list.
pub(crate) fn long_queue() -> QueueSnapshot {
    QueueSnapshot {
        previous: vec![killer_queen()],
        current: Some(bohemian()),
        next: (0..20)
            .map(|i| track(&format!("n{i}"), &format!("Song {i}"), "Queen", "Hits"))
            .collect(),
        edits: 0,
        next_locked: false,
    }
}

pub(crate) fn playlist(id: &str, name: &str, total: u32, editable: bool) -> Playlist {
    Playlist {
        id: id.into(),
        name: name.into(),
        owner: if editable { "Nuria" } else { "Spotify" }.into(),
        total,
        cover: None,
        editable,
        snapshot: None,
    }
}

pub(crate) fn favorites() -> Playlist {
    playlist("fav", "Favorites", 12, true)
}

pub(crate) fn hits() -> Playlist {
    playlist("hits", "Hits", 50, false)
}

pub(crate) fn playlist_row(playlist: &Playlist) -> String {
    let subtitle = if playlist.editable {
        playlist.count_line()
    } else {
        format!("By {}", playlist.owner)
    };
    format!("{} — {}", playlist.name, subtitle)
}

pub(crate) const ALREADY_THERE: &str = "Already in this playlist";

pub(crate) fn calm() -> Playlist {
    playlist("calm", "Calm", 5, true)
}

pub(crate) fn playlist_ids(playlists: &[Playlist]) -> Vec<String> {
    playlists.iter().map(|p| p.id.clone()).collect()
}

/// The playlist `id` moved to `index` of the first level.
pub(crate) fn to_place(id: &str, index: usize) -> Command {
    Command::EditLibrary(LibraryEdit::Move {
        item: LibraryKey::Playlist(id.into()),
        to: None,
        index: Some(index),
    })
}

pub(crate) fn favorites_with(total: u32) -> Playlist {
    let mut favorites = favorites();
    favorites.total = total;
    favorites
}

pub(crate) fn innuendo() -> Track {
    track("9", "Innuendo", "Queen", "Innuendo")
}

pub(crate) fn mustapha() -> Track {
    track("8", "Mustapha", "Queen", "Jazz")
}

pub(crate) fn bicycle() -> Track {
    track("7", "Bicycle Race", "Queen", "Jazz")
}

/// A track of "A Night at the Opera", which the user can open.
pub(crate) fn in_opera(track: Track) -> Track {
    Track {
        album_id: Some("opera".into()),
        ..track
    }
}

pub(crate) fn opera() -> Album {
    Album {
        id: "opera".into(),
        name: "A Night at the Opera".into(),
        year: Some(1975),
        tracks: vec![in_opera(best_friend()), in_opera(bohemian())],
    }
}

pub(crate) const OPEN_OPERA: &str = "Open album “A Night at the Opera”";
pub(crate) const OPERA_SONGS: &str = "Songs in the album “A Night at the Opera”";

/// `track` by Queen, which the user can open.
pub(crate) fn by_queen(track: Track) -> Track {
    Track {
        artist_ids: vec![Some("queen".into())],
        ..track
    }
}

pub(crate) fn release(
    id: &str,
    name: &str,
    kind: ReleaseKind,
    date: &str,
    total_tracks: u32,
) -> Release {
    Release {
        id: id.into(),
        name: name.into(),
        kind,
        release_date: date.into(),
        total_tracks,
        cover: None,
    }
}

/// An album ("A Night at the Opera") and two singles, one older and one newer.
pub(crate) fn queen() -> Artist {
    Artist::new(
        "queen".into(),
        "Queen".into(),
        vec![
            release(
                "opera",
                "A Night at the Opera",
                ReleaseKind::Album,
                "1975-11-21",
                12,
            ),
            release(
                "bohemian-single",
                "Bohemian Rhapsody",
                ReleaseKind::Single,
                "1975-10-31",
                2,
            ),
            release(
                "innuendo-single",
                "Innuendo",
                ReleaseKind::Single,
                "1991-01-14",
                1,
            ),
        ],
    )
}

pub(crate) const OPEN_QUEEN: &str = "Open artist “Queen”";
pub(crate) const QUEEN_RELEASES: &str = "Albums and singles of “Queen”";
pub(crate) const OPERA_RELEASE: &str = "A Night at the Opera — Album · 1975 · 12 songs";

/// The songs of "A Night at the Opera", as read when the user drops it on a playlist (only a few).
pub(crate) fn opera_songs() -> Vec<Track> {
    vec![bohemian(), radio(), somebody()]
}

pub(crate) fn appended(tracks: Vec<Track>) -> Vec<Command> {
    vec![Command::EditPlaylist {
        playlist: favorites(),
        edit: PlaylistEdit::Append { tracks },
    }]
}

/// A track that is not in the queue of [`queue_fixture`].
pub(crate) fn innuendo_track() -> Track {
    track("9", "Innuendo", "Queen", "Innuendo")
}

/// «Festivals» (with «Calm» in it), then «Favorites» and «Hits».
pub(crate) fn festivals_library() -> Library {
    Library::new(vec![
        LibraryItem::Folder(Folder {
            id: "folder-1".into(),
            name: "Festivals".into(),
            items: vec![LibraryItem::Playlist("calm".into())],
        }),
        LibraryItem::Playlist("fav".into()),
        LibraryItem::Playlist("hits".into()),
    ])
}

pub(crate) const FESTIVALS_ROW: &str = "Festivals — Folder · 1 playlist";

/// The three commands of an album's menu, «Play», «Play next» and «Play
/// last», for "A Night at the Opera".
pub(crate) fn opera_menu_commands() -> Vec<Command> {
    [QueueAt::Now, QueueAt::Next(0), QueueAt::End]
        .into_iter()
        .map(|at| Command::QueueAlbum {
            id: "opera".into(),
            name: "A Night at the Opera".into(),
            at,
        })
        .collect()
}
