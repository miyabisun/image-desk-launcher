//! The releases of the launcher on GitHub, each holding the launcher and the server: which is
//! the latest, whether it is newer than the launcher, and which of its files this system takes.
//!
//! The latest release is told by where the repository's `/releases/latest` page sends to
//! (`/releases/tag/v0.3.0`), not by GitHub's API: the API answers 60 requests an hour without a
//! token, counted for every machine behind the same address, and once they are spent it refuses
//! until the hour is over, while the web pages have no such count. The files of a release lie at
//! `/releases/download/<tag>/<name>`.

use std::ffi::OsString;

use semver::Version;

use crate::comfyui::pins::Kind;

/// The repository the releases are published in.
pub const REPOSITORY: &str = "https://github.com/miyabisun/image-desk-launcher";

/// The variable of the environment that names another place to look for releases, laid out as
/// the repository's web pages are: for tests and for trying an update made on this machine, in a
/// build with debug assertions alone.
pub const FROM: &str = "IMAGE_DESK_UPDATE_FROM";

/// Where releases are looked for: the repository, unless the environment `var` reads from names
/// another place and the launcher is a build with debug assertions. A release build looks in the
/// repository whatever it names.
#[must_use]
pub fn source(var: impl Fn(&str) -> Option<OsString>) -> String {
    source_of(var, cfg!(debug_assertions))
}

/// As [`source`], the place named taken when `takes`, and else told of and left.
fn source_of(var: impl Fn(&str) -> Option<OsString>, takes: bool) -> String {
    let named = var(FROM)
        .and_then(|from| from.into_string().ok())
        .map(|from| from.trim_end_matches('/').to_owned())
        .filter(|from| !from.is_empty());
    match named {
        Some(from) if takes => from,
        Some(from) => {
            tracing::warn!(
                "{FROM} names {from}, which a release build does not take: releases are looked \
                 for in {REPOSITORY}"
            );
            REPOSITORY.to_owned()
        }
        None => REPOSITORY.to_owned(),
    }
}

/// The version of the release whose page `location` is, where `{source}/releases/latest` sent
/// to: an address, or a path on the same server. None when it is no release's page, as when
/// nothing is published yet and the list of releases is sent to.
#[must_use]
pub fn tag_of(source: &str, location: &str) -> Option<Version> {
    let address = if location.starts_with('/') {
        // the server of `source`: its scheme, its host and its port
        let origin = source.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        format!("{origin}{location}")
    } else {
        location.to_owned()
    };
    let tag = address
        .strip_prefix(source)?
        .strip_prefix("/releases/tag/v")?;
    Version::parse(tag).ok()
}

/// The version to update to, of the latest release `latest`, for a launcher of `current`: one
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

/// The archive of a release for a system, and the names of the executables in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    pub name: &'static str,
    pub kind: Kind,
    pub server: &'static str,
    pub launcher: &'static str,
}

/// The archive of a release that `os` takes, with the launcher and the server in it. The releases
/// publish the Windows archive alone; the Linux one is named for a launcher built to try the desk
/// out, which looks for it where `FROM` names and finds none in the repository.
#[must_use]
pub fn asset(os: Os) -> Option<Asset> {
    match os {
        Os::Windows => Some(Asset {
            name: "image-desk-launcher-windows-x86_64.zip",
            kind: Kind::Zip,
            server: "image-desk.exe",
            launcher: "image-desk-launcher.exe",
        }),
        Os::Linux => Some(Asset {
            name: "image-desk-launcher-linux-x86_64.tar.gz",
            kind: Kind::TarGz,
            server: "image-desk",
            launcher: "image-desk-launcher",
        }),
        Os::Other => None,
    }
}

/// Where the archive `asset` of the release `version` lies, and the file of its SHA-256 beside it.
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
    fn releases_are_looked_for_in_the_repository_unless_the_environment_names_another_place() {
        assert_eq!(source(|_| None), REPOSITORY);
        let local = |key: &str| (key == FROM).then(|| OsString::from("http://127.0.0.1:5999/a/b/"));
        assert_eq!(
            source(local),
            "http://127.0.0.1:5999/a/b",
            "without its last slash"
        );
        assert_eq!(
            source(|_| Some(OsString::new())),
            REPOSITORY,
            "an empty one is none"
        );
    }

    #[test]
    fn a_release_build_looks_in_the_repository_whatever_the_environment_names() {
        let local = |key: &str| (key == FROM).then(|| OsString::from("http://127.0.0.1:5999/a"));
        assert_eq!(
            source_of(local, true),
            "http://127.0.0.1:5999/a",
            "a debug build"
        );
        assert_eq!(source_of(local, false), REPOSITORY, "a release build");
        assert_eq!(source_of(|_| None, false), REPOSITORY);
    }

    #[test]
    fn the_latest_version_is_the_tag_of_the_page_the_latest_release_sends_to() {
        let tag = |location: &str| tag_of(REPOSITORY, location);
        assert_eq!(
            tag("https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.2.0"),
            Some(version("0.2.0"))
        );
        assert_eq!(
            tag("/miyabisun/image-desk-launcher/releases/tag/v1.10.3"),
            Some(version("1.10.3")),
            "a path on the same server"
        );
        assert_eq!(
            tag("https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.3.0-rc.1"),
            Some(version("0.3.0-rc.1"))
        );
        for none in [
            "https://github.com/miyabisun/image-desk-launcher/releases",
            "https://github.com/miyabisun/image-desk-launcher/releases/latest",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/nightly",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/0.2.0",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.2",
            "https://github.com/miyabisun/image-desk-launcher/releases/tag/v0.2.0/more",
            "https://github.com/someone/else/releases/tag/v9.0.0",
            "https://github.com/miyabi-sunny-side/image-desk/releases/tag/v9.0.0",
            "https://example.com/miyabisun/image-desk-launcher/releases/tag/v9.0.0",
        ] {
            assert_eq!(tag(none), None, "{none}");
        }
        let local = "http://127.0.0.1:5999/a/b";
        assert_eq!(
            tag_of(local, "/a/b/releases/tag/v0.2.1"),
            Some(version("0.2.1"))
        );
        assert_eq!(
            tag_of(local, "http://127.0.0.1:5999/a/b/releases/tag/v0.2.1"),
            Some(version("0.2.1"))
        );
        assert_eq!(tag_of(local, "/c/b/releases/tag/v0.2.1"), None);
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
    fn each_system_takes_its_archive_and_others_none() {
        let windows = asset(Os::Windows).unwrap();
        assert_eq!(
            (windows.name, windows.kind, windows.server, windows.launcher),
            (
                "image-desk-launcher-windows-x86_64.zip",
                Kind::Zip,
                "image-desk.exe",
                "image-desk-launcher.exe"
            )
        );
        let linux = asset(Os::Linux).unwrap();
        assert_eq!(
            (linux.name, linux.kind, linux.server, linux.launcher),
            (
                "image-desk-launcher-linux-x86_64.tar.gz",
                Kind::TarGz,
                "image-desk",
                "image-desk-launcher"
            )
        );
        assert_eq!(asset(Os::Other), None);
    }

    #[test]
    fn the_files_of_a_release_lie_under_its_tag() {
        let asset = asset(Os::Windows).unwrap();
        let archive =
            format!("{REPOSITORY}/releases/download/v0.3.0/image-desk-launcher-windows-x86_64.zip");
        assert_eq!(
            files(REPOSITORY, &version("0.3.0"), &asset),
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
            format!("{hash}  image-desk-launcher-linux-x86_64.tar.gz"),
            hash[1..].to_owned(),
            format!("{}g", &hash[1..]),
            "<!DOCTYPE html>".to_owned(),
        ] {
            assert_eq!(published(&none, name), None, "{none}");
        }
    }
}
