//! What the top of the window shows at all times: a lamp for ComfyUI and one for the server, each
//! with its state in words, the button that starts both at once, the one that opens the desk in
//! the browser, and why the first cannot start them yet or what is still missing to draw.

/// How a program the window watches stands, as far as the launcher knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    /// Not started, or stopped.
    Off,
    /// Started, and not answering yet.
    Starting,
    /// Started, and it answered.
    Up,
    /// Asked to stop.
    Stopping,
    /// Ended on its own.
    Crashed,
}

/// A lamp: how a program stands, told by colour and by words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lamp {
    /// It answers.
    On,
    /// Started, not answering yet.
    Starting,
    /// It answered, and does not now.
    Silent,
    /// It ended on its own.
    Down,
    /// Not running.
    Off,
}

impl Lamp {
    /// The lamp's state in words.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::On => "稼働中",
            Self::Starting => "起動中",
            Self::Silent => "応答なし",
            Self::Down => "異常終了",
            Self::Off => "停止中",
        }
    }
}

/// The lamp of a program that stands as `life`, and `answers` the last time it was asked or not.
#[must_use]
pub fn lamp(life: Life, answers: bool) -> Lamp {
    if answers {
        return Lamp::On;
    }
    match life {
        Life::Starting => Lamp::Starting,
        Life::Up => Lamp::Silent,
        Life::Crashed => Lamp::Down,
        Life::Off | Life::Stopping => Lamp::Off,
    }
}

/// Whether a program can be started by the button that starts both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    /// Not installed (ComfyUI).
    Absent,
    /// Installed with other versions than the launcher's (ComfyUI).
    Outdated,
    /// Being installed (ComfyUI).
    Installing,
    /// Being removed or stopped.
    Busy,
    /// It can be started.
    Startable,
    /// It is started.
    Going,
}

/// What the top of the window offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Board {
    /// Whether the button that starts both can be used.
    pub can_start_all: bool,
    /// Whether the desk can be opened in the browser: both answer.
    pub can_open: bool,
    /// What stands in the way of drawing, if anything.
    pub hint: Option<&'static str>,
}

/// What the top of the window offers while ComfyUI is `comfyui`, the server `server`, a model
/// can be drawn with (`any_model`) or not, and both answer (`both_answer`) or not.
#[must_use]
pub fn board(comfyui: Ready, server: Ready, any_model: bool, both_answer: bool) -> Board {
    let started = |ready| matches!(ready, Ready::Startable | Ready::Going);
    let can_start_all = started(comfyui)
        && started(server)
        && (comfyui == Ready::Startable || server == Ready::Startable);
    let hint = match comfyui {
        Ready::Absent => Some("ComfyUI が未導入です。下で導入できます"),
        Ready::Outdated => Some("ComfyUI は要更新です。下で更新できます"),
        Ready::Installing => Some("ComfyUI を導入しています。終わると起動できます"),
        _ if !any_model => Some("モデルがまだありません。下で取得すると描けます"),
        _ => None,
    };
    Board {
        can_start_all,
        can_open: both_answer,
        hint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lamp_is_on_while_its_program_answers_and_else_says_how_it_stands() {
        for life in [
            Life::Off,
            Life::Starting,
            Life::Up,
            Life::Stopping,
            Life::Crashed,
        ] {
            assert_eq!(lamp(life, true), Lamp::On, "{life:?}");
        }
        assert_eq!(lamp(Life::Starting, false), Lamp::Starting);
        assert_eq!(lamp(Life::Up, false), Lamp::Silent);
        assert_eq!(lamp(Life::Crashed, false), Lamp::Down);
        assert_eq!(lamp(Life::Off, false), Lamp::Off);
        assert_eq!(lamp(Life::Stopping, false), Lamp::Off);
        let names: Vec<_> = [
            Lamp::On,
            Lamp::Starting,
            Lamp::Silent,
            Lamp::Down,
            Lamp::Off,
        ]
        .map(Lamp::name)
        .into();
        assert_eq!(
            names,
            ["稼働中", "起動中", "応答なし", "異常終了", "停止中"]
        );
    }

    #[test]
    fn both_start_at_once_when_comfyui_is_installed_and_one_of_them_is_not_started() {
        let start = |comfyui, server| board(comfyui, server, true, false).can_start_all;
        assert!(start(Ready::Startable, Ready::Startable));
        assert!(start(Ready::Going, Ready::Startable));
        assert!(start(Ready::Startable, Ready::Going));
        assert!(!start(Ready::Going, Ready::Going), "both are started");
        for comfyui in [
            Ready::Absent,
            Ready::Outdated,
            Ready::Installing,
            Ready::Busy,
        ] {
            assert!(!start(comfyui, Ready::Startable), "{comfyui:?}");
        }
        assert!(
            !start(Ready::Startable, Ready::Busy),
            "the server is stopping"
        );
    }

    #[test]
    fn what_stands_in_the_way_is_said_and_a_missing_model_does_not_stop_the_start() {
        let absent = board(Ready::Absent, Ready::Startable, false, false);
        assert!(
            absent.hint.is_some_and(|hint| hint.contains("未導入")),
            "{absent:?}"
        );
        let outdated = board(Ready::Outdated, Ready::Startable, true, false);
        assert!(
            outdated.hint.is_some_and(|hint| hint.contains("更新")),
            "{outdated:?}"
        );
        let installing = board(Ready::Installing, Ready::Startable, false, false);
        assert!(
            installing
                .hint
                .is_some_and(|hint| hint.contains("導入しています")),
            "{installing:?}"
        );
        let no_model = board(Ready::Startable, Ready::Startable, false, false);
        assert!(no_model.can_start_all, "it starts all the same");
        assert!(
            no_model.hint.is_some_and(|hint| hint.contains("モデル")),
            "{no_model:?}"
        );
        assert_eq!(
            board(Ready::Startable, Ready::Startable, true, false).hint,
            None
        );
    }

    #[test]
    fn the_desk_opens_in_the_browser_while_both_answer() {
        assert!(board(Ready::Going, Ready::Going, true, true).can_open);
        assert!(!board(Ready::Going, Ready::Going, true, false).can_open);
    }
}
