//! The Spotify Web API client against a mock server.

use std::sync::Arc;
use std::time::Duration;

use melodia::auth::{Session, SessionStore, TokenManager, unix_now};
use melodia::spotify::{ApiError, PlayOffset, PlayRequest, SpotifyClient};
use serde_json::{Value, json};
use wiremock::matchers::{
    body_json, body_string_contains, header, method, path, query_param, query_param_is_missing,
};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn session(access_token: &str, expires_in: i64) -> Session {
    Session {
        access_token: access_token.into(),
        refresh_token: "refresh-1".into(),
        expires_at: (unix_now() as i64 + expires_in) as u64,
        scope: String::new(),
    }
}

fn client(server: &MockServer, session: Session, store: Option<SessionStore>) -> SpotifyClient {
    // A proxy of the environment must not get the requests to the mock server.
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let tokens = TokenManager::new(http.clone(), &server.uri(), "client-id", session, store);
    SpotifyClient::new(http, format!("{}/v1", server.uri()), Arc::new(tokens))
}

fn track_json(id: &str, name: &str) -> Value {
    json!({
        "type": "track",
        "id": id,
        "uri": format!("spotify:track:{id}"),
        "name": name,
        "duration_ms": 215_000,
        "artists": [{ "name": "Queen" }, { "name": "David Bowie" }],
        "album": {
            "name": "Hot Space",
            "images": [
                { "url": "https://i.scdn.co/640", "width": 640, "height": 640 },
                { "url": "https://i.scdn.co/300", "width": 300, "height": 300 },
                { "url": "https://i.scdn.co/64", "width": 64, "height": 64 }
            ]
        }
    })
}

#[tokio::test]
async fn only_the_first_search_page_asks_for_albums_and_artists() {
    let server = MockServer::start().await;
    for (offset, types) in [("0", "track,album,artist"), ("10", "track")] {
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .and(query_param("q", "under pressure"))
            .and(query_param("type", types))
            .and(query_param("limit", "10"))
            .and(query_param("offset", offset))
            .and(query_param("market", "from_token"))
            .and(header("authorization", "Bearer token-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "tracks": { "items": [track_json("1", "Under Pressure")], "total": 42 }
            })))
            .expect(1)
            .mount(&server)
            .await;
    }

    let client = client(&server, session("token-1", 3600), None);
    for offset in [0, 10] {
        let page = client.search("under pressure", offset).await.unwrap();
        assert_eq!((page.offset, page.total), (offset, 42));
        assert_eq!(page.tracks[0].name, "Under Pressure");
    }
}

#[tokio::test]
async fn an_empty_playback_state_means_that_nothing_plays() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let state = client(&server, session("token-1", 3600), None)
        .playback_state()
        .await
        .unwrap();
    assert!(state.is_none());
}

#[tokio::test]
async fn the_playback_state_has_the_track_the_position_and_the_device() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player"))
        .and(query_param("market", "from_token"))
        .and(query_param_is_missing("additional_types"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device": {
                "id": "dev1", "name": "Living Room", "type": "Speaker", "is_active": true,
                "volume_percent": 35, "supports_volume": true
            },
            "is_playing": true,
            "shuffle_state": true,
            "progress_ms": 61_000,
            "item": track_json("1", "Under Pressure"),
            "currently_playing_type": "track"
        })))
        .mount(&server)
        .await;

    let state = client(&server, session("token-1", 3600), None)
        .playback_state()
        .await
        .unwrap()
        .unwrap();
    assert!(state.is_playing);
    assert!(state.shuffle);
    assert_eq!(state.progress_ms, 61_000);
    assert_eq!(state.track.unwrap().name, "Under Pressure");
    let device = state.device.unwrap();
    assert_eq!(
        (device.id.as_str(), device.name.as_str()),
        ("dev1", "Living Room")
    );
    assert_eq!(device.volume_percent, Some(35));
}

#[tokio::test]
async fn the_queue_has_only_the_next_tracks() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player/queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "currently_playing": track_json("1", "Under Pressure"),
            "queue": [
                track_json("2", "Radio Ga Ga"),
                { "type": "episode", "uri": "spotify:episode:9", "name": "Chapter 1", "duration_ms": 1000,
                  "images": [], "show": { "name": "Podcast", "images": [] } },
                { "type": "something-new", "uri": "x", "name": "?" }
            ]
        })))
        .mount(&server)
        .await;

    let queue = client(&server, session("token-1", 3600), None)
        .queue()
        .await
        .unwrap();
    assert_eq!(
        queue.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        ["Radio Ga Ga"],
        "the app shows no episodes and no unknown items"
    );
}

#[tokio::test]
async fn restricted_devices_are_not_listed() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player/devices"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "devices": [
                { "id": "pc", "name": "PC", "type": "Computer", "is_active": false, "is_restricted": false },
                { "id": "tv", "name": "Tele", "type": "TV", "is_active": false, "is_restricted": true }
            ]
        })))
        .mount(&server)
        .await;

    let devices = client(&server, session("token-1", 3600), None)
        .devices()
        .await
        .unwrap();
    let names: Vec<_> = devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(
        names,
        ["PC"],
        "the Web API cannot control a restricted device"
    );
}

#[tokio::test]
async fn an_expired_token_is_refreshed_and_saved_before_the_request() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=refresh-1"))
        .and(body_string_contains("client_id=client-id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "token-2",
            "token_type": "Bearer",
            "expires_in": 3600,
            "refresh_token": "refresh-2",
            "scope": "user-read-playback-state"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/me"))
        .and(header("authorization", "Bearer token-2"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "nuria", "display_name": "Nuria" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("session.json"));
    let client = client(&server, session("token-1", -10), Some(store.clone()));
    let profile = client.current_user().await.unwrap();
    assert_eq!(profile.display_name, "Nuria");

    let saved = store.load().expect("the refreshed session is persisted");
    assert_eq!(saved.access_token, "token-2");
    assert_eq!(saved.refresh_token, "refresh-2");
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_and_the_request_is_sent_again() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player/queue"))
        .and(header("authorization", "Bearer token-1"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": { "status": 401, "message": "The access token expired" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "token-2", "token_type": "Bearer", "expires_in": 3600
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/me/player/queue"))
        .and(header("authorization", "Bearer token-2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "queue": [] })))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server, session("token-1", 3600), None);
    assert!(client.queue().await.unwrap().is_empty());
    // Without a new refresh token, the previous one stays valid.
    assert_eq!(client.tokens().session().await.refresh_token, "refresh-1");
}

#[tokio::test]
async fn a_revoked_refresh_token_ends_the_session() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant", "error_description": "Refresh token revoked"
        })))
        .mount(&server)
        .await;
    let result = client(&server, session("token-1", -10), None).queue().await;
    assert_eq!(result, Err(ApiError::SessionExpired));
}

#[tokio::test]
async fn the_player_commands_send_the_expected_requests() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/play"))
        .and(query_param("device_id", "dev1"))
        .and(body_json(json!({
            "uris": ["spotify:track:1", "spotify:track:2"],
            "offset": { "position": 1 }
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/me/player/previous"))
        .and(header("content-length", "0"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/seek"))
        .and(query_param("position_ms", "90000"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/play"))
        .and(body_json(json!({
            "uris": ["spotify:track:3", "spotify:track:4"],
            "offset": { "position": 0 },
            "position_ms": 61_000
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/volume"))
        .and(query_param("volume_percent", "100"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/shuffle"))
        .and(query_param("state", "false"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/me/player/queue"))
        .and(query_param("uri", "spotify:track:5"))
        .and(header("content-length", "0"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player"))
        .and(body_json(json!({ "device_ids": ["dev2"], "play": true })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server, session("token-1", 3600), None);
    let request = PlayRequest {
        uris: vec!["spotify:track:1".into(), "spotify:track:2".into()],
        offset: PlayOffset { position: 1 },
        position_ms: None,
    };
    client.play(Some("dev1"), Some(&request)).await.unwrap();
    // The queue in a new order, and the current track resumes from its position.
    let request = PlayRequest {
        uris: vec!["spotify:track:3".into(), "spotify:track:4".into()],
        offset: PlayOffset { position: 0 },
        position_ms: Some(61_000),
    };
    client.play(None, Some(&request)).await.unwrap();
    client.previous().await.unwrap();
    client.seek(90_000).await.unwrap();
    client.set_volume(140).await.unwrap();
    client.set_shuffle(false).await.unwrap();
    client.add_to_queue("spotify:track:5").await.unwrap();
    client.transfer_playback("dev2", true).await.unwrap();
}

#[tokio::test]
async fn playlists_are_created_empty_and_private() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/me/playlists"))
        .and(body_json(json!({ "name": "Road Trip", "public": false })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "new-1",
            "name": "Road Trip",
            "owner": { "id": "nuria", "display_name": "Nuria" },
            "collaborative": false,
            "images": null,
            "items": { "total": 0 }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let playlist = client(&server, session("token-1", 3600), None)
        .create_playlist("Road Trip")
        .await
        .unwrap();
    assert_eq!(playlist.id, "new-1");
    assert_eq!(playlist.name, "Road Trip");
    assert_eq!(playlist.owner, "Nuria");
    assert_eq!(playlist.total, 0);
    assert!(playlist.editable);
}

#[tokio::test]
async fn playlists_are_renamed() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/v1/playlists/pl-1"))
        .and(body_json(json!({ "name": "Road Trip" })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    client(&server, session("token-1", 3600), None)
        .rename_playlist("pl-1", "Road Trip")
        .await
        .unwrap();
}

#[tokio::test]
async fn an_album_is_read_with_all_its_tracks_and_its_year() {
    let server = MockServer::start().await;
    let simple = |n: u32, name: &str| {
        json!({
            "type": "track",
            "uri": format!("spotify:track:{n}"),
            "name": name,
            "duration_ms": 200_000,
            "artists": [{ "name": "Queen" }]
        })
    };
    Mock::given(method("GET"))
        .and(path("/v1/albums/opera"))
        .and(query_param("market", "from_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "opera",
            "name": "A Night at the Opera",
            "release_date": "1975-11-21",
            "release_date_precision": "day",
            "images": [{ "url": "https://i.scdn.co/640", "width": 640, "height": 640 }],
            "tracks": {
                "items": [simple(1, "Death on Two Legs"), simple(2, "You're My Best Friend")],
                "total": 3,
                "next": "…"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/albums/opera/tracks"))
        .and(query_param("offset", "2"))
        .and(query_param("limit", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [simple(3, "Bohemian Rhapsody")],
            "total": 3
        })))
        .expect(1)
        .mount(&server)
        .await;

    let album = client(&server, session("token-1", 3600), None)
        .album("opera")
        .await
        .unwrap();
    assert_eq!(album.name, "A Night at the Opera");
    assert_eq!(album.year, Some(1975));
    let names: Vec<_> = album.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Death on Two Legs",
            "You're My Best Friend",
            "Bohemian Rhapsody"
        ]
    );
}

#[tokio::test]
async fn an_artist_is_read_with_their_albums_and_singles() {
    let server = MockServer::start().await;
    let release = |id: &str, kind: &str, date: &str| {
        json!({
            "id": id,
            "name": id.to_uppercase(),
            "album_type": kind,
            "release_date": date,
            "total_tracks": 10,
            "images": []
        })
    };
    Mock::given(method("GET"))
        .and(path("/v1/artists/queen"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "queen",
            "name": "Queen"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/artists/queen/albums"))
        .and(query_param("include_groups", "album,single"))
        .and(query_param("market", "from_token"))
        .and(query_param("limit", "10"))
        .and(query_param("offset", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [
                release("opera", "album", "1975-11-21"),
                release("innuendo", "album", "1991-02-04"),
            ],
            "total": 3
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/artists/queen/albums"))
        .and(query_param("offset", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [release("bohemian", "single", "1975-10-31")],
            "total": 3
        })))
        .expect(1)
        .mount(&server)
        .await;

    let artist = client(&server, session("token-1", 3600), None)
        .artist("queen")
        .await
        .unwrap();
    assert_eq!(artist.name, "Queen");
    let ids: Vec<_> = artist.releases.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["innuendo", "opera", "bohemian"]);
}

#[tokio::test]
async fn liked_songs_use_the_library_endpoints_with_uris() {
    let server = MockServer::start().await;
    let uris = "spotify:track:1,spotify:track:2";
    Mock::given(method("GET"))
        .and(path("/v1/me/library/contains"))
        .and(query_param("uris", uris))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([false, true])))
        .expect(1)
        .mount(&server)
        .await;
    for http_method in ["PUT", "DELETE"] {
        Mock::given(method(http_method))
            .and(path("/v1/me/library"))
            .and(query_param("uris", "spotify:track:1"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
    }
    let api = client(&server, session("token-1", 3600), None);
    let both = ["spotify:track:1".to_owned(), "spotify:track:2".to_owned()];
    assert_eq!(api.library_contains(&both).await.unwrap(), [false, true]);
    api.save_to_library(&both[..1]).await.unwrap();
    api.remove_from_library(&both[..1]).await.unwrap();
}

#[tokio::test]
async fn after_a_429_nothing_is_sent_until_the_wait_is_over() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player/pause"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "30"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/me/player/next"))
        .respond_with(ResponseTemplate::new(204))
        .expect(0)
        .mount(&server)
        .await;

    let client = client(&server, session("token-1", 3600), None);
    assert_eq!(
        client.pause().await,
        Err(ApiError::RateLimited(Duration::from_secs(30)))
    );
    // Other requests, also from clones, also wait: they fail, and the client does not send them.
    for api in [client.clone(), client] {
        match api.next().await {
            Err(ApiError::RateLimited(wait)) => {
                assert!(wait > Duration::from_secs(25) && wait <= Duration::from_secs(30));
            }
            other => panic!("expected to be rate limited, got {other:?}"),
        }
        assert!(api.pause().await.is_err());
    }
}
