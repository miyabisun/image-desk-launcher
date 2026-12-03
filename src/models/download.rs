//! Fetching the files of a model into the models folder, one after another: a file checked
//! before is left as it is, a file in its place not known to be the one of the catalog is read
//! to check it, and any other is fetched from its publisher, going on from its part, checked and
//! marked. A fetch stopped or ended with the launcher goes on from where it was the next time;
//! one cut off, or whose publisher could not be reached or failed for now, is asked again by
//! itself after a wait (`backoff`), going on from its part. What it did, and every failure in
//! full, is written to the models' log; the window is told a failure in a few words.

use std::{
    fs::OpenOptions,
    io::Write as _,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use super::{
    plan::Want,
    queue::role_name,
    shelf::{Held, held_at, mark, place},
};
use crate::{
    fetch::{Fetcher, Miss, Progress, Why, checks, part},
    machine::{Halt, Outcome},
};

/// How many times in a row a file that does not come on is asked again before the fetch fails.
pub const TRIES: u32 = 5;

/// The files of a model, to fetch into a models folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The model's id.
    pub id: String,
    /// The models folder.
    pub models: PathBuf,
    /// The log the fetch writes what it did and its failures in full to.
    pub log: PathBuf,
    pub wants: Vec<Want>,
}

/// What fetching a model tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The file of the job at this index is looked at.
    File(usize),
    /// So many bytes of what there is of the file, of `of`, are read to check them.
    Checking { done: u64, of: u64 },
    /// So many bytes of the file are there.
    Fetched(u64),
    /// The line was cut: the file is asked again in so many seconds, the `attempt`th time in
    /// a row (of `TRIES`).
    Waiting { seconds: u64, attempt: u32 },
    /// The file is checked and in its place.
    Placed,
    /// The fetch ended.
    Ended(Outcome),
}

/// What a fetch tells the window, from its thread.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// How long to wait before asking again a file that has failed `failed` times in a row without
/// coming on: 2, 4, 8, 16 and 30 seconds, and none after the fifth.
#[must_use]
pub fn backoff(failed: u32) -> Option<Duration> {
    let seconds = match failed {
        0 | 1 => 2,
        2 => 4,
        3 => 8,
        4 => 16,
        5 => 30,
        _ => return None,
    };
    Some(Duration::from_secs(seconds))
}

/// How many times in a row a file has failed without coming on, `failed` times before, once
/// more it failed after it came on (`progressed`) or not.
#[must_use]
pub fn tally(failed: u32, progressed: bool) -> u32 {
    if progressed { 1 } else { failed + 1 }
}

/// Fetches the files of `job` not checked yet, telling `tell` what goes on and waiting with
/// `pause` before asking a file again; `pause` says whether the wait ran its course (or was
/// stopped). Setting `stop` stops it, leaving the part of the file that was coming.
pub fn download(
    job: &Job,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
    pause: &mut dyn FnMut(Duration) -> bool,
) -> Outcome {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&job.log)
        .or_else(|_| {
            if let Some(folder) = job.log.parent() {
                std::fs::create_dir_all(folder)?;
            }
            OpenOptions::new().create(true).append(true).open(&job.log)
        })
        .ok();
    let mut note = |line: &str| {
        if let Some(log) = &mut log {
            let _ = writeln!(log, "{line}");
        }
    };
    note(&format!("== {} into {}", job.id, job.models.display()));
    let fetcher = match Fetcher::new() {
        Ok(fetcher) => fetcher,
        Err(why) => {
            note(&format!("== failed: {why}"));
            return Outcome::Failed(why);
        }
    };
    for (index, want) in job.wants.iter().enumerate() {
        tell(Event::File(index));
        note(&format!("{}: {}", want.path, want.url));
        match fetched(job, want, &fetcher, stop, tell, pause, &mut note) {
            Ok(()) => tell(Event::Placed),
            Err(Halt::Stopped) => {
                note("== stopped");
                return Outcome::Stopped;
            }
            Err(Halt::Failed(why)) => {
                note("== failed");
                return Outcome::Failed(format!("{}: {why}", role_name(want.role)));
            }
        }
    }
    note("== done");
    Outcome::Done
}

/// Puts the file of `want` in its place, checked and marked, asking it again while it is cut
/// off and comes on. A failure is told in a few words; `note` has it in full.
fn fetched(
    job: &Job,
    want: &Want,
    fetcher: &Fetcher,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
    pause: &mut dyn FnMut(Duration) -> bool,
    note: &mut dyn FnMut(&str),
) -> Result<(), Halt> {
    let place = place(&job.models, &want.path);
    match held_at(&job.models, &want.path, &want.sha256) {
        Held::Checked => return Ok(()),
        Held::Unchecked => {
            let checked = checks(&place, &want.pin(), stop, &mut |done, of| {
                tell(Event::Checking { done, of });
            })?;
            if checked {
                note("  checked in its place");
                return marked(job, want, note);
            }
        }
        Held::Part(_) | Held::Missing => {}
    }
    if let Some(folder) = place.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        note(&format!("  {}: {error}", folder.display()));
        return Err(Halt::Failed("書き込めませんでした".to_owned()));
    }
    let part = part(&place);
    let held = || std::fs::metadata(&part).map_or(0, |meta| meta.len());
    let mut failed = 0;
    loop {
        let before = held();
        let result = fetcher.fetch(&want.pin(), &place, stop, &mut |progress| match progress {
            Progress::Checking { done, of } => tell(Event::Checking { done, of }),
            Progress::Fetched { done, .. } => tell(Event::Fetched(done)),
        });
        let why = match result {
            Ok(()) => {
                note("  placed");
                return marked(job, want, note);
            }
            Err(Miss::Stopped) => return Err(Halt::Stopped),
            Err(Miss::Failed(Why { short, full })) => {
                note(&format!("  {full}"));
                return Err(Halt::Failed(short));
            }
            Err(Miss::Cut(why)) => why,
        };
        // it came on if its part is longer than before: one started over is not
        failed = tally(failed, held() > before);
        let Some(after) = backoff(failed) else {
            note(&format!(
                "  {}（{TRIES} 回続けて進みませんでした）",
                why.full
            ));
            return Err(Halt::Failed(format!(
                "{}。{TRIES} 回続けて続きを取得できませんでした",
                why.short
            )));
        };
        note(&format!(
            "  {}（{} 秒後にもう一度、{failed}/{TRIES}）",
            why.full,
            after.as_secs()
        ));
        tell(Event::Waiting {
            seconds: after.as_secs(),
            attempt: failed,
        });
        if !pause(after) {
            return Err(Halt::Stopped);
        }
    }
}

/// Marks the file of `want` in its place as checked.
fn marked(job: &Job, want: &Want, note: &mut dyn FnMut(&str)) -> Result<(), Halt> {
    mark(&job.models, &want.path, &want.sha256).map_err(|error| {
        note(&format!("  {error}"));
        Halt::Failed("印を書き込めませんでした".to_owned())
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use image_desk_catalog::Role;

    use super::*;
    use crate::{
        models::shelf::Mark,
        testing::{Route, Server, sha256},
    };

    #[test]
    fn a_file_cut_off_is_asked_again_after_ever_longer_waits_five_times() {
        let waits: Vec<_> = (1..=6).map(backoff).collect();
        assert_eq!(
            waits,
            [2, 4, 8, 16, 30]
                .map(|seconds| Some(Duration::from_secs(seconds)))
                .into_iter()
                .chain([None])
                .collect::<Vec<_>>()
        );
        assert_eq!(backoff(0), Some(Duration::from_secs(2)));
    }

    #[test]
    fn a_file_that_came_on_before_it_was_cut_off_counts_its_tries_anew() {
        assert_eq!(tally(0, false), 1);
        assert_eq!(tally(3, false), 4);
        assert_eq!(tally(4, true), 1, "it came on");
        assert_eq!(tally(0, true), 1);
    }

    /// A file of a model served at `/<name>`.
    fn want(server: &Server, path: &str, body: &[u8], role: Role) -> Want {
        let name = path.rsplit('/').next().unwrap();
        Want {
            path: path.to_owned(),
            url: server.url(&format!("/{name}")),
            sha256: sha256(body),
            size: body.len() as u64,
            role,
        }
    }

    const MODEL: &str = "diffusion_models/sample.safetensors";
    const VAE: &str = "vae/sample-vae.safetensors";

    fn big() -> Vec<u8> {
        (0..900_000_u32)
            .map(|at| u8::try_from(at % 253).unwrap())
            .collect()
    }

    struct Desk {
        server: Server,
        _dir: tempfile::TempDir,
        job: Job,
    }

    fn desk() -> Desk {
        let (model, vae) = (big(), b"the vae".to_vec());
        let server = Server::start(vec![
            ("/sample.safetensors", model.clone()),
            ("/sample-vae.safetensors", vae.clone()),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let job = Job {
            id: "sample".to_owned(),
            models: dir.path().join("models"),
            log: dir.path().join("logs").join("models.log"),
            wants: vec![
                want(&server, MODEL, &model, Role::Model),
                want(&server, VAE, &vae, Role::Vae),
            ],
        };
        Desk {
            server,
            _dir: dir,
            job,
        }
    }

    /// What a fetch did: how it ended, what it told, and the waits it asked for.
    struct Run {
        outcome: Outcome,
        events: Vec<Event>,
        waits: Vec<Duration>,
    }

    impl Desk {
        /// Fetches the job, stopping once `stop_after` bytes have come, and doing `meanwhile`
        /// in each wait (which runs its course unless it says no).
        fn run_with(
            &self,
            stop_after: Option<u64>,
            meanwhile: &mut dyn FnMut(usize) -> bool,
        ) -> Run {
            let stop = AtomicBool::new(false);
            let (mut events, mut waits) = (Vec::new(), Vec::new());
            let outcome = download(
                &self.job,
                &stop,
                &mut |event| {
                    if let (Event::Fetched(done), Some(after)) = (&event, stop_after)
                        && *done >= after
                    {
                        stop.store(true, Ordering::Relaxed);
                    }
                    events.push(event);
                },
                &mut |wait| {
                    waits.push(wait);
                    meanwhile(waits.len())
                },
            );
            Run {
                outcome,
                events,
                waits,
            }
        }

        fn run(&self, stop_after: Option<u64>) -> Run {
            self.run_with(stop_after, &mut |_| true)
        }

        fn held(&self, path: &str) -> Held {
            let want = self
                .job
                .wants
                .iter()
                .find(|want| want.path == path)
                .unwrap();
            held_at(&self.job.models, path, &want.sha256)
        }

        fn place(&self, path: &str) -> PathBuf {
            place(&self.job.models, path)
        }

        fn log(&self) -> String {
            std::fs::read_to_string(&self.job.log).unwrap_or_default()
        }
    }

    #[test]
    fn every_file_comes_into_its_place_checked_and_marked() {
        let desk = desk();
        let Run {
            outcome, events, ..
        } = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(desk.held(MODEL), Held::Checked);
        assert_eq!(desk.held(VAE), Held::Checked);
        assert_eq!(std::fs::read(desk.place(VAE)).unwrap(), b"the vae");
        assert_eq!(events.first(), Some(&Event::File(0)));
        assert!(events.contains(&Event::Fetched(900_000)));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::File(_) | Event::Placed))
                .collect::<Vec<_>>(),
            [
                &Event::File(0),
                &Event::Placed,
                &Event::File(1),
                &Event::Placed
            ]
        );
        let mark = std::fs::read_to_string(
            desk.job
                .models
                .join(".marks/checked/vae/sample-vae.safetensors"),
        )
        .unwrap();
        assert_eq!(Mark::parse(&mark).unwrap().sha256, sha256(b"the vae"));
        let log = desk.log();
        assert!(log.contains("== sample into "), "{log}");
        assert!(log.contains(&desk.job.wants[0].url), "{log}");
        assert!(log.ends_with("== done\n"), "{log}");
    }

    #[test]
    fn a_file_checked_before_is_not_fetched_or_read_again() {
        let desk = desk();
        assert_eq!(desk.run(None).outcome, Outcome::Done);
        let asked = desk.server.asked().len();
        let Run {
            outcome, events, ..
        } = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(desk.server.asked().len(), asked, "nothing fetched");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Checking { .. })),
            "nothing read"
        );
    }

    #[test]
    fn a_file_found_in_its_place_is_checked_and_kept_or_fetched_over() {
        let desk = desk();
        std::fs::create_dir_all(desk.place(VAE).parent().unwrap()).unwrap();
        std::fs::write(desk.place(VAE), b"the vae").unwrap();
        std::fs::create_dir_all(desk.place(MODEL).parent().unwrap()).unwrap();
        std::fs::write(desk.place(MODEL), b"another model").unwrap();
        let Run {
            outcome, events, ..
        } = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert!(
            events.contains(&Event::Checking { done: 7, of: 7 }),
            "{events:?}"
        );
        assert_eq!(
            desk.server.asked(),
            ["/sample.safetensors"],
            "the VAE that checks is kept"
        );
        assert_eq!(std::fs::read(desk.place(MODEL)).unwrap(), big());
        assert_eq!(desk.held(MODEL), Held::Checked);
        assert_eq!(desk.held(VAE), Held::Checked);
    }

    #[test]
    fn a_stopped_fetch_keeps_what_came_and_goes_on_from_it_later() {
        let desk = desk();
        assert_eq!(desk.run(Some(300_000)).outcome, Outcome::Stopped);
        let Held::Part(come) = desk.held(MODEL) else {
            panic!("a part: {:?}", desk.held(MODEL));
        };
        assert!(come >= 300_000, "{come}");
        assert_eq!(desk.held(VAE), Held::Missing, "the next file is not begun");

        let Run {
            outcome, events, ..
        } = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert!(
            events.contains(&Event::Checking {
                done: come,
                of: come
            }),
            "its part is read first, as far as it goes"
        );
        assert_eq!(
            desk.server.ranges()[1],
            Some(format!("bytes={come}-")),
            "the rest of it"
        );
        assert_eq!(std::fs::read(desk.place(MODEL)).unwrap(), big());
    }

    #[test]
    fn a_file_cut_off_is_asked_again_by_itself_from_where_it_was() {
        let desk = desk();
        desk.server
            .route("/sample.safetensors", Route::Cut(big(), 300_000));
        let Run {
            outcome,
            events,
            waits,
        } = desk.run_with(None, &mut |_| {
            // the line comes back meanwhile
            desk.server.route("/sample.safetensors", Route::Body(big()));
            true
        });
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(waits, [Duration::from_secs(2)]);
        assert!(events.contains(&Event::Waiting {
            seconds: 2,
            attempt: 1
        }));
        assert_eq!(desk.server.ranges()[1], Some("bytes=300000-".to_owned()));
        assert_eq!(std::fs::read(desk.place(MODEL)).unwrap(), big());
        let log = desk.log();
        assert!(log.contains("途中で切れました"), "{log}");
        assert!(log.contains("2 秒後にもう一度、1/5"), "{log}");
    }

    #[test]
    fn a_file_that_comes_on_each_time_is_asked_again_until_it_is_whole() {
        let desk = desk();
        desk.server
            .route("/sample.safetensors", Route::Trickle(big(), 100_000));
        let Run { outcome, waits, .. } = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(
            waits,
            vec![Duration::from_secs(2); 8],
            "more than five tries, each after it came on"
        );
        assert_eq!(std::fs::read(desk.place(MODEL)).unwrap(), big());
    }

    #[test]
    fn a_file_that_does_not_come_on_five_times_in_a_row_fails_and_keeps_its_part() {
        let desk = desk();
        desk.server
            .route("/sample.safetensors", Route::Cut(big(), 300_000));
        // the first try brings 300000 bytes; then the part starts over each time and gets no
        // further
        let Run {
            outcome,
            events,
            waits,
        } = desk.run(None);
        assert_eq!(
            waits,
            [2, 4, 8, 16, 30].map(Duration::from_secs),
            "the first came on: five more in a row did not"
        );
        assert!(events.contains(&Event::Waiting {
            seconds: 30,
            attempt: 5
        }));
        assert_eq!(
            outcome,
            Outcome::Failed(
                "本体: 途中で切れました。5 回続けて続きを取得できませんでした".to_owned()
            )
        );
        assert_eq!(desk.held(MODEL), Held::Part(300_000), "what came is kept");
        let log = desk.log();
        assert!(log.contains(&desk.job.wants[0].url), "{log}");
        assert!(log.contains("5 回続けて進みませんでした"), "{log}");
    }

    #[test]
    fn a_wait_stopped_stops_the_fetch_and_keeps_what_came() {
        let desk = desk();
        desk.server
            .route("/sample.safetensors", Route::Cut(big(), 300_000));
        let Run { outcome, waits, .. } = desk.run_with(None, &mut |_| false);
        assert_eq!(outcome, Outcome::Stopped);
        assert_eq!(waits.len(), 1);
        assert_eq!(desk.held(MODEL), Held::Part(300_000));
    }

    #[test]
    fn a_failure_that_asking_again_would_not_change_is_told_by_its_role_in_a_few_words() {
        let desk = desk();
        desk.server.route("/sample.safetensors", Route::Status(401));
        let Run { outcome, waits, .. } = desk.run(None);
        assert_eq!(
            outcome,
            Outcome::Failed("本体: 配布元が認証を求めています（HTTP 401）".to_owned())
        );
        assert!(waits.is_empty(), "not asked again");
        assert_eq!(desk.held(VAE), Held::Missing, "it stops there");
        assert!(desk.log().contains(&desk.job.wants[0].url));

        let desk = super::tests::desk();
        desk.server
            .route("/sample-vae.safetensors", Route::Body(b"another".to_vec()));
        let Run { outcome, waits, .. } = desk.run(None);
        assert_eq!(
            outcome,
            Outcome::Failed("VAE: SHA-256 が一致しません".to_owned())
        );
        assert!(waits.is_empty(), "not asked again");
        let log = desk.log();
        for told in [&desk.job.wants[1].sha256, &sha256(b"another")] {
            assert!(log.contains(told.as_str()), "{told}: {log}");
        }
    }

    #[test]
    fn a_publisher_failing_for_now_is_asked_again() {
        let desk = desk();
        desk.server.route("/sample.safetensors", Route::Status(503));
        let Run { outcome, waits, .. } = desk.run_with(None, &mut |tries| {
            if tries == 2 {
                desk.server.route("/sample.safetensors", Route::Body(big()));
            }
            true
        });
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(waits, [2, 4].map(Duration::from_secs));
    }
}
