//! The models tab: status filter + free drive space toolbar, single local `catalog.yaml`
//! management card, and family/tool cards with 1px dividers and uniform 2-row items.

use std::{path::PathBuf, sync::Arc, time::Instant};

use gpui::{
    Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative,
};
use image_desk_catalog::{Bundle, Entry, Family, Operation};

use super::{
    Launcher,
    theme::{FS_BODY, FS_SM, RADIUS_SM, SP_1, SP_2, SP_3, tabular},
    view_model::{ModelFilter, bundle_meta, matches_filter, model_size_meta},
    widgets::{
        button, card, destructive_button, divider, field, filter_chip, note, primary_button,
        progress, quiet_button, row, section, text, trouble,
    },
};
use crate::{
    comfyui::{
        install,
        phase::Event as ComfyEvent,
        pins::optional_node,
        plan::{optional_node_installed, optional_nodes_plan},
    },
    fetch::Why,
    machine::Outcome,
    models::{
        catalogs::{self, DEFAULT_CATALOG_URL, LocalState},
        download::{Event, Job},
        plan::{
            Removal, Standing, bundle_installed_count, bundle_missing_entries, bundle_standing,
            bundle_to_come, bundle_total_size, standing, to_come, total, wants,
        },
        queue::{Asked, amount, role_name},
        shelf::{self, Held, Shelf, place},
    },
    server::settings as server,
};

/// What the window says the models are, while no catalog is loaded yet.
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
const TOOLS_HEADING: &str = "道具（2 倍化・切り抜き・3D）";

/// What a tool is said to do, after its name.
const fn does(operation: Operation) -> &'static str {
    match operation {
        Operation::Upscale => "2 倍化",
        Operation::Cutout => "背景の切り抜き",
        Operation::PoseExtract => "3D ポーズ抽出",
        Operation::Turnaround => "360° ターンアラウンド",
        Operation::Vggt => "3D 幾何推定",
        Operation::Mesh3d => "3D メッシュ生成",
        Operation::Rig3d => "自動リギング",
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

/// Optional custom node installation running as the first step of a bundle install.
pub(super) struct BundleNodeInstall {
    pub bundle_id: String,
    pub pending_entries: Vec<String>,
    pub stage_label: String,
}

/// UI and install state for catalog bundles.
#[derive(Default)]
pub(super) struct BundleState {
    pub expanded: std::collections::BTreeSet<String>,
    pub trouble: std::collections::BTreeMap<String, String>,
    pub node_install: Option<BundleNodeInstall>,
    pub node_stop: Option<Box<dyn crate::machine::Stop>>,
    pub node_generation: u64,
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
                                        this.open.catalog_url = false;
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

    /// Returns the IDs of optional custom nodes required by `bundle` that are not installed yet.
    fn bundle_missing_nodes<'a>(&self, bundle: &'a Bundle) -> Vec<&'a str> {
        let layout = self.layout();
        let kept = install::marks(&layout);
        bundle
            .nodes
            .iter()
            .filter(|id| !optional_node_installed(&layout, id, &kept))
            .map(String::as_str)
            .collect()
    }

    /// Whether `bundle` is currently installing its optional nodes or downloading any of its
    /// entries.
    fn bundle_is_busy(&self, bundle: &Bundle) -> bool {
        self.bundles
            .node_install
            .as_ref()
            .is_some_and(|job| job.bundle_id == bundle.id)
            || bundle.entries.iter().any(|id| self.queue.busy(id))
    }

    /// Starts installing `bundle_id`: verifies free drive space first, installs any missing
    /// optional custom nodes, and then enqueues all missing model/tool/ControlNet entries into
    /// the serial download queue.
    fn install_bundle(&mut self, bundle_id: &str, cx: &mut Context<Self>) {
        self.look_at_models();
        let Some(bundle) = self.catalog.bundle(bundle_id).cloned() else {
            return;
        };
        if self.bundle_is_busy(&bundle) {
            return;
        }
        self.bundles.trouble.remove(bundle_id);

        let missing_entries: Vec<String> =
            bundle_missing_entries(&bundle, &self.catalog, &self.shelf)
                .into_iter()
                .map(str::to_owned)
                .collect();
        let missing_nodes: Vec<String> = self
            .bundle_missing_nodes(&bundle)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if missing_entries.is_empty() && missing_nodes.is_empty() {
            return;
        }

        // Check combined remaining disk space for active queue + this bundle's missing entries.
        let need_entries: Vec<Entry<'_>> = self
            .queue
            .busy_ids()
            .into_iter()
            .chain(missing_entries.iter().map(String::as_str))
            .filter_map(|id| self.catalog.entry(id))
            .collect();
        let need = to_come(&self.catalog, need_entries, &self.shelf);
        if let Ok(free) = self.free
            && need > free
        {
            self.bundles.trouble.insert(
                bundle_id.to_owned(),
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

        if !missing_nodes.is_empty() {
            if self.bundles.node_install.is_some() {
                self.bundles.trouble.insert(
                    bundle_id.to_owned(),
                    "他のセットのカスタムノードを導入中です。完了してからお試しください。"
                        .to_owned(),
                );
                cx.notify();
                return;
            }
            let node_refs: Vec<&str> = missing_nodes.iter().map(String::as_str).collect();
            let layout = self.layout();
            let plan = match optional_nodes_plan(&layout, &node_refs) {
                Ok(plan) => plan,
                Err(why) => {
                    self.bundles.trouble.insert(bundle_id.to_owned(), why);
                    cx.notify();
                    return;
                }
            };
            self.bundles.node_generation += 1;
            let generation = self.bundles.node_generation;
            let first_label = plan
                .stages
                .first()
                .map_or_else(|| "ノードの導入".to_owned(), |s| s.label.clone());
            self.bundles.node_install = Some(BundleNodeInstall {
                bundle_id: bundle_id.to_owned(),
                pending_entries: missing_entries,
                stage_label: first_label,
            });
            let (send, events) = async_channel::unbounded::<ComfyEvent>();
            super::heed_bursts(cx, events, move |this, event, cx| {
                if this.bundles.node_generation == generation {
                    this.heed_bundle_nodes(&event, cx);
                    cx.notify();
                }
            });
            self.bundles.node_stop = Some(self.machine.install(
                plan,
                layout,
                Arc::new(move |event| {
                    let _ = send.try_send(event);
                }),
            ));
            cx.notify();
            return;
        }

        self.enqueue_bundle_entries(bundle_id, &missing_entries, cx);
    }

    /// Handles progress and completion of optional custom node installation for a bundle.
    fn heed_bundle_nodes(&mut self, event: &ComfyEvent, cx: &mut Context<Self>) {
        match event {
            ComfyEvent::Stage { label, .. } => {
                if let Some(job) = &mut self.bundles.node_install {
                    job.stage_label.clone_from(label);
                }
            }
            ComfyEvent::InstallEnded(outcome) => {
                self.bundles.node_stop = None;
                let Some(job) = self.bundles.node_install.take() else {
                    return;
                };
                match outcome {
                    Outcome::Done => {
                        self.enqueue_bundle_entries(&job.bundle_id, &job.pending_entries, cx);
                    }
                    Outcome::Stopped => {}
                    Outcome::Failed(why) => {
                        self.bundles.trouble.insert(job.bundle_id, why.clone());
                    }
                }
            }
            ComfyEvent::Fetched { .. }
            | ComfyEvent::Log(_)
            | ComfyEvent::Answered
            | ComfyEvent::Exited(_)
            | ComfyEvent::Removed(_) => {}
        }
    }

    /// Enqueues `entry_ids` into the serial download queue, starting the first immediately if idle.
    fn enqueue_bundle_entries(
        &mut self,
        bundle_id: &str,
        entry_ids: &[String],
        cx: &mut Context<Self>,
    ) {
        let mut first_now: Option<String> = None;
        for id in entry_ids {
            if self.catalog.entry(id).is_none() {
                continue;
            }
            if let Err(why) = shelf::ask(&self.models_folder(), id) {
                self.bundles.trouble.insert(
                    bundle_id.to_owned(),
                    format!("取得を始められませんでした: {why}"),
                );
                break;
            }
            if self.queue.ask(id) == Asked::Now && first_now.is_none() {
                first_now = Some(id.clone());
            }
        }
        if let Some(id) = first_now {
            self.begin_fetch(id, cx);
        }
        self.look_at_models();
        cx.notify();
    }

    /// Stops an in-progress bundle install (optional node install and/or queued model fetches).
    fn stop_bundle(&mut self, bundle_id: &str, cx: &mut Context<Self>) {
        if self
            .bundles
            .node_install
            .as_ref()
            .is_some_and(|job| job.bundle_id == bundle_id)
            && let Some(stop) = &self.bundles.node_stop
        {
            stop.stop();
        }
        let entries: Vec<String> = self
            .catalog
            .bundle(bundle_id)
            .map(|b| b.entries.clone())
            .unwrap_or_default();
        for id in entries {
            if self.queue.busy(&id) {
                self.stop_model(&id, cx);
            }
        }
        cx.notify();
    }

    /// The models tab view: filter/free toolbar, catalog card, bundles card, and family/tool cards.
    pub(super) fn models_page(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let has_catalog_entries = !self.catalog.models.is_empty()
            || !self.catalog.tools.is_empty()
            || !self.catalog.controlnets.is_empty();
        let free = match &self.free {
            Ok(free) => format!("空き容量 {}", amount(*free)),
            Err(why) => format!("空き容量不明: {why}"),
        };
        let filters = row()
            .id("model-filters")
            .role(Role::RadioGroup)
            .aria_label("モデルの絞り込み")
            .children(ModelFilter::ALL.into_iter().map(|(filter, id, label)| {
                filter_chip(theme, id, label, self.model_filter == filter).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.model_filter = filter;
                        cx.notify();
                    },
                ))
            }));
        let toolbar = row()
            .justify_between()
            .when(has_catalog_entries, |r| r.child(filters))
            .child(
                div()
                    .id("models-free")
                    .debug_selector(|| "models-free".to_owned())
                    .text_size(FS_SM)
                    .font_features(tabular())
                    .line_height(relative(1.5))
                    .text_color(theme.muted)
                    .child(text(free)),
            );

        let catalog_card = self.catalog_card(theme, window, cx);
        let bundles_section = self.bundles_section(theme, cx);

        let families: Vec<_> = families_in_order()
            .filter_map(|family| {
                let models: Vec<Entry<'_>> = self
                    .catalog
                    .models
                    .iter()
                    .filter(|model| model.family == family)
                    .map(Entry::from)
                    .filter(|entry| {
                        matches_filter(self.model_filter, standing(*entry, &self.shelf))
                    })
                    .collect();
                (!models.is_empty()).then(|| {
                    let heading = family_heading(family);
                    let id = format!("family-{}", family_name(family).to_lowercase());
                    let items = self.divided_items(models, theme, cx);
                    section(theme, &id, &heading)
                        .child(card(theme, &format!("card-{id}"), &heading).children(items))
                })
            })
            .collect();

        let controlnets_section = self.controlnets_section(theme, cx);
        let tools_section = self.tools_section(theme, cx);
        let filtered_empty = has_catalog_entries
            && bundles_section.is_none()
            && families.is_empty()
            && controlnets_section.is_none()
            && tools_section.is_none()
            && self.model_filter != ModelFilter::All;

        div()
            .id("group-models")
            .debug_selector(|| "group-models".to_owned())
            .flex()
            .flex_col()
            .gap(SP_3 + SP_1)
            .child(toolbar)
            .child(catalog_card)
            .children(bundles_section)
            .children(families)
            .children(controlnets_section)
            .children(tools_section)
            .when(filtered_empty, |container| {
                container.child(
                    card(theme, "models-empty", "該当するモデルなし")
                        .child(note(theme, "この条件に一致するモデルはありません。"))
                        .child(row().child(
                            button(theme, "reset-filter", "すべて表示", true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.model_filter = ModelFilter::All;
                                    cx.notify();
                                }),
                            ),
                        )),
                )
            })
    }

    /// Renders a list of model entries separated by 1px horizontal dividers inside a card.
    fn divided_items(
        &self,
        entries: Vec<Entry<'_>>,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut out = Vec::with_capacity(entries.len().saturating_mul(2));
        for (index, entry) in entries.into_iter().enumerate() {
            if index > 0 {
                out.push(divider(theme).into_any_element());
            }
            out.push(self.model_item(entry, theme, cx).into_any_element());
        }
        out
    }

    /// Single local `catalog.yaml` management card.
    fn catalog_card(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let local_exists = self.catalog_state != LocalState::Absent;
        let can_fetch = !self.catalog_fetching;
        let show_form = !local_exists
            || matches!(self.catalog_state, LocalState::Failed(_))
            || self.open.catalog_url
            || self.confirming_catalog.is_some()
            || self.catalog_trouble.is_some()
            || self.catalog_fetching;

        let fetch_label = if self.catalog_fetching {
            "取得中…"
        } else if local_exists {
            "再取得"
        } else {
            "カタログを取得"
        };

        let fetch_btn = if local_exists {
            button(theme, "fetch-catalog", fetch_label, can_fetch)
        } else {
            primary_button(theme, "fetch-catalog", fetch_label, can_fetch)
        }
        .when(can_fetch, |b| {
            b.on_click(cx.listener(|this, _, window, cx| this.fetch_typed_catalog(window, cx)))
        });

        let url_form = show_form.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(SP_2)
                .child(
                    div()
                        .text_size(FS_SM)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.on_surface)
                        .child(text("カタログ URL（空欄で既定のカタログを取得）")),
                )
                .child(
                    row()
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
                        .child(fetch_btn),
                )
        });

        let confirm = self
            .confirming_catalog
            .as_ref()
            .map(|url| self.confirm_catalog_overwrite(url, theme, cx));

        let path_str = self.catalog_path().display().to_string();
        let header = self.catalog_header(theme, &path_str, cx);

        let footer_note = match &self.catalog_state {
            LocalState::Absent => Some(
                note(theme, format!("既定のカタログ: {DEFAULT_CATALOG_URL}")).into_any_element(),
            ),
            LocalState::Loaded if show_form => {
                Some(path_box(theme, "catalog-path", &path_str).into_any_element())
            }
            _ => None,
        };

        card(theme, "catalog-card", "カタログ")
            .child(header)
            .children(url_form)
            .children(confirm)
            .children(self.catalog_fetch_trouble(theme, cx))
            .children(footer_note)
    }

    fn catalog_file_buttons(
        &self,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> [gpui::Stateful<gpui::Div>; 2] {
        let open = button(theme, "open-catalog", "YAML を開く", true).on_click(cx.listener(
            |this, _, _, cx| {
                this.machine.open(&this.catalog_path(), cx);
            },
        ));
        let reload = button(
            theme,
            "reload-catalog",
            "再読み込み",
            !self.catalog_fetching,
        )
        .when(!self.catalog_fetching, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.reload_local_catalog(cx)))
        });
        [open, reload]
    }

    fn catalog_header(
        &self,
        theme: &super::Theme,
        path_str: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match &self.catalog_state {
            LocalState::Absent => div()
                .flex()
                .flex_col()
                .gap(SP_1)
                .child(
                    div()
                        .text_size(FS_BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text("モデルカタログ")),
                )
                .child(note(theme, MODELS_NOTE))
                .into_any_element(),
            LocalState::Loaded => {
                let summary = if self.catalog.tools.is_empty() {
                    format!(
                        "カタログ取得済み（モデル {} 件）",
                        self.catalog.models.len()
                    )
                } else {
                    format!(
                        "カタログ取得済み（モデル {} 件・道具 {} 件）",
                        self.catalog.models.len(),
                        self.catalog.tools.len()
                    )
                };
                let [open, reload] = self.catalog_file_buttons(theme, cx);
                let toggle = quiet_button(
                    theme,
                    "toggle-catalog-url",
                    if self.open.catalog_url {
                        "閉じる"
                    } else {
                        "再取得…"
                    },
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open.catalog_url = !this.open.catalog_url;
                    cx.notify();
                }));
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_SM)
                            .font_features(tabular())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.on_surface)
                            .child(text(summary)),
                    )
                    .child(row().child(open).child(reload).child(toggle))
                    .into_any_element()
            }
            LocalState::Failed(why) => {
                let [open, reload] = self.catalog_file_buttons(theme, cx);
                let log_btn = quiet_button(theme, "catalog-local-log", "ログを開く", true)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.machine.open(&this.models_log(), cx);
                    }));
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(SP_2)
                    .child(trouble(
                        theme,
                        "catalog-local",
                        format!("{}（詳しくはログ）", why.short),
                    ))
                    .child(path_box(theme, "catalog-path", path_str))
                    .child(row().child(open).child(reload).child(log_btn))
                    .into_any_element()
            }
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
                    quiet_button(theme, "catalog-log", "ログを開く", true).on_click(cx.listener(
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
            .p(SP_3)
            .border_1()
            .border_color(theme.danger)
            .rounded(RADIUS_SM)
            .bg(theme.surface)
            .text_size(FS_SM)
            .line_height(relative(1.5))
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
                        destructive_button(theme, "catalog-overwrite-go", "上書きして取得", true)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_fetch_catalog(url_owned.clone(), cx);
                            })),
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

    /// The bundles section ("機能セット") placed directly below the catalog card.
    /// Hidden when the catalog defines no bundles.
    fn bundles_section(
        &self,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if self.catalog.bundles.is_empty() {
            return None;
        }
        let visible: Vec<&Bundle> = self
            .catalog
            .bundles
            .iter()
            .filter(|bundle| {
                let st = bundle_standing(bundle, &self.catalog, &self.shelf);
                let missing_nodes = self.bundle_missing_nodes(bundle).len();
                let effective = if st == Standing::Installed && missing_nodes > 0 {
                    Standing::Partly
                } else {
                    st
                };
                matches_filter(self.model_filter, effective)
            })
            .collect();
        if visible.is_empty() {
            return None;
        }
        let mut items = Vec::with_capacity(visible.len().saturating_mul(2));
        for (index, bundle) in visible.into_iter().enumerate() {
            if index > 0 {
                items.push(divider(theme).into_any_element());
            }
            items.push(self.bundle_item(bundle, theme, cx).into_any_element());
        }
        Some(
            section(theme, "bundles", "機能セット")
                .child(card(theme, "card-bundles", "機能セット").children(items)),
        )
    }

    /// Single lifecycle-exclusive action button for a bundle row (or `None` when fully installed).
    fn bundle_action_button(
        id: &str,
        busy: bool,
        fully_installed: bool,
        fresh: bool,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if busy {
            let id_click = id.to_owned();
            Some(
                button(theme, &format!("bundle-stop-{id}"), "中止", true)
                    .on_click(cx.listener(move |this, _, _, cx| this.stop_bundle(&id_click, cx)))
                    .into_any_element(),
            )
        } else if fully_installed {
            None
        } else {
            let label = if fresh {
                "セットを導入"
            } else {
                "残りを導入"
            };
            let id_click = id.to_owned();
            Some(
                button(theme, &format!("bundle-install-{id}"), label, true)
                    .on_click(cx.listener(move |this, _, _, cx| this.install_bundle(&id_click, cx)))
                    .into_any_element(),
            )
        }
    }

    /// A uniform 2-row bundle item inside the bundles card, with optional inline breakdown.
    fn bundle_item(
        &self,
        bundle: &Bundle,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = bundle.id.clone();
        let st = bundle_standing(bundle, &self.catalog, &self.shelf);
        let (installed, total_entries) = bundle_installed_count(bundle, &self.catalog, &self.shelf);
        let missing_nodes = self.bundle_missing_nodes(bundle);
        let node_job = self
            .bundles
            .node_install
            .as_ref()
            .filter(|job| job.bundle_id == id);
        let busy = self.bundle_is_busy(bundle);
        let fully_installed = st == Standing::Installed && missing_nodes.is_empty();

        let meta = if let Some(job) = node_job {
            format!("ノード導入中・{}", job.stage_label)
        } else if busy {
            format!("取得中 ({installed}/{total_entries})")
        } else {
            bundle_meta(
                st,
                installed,
                total_entries,
                bundle_total_size(bundle, &self.catalog),
                bundle_to_come(bundle, &self.catalog, &self.shelf),
                missing_nodes.len(),
            )
        };

        let fresh = st == Standing::Absent && missing_nodes.len() == bundle.nodes.len();
        let action = Self::bundle_action_button(&id, busy, fully_installed, fresh, theme, cx);

        let expanded = self.bundles.expanded.contains(&id);
        let id_toggle = id.clone();
        let toggle = quiet_button(
            theme,
            &format!("bundle-toggle-{id}"),
            if expanded { "閉じる" } else { "内訳" },
            true,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.bundles.expanded.remove(&id_toggle) {
                this.bundles.expanded.insert(id_toggle.clone());
            }
            cx.notify();
        }));

        let breakdown = expanded.then(|| self.bundle_breakdown(bundle, theme));
        let err = self
            .bundles
            .trouble
            .get(&id)
            .map(|msg| trouble(theme, &format!("bundle-{id}"), msg.clone()));

        div()
            .id(SharedString::from(format!("bundle-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("bundle-{id}")
            })
            .role(Role::Group)
            .aria_label(format!("{}: {meta}", bundle.name))
            .flex()
            .flex_col()
            .gap(SP_1)
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_BODY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.4))
                            .child(text(bundle.name.clone())),
                    )
                    .child(row().children(action).child(toggle)),
            )
            .child(
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("bundle-detail-{id}")
                    })
                    .text_size(FS_SM)
                    .font_features(tabular())
                    .line_height(relative(1.5))
                    .text_color(theme.muted)
                    .child(text(meta)),
            )
            .children(err)
            .children(breakdown)
    }

    /// Inline breakdown panel showing the models/tools/ControlNets and custom nodes in `bundle`.
    fn bundle_breakdown(&self, bundle: &Bundle, theme: &super::Theme) -> impl IntoElement + use<> {
        let layout = self.layout();
        let kept = install::marks(&layout);
        let entry_rows: Vec<_> = bundle
            .entries
            .iter()
            .filter_map(|id| self.catalog.entry(id))
            .map(|entry| {
                let st = standing(entry, &self.shelf);
                let state = self.queue.state(entry.id, st);
                let size = amount(total(&self.catalog, entry));
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_SM)
                            .text_color(theme.on_surface)
                            .child(text(entry.name.to_owned())),
                    )
                    .child(
                        div()
                            .text_size(FS_SM)
                            .font_features(tabular())
                            .text_color(theme.muted)
                            .child(text(format!("{state}・{size}"))),
                    )
            })
            .collect();

        let node_rows: Vec<_> = bundle
            .nodes
            .iter()
            .map(|node_id| {
                let status = match optional_node(node_id) {
                    None => "未対応",
                    Some(opt) if opt.unavailable.is_some() => "導入不可",
                    Some(_) if optional_node_installed(&layout, node_id, &kept) => "導入済み",
                    Some(_) => "未導入",
                };
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_SM)
                            .text_color(theme.on_surface)
                            .child(text(format!("ノード: {node_id}"))),
                    )
                    .child(
                        div()
                            .text_size(FS_SM)
                            .text_color(theme.muted)
                            .child(text(status)),
                    )
            })
            .collect();

        div()
            .id(SharedString::from(format!(
                "bundle-breakdown-{}",
                bundle.id
            )))
            .debug_selector({
                let id = bundle.id.clone();
                move || format!("bundle-breakdown-{id}")
            })
            .flex()
            .flex_col()
            .gap(SP_1)
            .mt(SP_1)
            .p(SP_3)
            .border_1()
            .border_color(theme.border)
            .rounded(RADIUS_SM)
            .bg(theme.surface)
            .when(!bundle.summary.is_empty(), |panel| {
                panel.child(note(theme, bundle.summary.clone()))
            })
            .children(entry_rows)
            .children(node_rows)
            .child(note(
                theme,
                "個別の再取得や削除は下のモデル・道具カードから行えます。",
            ))
    }

    /// The `ControlNet` section under its heading, filtered by `self.model_filter`.
    fn controlnets_section(
        &self,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let controlnets: Vec<Entry<'_>> = self
            .catalog
            .controlnets
            .iter()
            .map(Entry::from)
            .filter(|entry| matches_filter(self.model_filter, standing(*entry, &self.shelf)))
            .collect();
        (!controlnets.is_empty()).then(|| {
            let items = self.divided_items(controlnets, theme, cx);
            section(theme, "controlnets", "ControlNet")
                .child(card(theme, "card-controlnets", "ControlNet").children(items))
        })
    }

    /// The tools section under its heading, filtered by `self.model_filter`.
    fn tools_section(
        &self,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let tools: Vec<Entry<'_>> = self
            .catalog
            .tools
            .iter()
            .map(Entry::from)
            .filter(|entry| matches_filter(self.model_filter, standing(*entry, &self.shelf)))
            .collect();
        (!tools.is_empty()).then(|| {
            let items = self.divided_items(tools, theme, cx);
            section(theme, "tools", TOOLS_HEADING)
                .child(card(theme, "card-tools", TOOLS_HEADING).children(items))
        })
    }

    /// A uniform 2-row model or tool item inside a family card:
    /// row 1: name + 1-2 relevant actions (no Primary, no disabled clutter);
    /// row 2: state + deduplicated tabular size/progress metadata.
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
        let st = standing(model, &self.shelf);
        let state = self.queue.state(&id, st);
        let detail = if self.queue.busy(&id) {
            self.queue.detail(
                &id,
                st,
                total(&self.catalog, model),
                to_come(&self.catalog, [model], &self.shelf),
                Instant::now(),
            )
        } else {
            model_size_meta(
                st,
                total(&self.catalog, model),
                to_come(&self.catalog, [model], &self.shelf),
            )
        };
        let line = format!("{state}・{detail}");

        let (can_fetch, can_stop, can_remove) = (
            self.queue.can_fetch(&id, st),
            self.queue.can_stop(&id),
            self.queue.can_remove(&id, st) && self.removing.is_none(),
        );

        let fetch = can_fetch.then(|| {
            let id_click = id.clone();
            button(
                theme,
                &format!("fetch-{id}"),
                self.queue.fetch_label(&id, st),
                true,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.fetch_model(&id_click, cx)))
        });
        let stop = can_stop.then(|| {
            let id_click = id.clone();
            button(theme, &format!("stop-{id}"), "中止", true)
                .on_click(cx.listener(move |this, _, _, cx| this.stop_model(&id_click, cx)))
        });
        let remove = (st != Standing::Absent && !self.queue.busy(&id)).then(|| {
            let id_click = id.clone();
            quiet_button(theme, &format!("remove-{id}"), "削除", can_remove).when(can_remove, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| this.ask_remove(&id_click, cx)))
            })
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
                            .text_size(FS_BODY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.4))
                            .child(text(name.clone())),
                    )
                    .child(row().children(fetch).children(stop).children(remove)),
            )
            .child(
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("model-detail-{id}")
                    })
                    .text_size(FS_SM)
                    .font_features(tabular())
                    .line_height(relative(1.5))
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

    /// Why the last fetch of the model of `id` failed or could not begin.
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
                    quiet_button(theme, &format!("model-log-{id}"), "ログを開く", true).on_click(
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
    /// two answers (destructive confirm + secondary cancel).
    fn confirm_remove(
        &self,
        name: &str,
        asked: &Removing,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let answers = row()
            .child(
                destructive_button(theme, "remove-go", "削除する", true)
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

    /// A question before files of models go: what goes and what stays.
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
            .p(SP_3)
            .border_1()
            .border_color(theme.danger)
            .rounded(RADIUS_SM)
            .bg(theme.surface)
            .text_size(FS_SM)
            .line_height(relative(1.5))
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
        .bg(theme.surface)
        .text_size(FS_SM)
        .line_height(relative(1.5))
        .child(text(value.to_owned()))
}
