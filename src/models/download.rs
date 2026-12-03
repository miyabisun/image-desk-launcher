//! Fetching the files of a model into the models folder, one after another: a file checked
//! before is left as it is, a file in its place not known to be the one of the catalog is read
//! to check it, and any other is fetched from its publisher, going on from its part, checked and
//! marked. A fetch stopped, cut off or ended with the launcher goes on from where it was.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use super::{
    plan::Want,
    shelf::{Held, held_at, mark, place},
};
use crate::{
    fetch::{Fetcher, checks},
    machine::{Halt, Outcome},
};

/// The files of a model, to fetch into a models folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The model's id.
    pub id: String,
    /// The models folder.
    pub models: PathBuf,
    pub wants: Vec<Want>,
}

/// What fetching a model tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The file of the job at this index is looked at.
    File(usize),
    /// What there is of the file is read to check it.
    Checking,
    /// So many bytes of the file are there.
    Fetched(u64),
    /// The file is checked and in its place.
    Placed,
    /// The fetch ended.
    Ended(Outcome),
}

/// What a fetch tells the window, from its thread.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// Fetches the files of `job` not checked yet, telling `tell` what goes on. Setting `stop`
/// stops it, leaving the part of the file that was coming.
pub fn download(job: &Job, stop: &AtomicBool, tell: &mut dyn FnMut(Event)) -> Outcome {
    let fetcher = match Fetcher::new() {
        Ok(fetcher) => fetcher,
        Err(why) => return Outcome::Failed(why),
    };
    for (index, want) in job.wants.iter().enumerate() {
        tell(Event::File(index));
        let placed = fetched(job, want, &fetcher, stop, tell);
        match placed {
            Ok(()) => tell(Event::Placed),
            Err(Halt::Stopped) => return Outcome::Stopped,
            Err(Halt::Failed(why)) => {
                let name = want.path.rsplit('/').next().unwrap_or(&want.path);
                return Outcome::Failed(format!("{name}: {why}"));
            }
        }
    }
    Outcome::Done
}

/// Puts the file of `want` in its place, checked and marked.
fn fetched(
    job: &Job,
    want: &Want,
    fetcher: &Fetcher,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
) -> Result<(), Halt> {
    let place = place(&job.models, &want.path);
    let held = held_at(&job.models, &want.path, &want.sha256);
    match held {
        Held::Checked => return Ok(()),
        Held::Unchecked => {
            tell(Event::Checking);
            if checks(&place, &want.pin(), stop)? {
                return mark(&job.models, &want.path, &want.sha256).map_err(Halt::Failed);
            }
        }
        Held::Part(_) => tell(Event::Checking),
        Held::Missing => {}
    }
    if let Some(folder) = place.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| Halt::Failed(format!("{}: {error}", folder.display())))?;
    }
    fetcher.fetch(&want.pin(), &place, stop, &mut |done, _| {
        tell(Event::Fetched(done));
    })?;
    mark(&job.models, &want.path, &want.sha256).map_err(Halt::Failed)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use image_desk_catalog::Role;

    use super::*;
    use crate::{
        fetch::part,
        models::shelf::Mark,
        testing::{Route, Server, sha256},
    };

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
        dir: tempfile::TempDir,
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
            wants: vec![
                want(&server, MODEL, &model, Role::Model),
                want(&server, VAE, &vae, Role::Vae),
            ],
        };
        Desk { server, dir, job }
    }

    impl Desk {
        fn run(&self, stop_after: Option<u64>) -> (Outcome, Vec<Event>) {
            let stop = AtomicBool::new(false);
            let mut events = Vec::new();
            let outcome = download(&self.job, &stop, &mut |event| {
                if let (Event::Fetched(done), Some(after)) = (&event, stop_after)
                    && *done >= after
                {
                    stop.store(true, Ordering::Relaxed);
                }
                events.push(event);
            });
            (outcome, events)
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
    }

    #[test]
    fn every_file_comes_into_its_place_checked_and_marked() {
        let desk = desk();
        let (outcome, events) = desk.run(None);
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
    }

    #[test]
    fn a_file_checked_before_is_not_fetched_or_read_again() {
        let desk = desk();
        assert_eq!(desk.run(None).0, Outcome::Done);
        let asked = desk.server.asked().len();
        let (outcome, events) = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(desk.server.asked().len(), asked, "nothing fetched");
        assert!(!events.contains(&Event::Checking), "nothing read");
    }

    #[test]
    fn a_file_found_in_its_place_is_checked_and_kept_or_fetched_over() {
        let desk = desk();
        std::fs::create_dir_all(desk.place(VAE).parent().unwrap()).unwrap();
        std::fs::write(desk.place(VAE), b"the vae").unwrap();
        std::fs::create_dir_all(desk.place(MODEL).parent().unwrap()).unwrap();
        std::fs::write(desk.place(MODEL), b"another model").unwrap();
        let (outcome, events) = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(events.iter().filter(|e| **e == Event::Checking).count(), 2);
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
        let (outcome, _) = desk.run(Some(300_000));
        assert_eq!(outcome, Outcome::Stopped);
        let Held::Part(come) = desk.held(MODEL) else {
            panic!("a part: {:?}", desk.held(MODEL));
        };
        assert!(come >= 300_000, "{come}");
        assert_eq!(desk.held(VAE), Held::Missing, "the next file is not begun");

        let (outcome, events) = desk.run(None);
        assert_eq!(outcome, Outcome::Done);
        assert!(events.contains(&Event::Checking), "its part is read first");
        assert_eq!(
            desk.server.ranges()[1],
            Some(format!("bytes={come}-")),
            "the rest of it"
        );
        assert_eq!(std::fs::read(desk.place(MODEL)).unwrap(), big());
    }

    #[test]
    fn a_failure_names_the_file_and_stops_there() {
        let desk = desk();
        desk.server.route("/sample.safetensors", Route::Status(401));
        let (outcome, _) = desk.run(None);
        let Outcome::Failed(why) = outcome else {
            panic!("failed: {outcome:?}");
        };
        assert!(why.starts_with("sample.safetensors: "), "{why}");
        assert!(why.contains("認証"), "{why}");
        assert_eq!(desk.held(VAE), Held::Missing);
        assert!(!part(&desk.place(MODEL)).exists());
        drop(desk.dir);
    }
}
