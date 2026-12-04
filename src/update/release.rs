//! The releases the launcher takes its updates from, each program from its own repository: the
//! launcher from the launcher's, the server from image-desk's. Which is the latest of each,
//! whether it is newer than what runs, and which of its files this system takes.
//!
//! The latest release is told by where the repository's `/releases/latest` page sends to
//! (`/releases/tag/v0.3.0`, or the list of releases while none is published), not by GitHub's
//! API: the API answers 60 requests an hour without a token, counted for every machine behind the
//! same address, and once they are spent it refuses until the hour is over, while the web pages
//! have no such count. The files of a release lie at `/releases/download/<tag>/<name>`.

use std::ffi::OsString;

use semver::Version;

use crate::comfyui::pins::Kind;

/// Where the repositories are published.
pub const GITHUB: &str = "https://github.com";

/// The variable of the environment that names another place to look for the repositories, laid
/// out as GitHub's web pages are (`<place>/<owner>/<name>/releases/…`): for tests and for trying
/// an update made on this machine, in a build with debug assertions alone.
pub const FROM: &str = "IMAGE_DESK_UPDATE_FROM";

/// Where the repositories are looked for: GitHub, unless the environment `var` reads from names
/// another place and the launcher is a build with debug assertions. A release build looks on
/// GitHub whatever it names.
#[must_use]
pub fn host(var: impl Fn(&str) -> Option<OsString>) -> String {
    host_of(var, cfg!(debug_assertions))
}

/// As [`host`], the place named taken when `takes`, and else told of and left.
fn host_of(var: impl Fn(&str) -> Option<OsString>, takes: bool) -> String {
    let named = var(FROM)
        .and_then(|from| from.into_string().ok())
        .map(|from| from.trim_end_matches('/').to_owned())
        .filter(|from| !from.is_empty());
    match named {
        Some(from) if takes => from,
        Some(from) => {
            tracing::warn!(
                "{FROM} names {from}, which a release build does not take: releases are looked \
                 for on {GITHUB}"
            );
            GITHUB.to_owned()
        }
        None => GITHUB.to_owned(),
    }
}

/// A program an update takes, from the releases of its own repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// The image-desk server, which runs beside the launcher.
    Server,
    /// The launcher itself.
    Launcher,
}

impl Program {
    /// Its repository, as `<owner>/<name>`.
    #[must_use]
    pub const fn repository(self) -> &'static str {
        match self {
            Self::Server => "miyabi-sunny-side/image-desk",
            Self::Launcher => "miyabisun/image-desk-launcher",
        }
    }

    /// The name it says before its version, asked `--version` (`image-desk 0.3.0`).
    #[must_use]
    pub const fn package(self) -> &'static str {
        match self {
            Self::Server => "image-desk",
            Self::Launcher => "image-desk-launcher",
        }
    }

    /// What the window calls it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Server => "サーバー",
            Self::Launcher => "ランチャー",
        }
    }

    /// Where its releases are looked for, on `host`.
    #[must_use]
    pub fn source(self, host: &str) -> String {
        format!("{host}/{}", self.repository())
    }

    /// The archive of its releases that `os` takes, with its executable: none for a system its
    /// releases have no archive for. The launcher's releases have the Windows archive alone.
    #[must_use]
    pub const fn asset(self, os: Os) -> Option<Asset> {
        match (self, os) {
            (Self::Server, Os::Windows) => Some(Asset {
                name: "image-desk-windows-x86_64.zip",
                kind: Kind::Zip,
                executable: "image-desk.exe",
            }),
            (Self::Server, Os::Linux) => Some(Asset {
                name: "image-desk-linux-x86_64.tar.gz",
                kind: Kind::TarGz,
                executable: "image-desk",
            }),
            (Self::Launcher, Os::Windows) => Some(Asset {
                name: "image-desk-launcher-windows-x86_64.zip",
                kind: Kind::Zip,
                executable: "image-desk-launcher.exe",
            }),
            (Self::Launcher, Os::Linux) | (_, Os::Other) => None,
        }
    }
}

/// What the latest release of a repository is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Latest {
    /// The release of this version.
    Release(Version),
    /// None is published yet.
    Unpublished,
}

/// What `location`, where `{source}/releases/latest` sent to, says of the latest release: the
/// page of a release, or the list of releases while none is published. `location` is an address,
/// or a path on the same server. None when it is neither.
#[must_use]
pub fn latest_of(source: &str, location: &str) -> Option<Latest> {
    let address = if location.starts_with('/') {
        // the server of `source`: its scheme, its host and its port
        let origin = source.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        format!("{origin}{location}")
    } else {
        location.to_owned()
    };
    let page = address.strip_prefix(source)?.strip_prefix("/releases")?;
    if page.is_empty() || page == "/" {
        return Some(Latest::Unpublished);
    }
    Version::parse(page.strip_prefix("/tag/v")?)
        .ok()
        .map(Latest::Release)
}

/// The version to update to, of the latest release `latest`, for a program of `current`: one
/// newer alone.
#[must_use]
pub fn newer(latest: &Version, current: &Version) -> Option<Version> {
    (latest > current).then(|| latest.clone())
}

/// The systems a release has files for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    Other,
}

impl Os {
    /// The system the launcher was built for.
    #[must_use]
    pub const fn this() -> Self {
        if cfg!(all(windows, target_arch = "x86_64")) {
            Self::Windows
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Self::Linux
        } else {
            Self::Other
        }
    }
}

/// The archive of a release for a system, and the name of the executable in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    pub name: &'static str,
    pub kind: Kind,
    pub executable: &'static str,
}

/// Where the archive `asset` of the release `version` of the repository at `source` lies, and the
/// file of its SHA-256 beside it.
#[must_use]
pub fn files(source: &str, version: &Version, asset: &Asset) -> (String, String) {
    let archive = format!("{source}/releases/download/v{version}/{}", asset.name);
    let sha256 = format!("{archive}.sha256");
    (archive, sha256)
}

/// The SHA-256 the file `text` publishes for the archive `name`, in lowercase hexadecimal: the
/// first word of a line of `sha256sum`, followed by the name or by nothing.
#[must_use]
pub fn published(text: &str, name: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let hash = words.next()?.to_ascii_lowercase();
    let named = words.next().map(|named| named.trim_start_matches('*'));
    (hash.len() == 64
        && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        && named.is_none_or(|named| named == name))
    .then_some(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_repositories_are_looked_for_on_github_unless_the_environment_names_another_place() {
        assert_eq!(host(|_| None), GITHUB);
        let local = |key: &str| (key == FROM).then(|| OsString::from("http://127.0.0.1:5999/a/"));
        assert_eq!(
            host(local),
            "http://127.0.0.1:5999/a",
            "without its last slash"
        );
        assert_eq!(
            host(|_| Some(OsString::new())),
            GITHUB,
            "an empty one is none"
        );
    }

    #[test]
    fn a_release_build_looks_on_github_whatever_the_environment_names() {
        let local = |key: &str| (key == FROM).then(|| OsString::from("http://127.0.0.1:5999"));
        assert_eq!(
            host_of(local, true),
            "http://127.0.0.1:5999",
            "a debug build"
        );
        assert_eq!(host_of(local, false), GITHUB, "a release build");
        assert_eq!(host_of(|_| None, false), GITHUB);
    }

    #[test]
    fn each_program_is_taken_from_its_own_repository() {
        assert_eq!(
            Program::Server.source(GITHUB),
            "https://github.com/miyabi-sunny-side/image-desk"
        );
        assert_eq!(
            Program::Launcher.source(GITHUB),
            "https://github.com/miyabisun/image-desk-launcher"
        );
        assert_eq!(
            Program::Launcher.source("http://127.0.0.1:5999"),
            "http://127.0.0.1:5999/miyabisun/image-desk-launcher",
            "the place named stands in for GitHub"
        );
    }

    #[test]
    fn the_latest_release_is_the_tag_of_the_page_it_sends_to_and_none_the_list_of_releases() {
        let source = Program::Launcher.source(GITHUB);
        let latest = |location: &str| latest_of(&source, location);
        let release = |text: &str| Some(Latest::Release(version(text)));
        assert_eq!(
            latest("https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.2.0"),
            release("0.2.0")
        );
        assert_eq!(
            latest("/miyabisun/image-desk-launcher/releases/tag/v1.10.3"),
            release("1.10.3"),
            "a path on the same server"
        );
        assert_eq!(
            latest("https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.3.0-rc.1"),
            release("0.3.0-rc.1")
        );
        // where GitHub sends to while no release is published
        assert_eq!(
            latest("https://github.com/miyabisun/image-desk-launcher/releases"),
            Some(Latest::Unpublished)
        );
        assert_eq!(
            latest("/miyabisun/image-desk-launcher/releases/"),
            Some(Latest::Unpublished)
        );
        for none in [
            "https://github.com/miyabisun/image-desk-launcher",
            "https://github.com/miyabisun/image-desk-launcher/releases/latest",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/nightly",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/0.2.0",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.2",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.2.0/more",
            "https://github.com/miyabisun/image-desk-launcher-old/releases",
            "https://github.com/someone/else/releases/tag/v9.0.0",
            "https://github.com/miyabi-sunny-side/image-desk/releases/tag/v9.0.0",
            "https://github.com/miyabi-sunny-side/image-desk/releases",
            "https://example.com/miyabisun/image-desk-launcher/releases/tag/v9.0.0",
            "https://github.com/login",
        ] {
            assert_eq!(latest(none), None, "{none}");
        }
        let local = Program::Server.source("http://127.0.0.1:5999");
        assert_eq!(
            latest_of(&local, "/miyabi-sunny-side/image-desk/releases/tag/v0.2.1"),
            release("0.2.1")
        );
        assert_eq!(
            latest_of(
                &local,
                "http://127.0.0.1:5999/miyabi-sunny-side/image-desk/releases/tag/v0.2.1"
            ),
            release("0.2.1")
        );
        assert_eq!(
            latest_of(&local, "/miyabisun/image-desk-launcher/releases/tag/v0.2.1"),
            None
        );
    }

    #[test]
    fn only_a_newer_version_is_offered_as_semver_orders_them() {
        let offer = |latest: &str, current: &str| newer(&version(latest), &version(current));
        assert_eq!(offer("0.3.0", "0.2.0"), Some(version("0.3.0")));
        assert_eq!(
            offer("0.2.10", "0.2.9"),
            Some(version("0.2.10")),
            "as numbers"
        );
        assert_eq!(offer("0.3.0", "0.3.0-rc.1"), Some(version("0.3.0")));
        assert_eq!(offer("0.2.0", "0.2.0"), None, "the same");
        assert_eq!(offer("0.1.9", "0.2.0"), None, "an older one");
        assert_eq!(offer("0.3.0-rc.1", "0.3.0"), None);
    }

    #[test]
    fn each_system_takes_the_archive_of_each_repository_it_has_one_of() {
        let taken = |program: Program, os| {
            program
                .asset(os)
                .map(|asset| (asset.name, asset.kind, asset.executable))
        };
        assert_eq!(
            taken(Program::Server, Os::Windows),
            Some(("image-desk-windows-x86_64.zip", Kind::Zip, "image-desk.exe"))
        );
        assert_eq!(
            taken(Program::Server, Os::Linux),
            Some(("image-desk-linux-x86_64.tar.gz", Kind::TarGz, "image-desk"))
        );
        assert_eq!(
            taken(Program::Launcher, Os::Windows),
            Some((
                "image-desk-launcher-windows-x86_64.zip",
                Kind::Zip,
                "image-desk-launcher.exe"
            ))
        );
        assert_eq!(taken(Program::Launcher, Os::Linux), None);
        assert_eq!(taken(Program::Server, Os::Other), None);
        assert_eq!(taken(Program::Launcher, Os::Other), None);
    }

    #[test]
    fn each_program_says_its_package_before_its_version() {
        assert_eq!(Program::Server.package(), "image-desk");
        assert_eq!(Program::Launcher.package(), "image-desk-launcher");
    }

    #[test]
    fn the_files_of_a_release_lie_under_its_tag() {
        let asset = Program::Server.asset(Os::Windows).unwrap();
        let source = Program::Server.source(GITHUB);
        let archive = "https://github.com/miyabi-sunny-side/image-desk/releases/download/v0.3.0/image-desk-windows-x86_64.zip".to_owned();
        assert_eq!(
            files(&source, &version("0.3.0"), &asset),
            (archive.clone(), format!("{archive}.sha256"))
        );
    }

    #[test]
    fn the_sha256_published_is_the_first_word_for_the_archive_named() {
        // SHA-256 of "abc"
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let name = "image-desk-launcher-windows-x86_64.zip";
        assert_eq!(
            published(&format!("{hash}  {name}\n"), name).as_deref(),
            Some(hash)
        );
        assert_eq!(
            published(&format!("{hash} *{name}"), name).as_deref(),
            Some(hash)
        );
        assert_eq!(published(&hash.to_uppercase(), name).as_deref(), Some(hash));
        for none in [
            String::new(),
            format!("{hash}  image-desk-windows-x86_64.zip"),
            hash[1..].to_owned(),
            format!("{}g", &hash[1..]),
            "<!DOCTYPE html>".to_owned(),
        ] {
            assert_eq!(published(&none, name), None, "{none}");
        }
    }
}
