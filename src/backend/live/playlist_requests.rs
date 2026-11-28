//! The Web API requests for playlists: the list, the entries, and the steps of an edit. They run
//! in the playlist tasks.

use std::collections::hash_map::Entry;

use super::playlists::{EditError, ExpectedChanges, Mirrors};
use super::session::{SessionProfile, user_profile};
use crate::backend::playlist_sync::{ApiStep, PlaylistMirror};
use crate::model::{Playlist, PlaylistEdit, Track};
use crate::spotify::{ApiError, SpotifyClient};
use crate::util;

/// The maximum number of tracks of a playlist that the playlist panel shows.
const MAX_SHOWN_PLAYLIST_TRACKS: usize = 500;

/// The user's playlists. Immediately after an edit, `GET /me/playlists` can show the count (or
/// name) from before the edit. That can undo on the screen what the UI already shows (or not show
/// a new playlist). The edit succeeded, so the function keeps the value of `expected` one time.
/// Later loads show Spotify's value.
pub(super) async fn fetch_playlists(
    api: &SpotifyClient,
    profile: &SessionProfile,
    expected: &ExpectedChanges,
) -> Result<(String, Vec<Playlist>), ApiError> {
    let user = user_profile(api, profile).await?.id.clone();
    let mut playlists = api.playlists(&user).await?;
    let mut expected = util::lock(expected);
    for playlist in &mut playlists {
        if let Some(total) = expected.totals.remove(&playlist.id) {
            playlist.total = total;
        }
        if let Some(name) = expected.names.remove(&playlist.id) {
            playlist.name = name;
        }
    }
    // Spotify lists new playlists first.
    for created in std::mem::take(&mut expected.created) {
        if !playlists.iter().any(|p| p.id == created.id) {
            playlists.insert(0, created);
        }
    }
    Ok((user, playlists))
}

/// Reads the entries of the playlist `id` (and its version): the data that edits need, and the
/// tracks to show.
pub(super) async fn read_playlist(
    api: &SpotifyClient,
    id: &str,
) -> Result<(PlaylistMirror, Vec<Track>, u32), ApiError> {
    // Read the version first: thus the entries are as new as the version, or newer.
    let snapshot = api.playlist_snapshot(id).await.unwrap_or_else(|error| {
        log::debug!("No snapshot for playlist {id}: {error}");
        None
    });
    let read = api
        .playlist_entries(id, 0, MAX_SHOWN_PLAYLIST_TRACKS)
        .await?;
    let uris = read
        .entries
        .iter()
        .map(|entry| entry.as_ref().map(|track| track.uri.clone()))
        .collect();
    let mirror = PlaylistMirror::new(uris, read.complete, snapshot);
    let tracks = read.entries.into_iter().flatten().collect();
    Ok((mirror, tracks, read.total))
}

/// True if the playlist `id` has `uri`. It reads the entries of the playlist if they are not
/// known (all entries, if necessary).
pub(super) async fn playlist_has(
    api: &SpotifyClient,
    mirrors: &Mirrors,
    id: &str,
    uri: &str,
) -> Result<bool, ApiError> {
    let found = playlist_has_any(api, mirrors, id, std::slice::from_ref(&uri.to_owned())).await?;
    Ok(!found.is_empty())
}

/// The items of `uris` that the playlist `id` has. It reads the entries of the playlist if they
/// are not known (all entries, if necessary).
pub(super) async fn playlist_has_any(
    api: &SpotifyClient,
    mirrors: &Mirrors,
    id: &str,
    uris: &[String],
) -> Result<Vec<String>, ApiError> {
    let mut mirrors = mirrors.lock().await;
    let mirror = match mirrors.entry(id.to_owned()) {
        Entry::Occupied(occupied) => occupied.into_mut(),
        Entry::Vacant(vacant) => vacant.insert(read_playlist(api, id).await?.0),
    };
    if uris.iter().any(|uri| mirror.has(uri).is_none()) {
        read_the_rest(api, id, mirror).await?;
    }
    Ok(uris
        .iter()
        .filter(|uri| mirror.has(uri) == Some(true))
        .cloned()
        .collect())
}

/// Reads the entries of the playlist `id` that `mirror` does not have yet. After this, `mirror`
/// has all of them.
async fn read_the_rest(
    api: &SpotifyClient,
    id: &str,
    mirror: &mut PlaylistMirror,
) -> Result<(), ApiError> {
    let rest = api
        .playlist_entries(id, mirror.entries_read(), usize::MAX)
        .await?;
    mirror.complete_with(
        rest.entries
            .into_iter()
            .map(|entry| entry.map(|track| track.uri)),
    );
    Ok(())
}

/// Makes `edit` in the playlist `id`, in Spotify.
pub(super) async fn apply_playlist_edit(
    api: &SpotifyClient,
    mirrors: &Mirrors,
    id: &str,
    edit: &PlaylistEdit,
) -> Result<(), EditError> {
    let mut mirrors = mirrors.lock().await;
    // An add at the end needs no positions (and no read of the playlist).
    if !matches!(
        edit,
        PlaylistEdit::Insert { index: None, .. } | PlaylistEdit::Append { .. }
    ) && let Entry::Vacant(vacant) = mirrors.entry(id.to_owned())
    {
        vacant.insert(read_playlist(api, id).await?.0);
    }
    let mut unknown = PlaylistMirror::default();
    let mirror = mirrors.get_mut(id).unwrap_or(&mut unknown);
    if mirror.needs_all_for(edit) {
        // Other copies of the track can be in the entries that the backend did not read.
        read_the_rest(api, id, mirror).await?;
    }
    let result = run_playlist_steps(api, mirror, id, edit).await;
    if result.is_err() {
        // The state is not known: read it again before the next edit.
        mirrors.remove(id);
    }
    result
}

async fn run_playlist_steps(
    api: &SpotifyClient,
    mirror: &mut PlaylistMirror,
    id: &str,
    edit: &PlaylistEdit,
) -> Result<(), EditError> {
    let steps = mirror.plan(edit).map_err(EditError::Plan)?;
    for step in steps {
        let snapshot = mirror.snapshot.as_deref();
        let new_snapshot = match &step {
            ApiStep::Reorder {
                range_start,
                insert_before,
            } => {
                api.reorder_playlist(id, *range_start, *insert_before, snapshot)
                    .await?
            }
            ApiStep::RemoveAll { uri } => api.remove_from_playlist(id, uri).await?,
            ApiStep::Add { uri, position } => {
                api.add_to_playlist(id, std::slice::from_ref(uri), *position)
                    .await?
            }
            ApiStep::Append { uris } => api.add_to_playlist(id, uris, None).await?,
        };
        if new_snapshot.is_some() {
            mirror.snapshot = new_snapshot;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::backend::live::test_support::client;

    async fn mount(server: &MockServer, verb: &str, at: &str, status: u16, body: Value) {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server)
            .await;
    }

    fn track_json(id: &str, name: &str) -> Value {
        json!({
            "type": "track",
            "uri": format!("spotify:track:{id}"),
            "name": name,
            "duration_ms": 240_000,
            "artists": [{ "name": "Queen" }],
            "album": { "name": "Innuendo", "images": [] }
        })
    }

    /// «Favorites» with two tracks, at the version `s1`.
    async fn mount_favorites(server: &MockServer) {
        mount(
            server,
            "GET",
            "/v1/playlists/mine",
            200,
            json!({ "snapshot_id": "s1" }),
        )
        .await;
        let items = json!({
            "total": 2,
            "items": [
                { "item": track_json("a", "Innuendo") },
                { "item": track_json("b", "I'm Going Slightly Mad") }
            ]
        });
        mount(server, "GET", "/v1/playlists/mine/items", 200, items).await;
    }

    fn shown(playlists: &[Playlist]) -> Vec<(&str, &str, u32)> {
        playlists
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str(), p.total))
            .collect()
    }

    #[tokio::test]
    async fn the_values_of_successful_edits_show_one_time() {
        let server = MockServer::start().await;
        mount(&server, "GET", "/v1/me", 200, json!({ "id": "nuria" })).await;
        let favorites = json!({
            "id": "mine", "name": "Favorites", "collaborative": false,
            "owner": { "id": "nuria", "display_name": "Nuria" },
            "images": [], "items": { "total": 4 }
        });
        let list = json!({ "total": 1, "items": [favorites] });
        mount(&server, "GET", "/v1/me/playlists", 200, list).await;
        let api = client(&server.uri(), "");
        let profile = SessionProfile::default();
        let expected = ExpectedChanges::default();
        {
            let mut expected = util::lock(&expected);
            expected.totals.insert("mine".into(), 3);
            expected.names.insert("mine".into(), "Best of".into());
            expected.created.push(Playlist {
                id: "new".into(),
                name: "Road Trip".into(),
                owner: "Nuria".into(),
                total: 0,
                cover: None,
                editable: true,
                snapshot: None,
            });
        }

        let (user, playlists) = fetch_playlists(&api, &profile, &expected).await.unwrap();
        assert_eq!(user, "nuria");
        assert_eq!(
            shown(&playlists),
            [("new", "Road Trip", 0), ("mine", "Best of", 3)]
        );
        // Later loads show what Spotify tells.
        let (_, playlists) = fetch_playlists(&api, &profile, &expected).await.unwrap();
        assert_eq!(shown(&playlists), [("mine", "Favorites", 4)]);
    }

    #[tokio::test]
    async fn a_read_playlist_knows_its_version_and_its_entries() {
        let server = MockServer::start().await;
        mount_favorites(&server).await;
        let api = client(&server.uri(), "");
        let (mirror, tracks, total) = read_playlist(&api, "mine").await.unwrap();
        assert_eq!(mirror.snapshot.as_deref(), Some("s1"));
        assert_eq!(mirror.has("spotify:track:a"), Some(true));
        assert_eq!(total, 2);
        let names: Vec<_> = tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Innuendo", "I'm Going Slightly Mad"]);
    }

    #[tokio::test]
    async fn a_playlist_is_read_one_time_to_look_for_tracks() {
        let server = MockServer::start().await;
        mount_favorites(&server).await;
        let api = client(&server.uri(), "");
        let mirrors = Mirrors::default();
        let wanted = ["spotify:track:b".to_owned(), "spotify:track:z".to_owned()];
        let found = playlist_has_any(&api, &mirrors, "mine", &wanted)
            .await
            .unwrap();
        assert_eq!(found, ["spotify:track:b"]);
        assert!(
            playlist_has(&api, &mirrors, "mine", "spotify:track:a")
                .await
                .unwrap()
        );
        let reads = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path() == "/v1/playlists/mine/items")
            .count();
        assert_eq!(reads, 1);
    }

    #[tokio::test]
    async fn an_add_at_the_end_needs_no_read_of_the_playlist() {
        let server = MockServer::start().await;
        let answer = json!({ "snapshot_id": "s2" });
        mount(&server, "POST", "/v1/playlists/mine/items", 201, answer).await;
        let api = client(&server.uri(), "");
        let edit = PlaylistEdit::Append {
            tracks: vec![crate::test_data::track("a", "Innuendo")],
        };
        apply_playlist_edit(&api, &Mirrors::default(), "mine", &edit)
            .await
            .unwrap();
        let requests = server.received_requests().await.unwrap();
        let methods: Vec<_> = requests.iter().map(|r| r.method.as_str()).collect();
        assert_eq!(methods, ["POST"]);
    }

    #[tokio::test]
    async fn a_failed_edit_forgets_the_entries_of_the_playlist() {
        let server = MockServer::start().await;
        mount_favorites(&server).await;
        let error = json!({ "error": { "status": 400, "message": "Bad request" } });
        mount(&server, "DELETE", "/v1/playlists/mine/items", 400, error).await;
        let api = client(&server.uri(), "");
        let mirrors = Mirrors::default();
        let edit = PlaylistEdit::Remove {
            index: 0,
            uri: "spotify:track:a".into(),
        };
        let result = apply_playlist_edit(&api, &mirrors, "mine", &edit).await;
        assert!(result.is_err());
        // The next edit reads the playlist again.
        assert!(!mirrors.lock().await.contains_key("mine"));
    }
}
