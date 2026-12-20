//! Looking up the latest release of a repository, asking the server beside the launcher its
//! version, and taking an update: the archive of each program it takes fetched and checked
//! against the SHA-256 published beside it (going on from what came before, and asked again by
//! itself while it is cut off), its executable unpacked beside the running ones and asked its
//! version, so that neither a broken archive nor a program of another version than its release
//! takes their place.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

use image_desk_catalog::USER_AGENT;
use semver::Version;

use super::{
    release::{Asset, Latest, Os, Program, files, latest_of, published},
    updater::{Event, Installed, Taking},
};
use crate::{
    comfyui::{plan::Pick, unpack::unpack},
    fetch::{Fetcher, Miss, Pin},
    machine::Halt,
};

/// How long a lookup of the latest release may take.
const LOOKUP: Duration = Duration::from_secs(20);

/// The latest release of the repository at `source`, or that none is published yet.
///
/// # Errors
///
/// Why it could not be looked up, in a few words: no connection, or a refusal (rate limiting
/// among them) or an answer that is neither.
pub fn latest(source: &str) -> Result<Latest, String> {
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
        "更新サーバーにつながりません".to_owned()
    })?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        tracing::info!("{page}: {status}: no release is published yet");
        return Ok(Latest::Unpublished);
    }
    if !status.is_redirection() {
        tracing::warn!("{page}: {status}");
        return Err(refusal(status.as_u16()));
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|location| location.to_str().ok())
        .unwrap_or_default();
    let latest = latest_of(source, location).ok_or_else(|| {
        tracing::warn!("{page} sends to {location:?}, neither a release nor the list of them");
        "更新サーバーの答えが分かりません".to_owned()
    })?;
    if latest == Latest::Unpublished {
        tracing::info!("{page} sends to {location:?}: no release is published yet");
    }
    Ok(latest)
}

/// Why a lookup that the update host answered with the status `code` failed, in a few words:
/// rate limiting (429), or else the status. The window says it beside the versions, so it is
/// short; the log has the address and the status.
#[must_use]
pub fn refusal(code: u16) -> String {
    if code == 429 {
        "更新サーバーの回数の制限".to_owned()
    } else {
        format!("更新サーバーが HTTP {code} を返しました")
    }
}

/// The server at `program`, beside the launcher, as it tells its version: absent when there is
/// none.
#[must_use]
pub fn installed(program: &Path) -> Installed {
    if !program.is_file() {
        return Installed::Absent;
    }
    let said = match version_of(program) {
        Ok(said) => said,
        Err(why) => {
            tracing::warn!("the server cannot be asked its version: {why}");
            return Installed::Unknown(why);
        }
    };
    version_said(&said, Program::Server.package()).map_or_else(
        || {
            tracing::warn!("{} tells no version: {said:?}", program.display());
            Installed::Unknown(said)
        },
        Installed::Version,
    )
}

/// What an update takes of a program: its release, the archive of it this system takes, and
/// where the archive and its SHA-256 lie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub program: Program,
    pub version: Version,
    pub asset: Asset,
    pub archive: String,
    pub sha256: String,
}

/// The parts of the update `taking`, the server first, of the archives `os` takes from the
/// repositories on `host`.
#[must_use]
pub fn parts(taking: &Taking, os: Os, host: &str) -> Vec<Part> {
    [
        (Program::Server, &taking.server),
        (Program::Launcher, &taking.launcher),
    ]
    .into_iter()
    .filter_map(|(program, version)| {
        let version = version.clone()?;
        let asset = program.asset(os)?;
        let (archive, sha256) = files(&program.source(host), &version, &asset);
        Some(Part {
            program,
            version,
            asset,
            archive,
            sha256,
        })
    })
    .collect()
}

/// An update to take: the parts it takes, and where their archives are fetched to and unpacked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub parts: Vec<Part>,
    /// The folder the archives are fetched into.
    pub download: PathBuf,
    /// The folder their executables are unpacked into, beside the running ones.
    pub staged: PathBuf,
}

/// Fetches the archive of each part of `job` in turn, checks it, and unpacks its executable of
/// the version of its release, telling `tell` how it goes on; `wait` waits before a fetch cut
/// off is asked again, and says whether it ran its course. Each archive is let go once unpacked,
/// and what was unpacked when one of them is not taken.
///
/// # Errors
///
/// When it is stopped, or it fails: an archive or its SHA-256 cannot be fetched, does not check,
/// lacks its executable, or holds one of another version than its release.
pub fn stage(
    job: &Job,
    stop: &AtomicBool,
    tell: &dyn Fn(Event),
    wait: &mut dyn FnMut(Duration) -> bool,
) -> Result<(), Halt> {
    let _ = std::fs::remove_dir_all(&job.staged);
    for part in &job.parts {
        if let Err(halt) = take(part, job, stop, tell, wait) {
            let _ = std::fs::remove_dir_all(&job.staged);
            return Err(halt);
        }
    }
    Ok(())
}

/// Fetches, checks and unpacks the archive of `part` of `job`.
fn take(
    part: &Part,
    job: &Job,
    stop: &AtomicBool,
    tell: &dyn Fn(Event),
    wait: &mut dyn FnMut(Duration) -> bool,
) -> Result<(), Halt> {
    let failed = |short: String| Halt::Failed(short);
    let text = crate::fetch::text(&part.sha256).map_err(|why| {
        tracing::warn!("{}", why.full);
        failed(format!(
            "照合の値（SHA-256）を取得できません: {}",
            why.short
        ))
    })?;
    let sha256 = published(&text, part.asset.name).ok_or_else(|| {
        tracing::warn!("{}: {text:?}", part.sha256);
        failed(format!("{} に照合の値（SHA-256）がありません", part.sha256))
    })?;
    let size = size_of(&part.archive)?;
    std::fs::create_dir_all(&job.download)
        .map_err(|error| failed(format!("{}: {error}", job.download.display())))?;
    let archive = job.download.join(part.asset.name);
    let pin = Pin {
        url: &part.archive,
        sha256: &sha256,
        size,
    };
    let program = part.program;
    Fetcher::new()
        .map_err(failed)?
        .fetch_again(
            &pin,
            &archive,
            stop,
            &mut |progress| tell(Event::Progress(program, progress)),
            &mut |after, tries, why| {
                tell(Event::Waiting {
                    program,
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
    tell(Event::Unpacking(program));
    let unpacked = unpack_checked(part, &archive, &job.staged);
    let _ = std::fs::remove_file(&archive);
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

/// Unpacks the executable of `part` from the archive at `archive` into `staged`, beside the
/// running ones, and asks it its version, which is to be its release's.
fn unpack_checked(part: &Part, archive: &Path, staged: &Path) -> Result<(), String> {
    let asset = &part.asset;
    let what = part.program.name();
    unpack(archive, asset.kind, Pick::File(asset.executable), staged).map_err(|why| {
        tracing::warn!("{why}");
        if why.ends_with(&format!("{} がありません", asset.executable)) {
            format!(
                "更新できる成果物がありません: {} に{what}が入っていません",
                asset.name
            )
        } else {
            why
        }
    })?;
    let said = version_of(&staged.join(asset.executable))?;
    let want = format!("{} {}", part.program.package(), part.version);
    if said != want {
        return Err(format!(
            "{what}のバージョンが合いません: {said:?}（{want} のはず）"
        ));
    }
    Ok(())
}

/// The version in `said`, what `package` answers to `--version` (`image-desk 0.3.0`).
fn version_said(said: &str, package: &str) -> Option<Version> {
    Version::parse(said.strip_prefix(package)?.strip_prefix(' ')?).ok()
}

/// What `program` says it is (`image-desk 0.3.0`), run with `--version`.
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
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_parts_of_an_update_are_the_archives_of_what_it_takes_the_server_first() {
        let both = Taking {
            server: Some(version("0.2.0")),
            launcher: Some(version("0.3.0")),
        };
        let taken: Vec<_> = parts(&both, Os::Windows, "https://git.sis.jp")
            .into_iter()
            .map(|part| {
                (
                    part.program,
                    part.version.to_string(),
                    part.archive,
                    part.sha256,
                )
            })
            .collect();
        let server = "https://git.sis.jp/miyabisun/image-desk/releases/download/v0.2.0/image-desk-windows-x86_64.zip";
        let launcher = "https://git.sis.jp/miyabisun/image-desk-launcher/releases/download/v0.3.0/image-desk-launcher-windows-x86_64.zip";
        assert_eq!(
            taken,
            [
                (
                    Program::Server,
                    "0.2.0".to_owned(),
                    server.to_owned(),
                    format!("{server}.sha256")
                ),
                (
                    Program::Launcher,
                    "0.3.0".to_owned(),
                    launcher.to_owned(),
                    format!("{launcher}.sha256")
                ),
            ]
        );
        let server = Taking {
            server: Some(version("0.2.0")),
            launcher: None,
        };
        let on_linux = parts(&server, Os::Linux, "http://127.0.0.1:5999");
        assert_eq!(on_linux.len(), 1);
        assert_eq!(
            on_linux[0].archive,
            "http://127.0.0.1:5999/miyabisun/image-desk/releases/download/v0.2.0/image-desk-linux-x86_64.tar.gz"
        );
        assert_eq!(
            parts(&both, Os::Linux, "https://git.sis.jp").len(),
            1,
            "no archive of the launcher for Linux"
        );
    }

    #[test]
    fn a_refusal_of_a_lookup_names_rate_limit_or_else_its_status() {
        assert_eq!(refusal(429), "更新サーバーの回数の制限");
        assert_eq!(refusal(403), "更新サーバーが HTTP 403 を返しました");
        assert_eq!(refusal(502), "更新サーバーが HTTP 502 を返しました");
    }

    #[test]
    fn a_version_is_read_from_what_its_package_says_alone() {
        assert_eq!(
            version_said("image-desk 0.1.3", "image-desk"),
            Some(version("0.1.3"))
        );
        for none in [
            "image-desk-launcher 0.1.3",
            "image-desk",
            "image-desk 0.1",
            "image-desk  0.1.3",
            "something else",
            "",
        ] {
            assert_eq!(version_said(none, "image-desk"), None, "{none}");
        }
    }

    /// The lookups of the latest release, asked of a web server on this machine.
    mod lookup {
        use super::*;
        use crate::testing::{Route, Server};

        #[test]
        fn the_latest_release_is_where_its_page_sends_to() {
            let server = Server::routes(vec![
                (
                    "/a/b/releases/latest",
                    Route::Moved("/a/b/releases/tag/v0.3.0".to_owned()),
                ),
                (
                    "/none/releases/latest",
                    Route::Moved("/none/releases".to_owned()),
                ),
                ("/empty/releases/latest", Route::Status(404)),
            ]);
            assert_eq!(
                latest(&server.url("/a/b")),
                Ok(Latest::Release(Version::new(0, 3, 0)))
            );
            assert_eq!(
                latest(&server.url("/none")),
                Ok(Latest::Unpublished),
                "none published yet (redirect to releases list)"
            );
            assert_eq!(
                latest(&server.url("/empty")),
                Ok(Latest::Unpublished),
                "none published yet (HTTP 404)"
            );
        }

        #[test]
        fn a_lookup_that_fails_says_why_in_a_few_words() {
            let server = Server::routes(vec![
                ("/busy/releases/latest", Route::Status(429)),
                ("/odd/releases/latest", Route::Moved("/login".to_owned())),
            ]);
            let why = latest(&server.url("/busy")).unwrap_err();
            assert_eq!(why, "更新サーバーの回数の制限");
            let why = latest(&server.url("/odd")).unwrap_err();
            assert_eq!(why, "更新サーバーの答えが分かりません");
            let why = latest("http://127.0.0.1:1/a/b").unwrap_err();
            assert!(why.contains("つながりません"), "{why}");
        }
    }

    /// The archives of an update and the server beside the launcher, whose executables are
    /// scripts of the shell that tell a version.
    #[cfg(unix)]
    mod run {
        use std::sync::Mutex;

        use super::*;
        use crate::{
            comfyui::pins::Kind,
            testing::{Route, Server, sha256, tar_gz},
        };

        /// An executable that says `said` to `--version`.
        fn says(said: &str) -> Vec<u8> {
            format!("#!/bin/sh\necho '{said}'\n").into_bytes()
        }

        fn executable(path: &Path, body: &[u8]) {
            std::fs::write(path, body).unwrap();
            let mut permissions = std::fs::metadata(path).unwrap().permissions();
            std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
            std::fs::set_permissions(path, permissions).unwrap();
        }

        #[test]
        fn the_server_beside_the_launcher_tells_its_version_or_is_absent() {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("image-desk");
            assert_eq!(installed(&program), Installed::Absent);
            executable(&program, &says("image-desk 0.1.3"));
            assert_eq!(installed(&program), Installed::Version(version("0.1.3")));
            executable(&program, &says("something else"));
            assert_eq!(
                installed(&program),
                Installed::Unknown("something else".to_owned())
            );
            std::fs::remove_file(&program).unwrap();
            std::fs::create_dir(&program).unwrap();
            assert_eq!(installed(&program), Installed::Absent, "a folder is none");
        }

        /// The Linux archive of the launcher's releases, which publish none: for the tests alone.
        const LAUNCHER: Asset = Asset {
            name: "image-desk-launcher-linux-x86_64.tar.gz",
            kind: Kind::TarGz,
            executable: "image-desk-launcher",
        };

        /// `archive` published as the release `version` of `program` by `server`, with its
        /// SHA-256 `hash`.
        fn publish(
            server: &Server,
            program: Program,
            version: &str,
            archive: &[u8],
            hash: &str,
        ) -> Part {
            let asset = match program {
                Program::Server => program.asset(Os::Linux).unwrap(),
                Program::Launcher => LAUNCHER,
            };
            let version = Version::parse(version).unwrap();
            let (url, sha) = files(&program.source(&server.url("")), &version, &asset);
            let path = |url: &str| url.strip_prefix(&server.url("")).unwrap().to_owned();
            server.route(&path(&url), Route::Body(archive.to_vec()));
            server.route(
                &path(&sha),
                Route::Body(format!("{hash}  {}\n", asset.name).into_bytes()),
            );
            Part {
                program,
                version,
                asset,
                archive: url,
                sha256: sha,
            }
        }

        fn job(parts: Vec<Part>, dir: &Path) -> Job {
            Job {
                parts,
                download: dir.join("data").join("update"),
                staged: dir.join("bin").join("image-desk-update"),
            }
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

        fn failure(job: &Job) -> String {
            let (result, _) = staged(job);
            let Err(Halt::Failed(why)) = result else {
                panic!("{result:?}");
            };
            assert!(!job.staged.exists(), "nothing is left unpacked");
            why
        }

        /// The archive of `program` holding its license and an executable that says `said`.
        fn archive(program: Program, said: &str) -> Vec<u8> {
            let name = match program {
                Program::Server => "image-desk",
                Program::Launcher => "image-desk-launcher",
            };
            tar_gz(&[("LICENSE", b"license", 0o644), (name, &says(said), 0o755)])
        }

        #[test]
        fn the_releases_of_both_that_check_are_unpacked_beside_the_running_files() {
            let server = Server::start(Vec::new());
            let new_server = archive(Program::Server, "image-desk 0.2.0");
            let new_launcher = archive(Program::Launcher, "image-desk-launcher 0.3.0");
            let parts = vec![
                publish(
                    &server,
                    Program::Server,
                    "0.2.0",
                    &new_server,
                    &sha256(&new_server),
                ),
                publish(
                    &server,
                    Program::Launcher,
                    "0.3.0",
                    &new_launcher,
                    &sha256(&new_launcher),
                ),
            ];
            let dir = tempfile::tempdir().unwrap();
            let job = job(parts, dir.path());
            std::fs::create_dir_all(&job.staged).unwrap();
            std::fs::write(job.staged.join("left"), "of an update before").unwrap();
            let (result, events) = staged(&job);
            assert_eq!(result, Ok(()));
            let unpacked: Vec<_> = events
                .iter()
                .filter(|event| matches!(event, Event::Unpacking(_)))
                .collect();
            assert_eq!(
                unpacked,
                [
                    &Event::Unpacking(Program::Server),
                    &Event::Unpacking(Program::Launcher)
                ]
            );
            for name in ["image-desk", "image-desk-launcher"] {
                assert!(job.staged.join(name).is_file(), "{name}");
            }
            for left in ["LICENSE", "left"] {
                assert!(
                    !job.staged.join(left).exists(),
                    "only what takes a place: {left}"
                );
            }
            for part in &job.parts {
                assert!(
                    !job.download.join(part.asset.name).exists(),
                    "the archive is let go"
                );
            }
        }

        #[test]
        fn an_archive_that_does_not_check_is_not_unpacked() {
            let server = Server::start(Vec::new());
            let body = archive(Program::Server, "image-desk 0.2.0");
            let part = publish(
                &server,
                Program::Server,
                "0.2.0",
                &body,
                &sha256(b"another"),
            );
            let dir = tempfile::tempdir().unwrap();
            let why = failure(&job(vec![part], dir.path()));
            assert!(why.contains("SHA-256"), "{why}");
        }

        #[test]
        fn a_program_of_another_version_than_its_release_is_not_taken() {
            for (program, said, told) in [
                (
                    Program::Server,
                    "image-desk 0.1.9",
                    "サーバーのバージョンが合いません: \"image-desk 0.1.9\"（image-desk 0.2.0 のはず）",
                ),
                (
                    Program::Server,
                    "image-desk 0.2.0-dev",
                    "サーバーのバージョンが合いません",
                ),
                (
                    Program::Server,
                    "image-desk-launcher 0.2.0",
                    "サーバーのバージョンが合いません",
                ),
                (
                    Program::Server,
                    "something else",
                    "サーバーのバージョンが合いません",
                ),
                (
                    Program::Launcher,
                    "image-desk-launcher 0.1.9",
                    "ランチャーのバージョンが合いません: \"image-desk-launcher 0.1.9\"（image-desk-launcher 0.2.0 のはず）",
                ),
            ] {
                let server = Server::start(Vec::new());
                let body = archive(program, said);
                let part = publish(&server, program, "0.2.0", &body, &sha256(&body));
                let dir = tempfile::tempdir().unwrap();
                let why = failure(&job(vec![part], dir.path()));
                assert!(why.contains(told), "{said}: {why}");
            }
        }

        #[test]
        fn an_archive_without_its_program_is_not_taken() {
            let server = Server::start(Vec::new());
            let body = tar_gz(&[("LICENSE", b"license", 0o644)]);
            let part = publish(&server, Program::Server, "0.2.0", &body, &sha256(&body));
            let dir = tempfile::tempdir().unwrap();
            let why = failure(&job(vec![part], dir.path()));
            assert!(why.contains("サーバーが入っていません"), "{why}");
        }

        #[test]
        fn a_launcher_that_fails_takes_the_server_unpacked_before_it_away() {
            let server = Server::start(Vec::new());
            let good = archive(Program::Server, "image-desk 0.2.0");
            let bad = archive(Program::Launcher, "image-desk-launcher 0.2.9");
            let parts = vec![
                publish(&server, Program::Server, "0.2.0", &good, &sha256(&good)),
                publish(&server, Program::Launcher, "0.3.0", &bad, &sha256(&bad)),
            ];
            let dir = tempfile::tempdir().unwrap();
            let why = failure(&job(parts, dir.path()));
            assert!(why.contains("ランチャーのバージョンが合いません"), "{why}");
        }

        #[test]
        fn a_sha256_file_that_names_nothing_is_refused() {
            let server = Server::start(Vec::new());
            let body = archive(Program::Server, "image-desk 0.2.0");
            let part = publish(&server, Program::Server, "0.2.0", &body, "<!DOCTYPE html>");
            let dir = tempfile::tempdir().unwrap();
            let why = failure(&job(vec![part], dir.path()));
            assert!(why.contains("SHA-256"), "{why}");
        }
    }
}
