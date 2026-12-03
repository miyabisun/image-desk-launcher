//! Carrying out the stages of an install (`plan`), from the first one not done: an archive is
//! fetched, checked and unpacked, and uv is run. Each stage done leaves its mark in the install
//! folder, so an install that stopped, failed or was cut off goes on from where it was, with
//! what was fetched and what uv kept so far. Once all are done, these are let go. What uv
//! writes out goes to `logs/install.log` and to the window.

use std::{
    fs::{File, OpenOptions},
    io::Write as _,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use super::{
    Halt,
    fetch::Fetcher,
    lines,
    phase::{Event, Outcome},
    plan::{Layout, Plan, Run, Work},
    process::{Process, describe},
    unpack::unpack,
};

/// The marks of the stages done in the install folder of `layout`, by their ids.
pub fn marks(layout: &Layout) -> impl Fn(&str) -> Option<String> + use<> {
    let folder = layout.marks();
    move |id| std::fs::read_to_string(folder.join(id)).ok()
}

/// Installs by `plan` into `layout`, from its first stage not done, telling `tell` what goes on.
/// Setting `stop` stops it between two reads of an archive or by ending uv.
pub fn install(
    plan: &Plan,
    layout: &Layout,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
) -> Outcome {
    let Some(first) = plan.first_pending(marks(layout)) else {
        return Outcome::Done;
    };
    let mut log = match open_log(&layout.logs().join("install.log")) {
        Ok(log) => log,
        Err(why) => return Outcome::Failed(why),
    };
    let mut note = |line: &str| {
        let _ = writeln!(log, "{line}");
    };
    let total = plan.stages.len();
    let fetcher = match Fetcher::new() {
        Ok(fetcher) => fetcher,
        Err(why) => return Outcome::Failed(why),
    };
    for ((index, stage), mark) in plan.stages.iter().enumerate().zip(plan.marks()).skip(first) {
        tell(Event::Stage {
            index,
            total,
            label: stage.label.clone(),
        });
        note(&format!("== {}/{total} {}", index + 1, stage.label));
        let done = match &stage.work {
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
                        fetcher.fetch(archive, &file, stop, &mut |done, total| {
                            tell(Event::Fetched { done, total });
                        })
                    })
                    .and_then(|()| unpack(&file, archive.kind, *pick, into).map_err(Halt::Failed))
            }
            Work::Uv(args) => run(&layout.run_uv(args), stop, &mut |line| {
                note(&line);
                tell(Event::Log(line));
            }),
        };
        match done {
            Ok(()) => {
                let kept = std::fs::create_dir_all(layout.marks())
                    .and_then(|()| std::fs::write(layout.marks().join(stage.id), &mark));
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

fn open_log(path: &Path) -> Result<File, String> {
    let at = |error: std::io::Error| format!("{}: {error}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(at)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(at)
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
    for output in [
        Box::new(stdout) as Box<dyn std::io::Read + Send>,
        Box::new(stderr),
    ] {
        let send = send.clone();
        std::thread::spawn(move || {
            lines::read(output, |text| {
                let _ = send.send(text);
            });
        });
    }
    drop(send);
    let mut stopped = false;
    let mut last = String::new();
    // until both outputs end, which they do when it and all it started have
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(text) => {
                if !text.trim().is_empty() {
                    last.clone_from(&text);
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
    Err(Halt::Failed(if last.is_empty() {
        ended
    } else {
        format!("{ended}: {last}")
    }))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use super::*;
    use crate::comfyui::{
        pins::Kind,
        plan::{Pick, Stage},
        testing::{Server, tar_gz, zip},
    };
    use image_desk_paths::System;

    /// A uv that writes down what it is asked into `calls` in the install folder, says so, and fails
    /// for a step that has a file `fail-<step>` there. `uv step slow` starts a sleeper it waits
    /// for, writing down both process ids, unless there is a file `quick`.
    const UV: &[u8] = br#"#!/bin/sh
dir=$(dirname "$(dirname "$UV_CACHE_DIR")")
mkdir -p "$UV_CACHE_DIR" && echo kept > "$UV_CACHE_DIR/wheel"
echo "$*" >> "$dir/calls"
echo "did $*"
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
    }

    /// An install folder and a plan of five stages: the fake uv and a tree fetched from this
    /// machine, then uv run for the steps named.
    fn desk(steps: &[&'static str]) -> Desk {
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
                work: Work::Unpack {
                    archive: server.archive("/uv.tar.gz", &tools, Kind::TarGz),
                    pick: Pick::File("uv-test/uv"),
                    into: layout.uv().parent().unwrap().to_path_buf(),
                },
            },
            Stage {
                id: "comfyui",
                label: "ComfyUI の取得".to_owned(),
                work: Work::Unpack {
                    archive: server.archive("/comfyui.zip", &tree, Kind::Zip),
                    pick: Pick::Tree,
                    into: layout.comfyui(),
                },
            },
        ];
        stages.extend(steps.iter().map(|step| Stage {
            id: step,
            label: format!("{step} の段"),
            work: Work::Uv(vec!["step".into(), (*step).into()]),
        }));
        Desk {
            server,
            _dir: dir,
            layout,
            plan: Plan { stages },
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
            let mut events = Vec::new();
            let outcome = install(
                &self.plan,
                &self.layout,
                &AtomicBool::new(false),
                &mut |event| {
                    events.push(event);
                },
            );
            (outcome, events)
        }

        fn pending(&self) -> Option<usize> {
            self.plan.first_pending(marks(&self.layout))
        }
    }

    fn stages(events: &[Event]) -> Vec<usize> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::Stage { index, total, .. } => {
                    assert_eq!(*total, 5);
                    Some(*index)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_install_does_every_stage_in_order_and_leaves_their_marks() {
        let desk = desk(&["python", "torch", "packages"]);
        assert_eq!(desk.pending(), Some(0));
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [0, 1, 2, 3, 4]);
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
        assert_eq!(desk.pending(), None, "all done");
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
    fn an_install_that_failed_goes_on_from_the_stage_that_failed() {
        let desk = desk(&["python", "torch", "packages"]);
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
        assert_eq!(desk.pending(), Some(3));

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
    fn an_archive_that_cannot_be_fetched_fails_its_stage_and_is_fetched_on_the_next_try() {
        let mut desk = desk(&["python"]);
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
        assert_eq!(desk.pending(), Some(1));

        let Work::Unpack { archive, .. } = &mut desk.plan.stages[1].work else {
            unreachable!()
        };
        *archive = pinned;
        assert_eq!(desk.install().0, Outcome::Done);
    }

    #[test]
    fn an_install_stopped_ends_uv_and_what_it_started_and_goes_on_later() {
        let desk = desk(&["python", "slow", "packages"]);
        let stop = Arc::new(AtomicBool::new(false));
        let events = Arc::new(Mutex::new(Vec::new()));
        let worker = {
            let (stop, events) = (Arc::clone(&stop), Arc::clone(&events));
            let (plan, layout) = (desk.plan.clone(), desk.layout.clone());
            std::thread::spawn(move || {
                install(&plan, &layout, &stop, &mut |event| {
                    events.lock().unwrap().push(event);
                })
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
        stop.store(true, Ordering::Relaxed);
        let outcome = worker.join().unwrap();
        assert_eq!(outcome, Outcome::Stopped);
        assert!(begun.elapsed() < Duration::from_secs(20), "at once");
        for pid in ["uv.pid", "sleeper.pid"] {
            let pid: i32 = std::fs::read_to_string(desk.file(pid))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            // SAFETY: signal 0 only asks whether the process is there.
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            assert!(!alive, "{pid} is gone");
        }
        assert_eq!(desk.pending(), Some(3));

        // the next install goes on with the step stopped, which is quick this time
        std::fs::write(desk.file("quick"), "").unwrap();
        let (outcome, events) = desk.install();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(stages(&events), [3, 4]);
    }
}
