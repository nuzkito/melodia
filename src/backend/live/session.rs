//! The session: restore, login, logout and the permissions of the session.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use tokio::sync::{OnceCell, watch};

use super::LiveBackend;
use super::playing::FETCH_RETRIES;
use super::playlists::Mirrors;
use super::volume::spawn_volume_task;
use crate::auth::{self, AuthError, OAuthConfig, Session, TokenManager};
use crate::backend::protocol::{AuthStatus, Event, ToastKind};
use crate::backend::response_cache;
use crate::model::{PlaybackSnapshot, UserProfile};
use crate::spotify::{ApiError, SpotifyClient};
use crate::util;

pub(super) type LoginResult = Result<Session, AuthError>;

/// The profile of the session's user. Its ID does not change during the session, so the backend
/// sends `GET /me` one time, not at each load of the playlists. When a read fails, the next load
/// tries again.
pub(super) type SessionProfile = Arc<OnceCell<UserProfile>>;

/// The session's user, which the backend reads from Spotify the first time it is necessary. The
/// login reads it two times at the same time: the second read waits for the first.
pub(super) async fn user_profile<'a>(
    api: &SpotifyClient,
    profile: &'a SessionProfile,
) -> Result<&'a UserProfile, ApiError> {
    profile.get_or_try_init(|| api.current_user()).await
}

/// True if a session with `scope` (permissions with spaces between them) has all of `needed`.
fn has_scopes(scope: &str, needed: &[&str]) -> bool {
    needed
        .iter()
        .all(|needed| scope.split_whitespace().any(|granted| granted == *needed))
}

// Sessions from older versions of the app can lack the permissions of newer features: «Play in
// this app», the playlists panel, «Liked Songs».
pub(super) fn has_streaming_scope(scope: &str) -> bool {
    has_scopes(scope, &["streaming"])
}

pub(super) fn has_playlist_scopes(scope: &str) -> bool {
    has_scopes(scope, &["playlist-read-private", "playlist-modify-private"])
}

pub(super) fn has_library_scopes(scope: &str) -> bool {
    has_scopes(scope, &["user-library-read", "user-library-modify"])
}

impl LiveBackend {
    pub(super) fn restore_session(&mut self) {
        match (self.config.client_id.clone(), self.store.load()) {
            (Some(client_id), Some(session)) => {
                log::info!("Restoring saved Spotify session");
                self.begin_session(session, client_id);
                self.restore_queue();
            }
            _ => self.emit_logged_out(None),
        }
    }

    pub(super) fn emit_logged_out(&self, error: Option<String>) {
        self.sink.send(Event::Auth(AuthStatus::LoggedOut {
            client_id: self.config.client_id.clone(),
            redirect_uri: self.config.redirect_uri(),
            error,
        }));
    }

    fn begin_session(&mut self, session: Session, client_id: String) {
        let tokens = TokenManager::new(
            self.http.clone(),
            &self.config.accounts_base,
            client_id,
            session,
            Some(self.store.clone()),
        );
        let api = SpotifyClient::new(self.http.clone(), &self.config.api_base, Arc::new(tokens));
        self.api = Some(api.clone());
        // Data that a different account read can be incorrect for this account. The backend first
        // saves the data read until now, for the account that read it.
        self.save_cache();
        let cache_generation = {
            let mut cache = util::lock(&self.cache);
            cache.clear();
            cache.generation()
        };
        self.profile = SessionProfile::default();
        // Ask one time what plays now. After that, the player page reports it.
        self.startup_fetch = true;
        self.where_check = false;
        self.fetch_retries = FETCH_RETRIES;
        self.state_fetch_at = Some(Instant::now());
        self.queue_stale = true;
        self.set_elsewhere(None);
        // «Play in this app» is the default device, if nothing plays on a different device. The
        // backend decides this when Spotify tells what plays.
        self.web_autostart = self.config.web_player.is_some();
        let (volume_tx, volume_rx) = watch::channel(None);
        self.volume_tx = volume_tx;
        let volume_task = spawn_volume_task(
            api.clone(),
            self.sink.clone(),
            volume_rx,
            self.config.config_dir.clone(),
        );
        if let Some(previous) = self.volume_task.replace(volume_task) {
            previous.abort();
        }
        self.sink
            .send(Event::Auth(AuthStatus::LoggedIn { demo: false }));
        self.load_playlists();

        let sink = self.sink.clone();
        let profile = self.profile.clone();
        let cache = Arc::clone(&self.cache);
        let config_dir = self.config.config_dir.clone();
        tokio::spawn(async move {
            match user_profile(&api, &profile).await {
                Ok(profile) => {
                    // The answers that earlier sessions of this account saved.
                    let saved = tokio::task::spawn_blocking(move || {
                        response_cache::read_saved(&config_dir)
                    })
                    .await
                    .ok()
                    .flatten();
                    util::lock(&cache).adopt(
                        &profile.id,
                        cache_generation,
                        saved,
                        SystemTime::now(),
                    );
                    sink.send(Event::Profile(profile.clone()));
                }
                Err(error) => log::warn!("Could not load the user profile: {error}"),
            }
        });
    }

    pub(super) fn start_login(&mut self, client_id: Option<String>) {
        if let Some(client_id) = client_id
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            && self.config.client_id.as_deref() != Some(client_id.as_str())
            && let Err(error) = self.config.save_client_id(&client_id)
        {
            log::warn!("Could not save the Client ID: {error}");
            self.config.client_id = Some(client_id);
        }
        let Some(client_id) = self.config.client_id.clone() else {
            self.emit_logged_out(Some("Enter your Spotify app's Client ID.".into()));
            return;
        };
        if let Some(task) = self.login_task.take() {
            task.abort();
        }

        let oauth = OAuthConfig {
            client_id,
            accounts_base: self.config.accounts_base.clone(),
            redirect_port: self.config.redirect_port,
            bind_addr: self.config.callback_bind,
        };
        let http = self.http.clone();
        let sink = self.sink.clone();
        let results = self.login_tx.clone();
        self.login_task = Some(tokio::spawn(async move {
            let result = auth::login(&http, &oauth, |auth_url| {
                let redirect_uri = url::Url::parse(auth_url)
                    .ok()
                    .and_then(|url| {
                        url.query_pairs()
                            .find(|(key, _)| key == "redirect_uri")
                            .map(|(_, value)| value.into_owned())
                    })
                    .unwrap_or_default();
                sink.send(Event::Auth(AuthStatus::WaitingForBrowser {
                    auth_url: auth_url.to_owned(),
                    redirect_uri,
                }));
            })
            .await;
            let _ = results.send(result);
        }));
    }

    pub(super) async fn finish_login(&mut self, result: LoginResult) {
        self.login_task = None;
        match result {
            Ok(session) => {
                if let Err(error) = self.store.save(&session) {
                    log::warn!("Could not save the session: {error}");
                    self.sink.toast(
                        ToastKind::Error,
                        "Could not save the session: you'll have to connect your account again next time.",
                    );
                }
                let client_id = self.config.client_id.clone().unwrap_or_default();
                self.begin_session(session, client_id);
                if std::mem::take(&mut self.web_after_login) {
                    self.start_web_player().await;
                }
                if let Some((track, liked)) = self.liked_after_login.take() {
                    self.change_liked(track, liked, true).await;
                }
            }
            Err(error) => {
                log::warn!("Login failed: {error}");
                self.web_after_login = false;
                self.liked_after_login = None;
                let message = capitalize(&error.to_string());
                if self.api.is_some() {
                    // The new login failed: the previous session still works.
                    self.sink
                        .send(Event::Auth(AuthStatus::LoggedIn { demo: false }));
                    self.sink.toast(ToastKind::Error, message);
                } else {
                    self.emit_logged_out(Some(message));
                }
            }
        }
    }

    pub(super) fn logout(&mut self, error: Option<String>) {
        self.abort_tasks();
        self.stop_web_player();
        self.api = None;
        self.save_cache();
        util::lock(&self.cache).clear();
        if let Err(error) = self.store.clear() {
            log::warn!("Could not delete the session file: {error}");
        }
        self.history.clear();
        self.playback = PlaybackSnapshot::idle();
        self.upcoming.clear();
        self.expectation = None;
        self.dismissed = None;
        self.give_queue_back();
        self.queue_stale = false;
        self.state_fetch_at = None;
        self.startup_fetch = false;
        self.where_check = false;
        self.set_elsewhere(None);
        self.volume_hold = None;
        self.moved_to = None;
        self.devices.clear();
        self.web_autostart = false;
        self.web_pending = None;
        self.resume_pending = None;
        self.store_resume(None);
        self.mirrors = Mirrors::default();
        self.liked_changes.clear();
        self.liked_after_login = None;
        self.sink.send(Event::Playback(self.playback.clone()));
        self.emit_queue();
        self.sink.send(Event::Devices(Vec::new()));
        self.emit_logged_out(error);
    }

    pub(super) fn abort_tasks(&mut self) {
        for task in [
            self.login_task.take(),
            self.search_task.take(),
            self.album_task.take(),
            self.artist_task.take(),
            self.volume_task.take(),
            self.playlists_task.take(),
            self.playlist_chain.take(),
            self.liked_chain.take(),
        ]
        .into_iter()
        .flatten()
        {
            task.abort();
        }
        self.liked_checks.abort_all();
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::{Fixture, playing};
    use crate::backend::protocol::Command;
    use crate::model::Device;
    use crate::test_data::track;

    #[test]
    fn play_in_this_app_needs_the_streaming_permission() {
        assert!(!has_streaming_scope("user-library-read"));
        assert!(has_streaming_scope("user-library-read streaming"));
    }

    #[tokio::test]
    async fn a_logout_forgets_the_queue_and_what_plays() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.playback = playing(track("a", "Bohemian Rhapsody"), 0, None);
        fixture.backend.upcoming = vec![track("b", "Under Pressure")];
        fixture.backend.queue_owned = true;
        fixture.backend.logout(None);
        assert!(fixture.backend.api.is_none());
        assert!(fixture.backend.upcoming.is_empty());
        assert!(!fixture.backend.queue_owned);
        assert_eq!(fixture.backend.playback.track, None);
        let events = fixture.events();
        assert!(events.contains(&Event::Devices(Vec::<Device>::new())));
        assert!(matches!(
            events.last(),
            Some(Event::Auth(AuthStatus::LoggedOut { error: None, .. }))
        ));
    }

    #[tokio::test]
    async fn a_login_needs_a_client_id() {
        let mut fixture = Fixture::new();
        fixture.backend.config.client_id = None;
        fixture.backend.start_login(Some("  ".into()));
        assert!(fixture.backend.login_task.is_none());
        assert_eq!(
            fixture.events(),
            [Event::Auth(AuthStatus::LoggedOut {
                client_id: None,
                redirect_uri: fixture.backend.config.redirect_uri(),
                error: Some("Enter your Spotify app's Client ID.".into()),
            })]
        );
    }

    #[tokio::test]
    async fn a_cancelled_login_keeps_the_session_that_works() {
        let mut fixture = Fixture::logged_in("");
        fixture.backend.handle(Command::CancelLogin).await;
        assert_eq!(
            fixture.events(),
            [Event::Auth(AuthStatus::LoggedIn { demo: false })]
        );
        assert!(fixture.backend.api.is_some());
    }

    #[test]
    fn liked_songs_need_their_permissions() {
        assert!(!has_library_scopes("streaming playlist-read-private"));
        assert!(!has_library_scopes("user-library-read"));
        assert!(has_library_scopes(
            "streaming user-library-read user-library-modify"
        ));
    }

    #[test]
    fn playlists_need_their_permissions() {
        assert!(!has_playlist_scopes(""));
        assert!(!has_playlist_scopes("streaming playlist-read-private"));
        assert!(has_playlist_scopes(
            "streaming playlist-read-private playlist-modify-private playlist-modify-public"
        ));
    }

    #[test]
    fn a_message_starts_with_a_capital_letter() {
        assert_eq!(capitalize("you cancelled"), "You cancelled");
        assert_eq!(capitalize(""), "");
    }
}
