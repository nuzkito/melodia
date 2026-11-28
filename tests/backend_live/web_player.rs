//! «Play in this app»: the token, the permissions and the errors of the player page.

use crate::prelude::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_web_player_gets_a_token_and_receives_the_music() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    Mock::given(method("PUT"))
        .and(path("/v1/me/player"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let host = fake_host(
        |_| {
            vec![
                page(r#"{"type":"log","message":"page up"}"#),
                page(r#"{"type":"need_token"}"#),
            ]
        },
        |token| match token {
            "token-1" => vec![page(r#"{"type":"ready","device_id":"web-device"}"#)],
            _ => vec![page(
                r#"{"type":"error","kind":"authentication_error","message":"unexpected token"}"#,
            )],
        },
    );
    let (mut backend, _dir) =
        start_web_player(&server, "user-read-playback-state streaming", Some(host)).await;

    backend
        .web_status(|s| *s == WebPlayerStatus::Starting)
        .await;
    let ready = backend
        .web_status(|s| !matches!(s, WebPlayerStatus::Starting))
        .await;
    assert_eq!(
        ready,
        WebPlayerStatus::Ready {
            device_id: "web-device".into()
        }
    );
    // The music moved to the new device and continues to play.
    let transfer = wait_for_request(&server, "PUT", "/v1/me/player").await;
    let body: Value = serde_json::from_slice(&transfer.body).unwrap();
    assert_eq!(body, json!({ "device_ids": ["web-device"], "play": true }));

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_web_player_needs_the_streaming_permission() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;
    let (mut backend, _dir) =
        start_web_player(&server, "user-read-playback-state", Some(silent_host())).await;

    assert_eq!(
        backend.web_status(|_| true).await,
        WebPlayerStatus::NeedsReauth
    );

    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_web_player_is_unavailable_without_a_host() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;

    let (mut backend, _dir) = start_web_player(&server, "streaming", None).await;
    assert!(matches!(
        backend.web_status(|_| true).await,
        WebPlayerStatus::Unavailable(_)
    ));
    backend.stop().await;

    // The window of the page is gone.
    let (gone, requests) = WebPlayerHost::new(|| {});
    drop(requests);
    let (mut backend, _dir) = start_web_player(&server, "streaming", Some(gone)).await;
    let WebPlayerStatus::Failed(message) = backend.web_status(|_| true).await else {
        panic!("expected a failure");
    };
    assert!(message.contains("isn't responding"), "{message}");
    backend.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_web_player_reports_drm_errors_and_crashes() {
    let server = MockServer::start().await;
    mount_playing_account(&server).await;

    let drm = fake_host(
        |_| {
            vec![page(
                r#"{"type":"error","kind":"initialization_error","message":"Failed to initialize player"}"#,
            )]
        },
        |_| Vec::new(),
    );
    let (mut backend, _dir) = start_web_player(&server, "streaming", Some(drm)).await;
    let WebPlayerStatus::Failed(message) = backend
        .web_status(|s| matches!(s, WebPlayerStatus::Failed(_)))
        .await
    else {
        unreachable!()
    };
    assert!(
        message.contains("DRM") && message.contains("Failed to initialize player"),
        "{message}"
    );
    backend.stop().await;

    let crash = fake_host(|_| vec![PlayerEvent::Closed], |_| Vec::new());
    let (mut backend, _dir) = start_web_player(&server, "streaming", Some(crash)).await;
    let WebPlayerStatus::Failed(message) = backend
        .web_status(|s| matches!(s, WebPlayerStatus::Failed(_)))
        .await
    else {
        unreachable!()
    };
    assert!(message.contains("closed unexpectedly"), "{message}");
    backend.stop().await;
}
