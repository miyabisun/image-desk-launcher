//! Looking up the latest release, and taking the archive of one: fetched and checked against
//! the SHA-256 published beside it (going on from what came before, and asked again by itself
//! while it is cut off), its server and launcher unpacked beside the running ones, and each
//! asked its version, so that neither a broken archive nor a launcher of another version takes
//! their place.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

use image_desk_catalog::USER_AGENT;
use semver::Version;

use super::{
    release::{Asset, published, tag_of},
    updater::Event,
};
use crate::{
    comfyui::{plan::Pick, unpack::unpack},
    fetch::{Fetcher, Miss, Pin},
    machine::Halt,
};

/// How long a lookup of the latest release may take.
const LOOKUP: Duration = Duration::from_secs(20);

/// The version of the latest release published at `source`.
///
/// # Errors
///
/// Why it could not be looked up, in a few words: no connection, a refusal (GitHub's count of
/// requests among them), or nothing published.
pub fn latest(source: &str) -> Result<Version, String> {
    let page = format!("{source}/releases/latest");
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        // where it sends to is the answer
        .redirect(reqwest::redirect::Policy::none())
        .timeout(LOOKUP)
        .build()
        .map_err(|error| error.to_string())?;
    let response = client.head(&page).send().map_err(|error| {
        tracing::warn!("{page}: {error}");
        "GitHub につながりません".to_owned()
    })?;
    let status = response.status();
    if !status.is_redirection() {
        tracing::warn!("{page}: {status}");
        return Err(match status.as_u16() {
            code @ (403 | 429) => {
                format!("GitHub が HTTP {code} を返しました（回数の制限かもしれません）")
            }
            code => format!("GitHub が HTTP {code} を返しました"),
        });
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|location| location.to_str().ok())
        .unwrap_or_default();
    tag_of(source, location).ok_or_else(|| {
        tracing::info!("{page} sends to {location:?}: no release");
        "公開された版がありません".to_owned()
    })
}

/// An update to take: the archive of a release and where its SHA-256 lies, and where it is
/// fetched to and unpacked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub version: Version,
    pub asset: Asset,
    pub archive: String,
    pub sha256: String,
    /// The folder the archive is fetched into.
    pub download: PathBuf,
    /// The folder its server and launcher are unpacked into, beside the running ones.
    pub staged: PathBuf,
}

/// Fetches the archive of `job`, checks it, and unpacks its server and its launcher of the
/// version of the release, telling `tell` how it goes on; `wait` waits before a fetch cut off
/// is asked again, and says whether it ran its course. The archive is let go once unpacked.
///
/// # Errors
///
/// When it is stopped, or it fails: the archive or its SHA-256 cannot be fetched, does not check,
/// lacks an executable, or holds a launcher of another version or a server that names none.
pub fn stage(
    job: &Job,
    stop: &AtomicBool,
    tell: &dyn Fn(Event),
    wait: &mut dyn FnMut(Duration) -> bool,
) -> Result<(), Halt> {
    let failed = |short: String| Halt::Failed(short);
    let text = crate::fetch::text(&job.sha256).map_err(|why| {
        tracing::warn!("{}", why.full);
        failed(format!(
            "照合の値（SHA-256）を取得できません: {}",
            why.short
        ))
    })?;
    let sha256 = published(&text, job.asset.name).ok_or_else(|| {
        tracing::warn!("{}: {text:?}", job.sha256);
        failed(format!("{} に照合の値（SHA-256）がありません", job.sha256))
    })?;
    let size = size_of(&job.archive)?;
    std::fs::create_dir_all(&job.download)
        .map_err(|error| failed(format!("{}: {error}", job.download.display())))?;
    let archive = job.download.join(job.asset.name);
    let pin = Pin {
        url: &job.archive,
        sha256: &sha256,
        size,
    };
    Fetcher::new()
        .map_err(failed)?
        .fetch_again(
            &pin,
            &archive,
            stop,
            &mut |progress| tell(Event::Progress(progress)),
            &mut |after, tries, why| {
                tell(Event::Waiting {
                    after,
                    tries,
                    why: why.short.clone(),
                });
                wait(after)
            },
        )
        .map_err(|miss| match miss {
            Miss::Stopped => Halt::Stopped,
            Miss::Cut(why) | Miss::Failed(why) => {
                tracing::warn!("{}", why.full);
                failed(why.short)
            }
        })?;
    tell(Event::Unpacking);
    let unpacked = unpack_checked(job, &archive);
    let _ = std::fs::remove_file(&archive);
    if unpacked.is_err() {
        let _ = std::fs::remove_dir_all(&job.staged);
    }
    unpacked.map_err(failed)
}

/// The size of the file at `url`, as its publisher tells it.
fn size_of(url: &str) -> Result<u64, Halt> {
    let failed = |detail: &dyn std::fmt::Display| {
        tracing::warn!("{url}: {detail}");
        Halt::Failed(format!("{url} の大きさが分かりません"))
    };
    let response = crate::fetch::client()
        .map_err(|error| failed(&error))?
        .head(url)
        .send()
        .map_err(|error| failed(&error))?;
    if !response.status().is_success() {
        return Err(failed(&response.status()));
    }
    response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse().ok())
        .ok_or_else(|| failed(&"no Content-Length"))
}

/// Unpacks the server and the launcher of the archive at `archive` beside the running ones,
/// and asks each its version: the launcher is of the release's, and the server, built from the
/// commit of image-desk the release takes, of a version of its own.
fn unpack_checked(job: &Job, archive: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(&job.staged);
    let asset = &job.asset;
    let both = [(asset.server, "サーバー"), (asset.launcher, "ランチャー")];
    // both are there before either is asked its version
    for (name, what) in both {
        unpack(archive, asset.kind, Pick::File(name), &job.staged).map_err(|why| {
            tracing::warn!("{why}");
            if why.ends_with(&format!("{name} がありません")) {
                format!(
                    "更新できる成果物がありません: {} に{what}が入っていません",
                    asset.name
                )
            } else {
                why
            }
        })?;
    }
    let server = version_of(&job.staged.join(asset.server))?;
    if version_said(&server, "image-desk").is_none() {
        return Err(format!("成果物のサーバーが版を答えません: {server:?}"));
    }
    let launcher = version_of(&job.staged.join(asset.launcher))?;
    let want = format!("image-desk-launcher {}", job.version);
    if launcher != want {
        return Err(format!(
            "成果物の版が合いません: {launcher:?}（{want} のはず）"
        ));
    }
    Ok(())
}

/// The version in `said`, what `package` answers to `--version` (`image-desk 0.3.0`).
fn version_said(said: &str, package: &str) -> Option<Version> {
    Version::parse(said.strip_prefix(package)?.strip_prefix(' ')?).ok()
}

/// The version `program` says it is (`image-desk 0.3.0`), run with `--version`.
fn version_of(program: &Path) -> Result<String, String> {
    let mut command = Command::new(program);
    command.arg("--version");
    // no console window for the server while the launcher asks it
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::{
        testing::{Route, Server, sha256, tar_gz},
        update::release::{Os, asset, files},
    };

    #[test]
    fn the_latest_release_is_where_its_page_sends_to() {
        let server = Server::routes(vec![(
            "/a/b/releases/latest",
            Route::Moved("/a/b/releases/tag/v0.3.0".to_owned()),
        )]);
        assert_eq!(latest(&server.url("/a/b")), Ok(Version::new(0, 3, 0)));
    }

    #[test]
    fn a_lookup_that_fails_says_why_in_a_few_words() {
        let server = Server::routes(vec![
            (
                "/none/releases/latest",
                Route::Moved("/none/releases".to_owned()),
            ),
            ("/busy/releases/latest", Route::Status(429)),
        ]);
        let why = latest(&server.url("/none")).unwrap_err();
        assert_eq!(why, "公開された版がありません");
        let why = latest(&server.url("/busy")).unwrap_err();
        assert!(why.contains("429"), "{why}");
        let why = latest("http://127.0.0.1:1/a/b").unwrap_err();
        assert!(why.contains("つながりません"), "{why}");
    }

    /// An executable that says it is `name` of `version`.
    fn says(name: &str, version: &str) -> Vec<u8> {
        format!("#!/bin/sh\necho '{name} {version}'\n").into_bytes()
    }

    /// The release 0.3.0 of `archive`, published by a server with its SHA-256 `published`.
    fn release(archive: &[u8], published: &str) -> (Server, Job, tempfile::TempDir) {
        let asset = asset(Os::Linux).unwrap();
        let version = Version::new(0, 3, 0);
        let server = Server::start(Vec::new());
        let (url, sha) = files(&server.url("/a/b"), &version, &asset);
        let path = |url: &str| url.strip_prefix(&server.url("")).unwrap().to_owned();
        server.route(&path(&url), Route::Body(archive.to_vec()));
        server.route(
            &path(&sha),
            Route::Body(format!("{published}  {}\n", asset.name).into_bytes()),
        );
        let dir = tempfile::tempdir().unwrap();
        let job = Job {
            version,
            asset,
            archive: url,
            sha256: sha,
            download: dir.path().join("data").join("update"),
            staged: dir.path().join("bin").join("image-desk-update"),
        };
        (server, job, dir)
    }

    fn staged(job: &Job) -> (Result<(), Halt>, Vec<Event>) {
        let events = Mutex::new(Vec::new());
        let result = stage(
            job,
            &AtomicBool::new(false),
            &|event| events.lock().unwrap().push(event),
            &mut |_| true,
        );
        (result, events.into_inner().unwrap())
    }

    #[test]
    fn a_release_that_checks_is_unpacked_beside_the_running_files() {
        let archive = tar_gz(&[
            ("LICENSE", b"license", 0o644),
            // the server of the commit of image-desk the release takes, of a version of its own
            ("image-desk", &says("image-desk", "0.1.3"), 0o755),
            (
                "image-desk-launcher",
                &says("image-desk-launcher", "0.3.0"),
                0o755,
            ),
        ]);
        let (_server, job, _dir) = release(&archive, &sha256(&archive));
        let (result, events) = staged(&job);
        assert_eq!(result, Ok(()));
        assert!(events.contains(&Event::Unpacking), "{events:?}");
        for name in ["image-desk", "image-desk-launcher"] {
            assert!(job.staged.join(name).is_file(), "{name}");
        }
        assert!(
            !job.staged.join("LICENSE").exists(),
            "only what takes a place"
        );
        assert!(
            !job.download.join(job.asset.name).exists(),
            "the archive is let go"
        );
    }

    #[test]
    fn an_archive_that_does_not_check_is_not_unpacked() {
        let archive = tar_gz(&[("image-desk", b"x", 0o755)]);
        let (_server, job, _dir) = release(&archive, &sha256(b"another"));
        let (result, _) = staged(&job);
        let Err(Halt::Failed(why)) = result else {
            panic!("{result:?}");
        };
        assert!(why.contains("SHA-256"), "{why}");
        assert!(!job.staged.exists());
    }

    #[test]
    fn an_archive_without_the_launcher_or_of_another_version_is_not_taken() {
        for (files, said) in [
            (
                vec![("image-desk", says("image-desk", "0.1.3"))],
                "ランチャーが入っていません",
            ),
            (
                vec![
                    ("image-desk", says("image-desk", "0.1.3")),
                    ("image-desk-launcher", says("image-desk-launcher", "0.2.9")),
                ],
                "image-desk-launcher 0.2.9",
            ),
            (
                vec![
                    ("image-desk", b"#!/bin/sh\necho 'something else'\n".to_vec()),
                    ("image-desk-launcher", says("image-desk-launcher", "0.3.0")),
                ],
                "サーバーが版を答えません",
            ),
        ] {
            let entries: Vec<(&str, &[u8], u32)> = files
                .iter()
                .map(|(name, body)| (*name, body.as_slice(), 0o755))
                .collect();
            let archive = tar_gz(&entries);
            let (_server, job, _dir) = release(&archive, &sha256(&archive));
            let (result, _) = staged(&job);
            let Err(Halt::Failed(why)) = result else {
                panic!("{result:?}");
            };
            assert!(why.contains(said), "{why}");
        }
    }

    #[test]
    fn a_sha256_file_that_names_nothing_is_refused() {
        let archive = tar_gz(&[("image-desk", b"x", 0o755)]);
        let (_server, job, _dir) = release(&archive, "<!DOCTYPE html>");
        let (result, _) = staged(&job);
        let Err(Halt::Failed(why)) = result else {
            panic!("{result:?}");
        };
        assert!(why.contains("SHA-256"), "{why}");
    }
}
