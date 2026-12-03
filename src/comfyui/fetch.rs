//! Fetching an archive from where it is published, checked against its pin: its size and its
//! SHA-256. It is written beside its place first and takes its place once it checks, so a file
//! in its place is always whole.

use std::{
    fs::File,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use sha2::{Digest as _, Sha256};

use super::{Halt, pins::Archive, plan::hex};

/// The browser's name the launcher fetches with: a CDN may refuse a name it does not know.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

/// How often the progress is told: every so many bytes.
const TELL_EVERY: u64 = 256 * 1024;

pub struct Fetcher {
    client: reqwest::blocking::Client,
}

impl Fetcher {
    /// # Errors
    ///
    /// When the system has no TLS to fetch with.
    pub fn new() -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(30))
            // for each read: a connection that stalls this long has failed
            .timeout(Duration::from_mins(1))
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { client })
    }

    /// Fetches `archive` to `to`, unless the file there checks already, telling `progress` the
    /// bytes come of all. Setting `stop` stops it.
    ///
    /// # Errors
    ///
    /// When it is stopped, or the archive cannot be fetched or does not check.
    pub fn fetch(
        &self,
        archive: &Archive,
        to: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Halt> {
        if checks(to, archive) {
            progress(archive.size, archive.size);
            return Ok(());
        }
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let fetched = self.fetch_to(archive, &part, stop, progress);
        let placed = fetched
            .and_then(|()| std::fs::rename(&part, to).map_err(|error| failed(archive, &error)));
        if placed.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        placed
    }

    fn fetch_to(
        &self,
        archive: &Archive,
        part: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Halt> {
        let stopped = || stop.load(Ordering::Relaxed);
        if stopped() {
            return Err(Halt::Stopped);
        }
        let mut response = self
            .client
            .get(archive.url)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| failed(archive, &error))?;
        let mut file = File::create(part).map_err(|error| failed(archive, &error))?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        let (mut done, mut told) = (0_u64, 0_u64);
        progress(0, archive.size);
        loop {
            if stopped() {
                return Err(Halt::Stopped);
            }
            let read = response
                .read(&mut buffer)
                .map_err(|error| failed(archive, &error))?;
            if read == 0 {
                break;
            }
            done += read as u64;
            if done > archive.size {
                return Err(Halt::Failed(format!(
                    "{}: 決められた大きさ（{} バイト）を超えました",
                    archive.url, archive.size
                )));
            }
            digest.update(&buffer[..read]);
            file.write_all(&buffer[..read])
                .map_err(|error| failed(archive, &error))?;
            if done - told >= TELL_EVERY || done == archive.size {
                progress(done, archive.size);
                told = done;
            }
        }
        file.sync_all().map_err(|error| failed(archive, &error))?;
        let sha256 = hex(&digest.finalize());
        if done != archive.size || sha256 != archive.sha256 {
            return Err(Halt::Failed(format!(
                "{}: SHA-256 が一致しません（{done} バイト、{sha256}。決められた物は {} バイト、{}）",
                archive.url, archive.size, archive.sha256
            )));
        }
        Ok(())
    }
}

/// Whether the file at `path` is the archive.
fn checks(path: &Path, archive: &Archive) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    if file.metadata().map(|meta| meta.len()).ok() != Some(archive.size) {
        return false;
    }
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest).is_ok() && hex(&digest.finalize()) == archive.sha256
}

fn failed(archive: &Archive, error: &dyn std::fmt::Display) -> Halt {
    Halt::Failed(format!("{}: {error}", archive.url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comfyui::{pins::Kind, testing::Server};

    const BODY: &[u8] = b"the archive, as it was published";

    fn fetched(archive: &Archive, to: &Path, stop: bool) -> (Result<(), Halt>, Vec<(u64, u64)>) {
        let mut told = Vec::new();
        let result =
            Fetcher::new()
                .unwrap()
                .fetch(archive, to, &AtomicBool::new(stop), &mut |done, of| {
                    told.push((done, of));
                });
        (result, told)
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn an_archive_that_checks_takes_its_place() {
        let server = Server::start(vec![("/a.zip", BODY.to_vec())]);
        let archive = server.archive("/a.zip", BODY, Kind::Zip);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.zip");
        let (result, told) = fetched(&archive, &to, false);
        assert_eq!(result, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), BODY);
        assert_eq!(told.last(), Some(&(BODY.len() as u64, BODY.len() as u64)));
        assert_eq!(entries(dir.path()), ["a.zip"], "nothing beside it");
    }

    #[test]
    fn an_archive_that_does_not_check_is_refused_and_not_kept() {
        let other = b"something else, as long as it".to_vec();
        let server = Server::start(vec![("/a.zip", other.clone())]);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.zip");

        // another file of the same size
        let mut archive = server.archive("/a.zip", &other, Kind::Zip);
        archive.sha256 = Box::leak(crate::comfyui::testing::sha256(b"pinned").into_boxed_str());
        let Err(Halt::Failed(why)) = fetched(&archive, &to, false).0 else {
            panic!("refused");
        };
        assert!(why.contains("SHA-256"), "{why}");
        assert!(why.contains(archive.url), "{why}");
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");

        // more than its size
        let archive = server.archive("/a.zip", &other[..10], Kind::Zip);
        let Err(Halt::Failed(why)) = fetched(&archive, &to, false).0 else {
            panic!("refused");
        };
        assert!(why.contains("大きさ"), "{why}");
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");
    }

    #[test]
    fn a_file_in_its_place_that_checks_is_not_fetched_again_and_one_that_does_not_is() {
        let server = Server::start(vec![("/a.zip", BODY.to_vec())]);
        let archive = server.archive("/a.zip", BODY, Kind::Zip);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.zip");
        std::fs::write(&to, BODY).unwrap();
        assert_eq!(fetched(&archive, &to, false).0, Ok(()));
        assert_eq!(server.asked(), Vec::<String>::new(), "not fetched");

        std::fs::write(&to, b"cut sh").unwrap();
        assert_eq!(fetched(&archive, &to, false).0, Ok(()));
        assert_eq!(server.asked(), ["/a.zip"]);
        assert_eq!(std::fs::read(&to).unwrap(), BODY);
    }

    #[test]
    fn what_cannot_be_fetched_says_why_with_its_address() {
        let server = Server::start(vec![]);
        let archive = server.archive("/gone.zip", BODY, Kind::Zip);
        let dir = tempfile::tempdir().unwrap();
        let Err(Halt::Failed(why)) = fetched(&archive, &dir.path().join("gone.zip"), false).0
        else {
            panic!("failed");
        };
        assert!(why.contains("404"), "{why}");
        assert!(why.contains(archive.url), "{why}");
    }

    #[test]
    fn a_fetch_asked_to_stop_stops_and_keeps_nothing() {
        let server = Server::start(vec![("/a.zip", BODY.to_vec())]);
        let archive = server.archive("/a.zip", BODY, Kind::Zip);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            fetched(&archive, &dir.path().join("a.zip"), true).0,
            Err(Halt::Stopped)
        );
        assert_eq!(entries(dir.path()), Vec::<String>::new());
    }
}
