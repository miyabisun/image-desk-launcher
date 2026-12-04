//! Where ComfyUI stands, as the window shows it: not installed, installed with other pins,
//! being installed, stopped, started, being stopped, ended on its own, or being removed. It moves on what the user asks for and on what
//! the install and ComfyUI tell (`Event`), and says which of the window's buttons can be used.

use super::plan::Installed;
use crate::machine::Outcome;

/// What the threads that install and run ComfyUI tell the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A stage of the install began: the `index`th of `total`.
    Stage {
        index: usize,
        total: usize,
        label: String,
    },
    /// So many bytes of the archive being fetched have come, of `total`.
    Fetched { done: u64, total: u64 },
    /// The install ended: done, stopped, or failed with why.
    InstallEnded(Outcome),
    /// The program was removed, or why not.
    Removed(Result<(), String>),
    /// ComfyUI answers.
    Answered,
    /// ComfyUI ended, with how.
    Exited(String),
    /// A line the install or ComfyUI wrote out.
    Log(String),
}

impl From<crate::child::Event> for Event {
    fn from(event: crate::child::Event) -> Self {
        match event {
            crate::child::Event::Log(line) => Self::Log(line),
            crate::child::Event::Answered => Self::Answered,
            crate::child::Event::Exited(exit) => Self::Exited(match exit.last {
                Some(last) => format!("{}: {last}", exit.how),
                None => exit.how,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Not installed, or only some of its stages are done (`partly`).
    Absent {
        partly: bool,
    },
    /// Installed with other pins than the launcher's.
    Outdated,
    Installing {
        index: usize,
        total: usize,
        label: String,
        fetched: Option<(u64, u64)>,
    },
    Stopped,
    /// Started, and not answering yet.
    Starting,
    /// Started and answering.
    Running,
    /// Asked to stop: the install or ComfyUI.
    Stopping,
    /// ComfyUI ended without being asked to, with how.
    Crashed(String),
    /// The program is being removed.
    Removing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comfy {
    pub phase: Phase,
    /// Why the last install or start failed.
    pub trouble: Option<String>,
}

impl Comfy {
    /// ComfyUI as it is found in the install folder (`Plan::installed`).
    #[must_use]
    pub fn found(installed: Installed) -> Self {
        Self {
            phase: Phase::of(installed),
            trouble: None,
        }
    }

    /// Begins to install, if it can be now.
    pub fn begin_install(&mut self) -> bool {
        self.begin(
            self.can_install(),
            Phase::Installing {
                index: 0,
                total: 0,
                label: String::new(),
                fetched: None,
            },
        )
    }

    /// Begins to start ComfyUI, if it can be now.
    pub fn begin_start(&mut self) -> bool {
        self.begin(self.can_start(), Phase::Starting)
    }

    /// ComfyUI could not be started, with why.
    pub fn start_failed(&mut self, why: &str) {
        self.phase = Phase::Stopped;
        self.trouble = Some(format!("起動できませんでした: {why}"));
    }

    /// Begins to remove the program, if it can be now.
    pub fn begin_uninstall(&mut self) -> bool {
        self.begin(self.can_uninstall(), Phase::Removing)
    }

    /// The program was removed, or why not, leaving ComfyUI `installed` so far.
    pub fn removed(&mut self, result: Result<(), String>, installed: Installed) {
        self.phase = Phase::of(installed);
        self.trouble = result
            .err()
            .map(|why| format!("削除できませんでした: {why}"));
    }

    /// Asks the install or ComfyUI to stop, if one is going on.
    pub fn begin_stop(&mut self) -> bool {
        let can = self.can_stop();
        if can {
            self.phase = Phase::Stopping;
        }
        can
    }

    /// The install ended as `outcome`, leaving ComfyUI `installed` so far.
    pub fn install_ended(&mut self, outcome: Outcome, installed: Installed) {
        self.phase = Phase::of(installed);
        self.trouble = match outcome {
            Outcome::Failed(why) => Some(format!("導入できませんでした: {why}")),
            Outcome::Done | Outcome::Stopped => None,
        };
    }

    /// What an event of a stage, of the archive being fetched or of ComfyUI changes.
    pub fn apply(&mut self, event: &Event) {
        match (&mut self.phase, event) {
            (
                Phase::Installing {
                    index,
                    total,
                    label,
                    fetched,
                },
                Event::Stage {
                    index: now,
                    total: of,
                    label: what,
                },
            ) => {
                (*index, *total) = (*now, *of);
                label.clone_from(what);
                *fetched = None;
            }
            (Phase::Installing { fetched, .. }, Event::Fetched { done, total }) => {
                *fetched = Some((*done, *total));
            }
            (Phase::Starting, Event::Answered) => self.phase = Phase::Running,
            (Phase::Starting | Phase::Running, Event::Exited(how)) => {
                self.phase = Phase::Crashed(how.clone());
            }
            (Phase::Stopping, Event::Exited(_)) => self.phase = Phase::Stopped,
            _ => {}
        }
    }

    /// The name of where it stands.
    #[must_use]
    pub fn state(&self) -> &'static str {
        match self.phase {
            Phase::Absent { .. } => "未導入",
            Phase::Outdated => "要更新",
            Phase::Removing => "削除中",
            Phase::Installing { .. } => "導入中",
            Phase::Stopped => "停止中",
            Phase::Starting => "起動しています",
            Phase::Running => "稼働中",
            Phase::Stopping => "停止しています",
            Phase::Crashed(_) => "異常終了",
        }
    }

    /// What more there is to say of where it stands; `url` is where ComfyUI answers.
    #[must_use]
    pub fn detail(&self, url: &str) -> Option<String> {
        match &self.phase {
            Phase::Absent { partly: true } => {
                Some("途中まで入っています。残りを続きから入れます".to_owned())
            }
            Phase::Installing {
                index,
                total,
                label,
                fetched,
            } => Some(match fetched {
                Some((done, of)) => format!(
                    "{}/{total} {label}（{} / {}）",
                    index + 1,
                    megabytes(*done).trim_end_matches(" MB"),
                    megabytes(*of)
                ),
                None => format!("{}/{total} {label}", index + 1),
            }),
            Phase::Starting => Some("応答を待っています".to_owned()),
            Phase::Running => Some(format!("{url} で応答しています")),
            Phase::Crashed(how) => Some(how.clone()),
            Phase::Outdated => Some(
                "ランチャーが新しくなり、入れる物が変わりました。変わった物だけ入れ直します（モデルは残ります）"
                    .to_owned(),
            ),
            Phase::Absent { partly: false } | Phase::Stopped | Phase::Stopping | Phase::Removing => {
                None
            }
        }
    }

    /// How much of the install is done, from 0 to 1, while it is going on.
    #[must_use]
    pub fn progress(&self) -> Option<f32> {
        let Phase::Installing {
            index,
            total,
            fetched,
            ..
        } = &self.phase
        else {
            return None;
        };
        let part = match fetched {
            Some((done, of)) if *of > 0 => fraction(*done, *of),
            _ => 0.,
        };
        // the stages are a handful: no precision is lost
        #[expect(clippy::cast_precision_loss)]
        Some(((*index as f32 + part) / (*total).max(1) as f32).clamp(0., 1.))
    }

    /// The name of the button that installs.
    #[must_use]
    pub fn install_label(&self) -> &'static str {
        match self.phase {
            Phase::Absent { partly: true } => "続きから導入",
            Phase::Outdated => "更新",
            _ => "導入",
        }
    }

    #[must_use]
    pub fn can_install(&self) -> bool {
        matches!(self.phase, Phase::Absent { .. } | Phase::Outdated)
    }

    #[must_use]
    pub fn can_start(&self) -> bool {
        matches!(self.phase, Phase::Stopped | Phase::Crashed(_))
    }

    #[must_use]
    pub fn can_stop(&self) -> bool {
        matches!(
            self.phase,
            Phase::Installing { .. } | Phase::Starting | Phase::Running
        )
    }

    /// Whether the program can be removed: when there is one and nothing runs.
    #[must_use]
    pub fn can_uninstall(&self) -> bool {
        matches!(
            self.phase,
            Phase::Absent { partly: true } | Phase::Outdated | Phase::Stopped | Phase::Crashed(_)
        )
    }

    /// Whether to tell what ComfyUI is and what installing it takes: while it is not installed.
    #[must_use]
    pub fn introduces(&self) -> bool {
        matches!(self.phase, Phase::Absent { .. })
    }

    /// Whether the install folder can be changed: not while anything is going on in it.
    #[must_use]
    pub fn can_change_folder(&self) -> bool {
        matches!(
            self.phase,
            Phase::Absent { .. } | Phase::Outdated | Phase::Stopped | Phase::Crashed(_)
        )
    }

    fn begin(&mut self, can: bool, phase: Phase) -> bool {
        if can {
            self.phase = phase;
            self.trouble = None;
        }
        can
    }
}

impl Phase {
    fn of(installed: Installed) -> Self {
        match installed {
            Installed::Nothing => Self::Absent { partly: false },
            Installed::Partly => Self::Absent { partly: true },
            Installed::Outdated => Self::Outdated,
            Installed::Whole => Self::Stopped,
        }
    }
}

/// `done` of `of` as a share from 0 to 1.
fn fraction(done: u64, of: u64) -> f32 {
    // to a thousandth: the bar is no finer
    let thousandths = done.min(of).saturating_mul(1000) / of;
    #[expect(clippy::cast_precision_loss)]
    let share = thousandths as f32 / 1000.;
    share
}

/// How long a stage has gone on, to the second.
#[must_use]
pub fn elapsed(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    if seconds < 60 {
        format!("{seconds}秒")
    } else {
        format!("{}分{}秒", seconds / 60, seconds % 60)
    }
}

/// A number of bytes in megabytes, to a tenth.
fn megabytes(bytes: u64) -> String {
    let tenths = (bytes + 50_000) / 100_000;
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "http://127.0.0.1:8188";

    fn buttons(comfy: &Comfy) -> (bool, bool, bool) {
        (comfy.can_install(), comfy.can_start(), comfy.can_stop())
    }

    fn installing() -> Comfy {
        let mut comfy = Comfy::found(Installed::Nothing);
        assert!(comfy.begin_install());
        comfy
    }

    fn stage(index: usize, label: &str) -> Event {
        Event::Stage {
            index,
            total: 7,
            label: label.to_owned(),
        }
    }

    fn running() -> Comfy {
        let mut comfy = Comfy::found(Installed::Whole);
        assert!(comfy.begin_start());
        comfy.apply(&Event::Answered);
        comfy
    }

    #[test]
    fn it_is_found_absent_partly_installed_or_stopped() {
        let absent = Comfy::found(Installed::Nothing);
        assert_eq!(absent.phase, Phase::Absent { partly: false });
        assert_eq!(absent.state(), "未導入");
        assert_eq!(absent.install_label(), "導入");
        assert_eq!(absent.detail(URL), None);
        assert_eq!(buttons(&absent), (true, false, false));

        let partly = Comfy::found(Installed::Partly);
        assert_eq!(partly.phase, Phase::Absent { partly: true });
        assert_eq!(partly.state(), "未導入");
        assert_eq!(partly.install_label(), "続きから導入");
        assert!(partly.detail(URL).is_some(), "says it goes on");
        assert_eq!(buttons(&partly), (true, false, false));

        let stopped = Comfy::found(Installed::Whole);
        assert_eq!(stopped.phase, Phase::Stopped);
        assert_eq!(stopped.state(), "停止中");
        assert_eq!(buttons(&stopped), (false, true, false));
        for comfy in [absent, partly, stopped] {
            assert!(comfy.can_change_folder(), "{comfy:?}");
            assert_eq!(comfy.progress(), None);
        }
    }

    #[test]
    fn the_install_shows_its_stage_and_what_has_come_of_the_archive() {
        let mut comfy = installing();
        assert_eq!(comfy.state(), "導入中");
        assert_eq!(buttons(&comfy), (false, false, true), "it can be stopped");
        assert!(!comfy.can_change_folder());
        assert!(!comfy.begin_install(), "once");

        comfy.apply(&stage(1, "ComfyUI v0.47.1 の取得"));
        assert_eq!(
            comfy.detail(URL).as_deref(),
            Some("2/7 ComfyUI v0.47.1 の取得")
        );
        comfy.apply(&Event::Fetched {
            done: 6_861_985,
            total: 13_723_970,
        });
        assert_eq!(
            comfy.detail(URL).as_deref(),
            Some("2/7 ComfyUI v0.47.1 の取得（6.9 / 13.7 MB）")
        );
        let progress = comfy.progress().unwrap();
        assert!((progress - 1.5 / 7.).abs() < 1e-6, "{progress}");

        // the next stage has fetched nothing yet
        comfy.apply(&stage(5, "PyTorch の導入"));
        assert_eq!(comfy.detail(URL).as_deref(), Some("6/7 PyTorch の導入"));
        let progress = comfy.progress().unwrap();
        assert!((progress - 5. / 7.).abs() < 1e-6, "{progress}");
        // what ComfyUI would tell changes nothing of it
        comfy.apply(&Event::Answered);
        comfy.apply(&Event::Log("Resolved 30 packages".to_owned()));
        assert_eq!(comfy.state(), "導入中");
    }

    #[test]
    fn an_install_done_leaves_comfyui_stopped() {
        let mut comfy = installing();
        comfy.install_ended(Outcome::Done, Installed::Whole);
        assert_eq!(comfy.phase, Phase::Stopped);
        assert_eq!(comfy.trouble, None);
        assert_eq!(buttons(&comfy), (false, true, false));
    }

    #[test]
    fn an_install_that_failed_says_why_and_goes_on_where_it_stopped() {
        let mut comfy = installing();
        comfy.apply(&stage(5, "PyTorch の導入"));
        comfy.install_ended(
            Outcome::Failed("uv が終了コード 2 で終わりました".to_owned()),
            Installed::Partly,
        );
        assert_eq!(comfy.phase, Phase::Absent { partly: true });
        assert_eq!(
            comfy.trouble.as_deref(),
            Some("導入できませんでした: uv が終了コード 2 で終わりました")
        );
        assert_eq!(comfy.install_label(), "続きから導入");
        assert!(comfy.begin_install(), "it can be tried again");
        assert_eq!(comfy.trouble, None, "until it fails again");

        let mut first = installing();
        first.install_ended(
            Outcome::Failed("つながりません".to_owned()),
            Installed::Nothing,
        );
        assert_eq!(first.phase, Phase::Absent { partly: false });
    }

    #[test]
    fn an_install_stopped_by_the_user_goes_on_from_where_it_stopped() {
        let mut comfy = installing();
        comfy.apply(&stage(3, "Python 3.12.14 の取得"));
        assert!(comfy.begin_stop());
        assert_eq!(comfy.phase, Phase::Stopping);
        assert_eq!(
            buttons(&comfy),
            (false, false, false),
            "nothing until it has stopped"
        );
        assert!(!comfy.can_change_folder());
        assert!(!comfy.begin_stop(), "once");
        comfy.install_ended(Outcome::Stopped, Installed::Partly);
        assert_eq!(comfy.phase, Phase::Absent { partly: true });
        assert_eq!(comfy.trouble, None, "no failure");
    }

    #[test]
    fn comfyui_is_starting_until_it_answers_and_then_runs() {
        let mut comfy = Comfy::found(Installed::Whole);
        assert!(comfy.begin_start());
        assert_eq!(comfy.phase, Phase::Starting);
        assert_eq!(comfy.state(), "起動しています");
        assert_eq!(comfy.detail(URL).as_deref(), Some("応答を待っています"));
        assert_eq!(buttons(&comfy), (false, false, true));
        assert!(!comfy.can_change_folder());
        assert!(!comfy.begin_start(), "once");

        comfy.apply(&Event::Answered);
        assert_eq!(comfy.phase, Phase::Running);
        assert_eq!(comfy.state(), "稼働中");
        assert_eq!(
            comfy.detail(URL).as_deref(),
            Some("http://127.0.0.1:8188 で応答しています")
        );
        assert_eq!(buttons(&comfy), (false, false, true));
    }

    #[test]
    fn comfyui_stopped_by_the_user_is_stopped() {
        for mut comfy in [running(), {
            let mut starting = Comfy::found(Installed::Whole);
            starting.begin_start();
            starting
        }] {
            assert!(comfy.begin_stop());
            assert_eq!(comfy.state(), "停止しています");
            assert_eq!(buttons(&comfy), (false, false, false));
            comfy.apply(&Event::Exited("シグナル 15 で終了".to_owned()));
            assert_eq!(comfy.phase, Phase::Stopped);
            assert_eq!(buttons(&comfy), (false, true, false));
        }
    }

    #[test]
    fn comfyui_that_ends_on_its_own_has_crashed_and_can_be_started_again() {
        for mut comfy in [running(), {
            let mut starting = Comfy::found(Installed::Whole);
            starting.begin_start();
            starting
        }] {
            comfy.apply(&Event::Exited("終了コード 1".to_owned()));
            assert_eq!(comfy.phase, Phase::Crashed("終了コード 1".to_owned()));
            assert_eq!(comfy.state(), "異常終了");
            assert_eq!(comfy.detail(URL).as_deref(), Some("終了コード 1"));
            assert_eq!(buttons(&comfy), (false, true, false));
            assert!(comfy.can_change_folder());
            assert!(comfy.begin_start());
            assert_eq!(comfy.phase, Phase::Starting);
        }
    }

    #[test]
    fn a_start_that_fails_says_why_and_leaves_it_stopped() {
        let mut comfy = Comfy::found(Installed::Whole);
        assert!(comfy.begin_start());
        comfy.start_failed("python が見つかりません");
        assert_eq!(comfy.phase, Phase::Stopped);
        assert_eq!(
            comfy.trouble.as_deref(),
            Some("起動できませんでした: python が見つかりません")
        );
        assert!(comfy.begin_start());
        assert_eq!(comfy.trouble, None);
    }

    #[test]
    fn what_cannot_be_done_now_changes_nothing() {
        let mut absent = Comfy::found(Installed::Nothing);
        assert!(!absent.begin_start());
        assert!(!absent.begin_stop());
        assert_eq!(absent, Comfy::found(Installed::Nothing));

        let mut stopped = Comfy::found(Installed::Whole);
        assert!(!stopped.begin_install());
        assert!(!stopped.begin_stop());
        stopped.apply(&Event::Answered);
        stopped.apply(&Event::Exited("終了コード 0".to_owned()));
        assert_eq!(
            stopped,
            Comfy::found(Installed::Whole),
            "late news of a run before"
        );
    }

    #[test]
    fn the_time_a_stage_takes_is_told_in_minutes_and_seconds() {
        use std::time::Duration;
        assert_eq!(elapsed(Duration::from_millis(400)), "0秒");
        assert_eq!(elapsed(Duration::from_secs(59)), "59秒");
        assert_eq!(elapsed(Duration::from_mins(1)), "1分0秒");
        assert_eq!(elapsed(Duration::from_secs(3 * 60 + 7)), "3分7秒");
    }

    #[test]
    fn comfyui_installed_with_other_pins_is_brought_up_to_date_before_it_starts() {
        let mut comfy = Comfy::found(Installed::Outdated);
        assert_eq!(comfy.phase, Phase::Outdated);
        assert_eq!(comfy.state(), "要更新");
        assert!(
            comfy
                .detail(URL)
                .is_some_and(|detail| detail.contains("モデルは残ります"))
        );
        assert_eq!(comfy.install_label(), "更新");
        assert_eq!(buttons(&comfy), (true, false, false));
        assert!(comfy.can_uninstall() && comfy.can_change_folder());
        assert!(
            !comfy.introduces(),
            "it is installed: what it is needs no telling"
        );
        assert!(comfy.begin_install());
        comfy.install_ended(Outcome::Done, Installed::Whole);
        assert_eq!(comfy.phase, Phase::Stopped);
    }

    #[test]
    fn what_comfyui_is_and_takes_is_told_while_it_is_not_installed_alone() {
        assert!(Comfy::found(Installed::Nothing).introduces());
        assert!(Comfy::found(Installed::Partly).introduces());
        assert!(!Comfy::found(Installed::Whole).introduces());
        assert!(!installing().introduces());
        assert!(!running().introduces());
    }

    #[test]
    fn the_program_is_removed_while_nothing_runs_and_then_it_is_not_installed() {
        assert!(
            !Comfy::found(Installed::Nothing).can_uninstall(),
            "nothing to remove"
        );
        assert!(!installing().can_uninstall());
        assert!(!running().can_uninstall());
        let mut starting = Comfy::found(Installed::Whole);
        starting.begin_start();
        assert!(!starting.begin_uninstall());
        assert_eq!(starting.phase, Phase::Starting);

        for found in [Installed::Partly, Installed::Outdated, Installed::Whole] {
            let mut comfy = Comfy::found(found);
            assert!(comfy.can_uninstall(), "{found:?}");
            assert!(comfy.begin_uninstall());
            assert_eq!(comfy.phase, Phase::Removing);
            assert_eq!(comfy.state(), "削除中");
            assert_eq!(buttons(&comfy), (false, false, false));
            assert!(!comfy.can_uninstall() && !comfy.can_change_folder());
            comfy.removed(Ok(()), Installed::Nothing);
            assert_eq!(comfy.phase, Phase::Absent { partly: false });
            assert_eq!(comfy.trouble, None);
        }

        let mut crashed = running();
        crashed.apply(&Event::Exited("終了コード 1".to_owned()));
        assert!(crashed.begin_uninstall(), "after it ended on its own");

        let mut failed = Comfy::found(Installed::Whole);
        failed.begin_uninstall();
        failed.removed(Err("venv: 使用中です".to_owned()), Installed::Partly);
        assert_eq!(failed.phase, Phase::Absent { partly: true });
        assert_eq!(
            failed.trouble.as_deref(),
            Some("削除できませんでした: venv: 使用中です")
        );
    }

    #[test]
    fn megabytes_are_told_to_a_tenth() {
        assert_eq!(megabytes(0), "0.0 MB");
        assert_eq!(megabytes(970_184), "1.0 MB");
        assert_eq!(megabytes(16_989_876), "17.0 MB");
        assert_eq!(megabytes(3_123_456_789), "3123.5 MB");
    }
}
