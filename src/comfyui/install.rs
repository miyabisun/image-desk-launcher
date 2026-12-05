//! Carrying out the stages of an install (`plan`) not done yet, and those built on them: an
//! archive is fetched, checked and unpacked, and uv is run. Each stage done leaves its mark in
//! the install folder, so an install that stopped, failed or was cut off goes on from where it
//! was, with what was fetched and what uv kept so far, and one made with other pins redoes what
//! they changed alone. Once all are done, what was fetched is let go. What uv writes out goes to
//! `logs/install.log` and to the window. An uninstall removes the program and leaves what is
//! the user's.

use std::{
    fs::File,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use super::{
    phase::Event,
    pins::Archive,
    plan::{Layout, Plan, Run, Work},
    unpack::unpack,
};
use crate::{
    child::{
        lines,
        process::{Process, describe},
    },
    fetch::{Fetcher, Progress, TRIES, checks},
    machine::{Halt, Outcome},
};

/// The marks of the stages done in the install folder of `layout`, by their ids.
pub fn marks(layout: &Layout) -> impl Fn(&str) -> Option<String> + use<> {
    let folder = layout.marks();
    move |id| std::fs::read_to_string(folder.join(id)).ok()
}

/// Installs by `plan` into `layout` the stages not done and those built on them, telling `tell`
/// what goes on. Setting `stop` stops it between two reads of an archive, in a wait (`pause`)
/// before an archive cut off is asked again, or by ending uv.
pub fn install(
    plan: &Plan,
    layout: &Layout,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
    pause: &mut dyn FnMut(Duration) -> bool,
) -> Outcome {
    let pending = plan.pending(marks(layout));
    if pending.is_empty() {
        return Outcome::Done;
    }
    let mut log = match open_log(&layout.logs().join("install.log")) {
        Ok(log) => log,
        Err(why) => return Outcome::Failed(why),
    };
    let mut note = |line: &str| {
        let _ = writeln!(log, "{line}");
    };
    // An install cut off from here on does them all again: what builds on a stage done again is
    // done again too, though its own mark would still match.
    for index in &pending {
        if let Err(why) = gone(&layout.marks().join(plan.stages[*index].id)) {
            return Outcome::Failed(why);
        }
    }
    // Re-running `comfyui` clears `custom_nodes/`; re-running `venv` clears `venv/`.
    // Drop optional node marks that lived there so wiped nodes are not treated as installed.
    let clears_comfyui = pending.iter().any(|&i| plan.stages[i].id == "comfyui");
    let clears_venv = pending.iter().any(|&i| plan.stages[i].id == "venv");
    if clears_comfyui || clears_venv {
        for opt in &super::pins::OPTIONAL_NODES {
            if clears_comfyui && let Err(why) = gone(&layout.marks().join(opt.node.name)) {
                return Outcome::Failed(why);
            }
            if clears_venv
                && opt.packages_lock.is_some()
                && let Err(why) = gone(&layout.marks().join(opt.packages_stage_id))
            {
                return Outcome::Failed(why);
            }
        }
    }
    let total = plan.stages.len();
    let fetcher = match Fetcher::new() {
        Ok(fetcher) => fetcher,
        Err(why) => return Outcome::Failed(why),
    };
    for index in pending {
        let stage = &plan.stages[index];
        tell(Event::Stage {
            index,
            total,
            label: stage.label.clone(),
        });
        note(&format!("== {}/{total} {}", index + 1, stage.label));
        let cleared = stage.clears.as_deref().map_or(Ok(()), gone);
        let done = cleared
            .map_err(Halt::Failed)
            .and_then(|()| match &stage.work {
                Work::Unpack {
                    archive,
                    pick,
                    into,
                } => {
                    let file = layout.downloads().join(archive.file_name());
                    std::fs::create_dir_all(layout.downloads())
                        .map_err(|error| {
                            Halt::Failed(format!("{}: {error}", layout.downloads().display()))
                        })
                        .and_then(|()| {
                            fetched(&fetcher, archive, &file, stop, tell, pause, &mut note)
                        })
                        .and_then(|()| {
                            unpack(&file, archive.kind, *pick, into).map_err(Halt::Failed)
                        })
                }
                Work::Write { files } => written(files).map_err(Halt::Failed),
                Work::Uv { args, files } => written(files).map_err(Halt::Failed).and_then(|()| {
                    run(&layout.run_uv(args), stop, &mut |line| {
                        note(&line);
                        tell(Event::Log(line));
                    })
                }),
            });
        match done {
            Ok(()) => {
                let kept = std::fs::create_dir_all(layout.marks())
                    .and_then(|()| std::fs::write(layout.marks().join(stage.id), plan.mark(index)));
                if let Err(error) = kept {
                    return Outcome::Failed(format!("{}: {error}", layout.marks().display()));
                }
            }
            Err(Halt::Stopped) => {
                note("== stopped");
                return Outcome::Stopped;
            }
            Err(Halt::Failed(why)) => {
                note(&format!("== failed: {why}"));
                return Outcome::Failed(format!("{}: {why}", stage.label));
            }
        }
    }
    // what was fetched is in its place now, and what uv kept to install is not needed: the
    // environment has its own copy or link of every file
    let _ = std::fs::remove_dir_all(layout.downloads());
    let _ = std::fs::remove_dir_all(layout.cache());
    note("== done");
    Outcome::Done
}

/// Fetches `archive` to `file`, unless it was fetched whole before, asking it again by itself
/// while it is cut off: each wait is told as a line, and `note` has every failure in full.
fn fetched(
    fetcher: &Fetcher,
    archive: &Archive,
    file: &Path,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
    pause: &mut dyn FnMut(Duration) -> bool,
    note: &mut dyn FnMut(&str),
) -> Result<(), Halt> {
    let pin = archive.pin();
    if checks(file, &pin, stop, &mut |_, _| {})? {
        return Ok(());
    }
    // told both as the archive comes and as it waits
    let tell = std::cell::RefCell::new(tell);
    fetcher
        .fetch_again(
            &pin,
            file,
            stop,
            &mut |progress| {
                if let Progress::Fetched { done, of } = progress {
                    (tell.borrow_mut())(Event::Fetched { done, total: of });
                }
            },
            &mut |after, attempt, why| {
                note(&format!(
                    "{}（{} 秒後にもう一度、{attempt}/{TRIES}）",
                    why.full,
                    after.as_secs()
                ));
                (tell.borrow_mut())(Event::Log(format!(
                    "回線が切れました。{} 秒後に続きから取得します（{attempt}/{TRIES}）",
                    after.as_secs()
                )));
                pause(after)
            },
        )
        .map_err(Halt::from)
}

/// Removes the program from the install folder of `layout`, the marks of its stages first, and
/// leaves what is the user's (`Layout::kept`).
///
/// # Errors
///
/// Tells what could not be removed, and why.
pub fn uninstall(layout: &Layout) -> Result<(), String> {
    let failed: Vec<_> = layout
        .program()
        .iter()
        .filter_map(|(_, path)| gone(path).err())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("、"))
    }
}

/// The log last written in the install folder of `layout`: of the install or of ComfyUI.
#[must_use]
pub fn last_log(layout: &Layout) -> Option<PathBuf> {
    ["install.log", "comfyui.log"]
        .into_iter()
        .map(|name| layout.logs().join(name))
        .filter_map(|path| {
            let modified = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()?;
            Some((modified, path))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// Removes the file or the folder at `path`, if there is one.
fn gone(path: &Path) -> Result<(), String> {
    let removed = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => Err(error),
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    };
    removed.map_err(|error| format!("{}: {error}", path.display()))
}

/// Writes each of `files` (path, text), making its folder.
fn written(files: &[(PathBuf, &str)]) -> Result<(), String> {
    for (path, text) in files {
        let at = |error: std::io::Error| format!("{}: {error}", path.display());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(at)?;
        }
        std::fs::write(path, text).map_err(at)?;
    }
    Ok(())
}

fn open_log(path: &Path) -> Result<File, String> {
    crate::logging::open(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Runs `run` to its end, giving `line` every line it writes out. Setting `stop` ends it and
/// every process it started.
fn run(run: &Run, stop: &AtomicBool, line: &mut dyn FnMut(String)) -> Result<(), Halt> {
    let name = run.program.file_stem().map_or_else(
        || run.program.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let (mut process, stdout, stderr) = Process::spawn(run).map_err(|error| {
        Halt::Failed(format!(
            "{} を起動できません: {error}",
            run.program.display()
        ))
    })?;
    let (send, lines) = mpsc::channel();
    for (output, errors) in [
        (Box::new(stdout) as Box<dyn std::io::Read + Send>, false),
        (Box::new(stderr), true),
    ] {
        let send = send.clone();
        std::thread::spawn(move || {
            lines::read(output, |text| {
                let _ = send.send((errors, text));
            });
        });
    }
    drop(send);
    let mut stopped = false;
    // the last it said, of what it wrote as errors first
    let (mut last_error, mut last_said) = (String::new(), String::new());
    // until both outputs end, which they do when it and all it started have
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok((errors, text)) => {
                if !text.trim().is_empty() {
                    if errors {
                        &mut last_error
                    } else {
                        &mut last_said
                    }
                    .clone_from(&text);
                }
                line(text);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !stopped && stop.load(Ordering::Relaxed) {
            process.kill();
            stopped = true;
        }
    }
    let status = loop {
        match process.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => return Err(Halt::Failed(format!("{name}: {error}"))),
        }
    };
    if stopped {
        return Err(Halt::Stopped);
    }
    if status.success() {
        return Ok(());
    }
    let ended = format!("{name} が失敗しました（{}）", describe(status));
    let last = if last_error.is_empty() {
        last_said
    } else {
        last_error
    };
    Err(Halt::Failed(if last.is_empty() {
        ended
    } else {
        format!("{ended}: {last}")
    }))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{
        comfyui::{
            pins::Kind,
            plan::{Pick, Stage},
        },
        testing::{Route, Server, tar_gz, zip},
    };
    use image_desk_paths::System;

    /// A uv that writes down what it is asked into `calls` in the install folder, says so, and
    /// fails for a step that has a file `fail-<step>` there. `uv step show FILE` writes out the
    /// file; `uv step slow` starts a sleeper it waits for, writing down both process ids, unless
    /// there is a file `quick`.
    const UV: &[u8] = br#"#!/bin/sh
dir=$(dirname "$(dirname "$UV_CACHE_DIR")")
mkdir -p "$UV_CACHE_DIR" && echo kept > "$UV_CACHE_DIR/wheel"
echo "$*" >> "$dir/calls"
echo "did $*"
if [ "$2" = show ]; then
  cat "$3"
fi
if [ "$2" = slow ] && [ ! -e "$dir/quick" ]; then
  echo $$ > "$dir/uv.pid"
  sleep 300 &
  echo $! > "$dir/sleeper.pid"
  wait
fi
if [ -e "$dir/fail-$2" ]; then
  echo "error: $2 cannot be done" >&2
  exit 2
fi
"#;

    struct Desk {
        server: Server,
        _dir: tempfile::TempDir,
        layout: Layout,
        plan: Plan,
        /// The archive of ComfyUI it serves.
        tree: Vec<u8>,
    }

    /// An install folder and a plan: the fake uv and a tree fetched from this machine, then uv
    /// run for each step named, which builds on the steps given with it.
    fn desk(steps: &[(&'static str, &'static [&'static str])]) -> Desk {
        let tools = tar_gz(&[("uv-test/uv", UV, 0o755)]);
        let tree = zip(&[("ComfyUI-1/", b""), ("ComfyUI-1/main.py", b"print()")]);
        let server = Server::start(vec![
            ("/uv.tar.gz", tools.clone()),
            ("/comfyui.zip", tree.clone()),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("desk"), System::Unix);
        let mut stages = vec![
            Stage {
                id: "uv",
                label: "uv の取得".to_owned(),
                pin: "uv test".to_owned(),
                after: &[],
                clears: None,
                work: Work::Unpack {
                    archive: server.archive("/uv.tar.gz", &tools, Kind::TarGz),
                    pick: Pick::File("uv-test/uv"),
                    into: layout.uv().parent().unwrap().to_path_buf(),
                },
            },
            Stage {
                id: "comfyui",
                label: "ComfyUI の取得".to_owned(),
                pin: "ComfyUI test".to_owned(),
                after: &[],
                clears: Some(layout.comfyui()),
                work: Work::Unpack {
                    archive: server.archive("/comfyui.zip", &tree, Kind::Zip),
                    pick: Pick::Tree,
                    into: layout.comfyui(),
                },
            },
        ];
        stages.extend(steps.iter().map(|(step, after)| Stage {
            id: step,
            label: format!("{step} の段"),
            pin: format!("{step} test"),
            after,
            clears: None,
            work: Work::Uv {
                args: vec!["step".into(), (*step).into()],
                files: Vec::new(),
            },
        }));
        Desk {
            server,
            _dir: dir,
            layout,
            plan: Plan { stages },
            tree,
        }
    }

    impl Desk {
        fn file(&self, name: &str) -> PathBuf {
            self.layout.root().join(name)
        }

        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.file("calls"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        fn install(&self) -> (Outcome, Vec<Event>) {
            self.install_waiting(&mut |_| true)
        }

        /// Installs, doing `meanwhile` in each wait before an archive is asked again (which
        /// runs its course unless it says no).
        fn install_waiting(
            &self,
            meanwhile: &mut dyn FnMut(Duration) -> bool,
        ) -> (Outcome, Vec<Event>) {
            let mut events = Vec::new();
            let outcome = install(
                &self.plan,
                &self.layout,
                &AtomicBool::new(false),
                &mut |event| {
                    events.push(event);
                },
                meanwhile,
            );
            (outcome, events)
        }

        fn pending(&self) -> Vec<&'static str> {
            self.plan
                .pending(marks(&self.layout))
                .into_iter()
                .map(|index| self.plan.stages[index].id)
                .collect()
        }

        fn total(&self) -> usize {
            self.plan.stages.len()
        }
    }

    fn stages(events: &[Event]) -> Vec<usize> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::Stage { index, .. } => Some(*index),
                _ => None,
            })
            .collect()
    }

    const STEPS: [(&str, &[&str]); 3] = [
        ("python", &[]),
        ("torch", &["python"]),
        ("packages", &["python"]),
    ];

    #[test]
    fn an_install_does_every_stage_in_order_and_leaves_their_marks() {
        let desk = desk(&STEPS);
        assert_eq!(desk.pending().len(), desk.total());
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [0, 1, 2, 3, 4]);
        assert!(
            events.iter().all(|event| match event {
                Event::Stage { total, .. } => *total == 5,
                _ => true,
            }),
            "{events:?}"
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Fetched { done, total } if done == total)),
            "the archives were fetched whole: {events:?}"
        );
        assert!(
            events.contains(&Event::Log("did step torch".to_owned())),
            "{events:?}"
        );
        assert_eq!(desk.calls(), ["step python", "step torch", "step packages"]);
        assert_eq!(desk.pending(), Vec::<&str>::new(), "all done");
        let mark = std::fs::read_to_string(desk.layout.marks().join("torch")).unwrap();
        assert_eq!(mark, desk.plan.mark(3), "the mark names the pins");
        assert!(desk.layout.comfyui().join("main.py").is_file());
        assert!(!desk.layout.downloads().exists(), "the archives are let go");
        assert!(!desk.layout.cache().exists(), "and what uv kept to install");
        let log = std::fs::read_to_string(desk.layout.logs().join("install.log")).unwrap();
        assert!(log.contains("did step packages"), "{log}");

        // done is done
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), Vec::<usize>::new());
        assert_eq!(desk.calls().len(), 3, "nothing run again");
        assert_eq!(desk.server.asked().len(), 2, "nothing fetched again");
    }

    #[test]
    fn an_archive_fetched_whole_before_is_not_fetched_again() {
        let desk = desk(&STEPS);
        // the stage of ComfyUI was cut off once its archive had come
        std::fs::create_dir_all(desk.layout.downloads()).unwrap();
        std::fs::write(desk.layout.downloads().join("comfyui.zip"), &desk.tree).unwrap();
        let (outcome, _) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(desk.server.asked(), ["/uv.tar.gz"]);
        assert!(desk.layout.comfyui().join("main.py").is_file());
    }

    #[test]
    fn an_install_that_failed_goes_on_from_the_stage_that_failed() {
        let desk = desk(&STEPS);
        std::fs::create_dir_all(desk.layout.root()).unwrap();
        std::fs::write(desk.file("fail-torch"), "").unwrap();
        let (outcome, events) = desk.install();
        let Outcome::Failed(why) = outcome else {
            panic!("{outcome:?}");
        };
        assert!(why.contains("torch の段"), "{why}");
        assert!(why.contains("終了コード 2"), "{why}");
        assert!(
            why.contains("error: torch cannot be done"),
            "the last it said: {why}"
        );
        assert_eq!(stages(&events), [0, 1, 2, 3]);
        assert_eq!(desk.pending(), ["torch", "packages"]);

        std::fs::remove_file(desk.file("fail-torch")).unwrap();
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [3, 4], "from where it failed");
        assert_eq!(
            desk.calls(),
            ["step python", "step torch", "step torch", "step packages"]
        );
        assert_eq!(desk.server.asked().len(), 2, "the archives once");
    }

    #[test]
    fn an_install_cut_off_does_again_what_builds_on_a_stage_it_redid() {
        let desk = desk(&STEPS);
        assert_eq!(desk.install().0, Outcome::Done);
        // python is done again, and what builds on it fails this time
        std::fs::remove_file(desk.layout.marks().join("python")).unwrap();
        std::fs::write(desk.file("fail-torch"), "").unwrap();
        assert!(matches!(desk.install().0, Outcome::Failed(_)));
        assert_eq!(
            desk.pending(),
            ["torch", "packages"],
            "their marks are gone, though they named the same pins as before"
        );
        std::fs::remove_file(desk.file("fail-torch")).unwrap();
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [3, 4]);
    }

    #[test]
    fn a_stage_done_again_empties_its_folder_and_touches_nothing_else() {
        let mut desk = desk(&STEPS);
        assert_eq!(desk.install().0, Outcome::Done);
        let stale = desk.layout.comfyui().join("left-from-before.py");
        std::fs::write(&stale, "").unwrap();
        let model = desk
            .layout
            .models()
            .join("diffusion_models")
            .join("a.safetensors");
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, "weights").unwrap();
        let data = desk.layout.data().join("user").join("settings.json");
        std::fs::create_dir_all(data.parent().unwrap()).unwrap();
        std::fs::write(&data, "{}").unwrap();

        // ComfyUI pinned anew
        desk.plan.stages[1].pin = "ComfyUI test 2".to_owned();
        assert_eq!(desk.pending(), ["comfyui"]);
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [1]);
        assert!(!stale.exists(), "the old ComfyUI is gone");
        assert!(desk.layout.comfyui().join("main.py").is_file());
        assert_eq!(std::fs::read_to_string(&model).unwrap(), "weights");
        assert_eq!(std::fs::read_to_string(&data).unwrap(), "{}");
        assert!(desk.layout.logs().join("install.log").is_file());
    }

    #[test]
    fn the_files_of_a_stage_are_written_before_uv_runs() {
        let mut desk = desk(&[]);
        let lock = desk.layout.downloads().join("lock.txt");
        desk.plan.stages.push(Stage {
            id: "show",
            label: "show".to_owned(),
            pin: "show".to_owned(),
            after: &[],
            clears: None,
            work: Work::Uv {
                args: vec!["step".into(), "show".into(), lock.clone().into()],
                files: vec![(lock, "torch==2.14.1+cu130\n")],
            },
        });
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert!(
            events.contains(&Event::Log("torch==2.14.1+cu130".to_owned())),
            "{events:?}"
        );
    }

    #[test]
    fn a_node_the_launcher_carries_is_written_whole_into_its_folder_and_marked() {
        let mut desk = desk(&[]);
        let folder = desk.layout.custom_node("carried");
        desk.plan.stages.push(Stage {
            id: "carried",
            label: "carried の配置".to_owned(),
            pin: "carried test".to_owned(),
            after: &["comfyui"],
            clears: Some(folder.clone()),
            work: Work::Write {
                files: vec![
                    (folder.join("__init__.py"), "NODE_CLASS_MAPPINGS = {}\n"),
                    (folder.join("LICENSE"), "MIT\n"),
                ],
            },
        });
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("left-from-before.py"), "").unwrap();
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [0, 1, 2]);
        assert_eq!(
            std::fs::read_to_string(folder.join("__init__.py")).unwrap(),
            "NODE_CLASS_MAPPINGS = {}\n"
        );
        assert!(folder.join("LICENSE").is_file());
        assert!(
            !folder.join("left-from-before.py").exists(),
            "written whole"
        );
        assert!(desk.pending().is_empty(), "marked as done");
    }

    #[test]
    fn an_archive_that_cannot_be_fetched_fails_its_stage_and_is_fetched_on_the_next_try() {
        let mut desk = desk(&[("python", &[])]);
        let Work::Unpack { archive, .. } = &mut desk.plan.stages[1].work else {
            unreachable!()
        };
        let pinned = *archive;
        archive.url = Box::leak(desk.server.url("/missing.zip").into_boxed_str());
        let (outcome, _) = desk.install();
        let Outcome::Failed(why) = outcome else {
            panic!("{outcome:?}");
        };
        assert!(why.contains("404"), "{why}");
        assert_eq!(
            desk.pending(),
            ["comfyui", "python"],
            "from where it failed"
        );

        let Work::Unpack { archive, .. } = &mut desk.plan.stages[1].work else {
            unreachable!()
        };
        *archive = pinned;
        assert_eq!(desk.install().0, Outcome::Done);
    }

    #[test]
    fn an_archive_cut_off_is_asked_again_by_itself_and_the_wait_is_told() {
        let desk = desk(&[("python", &[])]);
        desk.server.route(
            "/comfyui.zip",
            Route::Cut(desk.tree.clone(), desk.tree.len() / 2),
        );
        let mut waits = Vec::new();
        let (outcome, events) = desk.install_waiting(&mut |wait| {
            waits.push(wait);
            // the line comes back meanwhile
            desk.server
                .route("/comfyui.zip", Route::Body(desk.tree.clone()));
            true
        });
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(waits, [Duration::from_secs(2)]);
        assert!(
            events.contains(&Event::Log(
                "回線が切れました。2 秒後に続きから取得します（1/5）".to_owned()
            )),
            "{events:?}"
        );
        assert!(desk.layout.comfyui().join("main.py").is_file());
        let log = std::fs::read_to_string(desk.layout.logs().join("install.log")).unwrap();
        assert!(log.contains("途中で切れました"), "{log}");
    }

    #[test]
    fn an_install_stopped_ends_uv_and_what_it_started_and_goes_on_later() {
        let desk = desk(&[("python", &[]), ("slow", &[]), ("packages", &[])]);
        let stop = Arc::new(AtomicBool::new(false));
        let events = Arc::new(Mutex::new(Vec::new()));
        let worker = {
            let (stop, events) = (Arc::clone(&stop), Arc::clone(&events));
            let (plan, layout) = (desk.plan.clone(), desk.layout.clone());
            std::thread::spawn(move || {
                install(
                    &plan,
                    &layout,
                    &stop,
                    &mut |event| {
                        events.lock().unwrap().push(event);
                    },
                    &mut |_| true,
                )
            })
        };
        // stopped once the slow step waits on its sleeper
        let begun = std::time::Instant::now();
        while !desk.file("sleeper.pid").exists()
            || std::fs::read_to_string(desk.file("sleeper.pid"))
                .unwrap()
                .is_empty()
        {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "the slow step began"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let stopping = std::time::Instant::now();
        stop.store(true, Ordering::Relaxed);
        let outcome = worker.join().unwrap();
        assert_eq!(outcome, Outcome::Stopped);
        // not once the sleeper ends, 300 seconds on
        assert!(stopping.elapsed() < Duration::from_mins(1), "at once");
        for pid in ["uv.pid", "sleeper.pid"] {
            let pid: i32 = std::fs::read_to_string(desk.file(pid))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            // a process killed with its parent may take a moment to end while the machine is
            // busy, and lingers until it is reaped: ended, it is gone
            let ended = std::time::Instant::now();
            while crate::testing::alive(pid) {
                assert!(ended.elapsed() < Duration::from_secs(20), "{pid} is gone");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        assert_eq!(desk.pending(), ["slow", "packages"]);

        // the next install goes on with the step stopped, which is quick this time
        std::fs::write(desk.file("quick"), "").unwrap();
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [3, 4]);
    }

    #[test]
    fn an_uninstall_removes_the_program_and_leaves_what_is_the_users() {
        let desk = desk(&STEPS);
        assert_eq!(desk.install().0, Outcome::Done);
        let layout = &desk.layout;
        for folder in [
            layout.venv(),
            layout.pythons(),
            layout.models().join("vae"),
            layout.data().join("user"),
        ] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("a file"), "").unwrap();
        }
        std::fs::write(layout.model_paths(), "image-desk: {}").unwrap();
        assert_eq!(uninstall(layout), Ok(()));
        for (name, path) in layout.program() {
            assert!(!path.exists(), "{name}: {}", path.display());
        }
        for (name, path) in layout.kept() {
            assert!(path.exists(), "{name}: {}", path.display());
        }
        assert!(layout.models().join("vae").join("a file").is_file());
        assert_eq!(desk.pending().len(), desk.total(), "nothing is installed");
        assert_eq!(uninstall(layout), Ok(()), "nothing left to remove");
    }

    #[test]
    fn the_log_last_written_is_the_one_to_open() {
        let desk = desk(&[]);
        let logs = desk.layout.logs();
        assert_eq!(last_log(&desk.layout), None);
        std::fs::create_dir_all(&logs).unwrap();
        let at = |seconds| std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        for (name, when) in [
            ("install.log", 2_000_000_000),
            ("comfyui.log", 1_000_000_000),
        ] {
            let file = File::create(logs.join(name)).unwrap();
            file.set_modified(at(when)).unwrap();
        }
        assert_eq!(last_log(&desk.layout), Some(logs.join("install.log")));
        File::options()
            .write(true)
            .open(logs.join("comfyui.log"))
            .unwrap()
            .set_modified(at(2_100_000_000))
            .unwrap();
        assert_eq!(last_log(&desk.layout), Some(logs.join("comfyui.log")));
    }

    #[test]
    fn redoing_comfyui_or_venv_drops_optional_node_marks() {
        let desk = desk(&[("python", &[]), ("venv", &["python"])]);
        assert_eq!(desk.install().0, Outcome::Done);

        let node_mark = desk.layout.marks().join("ComfyUI-SAM3DBody");
        let pkg_mark = desk.layout.marks().join("packages-ComfyUI-SAM3DBody");
        std::fs::write(&node_mark, "node mark").unwrap();
        std::fs::write(&pkg_mark, "pkg mark").unwrap();

        // Redoing `comfyui` wipes custom_nodes/ -> node mark is dropped, package mark stays.
        std::fs::remove_file(desk.layout.marks().join("comfyui")).unwrap();
        assert_eq!(desk.install().0, Outcome::Done);
        assert!(
            !node_mark.exists(),
            "comfyui redo clears optional node mark"
        );
        assert!(pkg_mark.exists(), "venv was untouched");

        // Redoing `venv` wipes venv/ -> package mark is dropped, node mark stays.
        std::fs::write(&node_mark, "node mark").unwrap();
        std::fs::remove_file(desk.layout.marks().join("venv")).unwrap();
        assert_eq!(desk.install().0, Outcome::Done);
        assert!(node_mark.exists(), "comfyui was untouched");
        assert!(!pkg_mark.exists(), "venv redo clears optional package mark");
    }
}
