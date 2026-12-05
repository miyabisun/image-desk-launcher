//! The models being fetched, as the window shows them: one at a time, those asked for meanwhile
//! waiting in turn; which file of the one fetched is coming, how much of it and how fast; and why
//! the last fetch of a model failed or could not begin. With how a model stands in the models
//! folder (`plan::Standing`), it says what the window shows of each model and which of its
//! buttons can be used.

use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use image_desk_catalog::Role;

use super::{
    download::{Event, Job},
    plan::{Standing, Want},
};
use crate::{fetch::TRIES, machine::Outcome};

/// The model being fetched.
#[derive(Debug, Clone)]
struct Going {
    id: String,
    wants: Vec<Want>,
    /// The index of the file coming.
    file: usize,
    /// How much of what there is of the file has been read to check it, of how much.
    checking: Option<(u64, u64)>,
    /// When the file is asked again after the line was cut, and the how manyth time in a row.
    retry: Option<(Instant, u32)>,
    /// The bytes of the file there.
    done: u64,
    /// When the bytes began to come, with how many there were then.
    since: Option<(Instant, u64)>,
    /// Whether it was asked to stop.
    stopping: bool,
}

/// What asking for a model does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// It is fetched at once: nothing else is.
    Now,
    /// It waits for those before it.
    Later,
    /// It is being fetched or waits already.
    Already,
}

#[derive(Debug, Clone, Default)]
pub struct Queue {
    going: Option<Going>,
    waiting: VecDeque<String>,
    trouble: BTreeMap<String, Trouble>,
}

/// Why the last fetch of a model failed or could not begin, and whether the log has it in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub text: String,
    pub logged: bool,
}

impl Queue {
    /// Asks for the model of `id`, forgetting why it failed before.
    pub fn ask(&mut self, id: &str) -> Asked {
        if self.busy(id) {
            return Asked::Already;
        }
        self.trouble.remove(id);
        if self.going.is_none() {
            Asked::Now
        } else {
            self.waiting.push_back(id.to_owned());
            Asked::Later
        }
    }

    /// Asks for several models in order, forgetting why each failed before. Returns the first
    /// model to begin fetching at once when nothing is being fetched, while queueing the rest.
    pub fn ask_many<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) -> Option<String> {
        let mut now: Option<String> = None;
        for id in ids {
            if self.busy(id) || now.as_deref() == Some(id) {
                continue;
            }
            self.trouble.remove(id);
            if self.going.is_none() && now.is_none() {
                now = Some(id.to_owned());
            } else {
                self.waiting.push_back(id.to_owned());
            }
        }
        now
    }

    /// The fetch of `job` began.
    pub fn begin(&mut self, job: &Job) {
        self.waiting.retain(|id| *id != job.id);
        self.going = Some(Going {
            id: job.id.clone(),
            wants: job.wants.clone(),
            file: 0,
            checking: None,
            retry: None,
            done: 0,
            since: None,
            stopping: false,
        });
    }

    /// Asks the model of `id` to stop: whether the fetch going on has to be stopped (one that
    /// waits just leaves its turn).
    pub fn stop(&mut self, id: &str) -> bool {
        self.waiting.retain(|waiting| waiting != id);
        match &mut self.going {
            Some(going) if going.id == id && !going.stopping => {
                going.stopping = true;
                true
            }
            _ => false,
        }
    }

    /// What the fetch going on tells, at `now`.
    pub fn apply(&mut self, event: &Event, now: Instant) {
        let Some(going) = &mut self.going else {
            return;
        };
        match event {
            Event::File(index) => {
                going.file = *index;
                (going.checking, going.retry) = (None, None);
                (going.done, going.since) = (0, None);
            }
            Event::Checking { done, of } => {
                (going.checking, going.retry) = (Some((*done, *of)), None);
            }
            Event::Fetched(done) => {
                (going.checking, going.retry) = (None, None);
                going.done = *done;
                going.since.get_or_insert((now, *done));
            }
            Event::Waiting { seconds, attempt } => {
                going.checking = None;
                going.retry = Some((now + Duration::from_secs(*seconds), *attempt));
                // how fast counts again from when it comes on
                going.since = None;
            }
            Event::Placed => {
                (going.checking, going.retry) = (None, None);
                going.done = going.wants.get(going.file).map_or(0, |want| want.size);
            }
            Event::Ended(_) => {}
        }
    }

    /// The fetch going on ended as `outcome`: the model whose turn it is now, if one waits.
    pub fn ended(&mut self, outcome: &Outcome) -> Option<String> {
        if let (Some(going), Outcome::Failed(why)) = (self.going.take(), outcome) {
            self.trouble.insert(
                going.id,
                Trouble {
                    text: why.clone(),
                    logged: true,
                },
            );
        }
        self.waiting.pop_front()
    }

    /// The model of `id` could not be asked for, with why.
    pub fn refuse(&mut self, id: &str, why: String) {
        self.trouble.insert(
            id.to_owned(),
            Trouble {
                text: why,
                logged: false,
            },
        );
    }

    /// Why the last fetch of the model of `id` failed or could not begin.
    #[must_use]
    pub fn trouble(&self, id: &str) -> Option<&Trouble> {
        self.trouble.get(id)
    }

    /// The ids of the models being fetched or waiting to be.
    #[must_use]
    pub fn busy_ids(&self) -> Vec<&str> {
        self.going
            .iter()
            .map(|going| going.id.as_str())
            .chain(self.waiting.iter().map(String::as_str))
            .collect()
    }

    /// Whether the model of `id` is being fetched or waits to be.
    #[must_use]
    pub fn busy(&self, id: &str) -> bool {
        self.busy_ids().contains(&id)
    }

    /// The id of the model being fetched.
    #[must_use]
    pub fn going_id(&self) -> Option<&str> {
        self.going.as_ref().map(|going| going.id.as_str())
    }

    /// Whether nothing is being fetched.
    #[must_use]
    pub fn idle(&self) -> bool {
        self.going.is_none()
    }

    fn going(&self, id: &str) -> Option<&Going> {
        self.going.as_ref().filter(|going| going.id == id)
    }

    /// The name of where the model of `id` stands, being `standing` in the models folder.
    #[must_use]
    pub fn state(&self, id: &str, standing: Standing) -> &'static str {
        match self.going(id) {
            Some(going) if going.stopping => "停止しています",
            Some(going) if going.checking.is_some() => "照合中",
            Some(_) => "取得中",
            None if self.waiting.iter().any(|waiting| waiting == id) => "取得待ち",
            None => match standing {
                Standing::Installed => "導入済み",
                Standing::Absent | Standing::Partly => "未導入",
            },
        }
    }

    /// What more there is to say of the model of `id`: being `standing`, `total` bytes in all,
    /// `to_come` bytes still to come; at `now` for how fast it comes.
    #[must_use]
    pub fn detail(
        &self,
        id: &str,
        standing: Standing,
        total: u64,
        to_come: u64,
        now: Instant,
    ) -> String {
        if let Some(going) = self.going(id) {
            let count = going.wants.len();
            let Some(want) = going.wants.get(going.file) else {
                return String::new();
            };
            if let Some((at, attempt)) = going.retry {
                // to the next whole second, as a countdown goes
                let left = at.saturating_duration_since(now).as_millis().div_ceil(1000);
                return format!(
                    "回線が切れました。{left} 秒後に続きから取得します（{attempt}/{TRIES}）"
                );
            }
            let file = format!("{}/{count} {}", going.file + 1, role_name(want.role));
            if let Some((done, of)) = going.checking {
                return format!(
                    "{file}を照合しています（{}）",
                    amounts_as(done, of, want.size)
                );
            }
            let mut detail = format!("{file}（{}）", amounts_as(going.done, want.size, want.size));
            if let Some(speed) = going.since.and_then(|(since, from)| {
                per_second(going.done - from, now.saturating_duration_since(since))
            }) {
                detail.push('・');
                detail.push_str(&speed);
            }
            return detail;
        }
        if self.waiting.iter().any(|waiting| waiting == id) {
            return "前のモデルの取得が終わると始めます".to_owned();
        }
        let sizes = format!("合計 {}", amount(total));
        match standing {
            Standing::Installed => sizes,
            Standing::Absent => format!("{sizes}・取得に要る空き {}", amount(to_come)),
            Standing::Partly => format!(
                "途中まで取得しています。{sizes}・取得に要る空き {}",
                amount(to_come)
            ),
        }
    }

    /// How much of the model of `id` is there while it is fetched, from 0 to 1: the files of it
    /// done, and what has come of the one coming; or how much of what was there of the file has
    /// been read to check it.
    #[must_use]
    pub fn progress(&self, id: &str) -> Option<f32> {
        let going = self.going(id)?;
        if let Some((done, of)) = going.checking {
            return Some(share(done, of));
        }
        let all: u64 = going.wants.iter().map(|want| want.size).sum();
        let before: u64 = going
            .wants
            .iter()
            .take(going.file)
            .map(|want| want.size)
            .sum();
        Some(share(before + going.done, all))
    }

    /// The name of the button that fetches the model of `id`, being `standing`.
    #[must_use]
    pub fn fetch_label(&self, id: &str, standing: Standing) -> &'static str {
        match standing {
            Standing::Partly if !self.busy(id) => "続きから取得",
            _ => "取得",
        }
    }

    #[must_use]
    pub fn can_fetch(&self, id: &str, standing: Standing) -> bool {
        !self.busy(id) && standing != Standing::Installed
    }

    #[must_use]
    pub fn can_stop(&self, id: &str) -> bool {
        self.busy(id) && !self.going(id).is_some_and(|going| going.stopping)
    }

    #[must_use]
    pub fn can_remove(&self, id: &str, standing: Standing) -> bool {
        !self.busy(id) && standing != Standing::Absent
    }
}

/// What a file of `role` is called.
#[must_use]
pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Model => "本体",
        Role::TextEncoder => "Text Encoder",
        Role::ClipVision => "CLIP Vision",
        Role::Vae => "VAE",
        Role::Lora => "LoRA",
        Role::Taesd => "TAESD",
        Role::ControlNet => "ControlNet",
    }
}

/// From this many bytes on, an amount is told in gigabytes (where it would round to 1.00).
const GIGABYTES: u64 = 999_995_000;

/// A number of bytes in gigabytes to a hundredth, or below one in megabytes to a tenth.
#[must_use]
pub fn amount(bytes: u64) -> String {
    if bytes >= GIGABYTES {
        format!("{} GB", gigabytes(bytes))
    } else {
        format!("{} MB", megabytes(bytes))
    }
}

/// `done` of `of` bytes, both in the unit `amount` tells `like` in.
pub(crate) fn amounts_as(done: u64, of: u64, like: u64) -> String {
    if like >= GIGABYTES {
        format!("{} / {} GB", gigabytes(done), gigabytes(of))
    } else {
        format!("{} / {} MB", megabytes(done), megabytes(of))
    }
}

fn gigabytes(bytes: u64) -> String {
    let hundredths = (bytes + 5_000_000) / 10_000_000;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

fn megabytes(bytes: u64) -> String {
    let tenths = (bytes + 50_000) / 100_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// How fast `bytes` came in `time`, once a second has gone.
fn per_second(bytes: u64, time: std::time::Duration) -> Option<String> {
    let millis = u64::try_from(time.as_millis()).ok()?;
    if millis < 1000 {
        return None;
    }
    let per = bytes.saturating_mul(1000) / millis;
    Some(format!("{}/秒", amount(per)))
}

/// `done` of `of` as a share from 0 to 1, to a thousandth.
fn share(done: u64, of: u64) -> f32 {
    if of == 0 {
        return 0.;
    }
    let thousandths = done.min(of).saturating_mul(1000) / of;
    #[expect(clippy::cast_precision_loss, reason = "a thousandth at most")]
    let share = thousandths as f32 / 1000.;
    share
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use super::*;

    fn want(path: &str, size: u64, role: Role) -> Want {
        Want {
            path: path.to_owned(),
            url: format!("https://example.com/{path}"),
            sha256: "0".repeat(64),
            size,
            role,
        }
    }

    fn job(id: &str) -> Job {
        Job {
            id: id.to_owned(),
            models: PathBuf::from("/desk/models"),
            log: PathBuf::from("/desk/logs/models.log"),
            wants: vec![
                want(
                    "diffusion_models/sample.safetensors",
                    4_182_230_656,
                    Role::Model,
                ),
                want(
                    "text_encoders/te.safetensors",
                    1_192_135_096,
                    Role::TextEncoder,
                ),
                want("vae/vae.safetensors", 253_806_246, Role::Vae),
                want("vae_approx/tae.safetensors", 45_274_004, Role::Taesd),
            ],
        }
    }

    const TOTAL: u64 = 4_182_230_656 + 1_192_135_096 + 253_806_246 + 45_274_004;

    fn going(id: &str) -> Queue {
        let mut queue = Queue::default();
        assert_eq!(queue.ask(id), Asked::Now);
        queue.begin(&job(id));
        queue
    }

    fn buttons(queue: &Queue, id: &str, standing: Standing) -> (bool, bool, bool) {
        (
            queue.can_fetch(id, standing),
            queue.can_stop(id),
            queue.can_remove(id, standing),
        )
    }

    #[test]
    fn a_model_not_fetched_says_how_it_stands_its_size_and_the_room_it_takes() {
        let queue = Queue::default();
        let now = Instant::now();
        assert_eq!(queue.state("a", Standing::Absent), "未導入");
        assert_eq!(
            queue.detail("a", Standing::Absent, TOTAL, 4_182_230_656, now),
            "合計 5.67 GB・取得に要る空き 4.18 GB"
        );
        assert_eq!(buttons(&queue, "a", Standing::Absent), (true, false, false));
        assert_eq!(queue.fetch_label("a", Standing::Absent), "取得");

        assert_eq!(queue.state("a", Standing::Partly), "未導入");
        assert_eq!(
            queue.detail("a", Standing::Partly, TOTAL, 1_490_000_000, now),
            "途中まで取得しています。合計 5.67 GB・取得に要る空き 1.49 GB"
        );
        assert_eq!(buttons(&queue, "a", Standing::Partly), (true, false, true));
        assert_eq!(queue.fetch_label("a", Standing::Partly), "続きから取得");

        assert_eq!(queue.state("a", Standing::Installed), "導入済み");
        assert_eq!(
            queue.detail("a", Standing::Installed, TOTAL, 0, now),
            "合計 5.67 GB"
        );
        assert_eq!(
            buttons(&queue, "a", Standing::Installed),
            (false, false, true)
        );
    }

    #[test]
    fn one_model_is_fetched_at_a_time_and_the_next_waits_its_turn() {
        let mut queue = going("a");
        assert_eq!(queue.ask("a"), Asked::Already);
        assert_eq!(queue.ask("b"), Asked::Later);
        assert_eq!(queue.ask("c"), Asked::Later);
        assert_eq!(queue.ask("b"), Asked::Already);
        assert_eq!(queue.busy_ids(), ["a", "b", "c"]);
        assert!(!queue.idle());
        assert_eq!(queue.state("b", Standing::Absent), "取得待ち");
        assert_eq!(
            queue.detail("b", Standing::Absent, TOTAL, TOTAL, Instant::now()),
            "前のモデルの取得が終わると始めます"
        );
        assert_eq!(buttons(&queue, "b", Standing::Absent), (false, true, false));

        assert_eq!(queue.ended(&Outcome::Done), Some("b".to_owned()));
        queue.begin(&job("b"));
        assert_eq!(queue.busy_ids(), ["b", "c"]);
        assert_eq!(queue.ended(&Outcome::Done), Some("c".to_owned()));
        queue.begin(&job("c"));
        assert_eq!(queue.ended(&Outcome::Stopped), None);
        assert!(queue.idle());
        assert_eq!(queue.ask("a"), Asked::Now);
    }

    #[test]
    fn asking_for_several_models_from_idle_starts_the_first_and_queues_the_rest() {
        let mut queue = Queue::default();
        queue.refuse("a", "old error".to_owned());
        queue.refuse("b", "old error".to_owned());

        let first = queue.ask_many(["a", "b", "c", "a", "b"]);
        assert_eq!(first.as_deref(), Some("a"));
        assert_eq!(queue.trouble("a"), None);
        assert_eq!(queue.trouble("b"), None);

        queue.begin(&job("a"));
        assert_eq!(queue.busy_ids(), ["a", "b", "c"]);
        assert_eq!(queue.ended(&Outcome::Done), Some("b".to_owned()));
        queue.begin(&job("b"));
        assert_eq!(queue.busy_ids(), ["b", "c"]);
        assert_eq!(queue.ended(&Outcome::Done), Some("c".to_owned()));
        queue.begin(&job("c"));
        assert_eq!(queue.ended(&Outcome::Done), None);
        assert!(queue.idle());
    }

    #[test]
    fn asking_for_several_models_while_busy_queues_each_unseen_model_in_order() {
        let mut queue = going("x");
        assert_eq!(queue.ask_many(["x", "a", "b", "a"]), None);
        assert_eq!(queue.busy_ids(), ["x", "a", "b"]);
    }

    #[test]
    fn the_file_coming_how_much_of_it_and_how_fast_are_told() {
        let mut queue = going("a");
        let began = Instant::now();
        assert_eq!(queue.state("a", Standing::Partly), "取得中");
        assert_eq!(buttons(&queue, "a", Standing::Partly), (false, true, false));
        assert_eq!(
            queue.fetch_label("a", Standing::Partly),
            "取得",
            "nothing to go on with while it comes"
        );
        queue.apply(&Event::File(0), began);
        queue.apply(&Event::Fetched(1_000_000_000), began);
        assert_eq!(
            queue.detail("a", Standing::Partly, TOTAL, 0, began),
            "1/4 本体（1.00 / 4.18 GB）",
            "how fast once a second has gone"
        );
        queue.apply(
            &Event::Fetched(1_230_000_000),
            began + Duration::from_secs(1),
        );
        assert_eq!(
            queue.detail(
                "a",
                Standing::Partly,
                TOTAL,
                0,
                began + Duration::from_secs(5)
            ),
            "1/4 本体（1.23 / 4.18 GB）・46.0 MB/秒",
            "what came since the first bytes, over the time since"
        );
        let progress = queue.progress("a").unwrap();
        assert!((progress - 0.216).abs() < 1e-6, "{progress}");

        queue.apply(&Event::Placed, began);
        queue.apply(&Event::File(1), began);
        queue.apply(
            &Event::Checking {
                done: 300_000_000,
                of: 400_000_000,
            },
            began,
        );
        assert_eq!(queue.state("a", Standing::Partly), "照合中");
        assert_eq!(
            queue.detail("a", Standing::Partly, TOTAL, 0, began),
            "2/4 Text Encoderを照合しています（0.30 / 0.40 GB）",
            "in the unit of the file"
        );
        let progress = queue.progress("a").unwrap();
        assert!(
            (progress - 0.75).abs() < 1e-6,
            "how much of the part is read: {progress}"
        );
        queue.apply(&Event::Fetched(500_000_000), began + Duration::from_secs(9));
        assert_eq!(queue.state("a", Standing::Partly), "取得中");
        assert_eq!(
            queue.detail(
                "a",
                Standing::Partly,
                TOTAL,
                0,
                began + Duration::from_secs(9)
            ),
            "2/4 Text Encoder（0.50 / 1.19 GB）",
            "how fast begins again with each file"
        );
        let progress = queue.progress("a").unwrap();
        assert!((progress - 0.825).abs() < 1e-6, "{progress}");
        assert_eq!(queue.progress("b"), None);
    }

    #[test]
    fn a_model_asked_to_stop_stops_and_one_waiting_leaves_its_turn() {
        let mut queue = going("a");
        queue.ask("b");
        assert!(!queue.stop("b"), "nothing going on to stop");
        assert_eq!(queue.busy_ids(), ["a"]);
        assert!(queue.stop("a"));
        assert!(!queue.stop("a"), "once");
        assert_eq!(queue.state("a", Standing::Partly), "停止しています");
        assert_eq!(
            buttons(&queue, "a", Standing::Partly),
            (false, false, false),
            "nothing until it has stopped"
        );
        assert_eq!(queue.ended(&Outcome::Stopped), None);
        assert_eq!(queue.trouble("a"), None, "no failure");
        assert_eq!(buttons(&queue, "a", Standing::Partly), (true, false, true));
    }

    #[test]
    fn a_fetch_that_failed_or_could_not_begin_says_why_until_it_is_asked_again() {
        let mut queue = going("a");
        queue.ask("b");
        assert_eq!(
            queue.ended(&Outcome::Failed(
                "本体: 配布元が認証を求めています（HTTP 401）".to_owned()
            )),
            Some("b".to_owned()),
            "the next goes on"
        );
        assert_eq!(
            queue.trouble("a"),
            Some(&Trouble {
                text: "本体: 配布元が認証を求めています（HTTP 401）".to_owned(),
                logged: true
            }),
            "in full in the log"
        );
        queue.refuse("c", "空き容量が足りません".to_owned());
        assert_eq!(
            queue.trouble("c"),
            Some(&Trouble {
                text: "空き容量が足りません".to_owned(),
                logged: false
            })
        );
        queue.begin(&job("b"));
        assert_eq!(queue.ask("a"), Asked::Later);
        assert_eq!(queue.trouble("a"), None);
    }

    #[test]
    fn a_file_cut_off_says_when_it_is_asked_again_and_how_many_times_in_a_row() {
        let mut queue = going("a");
        let cut = Instant::now();
        queue.apply(&Event::File(0), cut);
        queue.apply(&Event::Fetched(1_000_000_000), cut);
        queue.apply(
            &Event::Waiting {
                seconds: 4,
                attempt: 2,
            },
            cut,
        );
        assert_eq!(queue.state("a", Standing::Partly), "取得中");
        assert_eq!(
            queue.detail(
                "a",
                Standing::Partly,
                TOTAL,
                0,
                cut + Duration::from_millis(1200)
            ),
            "回線が切れました。3 秒後に続きから取得します（2/5）"
        );
        assert_eq!(
            queue.detail(
                "a",
                Standing::Partly,
                TOTAL,
                0,
                cut + Duration::from_secs(9)
            ),
            "回線が切れました。0 秒後に続きから取得します（2/5）",
            "late, as the window is drawn"
        );
        assert_eq!(buttons(&queue, "a", Standing::Partly), (false, true, false));
        // it comes on again: how fast counts from now
        let back = cut + Duration::from_secs(4);
        queue.apply(&Event::Fetched(1_100_000_000), back);
        queue.apply(
            &Event::Fetched(1_200_000_000),
            back + Duration::from_secs(2),
        );
        assert_eq!(
            queue.detail(
                "a",
                Standing::Partly,
                TOTAL,
                0,
                back + Duration::from_secs(2)
            ),
            "1/4 本体（1.20 / 4.18 GB）・50.0 MB/秒"
        );
    }

    #[test]
    fn what_a_fetch_tells_when_none_goes_on_changes_nothing() {
        let mut queue = Queue::default();
        queue.apply(&Event::Fetched(10), Instant::now());
        assert_eq!(queue.ended(&Outcome::Failed("late".to_owned())), None);
        assert!(queue.idle());
        assert_eq!(queue.trouble("a"), None);
    }

    #[test]
    fn what_has_come_is_told_in_the_unit_of_the_whole() {
        let file = 4_182_230_656;
        assert_eq!(amounts_as(0, file, file), "0.00 / 4.18 GB");
        assert_eq!(amounts_as(45_000_000, file, file), "0.05 / 4.18 GB");
        assert_eq!(amounts_as(file, file, file), "4.18 / 4.18 GB");
        assert_eq!(
            amounts_as(12_300_000, 45_274_004, 45_274_004),
            "12.3 / 45.3 MB"
        );
        assert_eq!(
            amounts_as(300_000_000, 400_000_000, file),
            "0.30 / 0.40 GB",
            "a part of a big file"
        );
    }

    #[test]
    fn amounts_are_told_in_gigabytes_or_below_one_in_megabytes() {
        assert_eq!(amount(0), "0.0 MB");
        assert_eq!(amount(45_274_004), "45.3 MB");
        assert_eq!(amount(253_806_246), "253.8 MB");
        assert_eq!(amount(999_000_000), "999.0 MB");
        assert_eq!(amount(999_999_999), "1.00 GB");
        assert_eq!(amount(4_182_230_656), "4.18 GB");
        assert_eq!(amount(13_492_686_496), "13.49 GB");
    }
}
