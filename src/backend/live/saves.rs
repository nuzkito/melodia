//! The tasks that write the files of the backend (position, queue, response cache). They do not
//! run on the backend's main task, because a write waits for the disk.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::LiveBackend;
use crate::backend::response_cache;
use crate::util;

/// The interval between two saves of the answers from Spotify, if something changed. The backend
/// also saves them when the session ends and when the backend stops. Thus, if the app is killed,
/// it loses little.
pub(super) const CACHE_SAVE_EVERY: Duration = Duration::from_secs(30);

impl LiveBackend {
    /// Gives the cache to the cache task to write it, if something changed after the last time.
    pub(super) fn save_cache(&self) {
        let contents = util::lock(&self.cache).take_changes(SystemTime::now());
        if let Some(contents) = contents {
            self.cache_tx.send_replace(Some(Arc::new(contents)));
        }
    }
}

/// Writes the answers that `ResponseCache` keeps to `config_dir` (see
/// [`LiveBackend::save_cache`]). It does not run on the backend's main task, because the write
/// waits for the disk. Newer contents replace contents that wait. The task writes the last
/// contents before it ends, when `wanted` closes.
pub(super) fn spawn_cache_task(
    mut wanted: watch::Receiver<Option<Arc<Vec<u8>>>>,
    config_dir: PathBuf,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut written: Option<Arc<Vec<u8>>> = None;
        loop {
            let closed = wanted.changed().await.is_err();
            let contents = wanted.borrow_and_update().clone();
            if let Some(contents) = contents
                && !written
                    .as_ref()
                    .is_some_and(|old| Arc::ptr_eq(old, &contents))
            {
                let dir = config_dir.clone();
                let to_write = Arc::clone(&contents);
                let result = tokio::task::spawn_blocking(move || {
                    response_cache::write_saved(&dir, &to_write)
                })
                .await;
                match result {
                    Ok(Ok(())) => written = Some(contents),
                    Ok(Err(error)) => log::warn!("Could not save the cache: {error}"),
                    Err(error) => log::warn!("Could not save the cache: {error}"),
                }
            }
            if closed {
                break;
            }
        }
    })
}

/// Saves `wanted` (`what`, for the logs) to `config_dir` with `save`. It does not run on the
/// backend's main task, because the write waits for the disk. A newer value replaces a value that
/// waits. The task writes the last value before it ends, when `wanted` closes.
pub(super) fn spawn_save_task<T>(
    mut wanted: watch::Receiver<Option<T>>,
    config_dir: PathBuf,
    what: &'static str,
    save: fn(&Path, Option<&T>) -> std::io::Result<()>,
) -> JoinHandle<()>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    tokio::spawn(async move {
        let mut saved = wanted.borrow_and_update().clone();
        loop {
            let closed = wanted.changed().await.is_err();
            let value = wanted.borrow_and_update().clone();
            if value != saved {
                let dir = config_dir.clone();
                let to_save = value.clone();
                let result =
                    tokio::task::spawn_blocking(move || save(&dir, to_save.as_ref())).await;
                match result {
                    Ok(Ok(())) => saved = value,
                    Ok(Err(error)) => log::warn!("Could not save {what}: {error}"),
                    Err(error) => log::warn!("Could not save {what}: {error}"),
                }
            }
            if closed {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::live::test_support::Fixture;
    use crate::model::Album;

    const FILE: &str = "value.txt";

    fn save_text(dir: &Path, text: Option<&String>) -> std::io::Result<()> {
        std::fs::write(dir.join(FILE), text.map_or("", String::as_str))
    }

    #[tokio::test]
    async fn the_save_task_writes_the_last_value_before_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (wanted_tx, wanted) = watch::channel(None);
        let task = spawn_save_task(wanted, dir.path().to_owned(), "the name", save_text);
        // The task first reads the value that is already saved.
        tokio::task::yield_now().await;
        wanted_tx.send_replace(Some("Nuria".to_owned()));
        wanted_tx.send_replace(Some("Pablo".to_owned()));
        drop(wanted_tx);
        task.await.unwrap();
        let saved = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert_eq!(saved, "Pablo");
    }

    #[tokio::test]
    async fn the_save_task_does_not_write_the_value_that_is_already_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (wanted_tx, wanted) = watch::channel(Some("Nuria".to_owned()));
        let task = spawn_save_task(wanted, dir.path().to_owned(), "the name", save_text);
        wanted_tx.send_replace(Some("Nuria".to_owned()));
        drop(wanted_tx);
        task.await.unwrap();
        assert!(!dir.path().join(FILE).exists());
    }

    #[tokio::test]
    async fn the_cache_task_writes_the_last_contents_before_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (wanted_tx, wanted) = watch::channel(None);
        let task = spawn_cache_task(wanted, dir.path().to_owned());
        wanted_tx.send_replace(Some(Arc::new(b"{}".to_vec())));
        drop(wanted_tx);
        task.await.unwrap();
        let written = std::fs::read(dir.path().join("cache.json")).unwrap();
        assert_eq!(written, b"{}");
    }

    #[tokio::test]
    async fn the_cache_goes_to_its_task_only_when_something_changed() {
        let fixture = Fixture::new();
        fixture.backend.save_cache();
        assert!(fixture.backend.cache_tx.borrow().is_none());

        let now = SystemTime::now();
        {
            let mut cache = util::lock(&fixture.backend.cache);
            let generation = cache.generation();
            cache.adopt("nuria", generation, None, now);
            let album = Album {
                id: "innuendo".into(),
                name: "Innuendo".into(),
                year: Some(1991),
                tracks: Vec::new(),
            };
            cache.store_album(album, now);
        }
        fixture.backend.save_cache();
        assert!(fixture.backend.cache_tx.borrow().is_some());
    }
}
