//! The new files of an update taking the place of the running ones, so that whenever it is cut
//! off (a failure, the launcher ended, the power gone) the launcher and the server start again
//! in one version, the old or the new.
//!
//! The new files are unpacked beside the running ones first (`staged`), into the folder of the
//! executables, so that each step is a rename on one drive. The steps then go in order: the
//! server is put aside (`image-desk.exe.old`) and the new one put in its place, then the
//! launcher, which runs and so cannot be written over on Windows but can be renamed, likewise.
//! A record of the update says after each step how many are done. At the next start the record
//! is mended: a launcher of the new version finishes the steps left, one of the old version
//! takes back those done, and either clears away what is left over. Each step is a rename that
//! is skipped when it was done already, so a step done whose record was not written yet is
//! neither done twice nor lost.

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

/// The record of an update: from which version to which, what ran before it, where it moves
/// files, and how many of its steps are done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub from: String,
    pub to: String,
    pub running: Running,
    pub places: Places,
    pub done: usize,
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

/// The steps of an update, in order: the server put aside and its new file put in its place,
/// then the launcher likewise.
#[must_use]
pub fn moves(places: &Places) -> [Move; 4] {
    let staged = |path: &Path| places.staged.join(path.file_name().unwrap_or_default());
    [
        Move {
            from: places.server.clone(),
            to: aside(&places.server),
        },
        Move {
            from: staged(&places.server),
            to: places.server.clone(),
        },
        Move {
            from: places.launcher.clone(),
            to: aside(&places.launcher),
        },
        Move {
            from: staged(&places.launcher),
            to: places.launcher.clone(),
        },
    ]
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

/// What is done with `record` found at a start of the launcher of version `me`. The step after
/// those recorded may have been done before its record was written, and is taken back too.
#[must_use]
pub fn mend(record: &Record, me: &str) -> Mend {
    let steps = moves(&record.places);
    let done = record.done.min(steps.len());
    if me == record.to {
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
    let steps = moves(&record.places);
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

    /// An update in `dir`: the old server and launcher running there, the new ones unpacked.
    fn update(dir: &Path) -> (PathBuf, Record) {
        let places = Places {
            server: dir.join("image-desk"),
            launcher: dir.join("image-desk-launcher"),
            staged: dir.join("image-desk-update"),
        };
        std::fs::create_dir_all(&places.staged).unwrap();
        std::fs::write(&places.server, "server 0.2.0").unwrap();
        std::fs::write(&places.launcher, "launcher 0.2.0").unwrap();
        std::fs::write(places.staged.join("image-desk"), "server 0.3.0").unwrap();
        std::fs::write(places.staged.join("image-desk-launcher"), "launcher 0.3.0").unwrap();
        let record = Record {
            from: OLD.to_owned(),
            to: NEW.to_owned(),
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

    /// The server and the launcher as they are, and whether anything of the update is left.
    fn state(record: &Record) -> (Option<String>, Option<String>, bool) {
        let places = &record.places;
        let left = aside(&places.server).exists()
            || aside(&places.launcher).exists()
            || places.staged.exists();
        (content(&places.server), content(&places.launcher), left)
    }

    fn old() -> (Option<String>, Option<String>, bool) {
        (
            Some("server 0.2.0".to_owned()),
            Some("launcher 0.2.0".to_owned()),
            false,
        )
    }

    fn new() -> (Option<String>, Option<String>, bool) {
        (
            Some("server 0.3.0".to_owned()),
            Some("launcher 0.3.0".to_owned()),
            false,
        )
    }

    #[test]
    fn the_steps_put_the_server_aside_and_in_place_and_then_the_launcher() {
        let places = Places {
            server: PathBuf::from("/opt/desk/image-desk.exe"),
            launcher: PathBuf::from("/opt/desk/image-desk-launcher.exe"),
            staged: PathBuf::from("/opt/desk/image-desk-update"),
        };
        let step = |from: &str, to: &str| Move {
            from: PathBuf::from(from),
            to: PathBuf::from(to),
        };
        assert_eq!(
            moves(&places),
            [
                step("/opt/desk/image-desk.exe", "/opt/desk/image-desk.exe.old"),
                step(
                    "/opt/desk/image-desk-update/image-desk.exe",
                    "/opt/desk/image-desk.exe"
                ),
                step(
                    "/opt/desk/image-desk-launcher.exe",
                    "/opt/desk/image-desk-launcher.exe.old"
                ),
                step(
                    "/opt/desk/image-desk-update/image-desk-launcher.exe",
                    "/opt/desk/image-desk-launcher.exe"
                ),
            ]
        );
    }

    #[test]
    fn a_record_is_finished_by_the_new_version_and_taken_back_by_the_old() {
        let dir = Path::new("/d");
        let scratch = tempfile::tempdir().unwrap();
        let (_, mut record) = update(scratch.path());
        record.places = Places {
            server: dir.join("s"),
            launcher: dir.join("l"),
            staged: dir.join("t"),
        };
        let all = moves(&record.places);
        for done in 0..=4 {
            record.done = done;
            assert_eq!(
                mend(&record, NEW),
                Mend::Finish(all[done..].to_vec()),
                "{done}"
            );
            let back: Vec<Move> = all[..(done + 1).min(4)]
                .iter()
                .rev()
                .map(Move::back)
                .collect();
            assert_eq!(mend(&record, OLD), Mend::Undo(back), "{done}");
            assert_eq!(mend(&record, "0.1.0"), Mend::Drop);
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
        let dir = tempfile::tempdir().unwrap();
        let (path, mut record) = update(dir.path());
        swap(&path, &mut record, &mut |_| {}).unwrap();
        assert_eq!(record.done, 4);
        assert_eq!(read(&path), Some(Ok(record.clone())));
        let places = &record.places;
        assert_eq!(content(&places.server).as_deref(), Some("server 0.3.0"));
        assert_eq!(content(&places.launcher).as_deref(), Some("launcher 0.3.0"));
        assert_eq!(
            content(&aside(&places.server)).as_deref(),
            Some("server 0.2.0")
        );
        assert_eq!(
            content(&aside(&places.launcher)).as_deref(),
            Some("launcher 0.2.0")
        );

        // the new launcher starts: the record is finished and let go, and what is left cleared
        let mended = mend_at(&path, NEW).unwrap();
        assert_eq!(mended, Mended::Finished(record.clone()));
        assert!(!path.exists(), "the record is let go");
        clear(places).unwrap();
        assert_eq!(state(&record), new());
        assert_eq!(mend_at(&path, NEW), None, "nothing more");
    }

    #[test]
    fn what_an_update_before_left_aside_does_not_stand_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut record) = update(dir.path());
        std::fs::write(aside(&record.places.launcher), "launcher 0.1.0").unwrap();
        swap(&path, &mut record, &mut |_| {}).unwrap();
        assert_eq!(
            content(&aside(&record.places.launcher)).as_deref(),
            Some("launcher 0.2.0")
        );
    }

    #[test]
    fn an_update_whose_step_fails_takes_back_those_done_and_lets_its_record_go() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut record) = update(dir.path());
        // the new launcher is lost before its step
        std::fs::remove_file(record.places.staged.join("image-desk-launcher")).unwrap();
        let why = swap(&path, &mut record, &mut |_| {}).unwrap_err();
        assert!(why.contains("image-desk-launcher"), "{why}");
        assert!(!path.exists(), "the record is let go");
        clear(&record.places).unwrap();
        assert_eq!(state(&record), old());
    }

    /// The update of `dir` cut off after `taken` of its steps, its record saying `recorded`.
    fn cut_off(dir: &Path, taken: usize, recorded: usize) -> (PathBuf, Record) {
        let (path, mut record) = update(dir);
        for step in &moves(&record.places)[..taken] {
            shift(step).unwrap();
        }
        record.done = recorded;
        write(&path, &record).unwrap();
        (path, record)
    }

    #[test]
    fn an_update_cut_off_after_any_step_is_taken_back_by_the_old_launcher() {
        for taken in 0..=4_usize {
            // the record written after the step, or not yet
            for recorded in [taken, taken.saturating_sub(1)] {
                let dir = tempfile::tempdir().unwrap();
                let (path, record) = cut_off(dir.path(), taken, recorded);
                let mended = mend_at(&path, OLD).unwrap();
                assert_eq!(
                    mended,
                    Mended::Undone(record.clone()),
                    "{taken} steps, {recorded} recorded"
                );
                clear(&record.places).unwrap();
                assert_eq!(state(&record), old(), "{taken} steps, {recorded} recorded");
                assert!(!path.exists());
            }
        }
    }

    #[test]
    fn an_update_cut_off_after_its_launcher_took_its_place_is_finished_by_the_new_one() {
        for recorded in [4, 3] {
            let dir = tempfile::tempdir().unwrap();
            let (path, record) = cut_off(dir.path(), 4, recorded);
            assert_eq!(
                mend_at(&path, NEW),
                Some(Mended::Finished(record.clone())),
                "{recorded} recorded"
            );
            clear(&record.places).unwrap();
            assert_eq!(state(&record), new(), "{recorded} recorded");
        }
    }

    #[test]
    fn a_record_of_neither_version_is_let_go_and_the_files_left() {
        let dir = tempfile::tempdir().unwrap();
        let (path, record) = cut_off(dir.path(), 2, 2);
        assert_eq!(
            mend_at(&path, "0.1.0"),
            Some(Mended::Dropped(record.clone()))
        );
        assert!(!path.exists());
        assert_eq!(
            content(&record.places.server).as_deref(),
            Some("server 0.3.0"),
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
