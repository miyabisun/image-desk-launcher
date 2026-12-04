//! Where the server the launcher starts stands, as the window shows it: stopped, started and not
//! answering yet, answering, being stopped, or ended on its own, with why. It moves on what the
//! user asks for and on what the server tells (`child::Event`), and says which buttons can be used.

use super::launch::ended;
use crate::child::Event;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Stopped,
    /// Started, and not answering yet.
    Starting,
    /// Started and answering.
    Running,
    /// Asked to stop.
    Stopping,
    /// Ended without being asked to, with why.
    Crashed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Serve {
    pub phase: Phase,
    /// Why the last start failed.
    pub trouble: Option<String>,
}

impl Default for Serve {
    fn default() -> Self {
        Self {
            phase: Phase::Stopped,
            trouble: None,
        }
    }
}

impl Serve {
    /// Begins to start the server, if it can be now.
    pub fn begin_start(&mut self) -> bool {
        let can = self.can_start();
        if can {
            self.phase = Phase::Starting;
            self.trouble = None;
        }
        can
    }

    /// The server could not be started, with why.
    pub fn start_failed(&mut self, why: &str) {
        self.phase = Phase::Stopped;
        self.trouble = Some(format!("起動できませんでした: {why}"));
    }

    /// Asks the server to stop, if it goes on.
    pub fn begin_stop(&mut self) -> bool {
        let can = self.can_stop();
        if can {
            self.phase = Phase::Stopping;
        }
        can
    }

    /// What the server on `port` tells changes.
    pub fn apply(&mut self, event: &Event, port: u16) {
        match (&self.phase, event) {
            (Phase::Starting, Event::Answered) => self.phase = Phase::Running,
            (Phase::Starting | Phase::Running, Event::Exited(exit)) => {
                self.phase = Phase::Crashed(ended(exit, port));
            }
            (Phase::Stopping, Event::Exited(_)) => self.phase = Phase::Stopped,
            _ => {}
        }
    }

    /// The name of where it stands.
    #[must_use]
    pub fn state(&self) -> &'static str {
        match self.phase {
            Phase::Stopped => "停止中",
            Phase::Starting => "起動しています",
            Phase::Running => "稼働中",
            Phase::Stopping => "停止しています",
            Phase::Crashed(_) => "異常終了",
        }
    }

    /// What more there is to say of where it stands; `url` is where it answers.
    #[must_use]
    pub fn detail(&self, url: &str) -> Option<String> {
        match &self.phase {
            Phase::Starting => Some("応答を待っています".to_owned()),
            Phase::Running => Some(format!("{url} で応答しています")),
            Phase::Crashed(why) => Some(why.clone()),
            Phase::Stopped | Phase::Stopping => None,
        }
    }

    #[must_use]
    pub fn can_start(&self) -> bool {
        matches!(self.phase, Phase::Stopped | Phase::Crashed(_))
    }

    #[must_use]
    pub fn can_stop(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::child::Exit;

    const URL: &str = "http://127.0.0.1:5020";

    fn buttons(serve: &Serve) -> (bool, bool) {
        (serve.can_start(), serve.can_stop())
    }

    fn exited(how: &str, last: Option<&str>) -> Event {
        Event::Exited(Exit {
            how: how.to_owned(),
            last: last.map(str::to_owned),
        })
    }

    #[test]
    fn the_server_is_stopped_until_it_is_started() {
        let serve = Serve::default();
        assert_eq!(serve.state(), "停止中");
        assert_eq!(serve.detail(URL), None);
        assert_eq!(buttons(&serve), (true, false));
    }

    #[test]
    fn the_server_is_starting_until_it_answers_and_then_runs() {
        let mut serve = Serve::default();
        assert!(serve.begin_start());
        assert!(!serve.begin_start(), "once");
        assert_eq!(serve.state(), "起動しています");
        assert_eq!(serve.detail(URL).as_deref(), Some("応答を待っています"));
        assert_eq!(buttons(&serve), (false, true));
        serve.apply(&Event::Log("server listening".to_owned()), 5020);
        assert_eq!(serve.phase, Phase::Starting);
        serve.apply(&Event::Answered, 5020);
        assert_eq!(serve.phase, Phase::Running);
        assert_eq!(serve.state(), "稼働中");
        assert_eq!(
            serve.detail(URL).as_deref(),
            Some("http://127.0.0.1:5020 で応答しています")
        );
    }

    #[test]
    fn the_server_stopped_by_the_user_is_stopped() {
        let mut serve = Serve::default();
        serve.begin_start();
        serve.apply(&Event::Answered, 5020);
        assert!(serve.begin_stop());
        assert!(!serve.begin_stop(), "once");
        assert_eq!(serve.state(), "停止しています");
        assert_eq!(buttons(&serve), (false, false));
        serve.apply(&exited("シグナル 15 で終了", None), 5020);
        assert_eq!(serve.phase, Phase::Stopped);
        assert_eq!(buttons(&serve), (true, false));
    }

    #[test]
    fn the_server_that_ends_on_its_own_has_crashed_with_why_and_starts_again() {
        let mut serve = Serve::default();
        serve.begin_start();
        serve.apply(
            &exited(
                "終了コード 1",
                Some("image-desk: 127.0.0.1:5020: Address already in use (os error 98)"),
            ),
            5020,
        );
        assert_eq!(serve.state(), "異常終了");
        assert_eq!(
            serve.detail(URL).as_deref(),
            Some(
                "ポート 5020 は別のプログラムが使っています（終了コード 1）。［設定］で別のポートにできます"
            )
        );
        assert_eq!(buttons(&serve), (true, false));
        assert!(serve.begin_start());
    }

    #[test]
    fn a_start_that_fails_says_why_until_it_is_started_again() {
        let mut serve = Serve::default();
        serve.begin_start();
        serve.start_failed("サーバーの実行ファイルがありません: /opt/desk/image-desk");
        assert_eq!(serve.phase, Phase::Stopped);
        assert_eq!(
            serve.trouble.as_deref(),
            Some("起動できませんでした: サーバーの実行ファイルがありません: /opt/desk/image-desk")
        );
        assert!(serve.begin_start());
        assert_eq!(serve.trouble, None);
    }

    #[test]
    fn what_a_run_before_tells_late_changes_nothing() {
        let mut serve = Serve::default();
        serve.apply(&Event::Answered, 5020);
        serve.apply(&exited("終了コード 0", None), 5020);
        assert_eq!(serve, Serve::default());
    }
}
