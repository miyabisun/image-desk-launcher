//! Where an update stands, as the top of the window shows it: what is known of the latest
//! release, and what is being done to take it (its archive fetched and checked, ComfyUI and the
//! server stopped, the files put in place), with the words for each and which buttons can be
//! used.

use std::time::Duration;

use semver::Version;

use super::release::newer;
use crate::{fetch::Progress, models::queue::amounts_as};

/// What a fetch of an update tells as it goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Progress(Progress),
    /// It is asked again after this wait, the how manyth time in a row, for this reason.
    Waiting {
        after: Duration,
        tries: u32,
        why: String,
    },
    /// The archive came and checks: its files are unpacked and checked.
    Unpacking,
    /// The new files lie unpacked beside the running ones, ready to take their place.
    Ready,
    /// The fetch was stopped.
    Stopped,
    /// It failed, for this reason.
    Failed(String),
}

/// What is known of the latest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    /// Not looked up yet.
    Unasked,
    /// Being looked up.
    Checking,
    /// The launcher is of the latest version.
    Latest,
    /// A newer version is published.
    Newer(Version),
    /// It could not be looked up, for this reason.
    Unreadable(String),
}

/// What is being done to update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    Nothing,
    /// So many bytes of the archive, of `of`, have come.
    Fetching {
        done: u64,
        of: u64,
    },
    /// So many bytes of what came before, of `of`, are read to check them.
    Reading {
        done: u64,
        of: u64,
    },
    /// It is asked again after a wait, the how manyth time in a row.
    Waiting {
        after: Duration,
        tries: u32,
    },
    /// Its files are unpacked and checked.
    Unpacking,
    /// ComfyUI and the server are being stopped before the files take their place.
    Stopping,
    /// The files take their place, and the launcher starts again.
    Swapping,
    /// It failed, for this reason.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updater {
    /// The launcher's own version.
    pub current: Version,
    pub known: Known,
    pub doing: Doing,
    /// What came of the update before, told once the launcher started again.
    pub note: Option<Line>,
}

/// A line of the top about the update, and whether it tells of a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub failed: bool,
}

impl Updater {
    /// An updater of a launcher of `current`, which looks up the latest release first.
    #[must_use]
    pub fn new(current: Version) -> Self {
        Self {
            current,
            known: Known::Unasked,
            doing: Doing::Nothing,
            note: None,
        }
    }

    /// Begins to look up the latest release, if it can be now.
    pub fn begin_check(&mut self) -> bool {
        let can = self.can_check();
        if can {
            self.known = Known::Checking;
        }
        can
    }

    /// The latest release was looked up: its version, or why it could not be.
    pub fn checked(&mut self, latest: Result<Version, String>) {
        self.known = match latest {
            Ok(latest) => newer(&latest, &self.current).map_or(Known::Latest, Known::Newer),
            Err(why) => Known::Unreadable(why),
        };
    }

    /// Whether the latest release can be looked up now.
    #[must_use]
    pub fn can_check(&self) -> bool {
        self.known != Known::Checking && self.idle()
    }

    /// Whether nothing is being done to update, or what was done failed.
    fn idle(&self) -> bool {
        matches!(self.doing, Doing::Nothing | Doing::Failed(_))
    }

    /// The version being taken, or to be.
    fn taking(&self) -> Option<&Version> {
        match &self.known {
            Known::Newer(version) => Some(version),
            _ => None,
        }
    }

    /// Whether the update can be taken now, unless something else (an install, a fetch)
    /// `holds` the launcher.
    #[must_use]
    pub fn can_update(&self, holds: bool) -> bool {
        self.taking().is_some() && self.idle() && !holds
    }

    /// Whether the fetch of the update can be stopped now.
    #[must_use]
    pub fn can_stop(&self) -> bool {
        matches!(
            self.doing,
            Doing::Fetching { .. } | Doing::Reading { .. } | Doing::Waiting { .. }
        )
    }

    /// Begins to take the update, if it can be now: the version taken.
    pub fn begin_update(&mut self, holds: bool) -> Option<Version> {
        if !self.can_update(holds) {
            return None;
        }
        self.doing = Doing::Fetching { done: 0, of: 0 };
        self.note = None;
        self.taking().cloned()
    }

    /// What the fetch of the update tells changes.
    pub fn heard(&mut self, event: &Event) {
        self.doing = match event {
            Event::Progress(Progress::Fetched { done, of }) => Doing::Fetching {
                done: *done,
                of: *of,
            },
            Event::Progress(Progress::Checking { done, of }) => Doing::Reading {
                done: *done,
                of: *of,
            },
            Event::Waiting { after, tries, .. } => Doing::Waiting {
                after: *after,
                tries: *tries,
            },
            Event::Unpacking | Event::Ready => Doing::Unpacking,
            Event::Stopped => Doing::Nothing,
            Event::Failed(why) => Doing::Failed(why.clone()),
        };
    }

    /// ComfyUI and the server are being stopped before the files take their place.
    pub fn stopping(&mut self) {
        self.doing = Doing::Stopping;
    }

    /// The files take their place.
    pub fn swapping(&mut self) {
        self.doing = Doing::Swapping;
    }

    /// The update failed at its end, for this reason: the files are as they were.
    pub fn failed(&mut self, why: String) {
        self.doing = Doing::Failed(why);
    }

    /// What the top says of the update, beside its buttons.
    #[must_use]
    pub fn said(&self) -> String {
        let current = &self.current;
        let taking = self
            .taking()
            .map_or_else(String::new, |version| format!("v{version}"));
        match (&self.doing, &self.known) {
            (Doing::Nothing, Known::Unasked) => format!("v{current}"),
            (Doing::Nothing, Known::Checking) => format!("v{current}・最新の版を確かめています"),
            (Doing::Nothing, Known::Latest) => format!("v{current}・最新です"),
            (Doing::Nothing, Known::Newer(version)) => {
                format!("新しい版 v{version} があります（今は v{current}）")
            }
            (Doing::Nothing, Known::Unreadable(_)) => {
                format!("v{current}・最新の版を確かめられません")
            }
            (Doing::Fetching { done, of }, _) => {
                format!("{taking} を取得しています {}", amounts_as(*done, *of, *of))
            }
            (Doing::Reading { done, of }, _) => format!(
                "{taking} の取得済みの分を読んでいます {}",
                amounts_as(*done, *of, *of)
            ),
            (Doing::Waiting { after, tries }, _) => format!(
                "{taking} の取得を {} 秒後にやり直します（{tries} 回目）",
                after.as_secs()
            ),
            (Doing::Unpacking, _) => format!("{taking} を照合しています"),
            (Doing::Stopping, _) => "入れ替えのため ComfyUI とサーバーを止めています".to_owned(),
            (Doing::Swapping, _) => format!("{taking} に入れ替えています"),
            (Doing::Failed(_), _) => format!("{taking} に更新できませんでした"),
        }
    }

    /// What more the top says under it, if anything: why something failed, what came of the
    /// update before, or what holds the update while something else goes on.
    #[must_use]
    pub fn line(&self, holds: bool) -> Option<Line> {
        let quiet = |text: String| Line {
            text,
            failed: false,
        };
        match (&self.doing, &self.known) {
            (Doing::Failed(why), _) => Some(Line {
                text: why.clone(),
                failed: true,
            }),
            (Doing::Nothing, Known::Unreadable(why)) => {
                Some(quiet(format!("最新の版を確かめられません: {why}")))
            }
            (Doing::Nothing, Known::Newer(_)) if holds => Some(quiet(
                "ComfyUI の導入・削除やモデルの取得が終わると更新できます".to_owned(),
            )),
            _ => self.note.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn updater() -> Updater {
        Updater::new(version("0.2.0"))
    }

    fn line(text: &str, failed: bool) -> Line {
        Line {
            text: text.to_owned(),
            failed,
        }
    }

    #[test]
    fn the_latest_release_is_looked_up_first_and_then_on_asking() {
        let mut updater = updater();
        assert_eq!(updater.said(), "v0.2.0");
        assert!(updater.begin_check());
        assert_eq!(updater.said(), "v0.2.0・最新の版を確かめています");
        assert!(
            !updater.can_check() && !updater.begin_check(),
            "once at a time"
        );
        updater.checked(Ok(version("0.2.0")));
        assert_eq!(updater.said(), "v0.2.0・最新です");
        assert!(!updater.can_update(false));
        assert!(updater.begin_check());
        assert_eq!(updater.known, Known::Checking);
        updater.checked(Ok(version("0.1.9")));
        assert_eq!(updater.known, Known::Latest, "an older one is no update");
    }

    #[test]
    fn a_newer_release_is_told_and_can_be_taken_unless_something_holds_the_launcher() {
        let mut updater = updater();
        updater.checked(Ok(version("0.3.0")));
        assert_eq!(updater.said(), "新しい版 v0.3.0 があります（今は v0.2.0）");
        assert!(updater.can_update(false));
        assert!(!updater.can_update(true));
        assert_eq!(
            updater.line(true),
            Some(line(
                "ComfyUI の導入・削除やモデルの取得が終わると更新できます",
                false
            ))
        );
        assert_eq!(updater.line(false), None);
        assert_eq!(updater.begin_update(true), None);
        assert_eq!(updater.begin_update(false), Some(version("0.3.0")));
        assert!(!updater.can_check() && !updater.can_update(false));
    }

    #[test]
    fn a_release_that_cannot_be_looked_up_is_told_quietly() {
        let mut updater = updater();
        updater.checked(Err("GitHub につながりません".to_owned()));
        assert_eq!(updater.said(), "v0.2.0・最新の版を確かめられません");
        assert_eq!(
            updater.line(false),
            Some(line(
                "最新の版を確かめられません: GitHub につながりません",
                false
            ))
        );
        assert!(updater.can_check() && !updater.can_update(false));
    }

    #[test]
    fn an_update_tells_how_far_its_fetch_has_come_and_can_be_stopped_meanwhile() {
        let mut updater = updater();
        updater.checked(Ok(version("0.3.0")));
        updater.begin_update(false);
        assert!(updater.can_stop());
        let hear = |updater: &mut Updater, event: Event, said: &str| {
            updater.heard(&event);
            assert_eq!(updater.said(), said, "{event:?}");
        };
        hear(
            &mut updater,
            Event::Progress(Progress::Checking {
                done: 5_000_000,
                of: 10_000_000,
            }),
            "v0.3.0 の取得済みの分を読んでいます 5.0 / 10.0 MB",
        );
        hear(
            &mut updater,
            Event::Progress(Progress::Fetched {
                done: 12_300_000,
                of: 40_000_000,
            }),
            "v0.3.0 を取得しています 12.3 / 40.0 MB",
        );
        hear(
            &mut updater,
            Event::Waiting {
                after: Duration::from_secs(4),
                tries: 2,
                why: "途中で切れました".to_owned(),
            },
            "v0.3.0 の取得を 4 秒後にやり直します（2 回目）",
        );
        hear(&mut updater, Event::Unpacking, "v0.3.0 を照合しています");
        assert!(!updater.can_stop(), "not once it came");
        hear(&mut updater, Event::Ready, "v0.3.0 を照合しています");
        updater.stopping();
        assert_eq!(
            updater.said(),
            "入れ替えのため ComfyUI とサーバーを止めています"
        );
        updater.swapping();
        assert_eq!(updater.said(), "v0.3.0 に入れ替えています");
        assert!(!updater.can_check() && !updater.can_update(false) && !updater.can_stop());
    }

    #[test]
    fn a_fetch_stopped_can_be_taken_again() {
        let mut updater = updater();
        updater.checked(Ok(version("0.3.0")));
        updater.begin_update(false);
        updater.heard(&Event::Stopped);
        assert_eq!(updater.doing, Doing::Nothing);
        assert!(updater.can_update(false) && updater.can_check());
    }

    #[test]
    fn an_update_that_failed_says_why_and_can_be_taken_again() {
        for fail in [
            |updater: &mut Updater| {
                updater.heard(&Event::Failed("SHA-256 が一致しません".to_owned()));
            },
            |updater: &mut Updater| {
                updater.stopping();
                updater.swapping();
                updater.failed("SHA-256 が一致しません".to_owned());
            },
        ] {
            let mut updater = updater();
            updater.checked(Ok(version("0.3.0")));
            updater.begin_update(false);
            fail(&mut updater);
            assert_eq!(updater.said(), "v0.3.0 に更新できませんでした");
            assert_eq!(
                updater.line(false),
                Some(line("SHA-256 が一致しません", true))
            );
            assert!(updater.can_update(false) && updater.can_check());
            assert!(updater.begin_update(false).is_some());
            assert_eq!(updater.line(false), None, "until it fails again");
        }
    }

    #[test]
    fn what_came_of_the_update_before_is_told_until_another_is_begun() {
        let mut updater = updater();
        updater.note = Some(line("v0.2.0 に更新しました", false));
        updater.checked(Ok(version("0.2.0")));
        assert_eq!(
            updater.line(false),
            Some(line("v0.2.0 に更新しました", false))
        );
        updater.checked(Ok(version("0.3.0")));
        updater.begin_update(false);
        assert_eq!(updater.note, None);
    }
}
