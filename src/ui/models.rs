//! The window's group of the models: the single local `catalog.yaml` fetched from the default
//! Hugging Face URL (or a custom URL) and editable locally, followed by the models by family and
//! the tools, each with how it stands in the models folder, its size and the room it takes,
//! fetched, stopped and removed one by one, and the room left on the drive.

use std::{path::PathBuf, sync::Arc, time::Instant};

use gpui::{
    Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use image_desk_catalog::{Entry, Family, Operation};

use super::{
    Launcher,
    theme::{FS_BODY, FS_SM, RADIUS_SM, SP_1, SP_2, SP_3},
    widgets::{button, field, group, note, progress, row, text, trouble},
};
use crate::{
    fetch::Why,
    machine::Outcome,
    models::{
        catalogs::{self, DEFAULT_CATALOG_URL, LocalState},
        download::{Event, Job},
        plan::{Removal, standing, to_come, total, wants},
        queue::{Asked, amount, role_name},
        shelf::{self, Held, Shelf, place},
    },
    server::settings as server,
};

/// What the window says the models are, while none is there.
pub const MODELS_NOTE: &str = "カタログを取得し、選んだモデルのファイル一式を配布元から取得してインストール先の models に置きます。ComfyUI が入っていなくても取得できます。";

/// What a family is called.
fn family_name(family: Family) -> &'static str {
    match family {
        Family::Sdxl => "SDXL",
        Family::Anima => "Anima",
        Family::Krea2 => "Krea 2",
        Family::MossImage => "MOSS-Image",
        Family::MinimaxH3Image => "MiniMax H3-Image",
        Family::PH3Image => "P-Image-OSS",
        Family::QwenImage21 => "Qwen-Image 2.1",
    }
}

/// What is said above the tools of the catalog.
const TOOLS_HEADING: &str = "道具（2 倍化・背景の切り抜き）";

/// What a tool is said to do, after its name.
const fn does(operation: Operation) -> &'static str {
    match operation {
        Operation::Upscale => "2 倍化",
        Operation::Cutout => "背景の切り抜き",
    }
}

/// What is said above the models of a family: its name, and of one that edits pictures, so.
fn family_heading(family: Family) -> String {
    let name = family_name(family);
    if family.edits() {
        format!("{name}（加工）")
    } else {
        name.to_owned()
    }
}

/// The families, in the order the catalog's are listed: those that draw first, those that edit
/// after.
fn families_in_order() -> impl Iterator<Item = Family> {
    let (edit, draw): (Vec<_>, Vec<_>) = FAMILIES.into_iter().partition(|family| family.edits());
    draw.into_iter().chain(edit)
}

const FAMILIES: [Family; 7] = [
    Family::Sdxl,
    Family::Anima,
    Family::Krea2,
    Family::MossImage,
    Family::MinimaxH3Image,
    Family::PH3Image,
    Family::QwenImage21,
];

/// A model whose removal the user is asked about: its id, and what goes and what stays.
pub(super) struct Removing {
    pub id: String,
    pub removal: Removal,
}

impl Launcher {
    /// The models folder in the install folder.
    pub(super) fn models_folder(&self) -> PathBuf {
        self.layout().models()
    }

    /// The folder of the settings file, where `catalog.yaml` is kept.
    fn settings_folder(&self) -> PathBuf {
        self.places
            .settings
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default()
    }

    /// The local `catalog.yaml` path.
    pub(super) fn catalog_path(&self) -> PathBuf {
        catalogs::local_path(&self.settings_folder())
    }

    /// Loads the local `catalog.yaml`, refreshes the models folder view, and updates the server
    /// settings file.
    pub(super) fn load_local_catalog(&mut self) {
        let path = self.catalog_path();
        (self.catalog, self.catalog_state) = catalogs::load_local(&path);
        if let LocalState::Failed(why) = &self.catalog_state {
            let line = format!("== catalog {}: {}", path.display(), why.full);
            if self.logged.insert(line.clone()) {
                self.note_models(&[line]);
            }
        }
        self.look_at_models();
        self.tell_server();
    }

    /// Writes `lines` into the log of the models.
    fn note_models(&self, lines: &[String]) {
        let log = self.models_log();
        let written = crate::logging::open(&log).and_then(|mut file| {
            lines.iter().try_for_each(|line| {
                std::io::Write::write_all(&mut file, format!("{line}\n").as_bytes())
            })
        });
        if let Err(error) = written {
            tracing::warn!("{}: {error}", log.display());
        }
    }

    /// What the launcher tells the server in its settings file: the ComfyUI it manages, the local
    /// catalog file (when valid), the models folder of the install folder and the LLM of the
    /// settings.
    pub(super) fn told(&self) -> server::Told {
        let catalogs = if self.catalog_state == LocalState::Loaded {
            vec![self.catalog_path().display().to_string()]
        } else {
            Vec::new()
        };
        server::Told {
            comfyui: format!("http://127.0.0.1:{}", self.settings.comfyui_port),
            catalogs,
            models: self.models_folder().display().to_string(),
            llm: self.settings.llm.as_ref().map(crate::settings::Llm::told),
        }
    }

    /// Writes into the server's settings file what the launcher tells it, unless the file tells
    /// it already.
    pub(super) fn tell_server(&mut self) {
        let told = self.told();
        let path = &self.places.server_settings;
        self.server_trouble = match server::write(path, &told) {
            Ok(written) => {
                if written {
                    // the key of the LLM is not written down here
                    tracing::info!("the server is told {told:?} in {}", path.display());
                }
                None
            }
            Err(why) => {
                tracing::warn!("the server's settings are not written: {why}");
                Some(format!(
                    "サーバーの設定ファイルを書き換えられませんでした。直すと次の変更のときに書き込みます: {why}"
                ))
            }
        };
    }

    /// Looks at what the models folder holds, and at the room left on its drive.
    pub(super) fn look_at_models(&mut self) {
        let models = self.models_folder();
        self.shelf = Shelf::look(&models, &self.catalog);
        self.free = self.machine.free(&models);
    }

    /// Fetches the catalog from the typed URL (or the default Hugging Face URL when empty).
    /// When `catalog.yaml` already exists locally, asks for overwrite confirmation first.
    pub(super) fn fetch_typed_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.catalog_fetching {
            return;
        }
        let typed = self.catalog_field.read(cx).text().to_owned();
        let url = match catalogs::resolve_url(&typed) {
            Ok(url) => url,
            Err(short) => {
                self.catalog_trouble = Some(Why {
                    short,
                    full: String::new(),
                });
                window.focus(&self.catalog_field.focus_handle(cx), cx);
                cx.notify();
                return;
            }
        };
        self.catalog_trouble = None;
        if self.catalog_path().exists() {
            self.confirming_catalog = Some(url);
            cx.notify();
            return;
        }
        self.start_fetch_catalog(url, cx);
    }

    /// Downloads the catalog from `url`, validates it, saves it to `catalog.yaml`, and reloads.
    fn start_fetch_catalog(&mut self, url: String, cx: &mut Context<Self>) {
        if self.catalog_fetching {
            return;
        }
        self.catalog_fetching = true;
        self.confirming_catalog = None;
        self.catalog_trouble = None;
        cx.notify();

        let (send, read) = async_channel::bounded(1);
        self.machine.read(
            url.clone(),
            Box::new(move |result| {
                let _ = send.try_send(result);
            }),
        );
        cx.spawn(async move |this, cx| {
            if let Ok(result) = read.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.catalog_fetching = false;
                    match result {
                        Ok(text) => match catalogs::parse_downloaded(&text) {
                            Ok(_) => {
                                let path = this.catalog_path();
                                match catalogs::save_local(&path, &text) {
                                    Ok(()) => {
                                        tracing::info!("catalog saved to {}", path.display());
                                        this.catalog_trouble = None;
                                        this.load_local_catalog();
                                    }
                                    Err(why) => {
                                        this.record_catalog_trouble(&url, why);
                                    }
                                }
                            }
                            Err(why) => {
                                this.record_catalog_trouble(&url, why);
                            }
                        },
                        Err(why) => {
                            let why = Why {
                                short: format!("カタログを取得できませんでした。{}", why.short),
                                full: why.full,
                            };
                            this.record_catalog_trouble(&url, why);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Records a catalog fetch/validation/save error and appends its details to `models.log`.
    fn record_catalog_trouble(&mut self, url: &str, why: Why) {
        if !why.full.is_empty() {
            let line = format!("== catalog {url}: {}", why.full);
            if self.logged.insert(line.clone()) {
                self.note_models(&[line]);
            }
        }
        self.catalog_trouble = Some(why);
    }

    /// Reloads the local `catalog.yaml` from disk (e.g. after manual edits).
    fn reload_local_catalog(&mut self, cx: &mut Context<Self>) {
        self.catalog_trouble = None;
        self.confirming_catalog = None;
        self.load_local_catalog();
        cx.notify();
    }

    /// Asks for the model of `id`: it is fetched at once, or once those before it are, if there
    /// is room for it and for them on the drive.
    fn fetch_model(&mut self, id: &str, cx: &mut Context<Self>) {
        self.look_at_models();
        let Some(model) = self.catalog.entry(id) else {
            return;
        };
        let busy: Vec<Entry<'_>> = self
            .queue
            .busy_ids()
            .into_iter()
            .filter_map(|busy| self.catalog.entry(busy))
            .chain([model])
            .collect();
        let need = to_come(&self.catalog, busy, &self.shelf);
        if let Ok(free) = self.free
            && need > free
        {
            self.queue.refuse(
                id,
                format!(
                    "空き容量が足りません: 取得に {} 要りますが、空きは {} です（{}）",
                    amount(need),
                    amount(free),
                    self.models_folder().display()
                ),
            );
            cx.notify();
            return;
        }
        if let Err(why) = shelf::ask(&self.models_folder(), id) {
            self.queue
                .refuse(id, format!("取得を始められませんでした: {why}"));
            cx.notify();
            return;
        }
        tracing::info!("model {id} asked for");
        if self.queue.ask(id) == Asked::Now {
            self.begin_fetch(id.to_owned(), cx);
        }
        self.look_at_models();
        cx.notify();
    }

    /// Fetches the model of `id`, which is its turn.
    fn begin_fetch(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(model) = self.catalog.entry(&id) else {
            return;
        };
        let job = Job {
            wants: wants(&self.catalog, model),
            id,
            models: self.models_folder(),
            log: self.models_log(),
        };
        tracing::info!("model {} is fetched into {}", job.id, job.models.display());
        self.queue.begin(&job);
        self.fetch_generation += 1;
        let generation = self.fetch_generation;
        let (send, events) = async_channel::unbounded::<Event>();
        super::heed_bursts(cx, events, move |this, event, cx| {
            if this.fetch_generation == generation {
                this.heed_fetch(&event, cx);
                cx.notify();
            }
        });
        self.fetching = Some(self.machine.fetch(
            job,
            Arc::new(move |event| {
                let _ = send.try_send(event);
            }),
        ));
        self.tick(cx);
    }

    fn heed_fetch(&mut self, event: &Event, cx: &mut Context<Self>) {
        self.queue.apply(event, Instant::now());
        match event {
            Event::Placed => self.look_at_models(),
            Event::Ended(outcome) => {
                tracing::info!("fetch ended: {outcome:?}");
                self.fetching = None;
                let ended = self.queue.going_id().map(str::to_owned);
                let mut next = self.queue.ended(outcome);
                self.look_at_models();
                // a model nothing of which came is not asked for any more
                if let Some(model) = ended.as_deref().and_then(|id| self.catalog.entry(id))
                    && self.shelf.asked(model.id)
                    && model
                        .files
                        .iter()
                        .all(|used| self.shelf.held(&used.path) == Held::Missing)
                {
                    let _ = shelf::unask(&self.models_folder(), model.id);
                    self.look_at_models();
                }
                // a model removed from the catalog meanwhile is passed over
                while let Some(id) = next.take() {
                    if self.catalog.entry(&id).is_some() {
                        self.begin_fetch(id, cx);
                    } else {
                        next = self.queue.ended(&Outcome::Stopped);
                    }
                }
            }
            Event::File(_) | Event::Checking { .. } | Event::Fetched(_) | Event::Waiting { .. } => {
            }
        }
    }

    /// Stops the fetch of the model of `id`, or takes it out of its turn.
    fn stop_model(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.queue.stop(id)
            && let Some(fetching) = &self.fetching
        {
            tracing::info!("fetch of {id} asked to stop");
            fetching.stop();
        }
        cx.notify();
    }

    /// Asks whether to remove the model of `id`, telling what goes and what stays.
    fn ask_remove(&mut self, id: &str, cx: &mut Context<Self>) {
        self.look_at_models();
        let Some(model) = self.catalog.entry(id) else {
            return;
        };
        let busy = self.queue.busy_ids();
        self.removing = Some(Removing {
            id: id.to_owned(),
            removal: crate::models::plan::removal(&self.catalog, &[model], &self.shelf, &busy),
        });
        cx.notify();
    }

    /// Removes the model asked about, as the user agreed to.
    fn remove_model(&mut self, cx: &mut Context<Self>) {
        let Some(Removing { id, removal }) = self.removing.take() else {
            return;
        };
        if self.queue.busy(&id) {
            return;
        }
        let paths: Vec<&str> = removal.gone.iter().map(|want| want.path.as_str()).collect();
        tracing::info!("model {id} removed: {paths:?}");
        if let Err(why) = shelf::remove(&self.models_folder(), &paths, &[&id]) {
            self.queue
                .refuse(&id, format!("削除できませんでした: {why}"));
        }
        self.look_at_models();
        cx.notify();
    }

    pub(super) fn models_group(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let any_there = self.catalog.entries().any(|model| {
            standing(model, &self.shelf) != crate::models::plan::Standing::Absent
                || self.queue.busy(model.id)
        });
        let free = match &self.free {
            Ok(free) => format!("インストール先の空き {}", amount(*free)),
            Err(why) => format!("インストール先の空きを調べられません: {why}"),
        };
        let catalog_part = self.catalog_part(theme, window, cx);
        let families: Vec<_> = families_in_order()
            .filter_map(|family| {
                let models: Vec<Entry<'_>> = self
                    .catalog
                    .models
                    .iter()
                    .filter(|model| model.family == family)
                    .map(Entry::from)
                    .collect();
                (!models.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(SP_3)
                        .child(subheading(theme, &family_heading(family)))
                        .children(
                            models
                                .into_iter()
                                .map(|model| self.model_item(model, theme, cx)),
                        )
                })
            })
            .collect();
        let tools_part = self.tools_part(theme, cx);
        group(theme, "models", "モデル")
            .when(!any_there, |group| group.child(note(theme, MODELS_NOTE)))
            .child(
                div()
                    .id("models-free")
                    .debug_selector(|| "models-free".to_owned())
                    .text_size(FS_SM)
                    .line_height(gpui::relative(1.5))
                    .text_color(theme.muted)
                    .child(text(free)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SP_3 + SP_2)
                    .child(catalog_part)
                    .children(families)
                    .children(tools_part),
            )
    }

    /// The catalog section: URL field (empty = default HF catalog) + fetch button, overwrite
    /// confirmation when `catalog.yaml` already exists, and open/reload buttons once downloaded.
    fn catalog_part(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let local_exists = self.catalog_state != LocalState::Absent;
        let can_fetch = !self.catalog_fetching;
        let fetch_label = if self.catalog_fetching {
            "取得中…"
        } else if local_exists {
            "再取得"
        } else {
            "カタログを取得"
        };
        let input_row = row()
            .child(
                field(
                    theme,
                    "catalog",
                    self.catalog_field.focus_handle(cx).is_focused(window),
                )
                .flex_grow(1.)
                .flex_basis(px(220.))
                .child(self.catalog_field.clone()),
            )
            .child(
                button(theme, "fetch-catalog", fetch_label, can_fetch).when(can_fetch, |b| {
                    b.on_click(
                        cx.listener(|this, _, window, cx| this.fetch_typed_catalog(window, cx)),
                    )
                }),
            );

        let confirm = self
            .confirming_catalog
            .as_ref()
            .map(|url| self.confirm_catalog_overwrite(url, theme, cx));

        div()
            .flex()
            .flex_col()
            .gap(SP_2)
            .child(subheading(theme, "カタログ"))
            .child(input_row)
            .children(confirm)
            .children(self.catalog_fetch_trouble(theme, cx))
            .child(self.catalog_status(theme, cx))
    }

    /// Status line and open/reload controls for the local `catalog.yaml`.
    fn catalog_status(&self, theme: &super::Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let path_str = self.catalog_path().display().to_string();
        match &self.catalog_state {
            LocalState::Absent => div()
                .flex()
                .flex_col()
                .gap(SP_1)
                .child(note_line(
                    theme,
                    format!("既定のカタログ: {DEFAULT_CATALOG_URL}"),
                ))
                .into_any_element(),
            LocalState::Loaded => {
                let summary = if self.catalog.tools.is_empty() {
                    format!("取得済み（モデル {} 件）", self.catalog.models.len())
                } else {
                    format!(
                        "取得済み（モデル {} 件・道具 {} 件）",
                        self.catalog.models.len(),
                        self.catalog.tools.len()
                    )
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(SP_2)
                    .child(note_line(theme, summary))
                    .child(
                        row()
                            .child(path_box(theme, "catalog-path", &path_str))
                            .child(button(theme, "open-catalog", "YAML を開く", true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.machine.open(&this.catalog_path(), cx);
                                }),
                            ))
                            .child(
                                button(
                                    theme,
                                    "reload-catalog",
                                    "再読み込み",
                                    !self.catalog_fetching,
                                )
                                .when(
                                    !self.catalog_fetching,
                                    |b| {
                                        b.on_click(cx.listener(|this, _, _, cx| {
                                            this.reload_local_catalog(cx);
                                        }))
                                    },
                                ),
                            ),
                    )
                    .into_any_element()
            }
            LocalState::Failed(why) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(SP_2)
                .child(trouble(
                    theme,
                    "catalog-local",
                    format!("{}（詳しくはログ）", why.short),
                ))
                .child(path_box(theme, "catalog-path", &path_str))
                .child(
                    row()
                        .child(button(theme, "open-catalog", "YAML を開く", true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.machine.open(&this.catalog_path(), cx);
                            }),
                        ))
                        .child(
                            button(
                                theme,
                                "reload-catalog",
                                "再読み込み",
                                !self.catalog_fetching,
                            )
                            .when(!self.catalog_fetching, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.reload_local_catalog(cx);
                                }))
                            }),
                        )
                        .child(
                            button(theme, "catalog-local-log", "ログを開く", true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.machine.open(&this.models_log(), cx);
                                }),
                            ),
                        ),
                )
                .into_any_element(),
        }
    }

    /// Error message (and optional log button) for the last catalog URL input or download attempt.
    fn catalog_fetch_trouble(
        &self,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let why = self.catalog_trouble.as_ref()?;
        if why.full.is_empty() {
            return Some(trouble(theme, "catalog", why.short.clone()).into_any_element());
        }
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(SP_1)
                .child(trouble(
                    theme,
                    "catalog",
                    format!("{}（詳しくはログ）", why.short),
                ))
                .child(
                    button(theme, "catalog-log", "ログを開く", true).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.machine.open(&this.models_log(), cx);
                        },
                    )),
                )
                .into_any_element(),
        )
    }

    /// Confirmation panel before overwriting an existing local `catalog.yaml`.
    fn confirm_catalog_overwrite(
        &self,
        url: &str,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let url_owned = url.to_owned();
        let path = self.catalog_path().display().to_string();
        div()
            .id("confirm-catalog-overwrite")
            .debug_selector(|| "confirm-catalog-overwrite".to_owned())
            .role(Role::Group)
            .aria_label("カタログ上書きの確認")
            .flex()
            .flex_col()
            .gap(SP_3)
            .px(SP_3)
            .py(SP_3)
            .border_1()
            .border_color(theme.border)
            .rounded(RADIUS_SM)
            .bg(theme.surface_raised)
            .text_size(FS_SM)
            .line_height(gpui::relative(1.5))
            .child(text(
                "現在の catalog.yaml を上書きして再取得しますか？ 手動で編集した内容は失われます。",
            ))
            .child(
                div()
                    .text_color(theme.muted)
                    .child(text(format!("保存先: {path}"))),
            )
            .child(
                row()
                    .child(
                        button(theme, "catalog-overwrite-go", "上書きして取得", true).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.start_fetch_catalog(url_owned.clone(), cx);
                            }),
                        ),
                    )
                    .child(
                        button(theme, "catalog-overwrite-cancel", "やめる", true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.confirming_catalog = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
    }

    /// The tools of the catalog under their heading, installed as the models are; none when the
    /// catalog has none.
    fn tools_part(&self, theme: &super::Theme, cx: &mut Context<Self>) -> Option<gpui::Div> {
        (!self.catalog.tools.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(SP_3)
                .child(subheading(theme, TOOLS_HEADING))
                .children(
                    self.catalog
                        .tools
                        .iter()
                        .map(|tool| self.model_item(Entry::from(tool), theme, cx)),
                )
        })
    }

    /// A model or a tool: its name (and what a tool does) and buttons, how it stands, how far it
    /// has come, why it failed, and the question before it is removed.
    fn model_item(
        &self,
        model: Entry<'_>,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = model.id.to_owned();
        let name = match model.tool {
            Some(kind) => format!("{}（{}）", model.name, does(kind.operation())),
            None => model.name.to_owned(),
        };
        let standing = standing(model, &self.shelf);
        let state = self.queue.state(&id, standing);
        let detail = self.queue.detail(
            &id,
            standing,
            total(&self.catalog, model),
            to_come(&self.catalog, [model], &self.shelf),
            Instant::now(),
        );
        let line = format!("{state}・{detail}");
        let (can_fetch, can_stop, can_remove) = (
            self.queue.can_fetch(&id, standing),
            self.queue.can_stop(&id),
            self.queue.can_remove(&id, standing) && self.removing.is_none(),
        );
        let fetch = button(
            theme,
            &format!("fetch-{id}"),
            self.queue.fetch_label(&id, standing),
            can_fetch,
        )
        .when(can_fetch, |b| {
            let id = id.clone();
            b.on_click(cx.listener(move |this, _, _, cx| this.fetch_model(&id, cx)))
        });
        let stop = button(theme, &format!("stop-{id}"), "中止", can_stop).when(can_stop, |b| {
            let id = id.clone();
            b.on_click(cx.listener(move |this, _, _, cx| this.stop_model(&id, cx)))
        });
        let remove =
            button(theme, &format!("remove-{id}"), "削除", can_remove).when(can_remove, |b| {
                let id = id.clone();
                b.on_click(cx.listener(move |this, _, _, cx| this.ask_remove(&id, cx)))
            });
        let confirm = self
            .removing
            .as_ref()
            .filter(|asked| asked.id == id)
            .map(|asked| self.confirm_remove(&name, asked, theme, cx));
        div()
            .id(SharedString::from(format!("model-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("model-{id}")
            })
            .role(Role::Group)
            .aria_label(format!("{name}: {line}"))
            .flex()
            .flex_col()
            .gap(SP_1)
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(gpui::relative(1.5))
                            .child(text(name.clone())),
                    )
                    .child(row().child(fetch).child(stop).child(remove)),
            )
            .child(
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("model-detail-{id}")
                    })
                    .text_size(FS_SM)
                    .line_height(gpui::relative(1.5))
                    .text_color(theme.muted)
                    .child(text(line)),
            )
            .children(
                self.queue
                    .progress(&id)
                    .map(|done| progress(theme, &format!("model-{id}"), done)),
            )
            .children(self.model_trouble(&id, theme, cx))
            .children(confirm)
    }

    /// Why the last fetch of the model of `id` failed or could not begin: a failure of a fetch
    /// in a few words, with the button that opens the log which has it in full.
    fn model_trouble(
        &self,
        id: &str,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let why = self.queue.trouble(id)?;
        if !why.logged {
            return Some(
                trouble(theme, &format!("model-{id}"), why.text.clone()).into_any_element(),
            );
        }
        // the line wraps on its own, the button under it
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(SP_1)
                .child(trouble(
                    theme,
                    &format!("model-{id}"),
                    format!("{}（詳しくはログ）", why.text),
                ))
                .child(
                    button(theme, &format!("model-log-{id}"), "ログを開く", true).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.machine.open(&this.models_log(), cx);
                        }),
                    ),
                )
                .into_any_element(),
        )
    }

    /// The log the fetches of models write what they did and their failures in full to.
    fn models_log(&self) -> PathBuf {
        self.layout().logs().join("models.log")
    }

    /// The question before a model is removed: what goes, what stays and who needs it, and the
    /// two answers.
    fn confirm_remove(
        &self,
        name: &str,
        asked: &Removing,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let answers = row()
            .child(
                button(theme, "remove-go", "削除する", true)
                    .on_click(cx.listener(|this, _, _, cx| this.remove_model(cx))),
            )
            .child(
                button(theme, "remove-cancel", "やめる", true).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.removing = None;
                        cx.notify();
                    },
                )),
            );
        self.question(
            theme,
            "confirm-remove",
            "モデルの削除の確認",
            format!("{name} を削除しますか？"),
            &asked.removal,
        )
        .child(answers)
    }

    /// A question before files of models go: what goes and what stays, each by its role and
    /// path, a file that stays with the models that need it; its answers follow.
    fn question(
        &self,
        theme: &super::Theme,
        id: &'static str,
        label: &'static str,
        question: String,
        removal: &Removal,
    ) -> gpui::Stateful<gpui::Div> {
        let models = self.models_folder();
        let line = |text_: String| div().text_color(theme.muted).child(text(text_));
        let title = |title: &str| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text(title.to_owned()))
        };
        let gone: Vec<_> = if removal.gone.is_empty() {
            vec![line("なし".to_owned())]
        } else {
            removal
                .gone
                .iter()
                .map(|want| {
                    line(format!(
                        "{}: {}",
                        role_name(want.role),
                        place(&models, &want.path).display()
                    ))
                })
                .collect()
        };
        let kept: Vec<_> = removal
            .kept
            .iter()
            .map(|(want, by)| {
                line(format!(
                    "{}: {}（{} が使います）",
                    role_name(want.role),
                    place(&models, &want.path).display(),
                    by.join("・")
                ))
            })
            .collect();
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Group)
            .aria_label(label)
            .flex()
            .flex_col()
            .gap(SP_3)
            .px(SP_3)
            .py(SP_3)
            .border_1()
            .border_color(theme.border)
            .rounded(RADIUS_SM)
            .bg(theme.surface_raised)
            .text_size(FS_SM)
            .line_height(gpui::relative(1.5))
            .child(text(question))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(title("消える物"))
                    .children(gone),
            )
            .when(!kept.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .child(title("残る物"))
                        .children(kept),
                )
            })
    }
}

/// A heading within a group: body-sm, semibold, muted.
fn subheading(theme: &super::Theme, title: &str) -> impl IntoElement + use<> {
    div()
        .id(SharedString::from(format!("subheading-{title}")))
        .role(Role::Heading)
        .text_size(FS_SM)
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(gpui::relative(1.5))
        .text_color(theme.muted)
        .child(text(title.to_owned()))
}

/// A quiet line: body-sm, muted.
fn note_line(theme: &super::Theme, said: String) -> impl IntoElement + use<> {
    div()
        .text_size(FS_SM)
        .line_height(gpui::relative(1.5))
        .text_color(theme.muted)
        .child(text(said))
}

/// A long value in full, wrapped: a path or an address.
fn path_box(theme: &super::Theme, id: &str, value: &str) -> impl IntoElement + use<> {
    let selector = id.to_owned();
    div()
        .id(SharedString::from(id.to_owned()))
        .debug_selector(move || selector.clone())
        .role(Role::Label)
        .aria_label(value.to_owned())
        .flex_grow(1.)
        .flex_basis(px(220.))
        .min_w(px(0.))
        .px(SP_3)
        .py(SP_2)
        .border_1()
        .border_color(theme.border)
        .rounded(RADIUS_SM)
        .bg(theme.surface_raised)
        .text_size(FS_BODY)
        .line_height(gpui::relative(1.5))
        .child(text(value.to_owned()))
}
