//! Search, albums, artists and covers of the demo catalog. Search and covers answer from a
//! separate task, after a simulated delay.

use super::Demo;
use super::catalog::{ALBUM_YEARS, DEMO_COVER_PREFIX, releases_of};
use super::covers::render_cover;
use crate::backend::images::from_rgba;
use crate::backend::protocol::Event;
use crate::model::{Album, AlbumHit, Artist, ArtistHit, SearchPage, Track};
use crate::spotify::SEARCH_PAGE_SIZE;
use crate::util::normalize_for_search;

impl Demo {
    /// The album `id` of the catalog, with its tracks.
    pub(super) fn send_album(&self, id: String) {
        let tracks = self.album_tracks(&id);
        let Some(first) = tracks.first() else {
            self.sink.send(Event::AlbumFailed {
                id,
                message: "This album isn't available.".into(),
            });
            return;
        };
        let name = first.album.clone();
        let year = ALBUM_YEARS
            .iter()
            .find(|(album, _)| *album == name)
            .map(|(_, year)| *year);
        self.sink.send(Event::Album(Album {
            id,
            name,
            year,
            tracks,
        }));
    }

    /// The tracks of the album `id` of the catalog.
    pub(super) fn album_tracks(&self, id: &str) -> Vec<Track> {
        self.catalog
            .iter()
            .filter(|track| track.album_id.as_deref() == Some(id))
            .cloned()
            .collect()
    }

    /// The artist `id` of the catalog with their releases.
    pub(super) fn send_artist(&self, id: String) {
        let tracks: Vec<&Track> = self
            .catalog
            .iter()
            .filter(|track| track.artist_id(0) == Some(id.as_str()))
            .collect();
        let Some(first) = tracks.first() else {
            self.sink.send(Event::ArtistFailed {
                id,
                message: "This artist isn't available.".into(),
            });
            return;
        };
        let releases = releases_of(&tracks);
        let artist = Artist::new(id, first.artists[0].clone(), releases);
        self.sink.send(Event::Artist(artist));
    }

    pub(super) fn search(&self, query: String, offset: u32) {
        let needle = normalize_for_search(query.trim());
        let words: Vec<&str> = needle.split_whitespace().collect();
        let matches: Vec<Track> = self
            .catalog
            .iter()
            .filter(|track| {
                let haystack = normalize_for_search(&format!(
                    "{} {} {}",
                    track.name,
                    track.artist_line(),
                    track.album
                ));
                words.iter().all(|word| haystack.contains(word))
            })
            .cloned()
            .collect();
        // As in Spotify, albums and artists come only with the first page.
        let (albums, artists) = if offset == 0 {
            self.search_albums_and_artists(&words)
        } else {
            (Vec::new(), Vec::new())
        };
        let page = SearchPage {
            query,
            offset,
            albums,
            artists,
            total: matches.len() as u32,
            tracks: matches
                .into_iter()
                .skip(offset as usize)
                .take(SEARCH_PAGE_SIZE as usize)
                .collect(),
        };
        let sink = self.sink.clone();
        let latency = self.timings.demo_search;
        let work = self.sink.work_guard();
        tokio::spawn(async move {
            tokio::time::sleep(latency).await;
            sink.send(Event::SearchResults(page));
            drop(work);
        });
    }

    /// The artists with all the `words` in their name, and the albums with the words in their
    /// name or artist.
    fn search_albums_and_artists(&self, words: &[&str]) -> (Vec<AlbumHit>, Vec<ArtistHit>) {
        let matches_all = |text: &str| {
            let haystack = normalize_for_search(text);
            words.iter().all(|word| haystack.contains(word))
        };
        let mut artists: Vec<ArtistHit> = Vec::new();
        let mut albums: Vec<AlbumHit> = Vec::new();
        for track in &self.catalog {
            let Some(artist_id) = track.artist_id(0) else {
                continue;
            };
            let artist = track.artist_line();
            if matches_all(&artist) && !artists.iter().any(|hit| hit.id == artist_id) {
                artists.push(ArtistHit {
                    id: artist_id.to_owned(),
                    name: artist.clone(),
                    cover: track.cover_small.clone(),
                });
            }
            let Some(album_id) = &track.album_id else {
                continue;
            };
            if matches_all(&format!("{} {artist}", track.album))
                && !albums.iter().any(|hit| &hit.release.id == album_id)
            {
                let tracks: Vec<&Track> = self
                    .catalog
                    .iter()
                    .filter(|other| other.album_id.as_ref() == Some(album_id))
                    .collect();
                albums.extend(releases_of(&tracks).into_iter().map(|release| AlbumHit {
                    release,
                    artists: vec![artist.clone()],
                }));
            }
        }
        (albums, artists)
    }

    pub(super) fn load_image(&self, url: String, max_px: u32) {
        let sink = self.sink.clone();
        let work = self.sink.work_guard();
        tokio::task::spawn_blocking(move || {
            match url.strip_prefix(DEMO_COVER_PREFIX) {
                Some(seed) => {
                    let image = render_cover(seed, max_px.clamp(16, 640));
                    let image = from_rgba(image);
                    sink.send(Event::ImageLoaded { url, max_px, image });
                }
                None => sink.send(Event::ImageFailed { url, max_px }),
            }
            drop(work);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::demo::test_support::Fixture;

    #[test]
    fn an_album_of_the_catalog_comes_with_its_year_and_its_tracks() {
        let fixture = Fixture::logged_in();
        fixture.demo.send_album("demo-tides".into());
        let [Event::Album(album)] = &fixture.events()[..] else {
            panic!("the demo sends the album");
        };
        assert_eq!(album.name, "Tides");
        assert_eq!(album.year, Some(2019));
        assert_eq!(album.tracks.len(), 4);
    }

    #[test]
    fn an_album_that_is_not_in_the_catalog_fails() {
        let fixture = Fixture::logged_in();
        fixture.demo.send_album("demo-unknown".into());
        assert_eq!(
            fixture.events(),
            [Event::AlbumFailed {
                id: "demo-unknown".into(),
                message: "This album isn't available.".into(),
            }]
        );
    }

    #[test]
    fn an_artist_comes_with_all_their_releases() {
        let fixture = Fixture::logged_in();
        fixture.demo.send_artist("demo-artist-amber-moon".into());
        let [Event::Artist(artist)] = &fixture.events()[..] else {
            panic!("the demo sends the artist");
        };
        assert_eq!(artist.name, "Amber Moon");
        let mut releases: Vec<_> = artist.releases.iter().map(|r| r.name.as_str()).collect();
        releases.sort_unstable();
        assert_eq!(releases, ["First Light", "Paper Boats", "Rust", "Tides"]);
    }

    #[test]
    fn a_search_finds_artists_and_albums_by_their_names() {
        let fixture = Fixture::logged_in();
        let (albums, artists) = fixture.demo.search_albums_and_artists(&["glacier"]);
        let artists: Vec<_> = artists.iter().map(|hit| hit.name.as_str()).collect();
        assert_eq!(artists, ["Glacier"]);
        // An album matches by the name of its artist too.
        let albums: Vec<_> = albums.iter().map(|hit| hit.release.name.as_str()).collect();
        assert_eq!(albums, ["North"]);
    }
}
