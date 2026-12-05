//! Pure UI presentation decisions for the launcher window: tabs, header status summary,
//! home hero primary action, update banner visibility, model filters, and deduplicated size meta.

use crate::{
    models::{plan::Standing, queue::amount},
    server::board::{Board, Lamp, Ready},
    update::updater::{Doing, Updater},
};

/// Top-level navigation tabs in the 1-row fixed header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Home,
    Models,
    Settings,
}

impl Tab {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Home, "home", "ホーム"),
        (Self::Models, "models", "モデル"),
        (Self::Settings, "settings", "設定"),
    ];
}

/// Filter tabs for the models view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModelFilter {
    #[default]
    All,
    Installed,
    NotInstalled,
}

impl ModelFilter {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::All, "all", "すべて"),
        (Self::Installed, "installed", "導入済み"),
        (Self::NotInstalled, "not-installed", "未導入"),
    ];
}

/// The single primary action offered in the home hero card (at most one, none while busy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryAction {
    InstallServer,
    InstallComfy { resume: bool },
    UpdateComfy,
    StartAll,
    OpenDesk,
}

impl PrimaryAction {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::InstallServer => "サーバーを導入",
            Self::InstallComfy { resume: false } => "ComfyUI を導入",
            Self::InstallComfy { resume: true } => "続きから導入",
            Self::UpdateComfy => "ComfyUI を更新",
            Self::StartAll => "まとめて起動",
            Self::OpenDesk => "ブラウザで開く",
        }
    }

    #[must_use]
    pub const fn button_id(self) -> &'static str {
        match self {
            Self::InstallServer => "hero-install-server",
            Self::InstallComfy { .. } | Self::UpdateComfy => "hero-install-comfy",
            Self::StartAll => "start-all",
            Self::OpenDesk => "open-desk",
        }
    }
}

/// Update availability for the home hero card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateGate {
    Idle,
    CanUpdate,
    Busy,
}

/// Inputs used to decide the home hero card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroInput {
    pub comfy: Ready,
    pub server: Ready,
    pub board: Board,
    pub comfy_resume: bool,
    pub any_model: bool,
    pub update: UpdateGate,
}

/// Copy and single primary action for the home hero card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hero {
    pub title: &'static str,
    pub detail: &'static str,
    pub primary: Option<PrimaryAction>,
}

/// Short overall summary shown next to the two status dots in the header.
#[must_use]
pub const fn header_summary(comfy: Lamp, server: Lamp) -> &'static str {
    if matches!(comfy, Lamp::On) && matches!(server, Lamp::On) {
        return "稼働中";
    }
    if matches!(comfy, Lamp::Down | Lamp::Silent) || matches!(server, Lamp::Down | Lamp::Silent) {
        return "要確認";
    }
    if matches!(comfy, Lamp::Starting) || matches!(server, Lamp::Starting) {
        return "起動中";
    }
    if matches!(comfy, Lamp::On) || matches!(server, Lamp::On) {
        return "一部稼働";
    }
    "停止中"
}

/// Whether a model matches the selected filter.
#[must_use]
pub const fn matches_filter(filter: ModelFilter, standing: Standing) -> bool {
    match filter {
        ModelFilter::All => true,
        ModelFilter::Installed => matches!(standing, Standing::Installed),
        ModelFilter::NotInstalled => !matches!(standing, Standing::Installed),
    }
}

/// Whether the conditional update banner should appear at the top of the page.
/// Suppresses duplication on the Home tab when the hero card already owns initial server install.
#[must_use]
pub fn show_update_banner(updater: &Updater, tab: Tab) -> bool {
    if tab == Tab::Home
        && updater.doing == Doing::Nothing
        && updater.note.is_none()
        && updater.installed == crate::update::updater::Installed::Absent
        && updater
            .offer()
            .is_some_and(|taking| taking.launcher.is_none())
    {
        return false;
    }
    updater.doing != Doing::Nothing || updater.offer().is_some() || updater.note.is_some()
}

/// Decides the home hero card's title, detail, and single primary action.
#[must_use]
pub const fn home_hero(input: HeroInput) -> Hero {
    if matches!(input.update, UpdateGate::Busy) {
        return Hero {
            title: "更新を進めています",
            detail: "完了するまでしばらくお待ちください。",
            primary: None,
        };
    }
    if matches!(input.server, Ready::Absent) {
        return Hero {
            title: "サーバーが未導入です",
            detail: "image-desk サーバーを導入すると起動してブラウザで使えます。",
            primary: if matches!(input.update, UpdateGate::CanUpdate) {
                Some(PrimaryAction::InstallServer)
            } else {
                None
            },
        };
    }
    match input.comfy {
        Ready::Absent => Hero {
            title: if input.comfy_resume {
                "ComfyUI の導入が途中です"
            } else {
                "ComfyUI が未導入です"
            },
            detail: if input.any_model {
                "ComfyUI を導入すると起動して画像を生成できます。"
            } else {
                "導入の間に［モデル］タブでモデルを取得できます。"
            },
            primary: Some(PrimaryAction::InstallComfy {
                resume: input.comfy_resume,
            }),
        },
        Ready::Outdated => Hero {
            title: "ComfyUI の更新が必要です",
            detail: "ランチャーのバージョンに合わせて ComfyUI を更新してください。",
            primary: Some(PrimaryAction::UpdateComfy),
        },
        Ready::Installing => Hero {
            title: "ComfyUI を導入しています",
            detail: if input.any_model {
                "導入が終わるとまとめて起動できます。"
            } else {
                "完了を待つ間に［モデル］タブでモデルを取得できます。"
            },
            primary: None,
        },
        Ready::Busy => Hero {
            title: "処理中です",
            detail: "完了するまでしばらくお待ちください。",
            primary: None,
        },
        Ready::Startable | Ready::Going => {
            if input.board.can_open {
                Hero {
                    title: "稼働中・準備完了",
                    detail: if input.any_model {
                        "ブラウザで image-desk を開いて画像を生成できます。"
                    } else {
                        "ブラウザで開けます。画像を生成するには［モデル］タブでモデルを取得してください。"
                    },
                    primary: Some(PrimaryAction::OpenDesk),
                }
            } else if input.board.can_start_all {
                Hero {
                    title: if input.any_model {
                        "起動する準備ができています"
                    } else {
                        "起動できます（モデル未取得）"
                    },
                    detail: if input.any_model {
                        "ComfyUI とサーバーをまとめて起動します。"
                    } else {
                        "先に［モデル］タブでモデルを取得するとすぐ生成できます。"
                    },
                    primary: Some(PrimaryAction::StartAll),
                }
            } else if matches!(input.comfy, Ready::Going) && matches!(input.server, Ready::Going) {
                Hero {
                    title: "起動しています",
                    detail: "両方が稼働中になるとブラウザで開けます。",
                    primary: None,
                }
            } else {
                Hero {
                    title: "処理中です",
                    detail: "完了するまでしばらくお待ちください。",
                    primary: None,
                }
            }
        }
    }
}

/// Formats a model's idle size metadata without repeating identical total/remaining byte counts.
#[must_use]
pub fn model_size_meta(standing: Standing, total: u64, to_come: u64) -> String {
    match standing {
        Standing::Installed => amount(total),
        Standing::Absent if to_come == total => amount(total),
        Standing::Absent => format!("合計 {}（追加 {}）", amount(total), amount(to_come)),
        Standing::Partly => format!(
            "途中まで取得済み・残り {} / 合計 {}",
            amount(to_come),
            amount(total)
        ),
    }
}

/// Formats the loaded catalog summary counts, omitting zero-count optional categories
/// (while always showing the model count when everything else is empty).
#[must_use]
pub fn catalog_summary(models: usize, controlnets: usize, tools: usize, bundles: usize) -> String {
    let mut parts = Vec::with_capacity(4);
    if models > 0 || (controlnets == 0 && tools == 0 && bundles == 0) {
        parts.push(format!("モデル {models} 件"));
    }
    if controlnets > 0 {
        parts.push(format!("ControlNet {controlnets} 件"));
    }
    if tools > 0 {
        parts.push(format!("道具 {tools} 件"));
    }
    if bundles > 0 {
        parts.push(format!("機能セット {bundles} 件"));
    }
    format!("カタログ取得済み（{}）", parts.join("・"))
}

/// Formats a bundle's idle status and deduplicated tabular size metadata.
#[must_use]
pub fn bundle_meta(
    standing: Standing,
    installed: usize,
    total_entries: usize,
    total_bytes: u64,
    to_come_bytes: u64,
    missing_nodes: usize,
) -> String {
    match standing {
        Standing::Installed if missing_nodes == 0 => {
            format!("導入済み・合計 {}", amount(total_bytes))
        }
        Standing::Installed => {
            format!(
                "一部導入（ノード未導入 {missing_nodes} 件）・合計 {}",
                amount(total_bytes)
            )
        }
        Standing::Partly => {
            if to_come_bytes > 0 {
                format!(
                    "一部導入 ({installed}/{total_entries})・合計 {}（残り {}）",
                    amount(total_bytes),
                    amount(to_come_bytes)
                )
            } else {
                format!(
                    "一部導入 ({installed}/{total_entries})・合計 {}",
                    amount(total_bytes)
                )
            }
        }
        Standing::Absent => {
            if to_come_bytes < total_bytes {
                format!(
                    "未導入・合計 {}（残り {}）",
                    amount(total_bytes),
                    amount(to_come_bytes)
                )
            } else {
                format!("未導入・合計 {}", amount(total_bytes))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use semver::Version;

    use super::*;
    use crate::{
        server::board::board,
        update::{
            release::{Latest, Os, Program},
            updater::{Installed, Known, Line},
        },
    };

    #[test]
    fn header_summary_reflects_combined_lamp_states() {
        assert_eq!(header_summary(Lamp::On, Lamp::On), "稼働中", "both running");
        assert_eq!(
            header_summary(Lamp::Down, Lamp::On),
            "要確認",
            "comfy crashed"
        );
        assert_eq!(
            header_summary(Lamp::On, Lamp::Silent),
            "要確認",
            "server silent"
        );
        assert_eq!(
            header_summary(Lamp::Starting, Lamp::Off),
            "起動中",
            "starting"
        );
        assert_eq!(
            header_summary(Lamp::On, Lamp::Off),
            "一部稼働",
            "only one running"
        );
        assert_eq!(
            header_summary(Lamp::Off, Lamp::Off),
            "停止中",
            "both stopped"
        );
    }

    #[test]
    fn model_filter_partitions_installed_and_not_installed() {
        for standing in [Standing::Absent, Standing::Partly, Standing::Installed] {
            assert!(
                matches_filter(ModelFilter::All, standing),
                "all includes {standing:?}"
            );
        }
        assert!(
            matches_filter(ModelFilter::Installed, Standing::Installed),
            "installed matches installed"
        );
        assert!(
            !matches_filter(ModelFilter::Installed, Standing::Absent),
            "installed excludes absent"
        );
        assert!(
            !matches_filter(ModelFilter::Installed, Standing::Partly),
            "installed excludes partly"
        );
        assert!(
            matches_filter(ModelFilter::NotInstalled, Standing::Absent),
            "not-installed includes absent"
        );
        assert!(
            matches_filter(ModelFilter::NotInstalled, Standing::Partly),
            "not-installed includes partly"
        );
        assert!(
            !matches_filter(ModelFilter::NotInstalled, Standing::Installed),
            "not-installed excludes installed"
        );
    }

    #[test]
    fn update_banner_shows_only_when_action_or_result_needs_attention() {
        let mut updater = Updater::new(Version::new(0, 1, 5), Os::Windows);
        updater.installed = Installed::Version(Version::new(0, 2, 0));
        updater.launcher = Some(Known::Found(Latest::Release(Version::new(0, 1, 5))));
        updater.server = Some(Known::Found(Latest::Release(Version::new(0, 2, 0))));
        assert!(
            !show_update_banner(&updater, Tab::Home),
            "hidden when everything is up to date"
        );

        updater.launcher = Some(Known::Found(Latest::Release(Version::new(0, 1, 6))));
        assert!(
            show_update_banner(&updater, Tab::Home),
            "shown when a newer release is offered"
        );

        updater.launcher = Some(Known::Found(Latest::Release(Version::new(0, 1, 5))));
        updater.doing = Doing::Failed("network error".to_owned());
        assert!(
            show_update_banner(&updater, Tab::Home),
            "shown on update failure"
        );

        updater.doing = Doing::Nothing;
        updater.note = Some(Line {
            text: "updated".to_owned(),
            failed: false,
        });
        assert!(
            show_update_banner(&updater, Tab::Home),
            "shown for previous update note"
        );

        // Initial server install on Home is handled by the hero card, avoiding duplicate banners.
        updater.note = None;
        updater.installed = Installed::Absent;
        assert!(
            !show_update_banner(&updater, Tab::Home),
            "suppressed on Home when hero card offers server install"
        );
        assert!(
            show_update_banner(&updater, Tab::Models),
            "still shown on other tabs when server is absent"
        );
    }

    #[test]
    fn home_hero_picks_at_most_one_primary_action_by_state() {
        let b = board(Ready::Absent, Ready::Absent, false, false);
        let hero = home_hero(HeroInput {
            comfy: Ready::Absent,
            server: Ready::Absent,
            board: b,
            comfy_resume: false,
            any_model: false,
            update: UpdateGate::CanUpdate,
        });
        assert_eq!(
            hero.primary,
            Some(PrimaryAction::InstallServer),
            "server install comes first"
        );

        let b = board(Ready::Absent, Ready::Startable, false, false);
        let hero = home_hero(HeroInput {
            comfy: Ready::Absent,
            server: Ready::Startable,
            board: b,
            comfy_resume: true,
            any_model: false,
            update: UpdateGate::Idle,
        });
        assert_eq!(
            hero.primary,
            Some(PrimaryAction::InstallComfy { resume: true }),
            "resume comfy install"
        );

        let b = board(Ready::Outdated, Ready::Startable, true, false);
        let hero = home_hero(HeroInput {
            comfy: Ready::Outdated,
            server: Ready::Startable,
            board: b,
            comfy_resume: false,
            any_model: true,
            update: UpdateGate::Idle,
        });
        assert_eq!(
            hero.primary,
            Some(PrimaryAction::UpdateComfy),
            "update outdated comfy"
        );

        let b = board(Ready::Startable, Ready::Startable, true, false);
        let hero = home_hero(HeroInput {
            comfy: Ready::Startable,
            server: Ready::Startable,
            board: b,
            comfy_resume: false,
            any_model: true,
            update: UpdateGate::Idle,
        });
        assert_eq!(
            hero.primary,
            Some(PrimaryAction::StartAll),
            "start both when ready"
        );

        let b = board(Ready::Going, Ready::Going, true, true);
        let hero = home_hero(HeroInput {
            comfy: Ready::Going,
            server: Ready::Going,
            board: b,
            comfy_resume: false,
            any_model: true,
            update: UpdateGate::Idle,
        });
        assert_eq!(
            hero.primary,
            Some(PrimaryAction::OpenDesk),
            "open desk when both answer"
        );

        let b = board(Ready::Installing, Ready::Startable, false, false);
        let hero = home_hero(HeroInput {
            comfy: Ready::Installing,
            server: Ready::Startable,
            board: b,
            comfy_resume: false,
            any_model: false,
            update: UpdateGate::Idle,
        });
        assert_eq!(hero.primary, None, "no primary while installing");

        let b = board(Ready::Startable, Ready::Startable, true, false);
        let hero = home_hero(HeroInput {
            comfy: Ready::Startable,
            server: Ready::Startable,
            board: b,
            comfy_resume: false,
            any_model: true,
            update: UpdateGate::Busy,
        });
        assert_eq!(hero.primary, None, "no primary while update is busy");
    }

    #[test]
    fn model_size_meta_avoids_repeating_identical_total_and_remaining() {
        let gb = 6_460_000_000;
        let half = 3_200_000_000;
        assert_eq!(
            model_size_meta(Standing::Absent, gb, gb),
            "6.46 GB",
            "absent with no shared files shows single size"
        );
        assert_eq!(
            model_size_meta(Standing::Absent, gb, half),
            "合計 6.46 GB（追加 3.20 GB）",
            "absent with shared files shows total and remaining"
        );
        assert_eq!(
            model_size_meta(Standing::Partly, gb, half),
            "途中まで取得済み・残り 3.20 GB / 合計 6.46 GB",
            "partly shows remaining and total"
        );
        assert_eq!(
            model_size_meta(Standing::Installed, gb, 0),
            "6.46 GB",
            "installed shows single size"
        );
    }

    #[test]
    fn update_banner_shows_while_fetching_update() {
        let mut updater = Updater::new(Version::new(0, 1, 5), Os::Windows);
        updater.doing = Doing::Unpacking(Program::Server);
        assert!(
            show_update_banner(&updater, Tab::Home),
            "shown while update is active"
        );
    }

    #[test]
    fn bundle_meta_formats_status_and_sizes_without_duplication() {
        let total = 7_500_000_000;
        let rem = 2_500_000_000;
        assert_eq!(
            bundle_meta(Standing::Absent, 0, 3, total, total, 0),
            "未導入・合計 7.50 GB",
            "absent with no shared files"
        );
        assert_eq!(
            bundle_meta(Standing::Absent, 0, 3, total, rem, 0),
            "未導入・合計 7.50 GB（残り 2.50 GB）",
            "absent with shared files already present"
        );
        assert_eq!(
            bundle_meta(Standing::Partly, 2, 4, total, rem, 0),
            "一部導入 (2/4)・合計 7.50 GB（残り 2.50 GB）",
            "partly installed"
        );
        assert_eq!(
            bundle_meta(Standing::Installed, 3, 3, total, 0, 0),
            "導入済み・合計 7.50 GB",
            "fully installed"
        );
        assert_eq!(
            bundle_meta(Standing::Installed, 1, 1, total, 0, 2),
            "一部導入（ノード未導入 2 件）・合計 7.50 GB",
            "models present but optional nodes missing"
        );
    }

    #[test]
    fn catalog_summary_includes_present_controlnets_tools_and_bundles() {
        assert_eq!(
            catalog_summary(1, 0, 0, 0),
            "カタログ取得済み（モデル 1 件）"
        );
        assert_eq!(
            catalog_summary(2, 0, 1, 0),
            "カタログ取得済み（モデル 2 件・道具 1 件）"
        );
        assert_eq!(
            catalog_summary(2, 3, 1, 2),
            "カタログ取得済み（モデル 2 件・ControlNet 3 件・道具 1 件・機能セット 2 件）"
        );
        assert_eq!(
            catalog_summary(0, 2, 1, 2),
            "カタログ取得済み（ControlNet 2 件・道具 1 件・機能セット 2 件）"
        );
        assert_eq!(
            catalog_summary(0, 0, 0, 0),
            "カタログ取得済み（モデル 0 件）"
        );
    }
}
