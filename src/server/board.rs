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
            Self::Starting => "起動しています",
            Self::Silent => "応答なし",
            Self::Down => "異常終了",
            Self::Off => "停止中",
        }
    }
}

/// The colour a lamp is drawn in, by its role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Things go as they should: the colour of a program that answers.
    Ok,
    /// Under way.
    Accent,
    /// Something went wrong.
    Danger,
    /// Nothing goes on.
    Muted,
}

/// How a lamp is drawn: its colour, and whether its dot is filled or a ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub tone: Tone,
    pub filled: bool,
}

impl Lamp {
    /// How the lamp is drawn.
    #[must_use]
    pub fn look(self) -> Look {
        let (tone, filled) = match self {
            Self::On => (Tone::Ok, true),
            Self::Starting => (Tone::Accent, false),
            Self::Silent => (Tone::Danger, false),
            Self::Down => (Tone::Danger, true),
            Self::Off => (Tone::Muted, false),
        };
        Look { tone, filled }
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
    /// Not installed.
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
    /// What stands in the way of drawing, or the next step towards it, until the desk can be
    /// opened.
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
        // the server is installed first: an update waits while ComfyUI is installed or a model
        // fetched
        _ if server == Ready::Absent => Some("サーバーが未導入です。［更新］で導入します"),
        // a model is fetched while ComfyUI is installed, so a new user is told of both at once
        Ready::Absent if !any_model => Some("下で ComfyUI を導入し、モデルを 1 つ取得します"),
        Ready::Absent => Some("ComfyUI が未導入です。下で導入できます"),
        Ready::Outdated => Some("ComfyUI は要更新です。下で更新できます"),
        Ready::Installing if !any_model => {
            Some("ComfyUI を導入しています。その間に下でモデルを取得できます")
        }
        Ready::Installing => Some("ComfyUI を導入しています。終わると起動できます"),
        _ if !any_model => Some("モデルがまだありません。下で取得すると描けます"),
        _ if can_start_all => Some("［まとめて起動］で ComfyUI とサーバーを起動します"),
        // why the desk cannot be opened yet while one of them starts or does not answer
        Ready::Going if server == Ready::Going && !both_answer => {
            Some("両方が稼働中になると［ブラウザで開く］で開けます")
        }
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
            ["稼働中", "起動しています", "応答なし", "異常終了", "停止中"]
        );
    }

    #[test]
    fn a_lamp_is_told_apart_by_its_colour_and_its_shape_and_answering_is_the_ok_colour() {
        let all = [
            Lamp::On,
            Lamp::Starting,
            Lamp::Silent,
            Lamp::Down,
            Lamp::Off,
        ];
        let looks: Vec<Look> = all.iter().map(|lamp| lamp.look()).collect();
        for (at, look) in looks.iter().enumerate() {
            assert!(
                !looks[at + 1..].contains(look),
                "{:?} looks like another: {look:?}",
                all[at]
            );
        }
        assert_eq!(
            Lamp::On.look(),
            Look {
                tone: Tone::Ok,
                filled: true
            }
        );
        assert_eq!(
            Lamp::Down.look(),
            Look {
                tone: Tone::Danger,
                filled: true
            }
        );
        assert_eq!(
            Lamp::Off.look(),
            Look {
                tone: Tone::Muted,
                filled: false
            }
        );
        assert!(
            looks
                .iter()
                .all(|look| look.tone != Tone::Ok || *look == Lamp::On.look()),
            "the ok colour is the answering lamp's alone"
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

    /// Whether the top says something holding each of `words`.
    fn says(board: Board, words: &[&str]) -> bool {
        board
            .hint
            .is_some_and(|hint| words.iter().all(|word| hint.contains(word)))
    }

    #[test]
    fn a_new_user_is_told_both_comfyui_and_a_model_are_needed_and_they_go_at_once() {
        let first = board(Ready::Absent, Ready::Startable, false, false);
        assert!(says(first, &["導入", "モデル"]), "{first:?}");
        let installing = board(Ready::Installing, Ready::Startable, false, false);
        assert!(
            says(installing, &["導入しています", "その間", "モデル"]),
            "{installing:?}"
        );
    }

    #[test]
    fn what_stands_in_the_way_is_said_and_a_missing_model_does_not_stop_the_start() {
        let absent = board(Ready::Absent, Ready::Startable, true, false);
        assert!(
            says(absent, &["未導入"]) && !says(absent, &["モデル"]),
            "{absent:?}"
        );
        let outdated = board(Ready::Outdated, Ready::Startable, true, false);
        assert!(says(outdated, &["更新"]), "{outdated:?}");
        let installing = board(Ready::Installing, Ready::Startable, true, false);
        assert!(
            says(installing, &["導入しています"]) && !says(installing, &["モデル"]),
            "{installing:?}"
        );
        let no_model = board(Ready::Startable, Ready::Startable, false, false);
        assert!(no_model.can_start_all, "it starts all the same");
        assert!(says(no_model, &["モデル"]), "{no_model:?}");
    }

    #[test]
    fn the_next_step_is_said_until_the_desk_can_be_opened() {
        for (comfyui, server) in [
            (Ready::Startable, Ready::Startable),
            (Ready::Going, Ready::Startable),
            (Ready::Startable, Ready::Going),
        ] {
            let ready = board(comfyui, server, true, false);
            assert!(says(ready, &["［まとめて起動］"]), "{ready:?}");
        }
        let starting = board(Ready::Going, Ready::Going, true, false);
        assert!(
            says(starting, &["稼働中", "［ブラウザで開く］"]),
            "why it cannot be opened yet: {starting:?}"
        );
        assert_eq!(board(Ready::Going, Ready::Going, true, true).hint, None);
        assert_eq!(
            board(Ready::Startable, Ready::Busy, true, false).hint,
            None,
            "the server is stopping"
        );
        assert_eq!(board(Ready::Busy, Ready::Startable, true, false).hint, None);
    }

    #[test]
    fn a_server_not_installed_comes_first_and_holds_the_start() {
        for comfyui in [
            Ready::Absent,
            Ready::Installing,
            Ready::Startable,
            Ready::Going,
        ] {
            for any_model in [false, true] {
                let board = board(comfyui, Ready::Absent, any_model, false);
                assert!(!board.can_start_all, "{comfyui:?}");
                assert!(
                    says(board, &["サーバー", "未導入", "［更新］"]),
                    "{comfyui:?}: {board:?}"
                );
            }
        }
    }

    #[test]
    fn the_desk_opens_in_the_browser_while_both_answer() {
        assert!(board(Ready::Going, Ready::Going, true, true).can_open);
        assert!(!board(Ready::Going, Ready::Going, true, false).can_open);
    }
}
