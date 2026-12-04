//! The new files of an update taking the place of the running ones, so that whenever it is cut
//! off (a failure, the launcher ended, the power gone) the launcher and the server start again
//! as they were or as the update leaves them, never one of each.
//!
//! An update takes the server, the launcher or both. Their new files are unpacked beside the
//! running ones first (`staged`), into the folder of the executables, so that each step is a
//! rename on one drive. The steps then go in order: the server is put aside
//! (`image-desk.exe.old`), when one is there, and the new one put in its place, then the launcher,
//! which runs and so cannot be written over on Windows but can be renamed, likewise. A record of
//! the update says what it takes and, after each step, how many are done. At the next start the
//! record is mended: a launcher of the version the update leaves finishes the steps left, one of
//! the version before takes back those done, and either clears away what is left over. Each step
//! is a rename that is skipped when it was done already, so a step done whose record was not
//! written yet is neither done twice nor lost.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The folder an update is unpacked into, beside the executables it takes the place of.
pub const STAGED: &str = "image-desk-update";

/// Where an update moves files: the server and the launcher as they run, and the folder the new
/// ones were unpacked into, under the same names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    pub server: PathBuf,
    pub launcher: PathBuf,
    pub staged: PathBuf,
}

/// What ran before the update, to be started again after it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub comfyui: bool,
    pub server: bool,
}

/// What an update puts in place of the server: its version, and whether a server is there to be
/// put aside first (none is before the server is first installed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewServer {
    pub version: String,
    pub replaces: bool,
}

/// The record of an update: the launcher's version as it began, what it takes, what ran before
/// it, where it moves files, and how many of its steps are done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub from: String,
    /// The version of the launcher it puts in place, when it takes the launcher.
    pub launcher: Option<String>,
    /// What it puts in place of the server, when it takes the server.
    pub server: Option<NewServer>,
    pub running: Running,
    pub places: Places,
    pub done: usize,
}

impl Record {
    /// The launcher's version once the update is done.
    #[must_use]
    pub fn to(&self) -> &str {
        self.launcher.as_deref().unwrap_or(&self.from)
    }
}

/// A step: a file renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
}

impl Move {
    fn back(&self) -> Self {
        Self {
            from: self.to.clone(),
            to: self.from.clone(),
        }
    }
}

/// Where a running file is put aside while its update takes its place: `<name>.old` beside it.
#[must_use]
pub fn aside(path: &Path) -> PathBuf {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".old");
    PathBuf::from(aside)
}

/// The steps of the update `record`, in order: the server put aside, when one is there, and its
/// new file put in its place, then the launcher likewise, of those it takes.
#[must_use]
pub fn moves(record: &Record) -> Vec<Move> {
    let places = &record.places;
    let staged = |path: &Path| places.staged.join(path.file_name().unwrap_or_default());
    let aside_and_in = |path: &Path, replaces: bool| {
        let aside = replaces.then(|| Move {
            from: path.to_path_buf(),
            to: aside(path),
        });
        aside.into_iter().chain([Move {
            from: staged(path),
            to: path.to_path_buf(),
        }])
    };
    let server = record
        .server
        .iter()
        .flat_map(|server| aside_and_in(&places.server, server.replaces));
    let launcher = record
        .launcher
        .iter()
        .flat_map(|_| aside_and_in(&places.launcher, true));
    server.chain(launcher).collect()
}

/// What is done with the record of an update found at a start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mend {
    /// The new version runs: the steps left are done.
    Finish(Vec<Move>),
    /// The old version runs: the steps done are taken back, the last first.
    Undo(Vec<Move>),
    /// Neither runs: the files are left as they are.
    Drop,
}

/// What is done with `record` found at a start of the launcher of version `me`: finished by the
/// launcher the update leaves (the same as before when it does not take the launcher), taken back
/// by the one before. The step after those recorded may have been done before its record was
/// written, and is taken back too.
#[must_use]
pub fn mend(record: &Record, me: &str) -> Mend {
    let steps = moves(record);
    let done = record.done.min(steps.len());
    if me == record.to() {
        Mend::Finish(steps[done..].to_vec())
    } else if me == record.from {
        let maybe = (done + 1).min(steps.len());
        Mend::Undo(steps[..maybe].iter().rev().map(Move::back).collect())
    } else {
        Mend::Drop
    }
}

/// Takes a step, or nothing when it was taken already: the file is at its new place and none
/// at its old.
///
/// # Errors
///
/// When the file is at neither place or at both, or cannot be renamed.
pub fn shift(step: &Move) -> Result<(), String> {
    let here = |path: &Path| path.symlink_metadata().is_ok();
    let (from, to) = (step.from.display(), step.to.display());
    match (here(&step.from), here(&step.to)) {
        (true, false) => {
            std::fs::rename(&step.from, &step.to).map_err(|error| format!("{from} → {to}: {error}"))
        }
        (false, true) => Ok(()),
        (true, true) => Err(format!("{from} と {to} の両方があります")),
        (false, false) => Err(format!("{from} がありません")),
    }
}

/// Writes `record` at `path`, whole or not at all.
///
/// # Errors
///
/// When it cannot be written.
pub fn write(path: &Path, record: &Record) -> Result<(), String> {
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|error| at(&error))?;
    }
    let text = serde_norway::to_string(record).map_err(|error| at(&error))?;
    let part = crate::fetch::part(path);
    let mut file = std::fs::File::create(&part).map_err(|error| at(&error))?;
    std::io::Write::write_all(&mut file, text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| at(&error))?;
    std::fs::rename(&part, path).map_err(|error| at(&error))
}

/// The record at `path`: none when there is none, why when it cannot be read.
#[must_use]
pub fn read(path: &Path) -> Option<Result<Record, String>> {
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    match std::fs::read_to_string(path) {
        Ok(text) => Some(serde_norway::from_str(&text).map_err(|error| at(&error))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => Some(Err(at(&error))),
    }
}

/// Takes the steps of `record` not done yet, writing at `path` after each how many are done and
/// telling `recorded` so. When one fails, those done are taken back and the record let go.
///
/// # Errors
///
/// Why a step failed, the files then being as they were.
pub fn swap(
    path: &Path,
    record: &mut Record,
    recorded: &mut dyn FnMut(usize),
) -> Result<(), String> {
    let steps = moves(record);
    if record.done == 0 {
        // what an update before left aside, if it could not be removed then
        for left in [aside(&record.places.server), aside(&record.places.launcher)] {
            remove(&left)?;
        }
    }
    write(path, record)?;
    for at in record.done..steps.len() {
        // a rename is whole or not at all: a step that failed was not taken, while one whose
        // record could not be written was
        let failed = if let Err(why) = shift(&steps[at]) {
            Some((why, at))
        } else {
            record.done = at + 1;
            let written = write(path, record).err().map(|why| (why, at + 1));
            if written.is_none() {
                recorded(record.done);
            }
            written
        };
        if let Some((why, taken)) = failed {
            let back = steps[..taken].iter().rev().map(Move::back);
            if back.clone().try_for_each(|step| shift(&step)).is_ok() {
                let _ = std::fs::remove_file(path);
            }
            return Err(why);
        }
    }
    Ok(())
}

/// What came of mending a record at a start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mended {
    /// The update was finished: the new version runs.
    Finished(Record),
    /// The update was taken back: the old version runs.
    Undone(Record),
    /// The record was of neither version, and let go.
    Dropped(Record),
    /// The record could not be read or the steps taken, for this reason: the files are left.
    Failed(String),
}

/// Mends the record of an update at `path` as the launcher of version `me` starts, and lets the
/// record go once it is mended: none when there is no record. What the update leaves (the files
/// put aside, the folder it unpacked into) is left to `clear`, the old launcher being possibly
/// still at its end.
#[must_use]
pub fn mend_at(path: &Path, me: &str) -> Option<Mended> {
    let record = match read(path)? {
        Ok(record) => record,
        Err(why) => return Some(Mended::Failed(why)),
    };
    let mended = match mend(&record, me) {
        Mend::Finish(steps) => steps
            .iter()
            .try_for_each(shift)
            .map(|()| Mended::Finished(record.clone())),
        Mend::Undo(steps) => steps
            .iter()
            .try_for_each(shift)
            .map(|()| Mended::Undone(record.clone())),
        Mend::Drop => Ok(Mended::Dropped(record.clone())),
    };
    Some(match mended {
        Ok(mended) => {
            let _ = std::fs::remove_file(path);
            mended
        }
        Err(why) => Mended::Failed(format!("{}: {why}", path.display())),
    })
}

/// Removes the files an update put aside and the folder it unpacked into, of the server and
/// the launcher at `places`, where they are left.
///
/// # Errors
///
/// What could not be removed, such as the old launcher while it still runs on Windows.
pub fn clear(places: &Places) -> Result<(), String> {
    remove(&aside(&places.server))?;
    remove(&aside(&places.launcher))?;
    match std::fs::remove_dir_all(&places.staged) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", places.staged.display()))
        }
        _ => Ok(()),
    }
}

/// Removes the file at `path`, if it is there.
fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "0.2.0";
    const NEW: &str = "0.3.0";

    /// What an update takes.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Takes {
        /// The server and the launcher.
        Both,
        /// The server where there was none, and the launcher.
        FirstServerAndLauncher,
        /// The server alone.
        Server,
        /// The server alone, where there was none.
        FirstServer,
        /// The launcher alone.
        Launcher,
    }

    const ALL: [Takes; 5] = [
        Takes::Both,
        Takes::FirstServerAndLauncher,
        Takes::Server,
        Takes::FirstServer,
        Takes::Launcher,
    ];

    impl Takes {
        const fn server(self) -> Option<bool> {
            match self {
                Self::Both | Self::Server => Some(true),
                Self::FirstServerAndLauncher | Self::FirstServer => Some(false),
                Self::Launcher => None,
            }
        }

        const fn launcher(self) -> bool {
            matches!(
                self,
                Self::Both | Self::FirstServerAndLauncher | Self::Launcher
            )
        }
    }

    /// The server and the launcher as they are, and whether anything of the update is left.
    type State = (Option<String>, Option<String>, bool);

    /// An update in `dir` that `takes`: the old server (unless there is none yet) and launcher
    /// running there, the new ones it takes unpacked.
    fn update(dir: &Path, takes: Takes) -> (PathBuf, Record) {
        let places = Places {
            server: dir.join("image-desk"),
            launcher: dir.join("image-desk-launcher"),
            staged: dir.join("image-desk-update"),
        };
        std::fs::create_dir_all(&places.staged).unwrap();
        if takes.server() != Some(false) {
            std::fs::write(&places.server, "server 0.1.3").unwrap();
        }
        std::fs::write(&places.launcher, "launcher 0.2.0").unwrap();
        if takes.server().is_some() {
            std::fs::write(places.staged.join("image-desk"), "server 0.1.4").unwrap();
        }
        if takes.launcher() {
            std::fs::write(places.staged.join("image-desk-launcher"), "launcher 0.3.0").unwrap();
        }
        let record = Record {
            from: OLD.to_owned(),
            launcher: takes.launcher().then(|| NEW.to_owned()),
            server: takes.server().map(|replaces| NewServer {
                version: "0.1.4".to_owned(),
                replaces,
            }),
            running: Running {
                comfyui: true,
                server: true,
            },
            places,
            done: 0,
        };
        (dir.join("data").join("update").join("record.yaml"), record)
    }

    fn content(path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn state(record: &Record) -> State {
        let places = &record.places;
        let left = aside(&places.server).exists()
            || aside(&places.launcher).exists()
            || places.staged.exists();
        (content(&places.server), content(&places.launcher), left)
    }

    /// The files as they were before the update that `takes`.
    fn old(takes: Takes) -> State {
        (
            (takes.server() != Some(false)).then(|| "server 0.1.3".to_owned()),
            Some("launcher 0.2.0".to_owned()),
            false,
        )
    }

    /// The files as the update that `takes` leaves them.
    fn new(takes: Takes) -> State {
        let server = if takes.server().is_some() {
            "server 0.1.4"
        } else {
            "server 0.1.3"
        };
        let launcher = if takes.launcher() {
            "launcher 0.3.0"
        } else {
            "launcher 0.2.0"
        };
        (Some(server.to_owned()), Some(launcher.to_owned()), false)
    }

    /// The version of the launcher once the update that `takes` is done.
    fn after(takes: Takes) -> &'static str {
        if takes.launcher() { NEW } else { OLD }
    }

    #[test]
    fn the_steps_put_the_server_aside_and_in_place_and_then_the_launcher_of_those_taken() {
        let dir = Path::new("/opt/desk");
        let record = |takes: Takes| Record {
            places: Places {
                server: dir.join("image-desk.exe"),
                launcher: dir.join("image-desk-launcher.exe"),
                staged: dir.join("image-desk-update"),
            },
            ..update(tempfile::tempdir().unwrap().path(), takes).1
        };
        let step = |from: &str, to: &str| Move {
            from: PathBuf::from(from),
            to: PathBuf::from(to),
        };
        let server_aside = step("/opt/desk/image-desk.exe", "/opt/desk/image-desk.exe.old");
        let server_in = step(
            "/opt/desk/image-desk-update/image-desk.exe",
            "/opt/desk/image-desk.exe",
        );
        let launcher_aside = step(
            "/opt/desk/image-desk-launcher.exe",
            "/opt/desk/image-desk-launcher.exe.old",
        );
        let launcher_in = step(
            "/opt/desk/image-desk-update/image-desk-launcher.exe",
            "/opt/desk/image-desk-launcher.exe",
        );
        assert_eq!(
            moves(&record(Takes::Both)),
            [
                server_aside.clone(),
                server_in.clone(),
                launcher_aside.clone(),
                launcher_in.clone()
            ]
        );
        assert_eq!(
            moves(&record(Takes::FirstServerAndLauncher)),
            [
                server_in.clone(),
                launcher_aside.clone(),
                launcher_in.clone()
            ]
        );
        assert_eq!(
            moves(&record(Takes::Server)),
            [server_aside, server_in.clone()]
        );
        assert_eq!(moves(&record(Takes::FirstServer)), [server_in]);
        assert_eq!(
            moves(&record(Takes::Launcher)),
            [launcher_aside, launcher_in]
        );
    }

    #[test]
    fn a_record_is_finished_by_the_launcher_it_leaves_and_taken_back_by_the_one_before() {
        for takes in ALL {
            let scratch = tempfile::tempdir().unwrap();
            let (_, mut record) = update(scratch.path(), takes);
            let all = moves(&record);
            for done in 0..=all.len() {
                record.done = done;
                assert_eq!(
                    mend(&record, after(takes)),
                    Mend::Finish(all[done..].to_vec()),
                    "{takes:?} {done}"
                );
                if takes.launcher() {
                    let back: Vec<Move> = all[..(done + 1).min(all.len())]
                        .iter()
                        .rev()
                        .map(Move::back)
                        .collect();
                    assert_eq!(mend(&record, OLD), Mend::Undo(back), "{takes:?} {done}");
                }
                assert_eq!(mend(&record, "0.1.0"), Mend::Drop);
            }
        }
    }

    #[test]
    fn a_step_is_taken_once_and_refused_when_its_file_is_lost_or_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let step = Move {
            from: dir.path().join("a"),
            to: dir.path().join("b"),
        };
        std::fs::write(&step.from, "a").unwrap();
        shift(&step).unwrap();
        assert_eq!(content(&step.to).as_deref(), Some("a"));
        shift(&step).unwrap();
        assert_eq!(content(&step.to).as_deref(), Some("a"), "done already");
        std::fs::write(&step.from, "again").unwrap();
        assert!(shift(&step).is_err(), "both are there");
        std::fs::remove_file(&step.from).unwrap();
        std::fs::remove_file(&step.to).unwrap();
        assert!(shift(&step).is_err(), "neither is there");
    }

    #[test]
    fn an_update_puts_the_new_files_in_place_and_the_old_aside_recording_each_step() {
        for takes in ALL {
            let dir = tempfile::tempdir().unwrap();
            let (path, mut record) = update(dir.path(), takes);
            let mut recorded = Vec::new();
            swap(&path, &mut record, &mut |done| recorded.push(done)).unwrap();
            let steps = moves(&record).len();
            assert_eq!(record.done, steps, "{takes:?}");
            assert_eq!(recorded, (1..=steps).collect::<Vec<_>>(), "{takes:?}");
            assert_eq!(read(&path), Some(Ok(record.clone())));
            let places = &record.places;
            assert_eq!(
                (content(&places.server), content(&places.launcher)),
                (new(takes).0, new(takes).1),
                "{takes:?}"
            );
            let put_aside = (
                content(&aside(&places.server)),
                content(&aside(&places.launcher)),
            );
            assert_eq!(
                put_aside,
                (
                    (takes.server() == Some(true)).then(|| "server 0.1.3".to_owned()),
                    takes.launcher().then(|| "launcher 0.2.0".to_owned())
                ),
                "{takes:?}"
            );

            // the launcher starts again: the record is finished and let go, and what is left
            // cleared
            let mended = mend_at(&path, after(takes)).unwrap();
            assert_eq!(mended, Mended::Finished(record.clone()), "{takes:?}");
            assert!(!path.exists(), "the record is let go");
            clear(places).unwrap();
            assert_eq!(state(&record), new(takes), "{takes:?}");
            assert_eq!(mend_at(&path, after(takes)), None, "nothing more");
        }
    }

    #[test]
    fn what_an_update_before_left_aside_does_not_stand_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut record) = update(dir.path(), Takes::Both);
        std::fs::write(aside(&record.places.launcher), "launcher 0.1.0").unwrap();
        swap(&path, &mut record, &mut |_| {}).unwrap();
        assert_eq!(
            content(&aside(&record.places.launcher)).as_deref(),
            Some("launcher 0.2.0")
        );
    }

    #[test]
    fn an_update_whose_step_fails_takes_back_those_done_and_lets_its_record_go() {
        for takes in ALL {
            let dir = tempfile::tempdir().unwrap();
            let (path, mut record) = update(dir.path(), takes);
            // the last new file is lost before its step
            let lost = if takes.launcher() {
                "image-desk-launcher"
            } else {
                "image-desk"
            };
            std::fs::remove_file(record.places.staged.join(lost)).unwrap();
            let why = swap(&path, &mut record, &mut |_| {}).unwrap_err();
            assert!(why.contains(lost), "{why}");
            assert!(!path.exists(), "the record is let go");
            clear(&record.places).unwrap();
            assert_eq!(state(&record), old(takes), "{takes:?}");
        }
    }

    #[test]
    fn a_server_put_in_where_one_appeared_meanwhile_is_refused_and_nothing_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut record) = update(dir.path(), Takes::FirstServer);
        std::fs::write(&record.places.server, "server by hand").unwrap();
        let why = swap(&path, &mut record, &mut |_| {}).unwrap_err();
        assert!(why.contains("両方"), "{why}");
        assert_eq!(
            content(&record.places.server).as_deref(),
            Some("server by hand")
        );
    }

    /// The update of `dir` that `takes`, cut off after `shifted` of its steps, its record saying
    /// `recorded`.
    fn cut_off(dir: &Path, takes: Takes, shifted: usize, recorded: usize) -> (PathBuf, Record) {
        let (path, mut record) = update(dir, takes);
        for step in &moves(&record)[..shifted] {
            shift(step).unwrap();
        }
        record.done = recorded;
        write(&path, &record).unwrap();
        (path, record)
    }

    #[test]
    fn an_update_cut_off_after_any_step_is_taken_back_by_the_launcher_before_it() {
        for takes in ALL.into_iter().filter(|takes| takes.launcher()) {
            let steps = moves(&update(tempfile::tempdir().unwrap().path(), takes).1).len();
            for taken in 0..=steps {
                // the record written after the step, or not yet
                for recorded in [taken, taken.saturating_sub(1)] {
                    let dir = tempfile::tempdir().unwrap();
                    let (path, record) = cut_off(dir.path(), takes, taken, recorded);
                    let at = format!("{takes:?}: {taken} steps, {recorded} recorded");
                    let mended = mend_at(&path, OLD).unwrap();
                    assert_eq!(mended, Mended::Undone(record.clone()), "{at}");
                    clear(&record.places).unwrap();
                    assert_eq!(state(&record), old(takes), "{at}");
                    assert!(!path.exists());
                }
            }
        }
    }

    #[test]
    fn an_update_cut_off_is_finished_by_the_launcher_it_leaves() {
        for takes in ALL {
            let steps = moves(&update(tempfile::tempdir().unwrap().path(), takes).1).len();
            // the launcher's own steps are the last: before they are done, the launcher that
            // runs is the one before, unless the update leaves it
            let from = if takes.launcher() { steps } else { 0 };
            for taken in from..=steps {
                for recorded in [taken, taken.saturating_sub(1)] {
                    let dir = tempfile::tempdir().unwrap();
                    let (path, record) = cut_off(dir.path(), takes, taken, recorded);
                    let at = format!("{takes:?}: {taken} steps, {recorded} recorded");
                    assert_eq!(
                        mend_at(&path, after(takes)),
                        Some(Mended::Finished(record.clone())),
                        "{at}"
                    );
                    clear(&record.places).unwrap();
                    assert_eq!(state(&record), new(takes), "{at}");
                }
            }
        }
    }

    #[test]
    fn a_record_of_neither_version_is_let_go_and_the_files_left() {
        let dir = tempfile::tempdir().unwrap();
        let (path, record) = cut_off(dir.path(), Takes::Both, 2, 2);
        assert_eq!(
            mend_at(&path, "0.1.0"),
            Some(Mended::Dropped(record.clone()))
        );
        assert!(!path.exists());
        assert_eq!(
            content(&record.places.server).as_deref(),
            Some("server 0.1.4"),
            "left as it is"
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_is_told_and_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record.yaml");
        std::fs::write(&path, "from: [").unwrap();
        let Some(Mended::Failed(why)) = mend_at(&path, NEW) else {
            panic!("told");
        };
        assert!(why.contains("record.yaml"), "{why}");
        assert!(path.exists(), "left to be looked at");
    }
}
