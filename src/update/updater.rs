//! Where an update stands, as the top of the window shows it: the launcher's version and the
//! server's beside it, what is known of the latest release of each, and what is being done to take
//! the newer ones (their archives fetched and checked, ComfyUI and the server stopped, the files
//! put in place), with the words for each and which buttons can be used.

use std::time::Duration;

use semver::Version;

use super::{
    release::{Latest, Os, Program, newer},
    swap::{Mended, NewServer, Places, Record, Running},
};
use crate::{fetch::Progress, models::queue::amounts_as};

/// What a fetch of an update tells as it goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// How far the archive of the program has come.
    Progress(Program, Progress),
    /// The archive of the program is asked again after this wait, the how manyth time in a row,
    /// for this reason.
    Waiting {
        program: Program,
        after: Duration,
        tries: u32,
        why: String,
    },
    /// The archive of the program came and checks: its executable is unpacked and asked its
    /// version.
    Unpacking(Program),
    /// The new files lie unpacked beside the running ones, ready to take their place.
    Ready,
    /// The fetch was stopped.
    Stopped,
    /// It failed, for this reason.
    Failed(String),
}

/// What is known of the latest release of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    /// Not looked up yet.
    Unasked,
    /// Being looked up.
    Checking,
    /// The latest release, or that none is published yet.
    Found(Latest),
    /// It could not be looked up, for this reason.
    Unreadable(String),
}

/// The server beside the launcher, as it tells its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// Not asked yet.
    Unasked,
    /// There is none.
    Absent,
    /// It is of this version.
    Version(Version),
    /// It is there and does not tell its version: what it said instead, or why it could not be
    /// asked.
    Unknown(String),
}

/// The versions an update takes: the server's, the launcher's, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taking {
    pub server: Option<Version>,
    pub launcher: Option<Version>,
}

/// What is being done to update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    Nothing,
    /// So many bytes of the program's archive, of `of`, have come.
    Fetching {
        program: Program,
        done: u64,
        of: u64,
    },
    /// So many bytes of what came before of the program's archive, of `of`, are read to check
    /// them.
    Reading {
        program: Program,
        done: u64,
        of: u64,
    },
    /// The program's archive is asked again after a wait, the how manyth time in a row.
    Waiting {
        program: Program,
        after: Duration,
        tries: u32,
    },
    /// The program's executable is unpacked and checked.
    Unpacking(Program),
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
    /// The server beside the launcher.
    pub installed: Installed,
    /// What is known of the latest release of the launcher and of the server: none when their
    /// releases have no archive for this system.
    pub launcher: Option<Known>,
    pub server: Option<Known>,
    pub doing: Doing,
    /// What the update begun takes.
    taking: Option<Taking>,
    /// What came of the update before, told once the launcher started again.
    pub note: Option<Line>,
}

/// A line of the top about the update, and whether it tells of a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub failed: bool,
}

impl Line {
    fn quiet(text: String) -> Self {
        Self {
            text,
            failed: false,
        }
    }
}

/// The versions `server` and `launcher` as the window names them together.
fn listed(server: Option<&str>, launcher: Option<&str>) -> String {
    match (server, launcher) {
        (Some(server), Some(launcher)) => format!("サーバー v{server} とランチャー v{launcher}"),
        (Some(server), None) => format!("サーバー v{server}"),
        (None, Some(launcher)) => format!("ランチャー v{launcher}"),
        (None, None) => String::new(),
    }
}

/// How an update is called: one that adds the server where there was none and leaves the
/// launcher installs it, any other updates.
const fn verb(adds: bool) -> &'static str {
    if adds { " を導入" } else { " に更新" }
}

impl Updater {
    /// An updater of a launcher of `current` built for `os`, which asks the server its version
    /// and looks up the latest releases first.
    #[must_use]
    pub fn new(current: Version, os: Os) -> Self {
        let known = |program: Program| program.asset(os).map(|_| Known::Unasked);
        Self {
            current,
            installed: Installed::Unasked,
            launcher: known(Program::Launcher),
            server: known(Program::Server),
            doing: Doing::Nothing,
            taking: None,
            note: None,
        }
    }

    fn known(&self, program: Program) -> Option<&Known> {
        match program {
            Program::Server => self.server.as_ref(),
            Program::Launcher => self.launcher.as_ref(),
        }
    }

    fn knowns(&self) -> impl Iterator<Item = (Program, &Known)> {
        [Program::Launcher, Program::Server]
            .into_iter()
            .filter_map(|program| self.known(program).map(|known| (program, known)))
    }

    /// The latest release of `program`, when one is known.
    fn release(&self, program: Program) -> Option<&Version> {
        match self.known(program) {
            Some(Known::Found(Latest::Release(version))) => Some(version),
            _ => None,
        }
    }

    /// Begins to look up the latest releases, if they can be now: the programs whose releases are
    /// looked up. The server beside the launcher is asked its version along with them.
    pub fn begin_check(&mut self) -> Option<Vec<Program>> {
        if !self.can_check() {
            return None;
        }
        let programs: Vec<Program> = self.knowns().map(|(program, _)| program).collect();
        for program in &programs {
            self.checked_as(*program, Known::Checking);
        }
        Some(programs)
    }

    fn checked_as(&mut self, program: Program, known: Known) {
        let slot = match program {
            Program::Server => &mut self.server,
            Program::Launcher => &mut self.launcher,
        };
        if let Some(slot) = slot {
            *slot = known;
        }
    }

    /// The latest release of `program` was looked up: what it is, or why it could not be.
    pub fn checked(&mut self, program: Program, latest: Result<Latest, String>) {
        self.checked_as(program, latest.map_or_else(Known::Unreadable, Known::Found));
    }

    /// The server beside the launcher was asked its version.
    pub fn found(&mut self, installed: Installed) {
        self.installed = installed;
    }

    /// Whether the latest releases can be looked up now.
    #[must_use]
    pub fn can_check(&self) -> bool {
        self.idle() && self.knowns().all(|(_, known)| *known != Known::Checking)
    }

    /// Whether nothing is being done to update, or what was done failed.
    fn idle(&self) -> bool {
        matches!(self.doing, Doing::Nothing | Doing::Failed(_))
    }

    /// What there is to take: the latest launcher when it is newer than this one, and the latest
    /// server when it is newer than the one beside the launcher, or there is none there or it does
    /// not tell its version.
    #[must_use]
    pub fn offer(&self) -> Option<Taking> {
        let launcher = self
            .release(Program::Launcher)
            .and_then(|latest| newer(latest, &self.current));
        let server = self
            .release(Program::Server)
            .and_then(|latest| match &self.installed {
                Installed::Version(current) => newer(latest, current),
                Installed::Absent | Installed::Unknown(_) => Some(latest.clone()),
                Installed::Unasked => None,
            });
        (server.is_some() || launcher.is_some()).then_some(Taking { server, launcher })
    }

    /// Whether the update can be taken now, unless something else (an install, a fetch)
    /// `holds` the launcher.
    #[must_use]
    pub fn can_update(&self, holds: bool) -> bool {
        self.offer().is_some() && self.idle() && !holds
    }

    /// Whether the fetch of the update can be stopped now.
    #[must_use]
    pub fn can_stop(&self) -> bool {
        matches!(
            self.doing,
            Doing::Fetching { .. } | Doing::Reading { .. } | Doing::Waiting { .. }
        )
    }

    /// Begins to take the update, if it can be now: the versions taken, the server's archive
    /// fetched first.
    pub fn begin_update(&mut self, holds: bool) -> Option<Taking> {
        if !self.can_update(holds) {
            return None;
        }
        let taking = self.offer()?;
        let program = if taking.server.is_some() {
            Program::Server
        } else {
            Program::Launcher
        };
        self.doing = Doing::Fetching {
            program,
            done: 0,
            of: 0,
        };
        self.note = None;
        self.taking = Some(taking.clone());
        Some(taking)
    }

    /// What the fetch of the update tells changes.
    pub fn heard(&mut self, event: &Event) {
        self.doing = match event {
            Event::Progress(program, Progress::Fetched { done, of }) => Doing::Fetching {
                program: *program,
                done: *done,
                of: *of,
            },
            Event::Progress(program, Progress::Checking { done, of }) => Doing::Reading {
                program: *program,
                done: *done,
                of: *of,
            },
            Event::Waiting {
                program,
                after,
                tries,
                ..
            } => Doing::Waiting {
                program: *program,
                after: *after,
                tries: *tries,
            },
            Event::Unpacking(program) => Doing::Unpacking(*program),
            // what is said of the last check stays until ComfyUI and the server are stopped
            Event::Ready => self.doing.clone(),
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

    /// The record of the update begun, for its files to take their place at `places`: from the
    /// launcher of now, with what `running` ran before it.
    #[must_use]
    pub fn record(&self, running: Running, places: Places) -> Option<Record> {
        let taking = self.taking.as_ref()?;
        Some(Record {
            from: self.current.to_string(),
            launcher: taking.launcher.as_ref().map(ToString::to_string),
            server: taking.server.as_ref().map(|version| NewServer {
                version: version.to_string(),
                replaces: self.installed != Installed::Absent,
            }),
            running,
            places,
            done: 0,
        })
    }

    /// What the top says of the update, beside its buttons.
    #[must_use]
    pub fn said(&self) -> String {
        let taking = self.taking.as_ref();
        let version = |program: Program| {
            let version = taking.and_then(|taking| match program {
                Program::Server => taking.server.as_ref(),
                Program::Launcher => taking.launcher.as_ref(),
            });
            format!(
                "{} v{}",
                program.name(),
                version.map_or_else(String::new, ToString::to_string)
            )
        };
        let all = || {
            let names = taking.map_or_else(String::new, |taking| {
                listed(
                    taking.server.as_ref().map(ToString::to_string).as_deref(),
                    taking.launcher.as_ref().map(ToString::to_string).as_deref(),
                )
            });
            let adds = taking.is_some_and(|taking| taking.launcher.is_none())
                && self.installed == Installed::Absent;
            (names, verb(adds))
        };
        match &self.doing {
            Doing::Nothing => self.state(),
            Doing::Fetching { program, done, of } => format!(
                "{} を取得しています {}",
                version(*program),
                amounts_as(*done, *of, *of)
            ),
            Doing::Reading { program, done, of } => format!(
                "{} の取得済みの分を読んでいます {}",
                version(*program),
                amounts_as(*done, *of, *of)
            ),
            Doing::Waiting {
                program,
                after,
                tries,
            } => format!(
                "{} の取得を {} 秒後にやり直します（{tries} 回目）",
                version(*program),
                after.as_secs()
            ),
            Doing::Unpacking(program) => format!("{} を照合しています", version(*program)),
            Doing::Stopping => "入れ替えのため ComfyUI とサーバーを止めています".to_owned(),
            Doing::Swapping => {
                let (names, verb) = all();
                format!("{names}{verb}しています")
            }
            Doing::Failed(_) => {
                let (names, verb) = all();
                format!("{names}{verb}できませんでした")
            }
        }
    }

    /// The versions of the launcher and the server, with what is newer or missing, and how the
    /// lookups of the latest releases went.
    fn state(&self) -> String {
        let news = |latest: Option<Version>| {
            latest.map_or_else(String::new, |latest| {
                format!("（新しいバージョン v{latest}）")
            })
        };
        let launcher = self
            .release(Program::Launcher)
            .and_then(|latest| newer(latest, &self.current));
        let mut parts = vec![format!("ランチャー v{}{}", self.current, news(launcher))];
        match &self.installed {
            Installed::Unasked => {}
            Installed::Version(current) => {
                let server = self
                    .release(Program::Server)
                    .and_then(|latest| newer(latest, current));
                parts.push(format!("サーバー v{current}{}", news(server)));
            }
            Installed::Absent | Installed::Unknown(_) => {
                let state = if self.installed == Installed::Absent {
                    "未導入"
                } else {
                    "バージョン不明"
                };
                let latest = match &self.server {
                    Some(Known::Found(Latest::Release(latest))) => format!("（最新は v{latest}）"),
                    Some(Known::Found(Latest::Unpublished)) => {
                        "（公開されたバージョンはまだありません）".to_owned()
                    }
                    _ => String::new(),
                };
                parts.push(format!("サーバー {state}{latest}"));
            }
        }
        let unreadable: Vec<(Program, &String)> = self
            .knowns()
            .filter_map(|(program, known)| match known {
                Known::Unreadable(why) => Some((program, why)),
                _ => None,
            })
            .collect();
        if self.knowns().any(|(_, known)| *known == Known::Checking) {
            parts.push("最新のバージョンを確かめています".to_owned());
        } else if let [(program, why)] = unreadable.as_slice() {
            parts.push(format!(
                "{}の最新のバージョンを確かめられません（{why}）",
                program.name()
            ));
        } else if let [(_, why), ..] = unreadable.as_slice() {
            parts.push(format!("最新のバージョンを確かめられません（{why}）"));
        } else if self.knowns().next().is_some()
            && self
                .knowns()
                .all(|(_, known)| matches!(known, Known::Found(_)))
            && matches!(self.installed, Installed::Version(_))
            && self.offer().is_none()
        {
            parts.push("最新です".to_owned());
        }
        parts.join("・")
    }

    /// What more the top says under it, if anything: why the update failed, what came of the
    /// update before, or what holds the update while something else goes on. Why the latest
    /// releases could not be looked up is said beside the buttons alone.
    #[must_use]
    pub fn line(&self, holds: bool) -> Option<Line> {
        match &self.doing {
            Doing::Failed(why) => Some(Line {
                text: why.clone(),
                failed: true,
            }),
            Doing::Nothing if holds && self.offer().is_some() => Some(Line::quiet(
                "ComfyUI の導入・削除やモデルの取得が終わると更新できます".to_owned(),
            )),
            _ => self.note.clone(),
        }
    }
}

/// What the top says of the update before, once the launcher started again and mended its
/// record.
#[must_use]
pub fn mended(mended: &Mended) -> Line {
    let names = |record: &Record| {
        listed(
            record.server.as_ref().map(|server| server.version.as_str()),
            record.launcher.as_deref(),
        )
    };
    match mended {
        Mended::Finished(record) => {
            let adds = record.launcher.is_none()
                && record
                    .server
                    .as_ref()
                    .is_some_and(|server| !server.replaces);
            Line::quiet(format!("{}{}しました", names(record), verb(adds)))
        }
        Mended::Undone(record) => Line::quiet(format!(
            "{} への更新は途中で止まったため、元に戻しました",
            names(record)
        )),
        Mended::Dropped(record) => Line::quiet(format!(
            "このバージョンと合わない更新（ランチャー v{} から {}）の記録を片付けました",
            record.from,
            names(record)
        )),
        Mended::Failed(why) => Line {
            text: format!("前回の更新を直せませんでした: {why}"),
            failed: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn release(text: &str) -> Latest {
        Latest::Release(version(text))
    }

    /// A launcher of 0.2.0 on Windows, beside a server of 0.1.3.
    fn updater() -> Updater {
        let mut updater = Updater::new(version("0.2.0"), Os::Windows);
        updater.found(Installed::Version(version("0.1.3")));
        updater
    }

    /// The latest releases looked up: the launcher's and the server's.
    fn looked_up(
        updater: &mut Updater,
        launcher: Result<Latest, String>,
        server: Result<Latest, String>,
    ) {
        assert_eq!(
            updater.begin_check(),
            Some(vec![Program::Launcher, Program::Server])
        );
        updater.checked(Program::Launcher, launcher);
        updater.checked(Program::Server, server);
    }

    fn line(text: &str, failed: bool) -> Line {
        Line {
            text: text.to_owned(),
            failed,
        }
    }

    fn taking(server: Option<&str>, launcher: Option<&str>) -> Taking {
        Taking {
            server: server.map(version),
            launcher: launcher.map(version),
        }
    }

    #[test]
    fn the_latest_releases_are_looked_up_first_and_then_on_asking() {
        let mut updater = Updater::new(version("0.2.0"), Os::Windows);
        assert_eq!(updater.said(), "ランチャー v0.2.0");
        assert_eq!(
            updater.begin_check(),
            Some(vec![Program::Launcher, Program::Server])
        );
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・最新のバージョンを確かめています"
        );
        updater.found(Installed::Version(version("0.1.3")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー v0.1.3・最新のバージョンを確かめています"
        );
        assert!(
            !updater.can_check() && updater.begin_check().is_none(),
            "once at a time"
        );
        updater.checked(Program::Launcher, Ok(release("0.2.0")));
        assert!(!updater.can_check(), "until both are looked up");
        updater.checked(Program::Server, Ok(release("0.1.3")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー v0.1.3・最新です"
        );
        assert_eq!(updater.offer(), None);
        assert!(!updater.can_update(false));
        looked_up(&mut updater, Ok(release("0.1.9")), Ok(release("0.1.2")));
        assert_eq!(updater.offer(), None, "an older one is no update");
    }

    #[test]
    fn what_is_newer_is_told_of_each_and_taken_together() {
        let mut updater = updater();
        looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.1.3")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0（新しいバージョン v0.3.0）・サーバー v0.1.3"
        );
        assert_eq!(updater.offer(), Some(taking(None, Some("0.3.0"))));

        looked_up(&mut updater, Ok(release("0.2.0")), Ok(release("0.2.0")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー v0.1.3（新しいバージョン v0.2.0）"
        );
        assert_eq!(updater.offer(), Some(taking(Some("0.2.0"), None)));

        looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.2.0")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0（新しいバージョン v0.3.0）・サーバー v0.1.3（新しいバージョン v0.2.0）"
        );
        assert_eq!(updater.offer(), Some(taking(Some("0.2.0"), Some("0.3.0"))));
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
        assert_eq!(
            updater.begin_update(false),
            Some(taking(Some("0.2.0"), Some("0.3.0")))
        );
        assert!(!updater.can_check() && !updater.can_update(false));
    }

    #[test]
    fn a_server_not_installed_is_installed_from_the_latest_release() {
        let mut updater = Updater::new(version("0.2.0"), Os::Windows);
        updater.found(Installed::Absent);
        looked_up(&mut updater, Ok(release("0.2.0")), Ok(release("0.1.3")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー 未導入（最新は v0.1.3）"
        );
        assert_eq!(updater.offer(), Some(taking(Some("0.1.3"), None)));
        updater.begin_update(false);
        updater.stopping();
        updater.swapping();
        assert_eq!(updater.said(), "サーバー v0.1.3 を導入しています");
        updater.failed("両方があります".to_owned());
        assert_eq!(updater.said(), "サーバー v0.1.3 を導入できませんでした");

        // one that does not tell its version is taken over by the latest release
        let mut unknown = Updater::new(version("0.2.0"), Os::Windows);
        unknown.found(Installed::Unknown("something else".to_owned()));
        looked_up(&mut unknown, Ok(release("0.2.0")), Ok(release("0.1.3")));
        assert_eq!(
            unknown.said(),
            "ランチャー v0.2.0・サーバー バージョン不明（最新は v0.1.3）"
        );
        assert_eq!(unknown.offer(), Some(taking(Some("0.1.3"), None)));
        unknown.begin_update(false);
        unknown.stopping();
        unknown.swapping();
        assert_eq!(unknown.said(), "サーバー v0.1.3 に更新しています");
    }

    #[test]
    fn a_repository_with_no_release_yet_is_no_failure() {
        let mut updater = Updater::new(version("0.2.0"), Os::Windows);
        updater.found(Installed::Absent);
        looked_up(
            &mut updater,
            Ok(Latest::Unpublished),
            Ok(Latest::Unpublished),
        );
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー 未導入（公開されたバージョンはまだありません）"
        );
        assert_eq!(updater.offer(), None);
        assert_eq!(updater.line(true), None, "nothing is held");
        updater.found(Installed::Version(version("0.1.3")));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー v0.1.3・最新です"
        );
    }

    #[test]
    fn the_launcher_is_not_looked_up_where_its_releases_have_no_archive() {
        let mut updater = Updater::new(version("0.2.0"), Os::Linux);
        assert_eq!(updater.launcher, None);
        assert_eq!(updater.begin_check(), Some(vec![Program::Server]));
        updater.found(Installed::Version(version("0.1.3")));
        updater.checked(Program::Launcher, Ok(release("0.3.0")));
        updater.checked(Program::Server, Ok(release("0.2.0")));
        assert_eq!(updater.offer(), Some(taking(Some("0.2.0"), None)));
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー v0.1.3（新しいバージョン v0.2.0）"
        );

        let mut other = Updater::new(version("0.2.0"), Os::Other);
        assert_eq!((&other.launcher, &other.server), (&None, &None));
        assert_eq!(other.begin_check(), Some(Vec::new()));
        other.found(Installed::Version(version("0.1.3")));
        assert_eq!(other.said(), "ランチャー v0.2.0・サーバー v0.1.3");
    }

    #[test]
    fn a_release_that_cannot_be_looked_up_is_told_quietly() {
        let mut updater = updater();
        let offline = || Err("GitHub につながりません".to_owned());
        looked_up(&mut updater, offline(), offline());
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0・サーバー v0.1.3・最新のバージョンを確かめられません（GitHub につながりません）"
        );
        assert_eq!(updater.line(false), None, "said once");
        assert!(updater.can_check() && !updater.can_update(false));

        looked_up(&mut updater, Ok(release("0.3.0")), offline());
        assert_eq!(
            updater.said(),
            "ランチャー v0.2.0（新しいバージョン v0.3.0）・サーバー v0.1.3・サーバーの最新のバージョンを確かめられません（GitHub につながりません）"
        );
        assert_eq!(updater.offer(), Some(taking(None, Some("0.3.0"))));
    }

    #[test]
    fn an_update_tells_how_far_each_fetch_has_come_and_can_be_stopped_meanwhile() {
        let mut updater = updater();
        looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.2.0")));
        updater.begin_update(false);
        assert_eq!(
            updater.said(),
            "サーバー v0.2.0 を取得しています 0.0 / 0.0 MB"
        );
        assert!(updater.can_stop());
        let hear = |updater: &mut Updater, event: Event, said: &str| {
            updater.heard(&event);
            assert_eq!(updater.said(), said, "{event:?}");
        };
        hear(
            &mut updater,
            Event::Progress(
                Program::Server,
                Progress::Checking {
                    done: 5_000_000,
                    of: 10_000_000,
                },
            ),
            "サーバー v0.2.0 の取得済みの分を読んでいます 5.0 / 10.0 MB",
        );
        hear(
            &mut updater,
            Event::Waiting {
                program: Program::Server,
                after: Duration::from_secs(4),
                tries: 2,
                why: "途中で切れました".to_owned(),
            },
            "サーバー v0.2.0 の取得を 4 秒後にやり直します（2 回目）",
        );
        hear(
            &mut updater,
            Event::Unpacking(Program::Server),
            "サーバー v0.2.0 を照合しています",
        );
        assert!(!updater.can_stop(), "not while it is checked");
        hear(
            &mut updater,
            Event::Progress(
                Program::Launcher,
                Progress::Fetched {
                    done: 12_300_000,
                    of: 40_000_000,
                },
            ),
            "ランチャー v0.3.0 を取得しています 12.3 / 40.0 MB",
        );
        assert!(updater.can_stop());
        hear(
            &mut updater,
            Event::Unpacking(Program::Launcher),
            "ランチャー v0.3.0 を照合しています",
        );
        hear(
            &mut updater,
            Event::Ready,
            "ランチャー v0.3.0 を照合しています",
        );
        updater.stopping();
        assert_eq!(
            updater.said(),
            "入れ替えのため ComfyUI とサーバーを止めています"
        );
        updater.swapping();
        assert_eq!(
            updater.said(),
            "サーバー v0.2.0 とランチャー v0.3.0 に更新しています"
        );
        assert!(!updater.can_check() && !updater.can_update(false) && !updater.can_stop());
    }

    #[test]
    fn a_fetch_stopped_can_be_taken_again() {
        let mut updater = updater();
        looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.1.3")));
        assert_eq!(
            updater.begin_update(false),
            Some(taking(None, Some("0.3.0")))
        );
        assert_eq!(
            updater.said(),
            "ランチャー v0.3.0 を取得しています 0.0 / 0.0 MB",
            "the launcher alone"
        );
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
            looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.1.3")));
            updater.begin_update(false);
            fail(&mut updater);
            assert_eq!(updater.said(), "ランチャー v0.3.0 に更新できませんでした");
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
    fn the_record_of_an_update_names_what_it_takes_and_whether_a_server_is_put_aside() {
        let places = Places {
            server: PathBuf::from("/d/image-desk"),
            launcher: PathBuf::from("/d/image-desk-launcher"),
            staged: PathBuf::from("/d/image-desk-update"),
        };
        let running = Running {
            comfyui: true,
            server: false,
        };
        let mut updater = updater();
        assert_eq!(updater.record(running, places.clone()), None, "none begun");
        looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.2.0")));
        updater.begin_update(false);
        assert_eq!(
            updater.record(running, places.clone()),
            Some(Record {
                from: "0.2.0".to_owned(),
                launcher: Some("0.3.0".to_owned()),
                server: Some(NewServer {
                    version: "0.2.0".to_owned(),
                    replaces: true,
                }),
                running,
                places: places.clone(),
                done: 0,
            })
        );

        let mut first = Updater::new(version("0.2.0"), Os::Windows);
        first.found(Installed::Absent);
        looked_up(&mut first, Ok(release("0.2.0")), Ok(release("0.1.3")));
        first.begin_update(false);
        let record = first.record(Running::default(), places).unwrap();
        assert_eq!(record.launcher, None);
        assert_eq!(
            record.server,
            Some(NewServer {
                version: "0.1.3".to_owned(),
                replaces: false,
            }),
            "none is there to put aside"
        );
    }

    #[test]
    fn what_came_of_the_update_before_is_told_until_another_is_begun() {
        let places = Places {
            server: PathBuf::from("/d/image-desk"),
            launcher: PathBuf::from("/d/image-desk-launcher"),
            staged: PathBuf::from("/d/image-desk-update"),
        };
        let record = |launcher: Option<&str>, server: Option<(&str, bool)>| Record {
            from: "0.1.0".to_owned(),
            launcher: launcher.map(str::to_owned),
            server: server.map(|(version, replaces)| NewServer {
                version: version.to_owned(),
                replaces,
            }),
            running: Running::default(),
            places: places.clone(),
            done: 4,
        };
        let both = record(Some("0.2.0"), Some(("0.1.3", true)));
        assert_eq!(
            mended(&Mended::Finished(both.clone())),
            line("サーバー v0.1.3 とランチャー v0.2.0 に更新しました", false)
        );
        assert_eq!(
            mended(&Mended::Finished(record(None, Some(("0.1.3", true))))),
            line("サーバー v0.1.3 に更新しました", false)
        );
        assert_eq!(
            mended(&Mended::Finished(record(None, Some(("0.1.3", false))))),
            line("サーバー v0.1.3 を導入しました", false)
        );
        assert_eq!(
            mended(&Mended::Finished(record(
                Some("0.2.0"),
                Some(("0.1.3", false))
            ))),
            line("サーバー v0.1.3 とランチャー v0.2.0 に更新しました", false)
        );
        assert_eq!(
            mended(&Mended::Undone(record(Some("0.2.0"), None))),
            line(
                "ランチャー v0.2.0 への更新は途中で止まったため、元に戻しました",
                false
            )
        );
        assert_eq!(
            mended(&Mended::Dropped(both)),
            line(
                "このバージョンと合わない更新（ランチャー v0.1.0 から サーバー v0.1.3 とランチャー v0.2.0）の記録を片付けました",
                false
            )
        );
        assert_eq!(
            mended(&Mended::Failed("record.yaml: から".to_owned())),
            line("前回の更新を直せませんでした: record.yaml: から", true)
        );

        let mut updater = updater();
        updater.note = Some(line("ランチャー v0.2.0 に更新しました", false));
        looked_up(&mut updater, Ok(release("0.2.0")), Ok(release("0.1.3")));
        assert_eq!(
            updater.line(false),
            Some(line("ランチャー v0.2.0 に更新しました", false))
        );
        looked_up(&mut updater, Ok(release("0.3.0")), Ok(release("0.1.3")));
        updater.begin_update(false);
        assert_eq!(updater.note, None);
    }
}
