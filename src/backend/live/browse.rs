//! Search, albums, artists and images. Each read runs in its own task, and the answers go to the
//! response cache.

use std::sync::Arc;
use std::time::SystemTime;

use super::LiveBackend;
use crate::backend::images::fetch_image;
use crate::backend::protocol::Event;
use crate::spotify::models::parse_search;
use crate::util;

pub(super) const MAX_PARALLEL_IMAGES: usize = 6;

impl LiveBackend {
    pub(super) fn search(&mut self, query: String, offset: u32) {
        let Some(api) = self.api.clone() else {
            self.sink.send(Event::SearchFailed {
                query,
                offset,
                message: "Connect your Spotify account to search.".into(),
            });
            return;
        };
        if let Some(task) = self.search_task.take() {
            task.abort();
        }
        if let Some(raw) = util::lock(&self.cache).search(&query, offset, SystemTime::now()) {
            self.sink
                .send(Event::SearchResults(parse_search(&query, offset, raw)));
            return;
        }
        let sink = self.sink.clone();
        let cache = Arc::clone(&self.cache);
        self.search_task = Some(tokio::spawn(async move {
            match api.search_raw(&query, offset).await {
                Ok(raw) => {
                    util::lock(&cache).store_search(&query, offset, raw.clone(), SystemTime::now());
                    sink.send(Event::SearchResults(parse_search(&query, offset, raw)));
                }
                Err(error) => sink.send(Event::SearchFailed {
                    query,
                    offset,
                    message: error.user_message(),
                }),
            }
        }));
    }

    /// Reads the album `id` in its own task, if the backend did not read it recently. Only the
    /// last album requested is important: the backend cancels an earlier request that did not
    /// end.
    pub(super) fn load_album(&mut self, id: String) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if let Some(task) = self.album_task.take() {
            task.abort();
        }
        if let Some(album) = util::lock(&self.cache).album(&id, SystemTime::now()) {
            self.sink.send(Event::Album(album));
            return;
        }
        let sink = self.sink.clone();
        let cache = Arc::clone(&self.cache);
        self.album_task = Some(tokio::spawn(async move {
            match api.album(&id).await {
                Ok(album) => {
                    util::lock(&cache).store_album(album.clone(), SystemTime::now());
                    sink.send(Event::Album(album));
                }
                Err(error) => {
                    log::warn!("Could not load album {id}: {error}");
                    sink.send(Event::AlbumFailed {
                        id,
                        message: error.user_message(),
                    });
                }
            }
        }));
    }

    /// Reads the artist `id` and the list of their releases in its own task, if the backend did
    /// not read them recently. Only the last artist requested is important: the backend cancels
    /// an earlier request that did not end.
    pub(super) fn load_artist(&mut self, id: String) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if let Some(task) = self.artist_task.take() {
            task.abort();
        }
        if let Some(artist) = util::lock(&self.cache).artist(&id, SystemTime::now()) {
            self.sink.send(Event::Artist(artist));
            return;
        }
        let sink = self.sink.clone();
        let cache = Arc::clone(&self.cache);
        self.artist_task = Some(tokio::spawn(async move {
            match api.artist(&id).await {
                Ok(artist) => {
                    util::lock(&cache).store_artist(artist.clone(), SystemTime::now());
                    sink.send(Event::Artist(artist));
                }
                Err(error) => {
                    log::warn!("Could not load artist {id}: {error}");
                    sink.send(Event::ArtistFailed {
                        id,
                        message: error.user_message(),
                    });
                }
            }
        }));
    }

    pub(super) fn load_image(&self, url: String, max_px: u32) {
        let http = self.http.clone();
        let sink = self.sink.clone();
        let permits = Arc::clone(&self.image_permits);
        tokio::spawn(async move {
            let _permit = permits.acquire_owned().await;
            match fetch_image(&http, &url, max_px).await {
                Ok(image) => sink.send(Event::ImageLoaded { url, max_px, image }),
                Err(error) => {
                    log::debug!("Could not load image {url}: {error}");
                    sink.send(Event::ImageFailed { url, max_px });
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::Fixture;
    use crate::model::{Album, Artist};
    use crate::test_data::track;

    #[tokio::test]
    async fn a_search_without_a_session_asks_to_connect_the_account() {
        let mut fixture = Fixture::new();
        fixture.backend.search("queen".into(), 0);
        assert_eq!(
            fixture.events(),
            [Event::SearchFailed {
                query: "queen".into(),
                offset: 0,
                message: "Connect your Spotify account to search.".into(),
            }]
        );
    }

    #[tokio::test]
    async fn an_album_read_recently_comes_from_the_cache() {
        let mut fixture = Fixture::logged_in("");
        let album = Album {
            id: "innuendo".into(),
            name: "Innuendo".into(),
            year: Some(1991),
            tracks: vec![track("a", "Innuendo")],
        };
        util::lock(&fixture.backend.cache).store_album(album.clone(), SystemTime::now());
        fixture.backend.load_album("innuendo".into());
        assert_eq!(fixture.events(), [Event::Album(album)]);
        assert!(fixture.backend.album_task.is_none());
    }

    #[tokio::test]
    async fn an_artist_read_recently_comes_from_the_cache() {
        let mut fixture = Fixture::logged_in("");
        let artist = Artist::new("queen".into(), "Queen".into(), Vec::new());
        util::lock(&fixture.backend.cache).store_artist(artist.clone(), SystemTime::now());
        fixture.backend.load_artist("queen".into());
        assert_eq!(fixture.events(), [Event::Artist(artist)]);
        assert!(fixture.backend.artist_task.is_none());
    }
}
