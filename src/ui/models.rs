//! The window's group of the models: those of the catalogs by family, and then their tools, each
//! with how it stands in the models folder, its size and the room it takes, fetched, stopped and
//! removed one by one;
//! the room left on the drive; and the catalogs added to the built-in one, added by address or
//! file and removed.

use std::{path::PathBuf, sync::Arc, time::Instant};

use gpui::{
    Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _, px,
};
use image_desk_catalog::{Entry, Family, Operation, Source};

use super::{
    Launcher,
    theme::{FS_BODY, FS_SM, RADIUS_SM, SP_1, SP_2, SP_3},
    widgets::{button, field, group, note, progress, row, text, trouble},
};
use crate::{
    machine::Outcome,
    models::{
        catalogs::{self, Joined, Listed, Read},
        download::{Event, Job},
        plan::{Removal, standing, to_come, total, wants},
        queue::{Asked, amount, role_name},
        shelf::{self, Held, Shelf, place},
    },
    server::settings as server,
};

/// What the window says the models are, while none is there.
pub const MODELS_NOTE: &str = "選んだモデルのファイル一式を配布元から取得し、インストール先の models に置きます。ComfyUI が入っていなくても取得できます。";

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

/// What is said above the tools of the catalogs.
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

/// An added catalog the user is asked about before it is taken out: where it is listed, the
/// models it added, and what of their files would go and what stays.
pub(super) struct Dropping {
    pub index: usize,
    pub ids: Vec<String>,
    pub removal: Removal,
}

/// Writes the copy of a catalog of the web whole, making its folder.
fn keep_copy(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = crate::fetch::part(path);
    std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, path))
}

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

    /// Reads the catalogs the settings add: a file at once, an address on the web on a thread of
    /// the machine, whose text joins them when it comes.
    pub(super) fn read_catalogs(&mut self, cx: &mut Context<Self>) {
        self.added.clear();
        for entry in self.settings.catalogs.clone() {
            self.read_catalog(entry, cx);
        }
        self.join_catalogs();
    }

    /// Reads the catalog of `entry`, listing it: a file at once, an address on the web on a
    /// thread of the machine. A relative path is from the folder of the settings file, as the
    /// server takes it.
    fn read_catalog(&mut self, entry: String, cx: &mut Context<Self>) {
        let listed = match Source::of(&entry, &self.settings_folder()) {
            Source::File(path) => Listed {
                read: catalogs::read_file(&path),
                copy: None,
            },
            // one listed before by hand, which is not fetched
            Source::Web(url) if let Err(why) = image_desk_catalog::web_checked(&url) => Listed {
                read: Read::Failed(crate::fetch::Why {
                    short: "https ではありません".to_owned(),
                    full: why,
                }),
                copy: None,
            },
            Source::Web(url) => {
                let copy = std::fs::read_to_string(self.copy_of(&url)).ok();
                self.read_web(entry.clone(), url, cx);
                Listed {
                    read: Read::Reading,
                    copy,
                }
            }
        };
        self.added.push((entry, listed));
    }

    /// The folder of the settings file, which relative paths of catalogs are from and the
    /// copies of the catalogs of the web are kept in.
    fn settings_folder(&self) -> PathBuf {
        self.places
            .settings
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default()
    }

    /// Where the copy of the catalog at `url` is kept.
    fn copy_of(&self, url: &str) -> PathBuf {
        catalogs::copy_of(&self.settings_folder(), url)
    }

    /// Reads the catalog of `entry` at `url` on a thread of the machine.
    fn read_web(&mut self, entry: String, url: String, cx: &mut Context<Self>) {
        let copy = self.copy_of(&url);
        let (send, read) = async_channel::bounded(1);
        self.machine.read(
            url,
            Box::new(move |text| {
                let _ = send.try_send(text);
            }),
        );
        cx.spawn(async move |this, cx| {
            if let Ok(text) = read.recv().await {
                let _ = this.update(cx, |this, cx| {
                    // what is listed now: it may have been taken out meanwhile
                    let Some((_, listed)) =
                        this.added.iter_mut().find(|(listed, _)| *listed == entry)
                    else {
                        return;
                    };
                    listed.read = match text {
                        Ok(text) => {
                            if catalogs::keeps(&text)
                                && let Err(why) = keep_copy(&copy, &text)
                            {
                                tracing::warn!("the copy of {entry} is not kept: {why}");
                            }
                            Read::Text(text)
                        }
                        Err(why) => Read::Failed(why),
                    };
                    this.join_catalogs();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Joins the catalogs read so far to the built-in one, looks at the models folder anew,
    /// and tells the server the catalogs listed.
    fn join_catalogs(&mut self) {
        let listed: Vec<Listed> = self
            .added
            .iter()
            .map(|(_, listed)| listed.clone())
            .collect();
        (self.catalog, self.joined) = catalogs::join(&listed);
        // why a catalog is left out or shown from its copy, in full, once
        let lines: Vec<String> = self
            .settings
            .catalogs
            .iter()
            .zip(&self.joined)
            .filter_map(|(entry, joined)| match joined {
                Joined::Left(why) | Joined::Copied { why: Some(why), .. } => {
                    Some(format!("== catalog {entry}: {}", why.full))
                }
                Joined::Reading | Joined::Added(_) | Joined::Copied { why: None, .. } => None,
            })
            .filter(|line| self.logged.insert(line.clone()))
            .collect();
        if !lines.is_empty() {
            self.note_models(&lines);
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

    /// What the launcher tells the server in its settings file: the ComfyUI it manages, the
    /// catalogs it lists, the models folder of the install folder and the LLM of the settings.
    pub(super) fn told(&self) -> server::Told {
        let folder = self.settings_folder();
        let catalogs: Vec<String> = self
            .settings
            .catalogs
            .iter()
            .zip(&self.joined)
            .filter_map(|(entry, joined)| {
                let listed = matches!(joined, Joined::Added(_) | Joined::Copied { .. });
                let copy = match Source::of(entry, &folder) {
                    Source::Web(url) => Some(self.copy_of(&url)).filter(|copy| copy.is_file()),
                    Source::File(_) => None,
                };
                server::told(entry, listed, copy.as_deref())
            })
            .collect();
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
                // a model whose catalog was let go meanwhile is passed over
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

    /// Adds the catalog the user typed or pasted into the field.
    pub(super) fn add_typed_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.catalog_field.read(cx).text().to_owned();
        if self.add_catalog(&typed, cx) {
            self.catalog_field
                .update(cx, |field, cx| field.set_text("", cx));
        }
        window.focus(&self.catalog_field.focus_handle(cx), cx);
    }

    /// Opens the system's file picker; the file picked is added as a catalog.
    fn pick_catalog(&mut self, cx: &mut Context<Self>) {
        self.picking_catalog = true;
        cx.notify();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("このカタログを追加".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.picking_catalog = false;
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.add_catalog(&path.display().to_string(), cx);
                        }
                    }
                    Ok(Err(error)) => {
                        this.catalog_trouble =
                            Some(format!("ファイルを選ぶ画面を開けませんでした: {error:#}"));
                    }
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds the catalog `text` names, keeps it and reads it: whether it was taken.
    fn add_catalog(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        match catalogs::entry(text, &self.settings.catalogs) {
            Err(why) => {
                self.catalog_trouble = Some(why);
                cx.notify();
                false
            }
            Ok(entry) => {
                tracing::info!("catalog {entry} added");
                self.catalog_trouble = None;
                self.settings.catalogs.push(entry.clone());
                self.keep();
                self.read_catalog(entry, cx);
                self.join_catalogs();
                cx.notify();
                true
            }
        }
    }

    /// Takes the added catalog at `index` out of the list: at once when none of the files of its
    /// models is in the models folder, and else once the user is asked whether they go too.
    fn remove_catalog(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.settings.catalogs.len() || !self.queue.idle() {
            return;
        }
        self.look_at_models();
        let ids: Vec<String> = self
            .joined
            .get(index)
            .map(|joined| joined.ids().to_vec())
            .unwrap_or_default();
        let models: Vec<Entry<'_>> = ids.iter().filter_map(|id| self.catalog.entry(id)).collect();
        let there = models.iter().any(|model| {
            model
                .files
                .iter()
                .any(|used| self.shelf.held(&used.path) != Held::Missing)
        });
        if there {
            let busy = self.queue.busy_ids();
            self.dropping = Some(Dropping {
                index,
                removal: crate::models::plan::removal(&self.catalog, &models, &self.shelf, &busy),
                ids,
            });
        } else {
            self.drop_catalog(index, false);
        }
        cx.notify();
    }

    /// Takes the added catalog at `index` out of the list and keeps the list, letting go of the
    /// files its models alone need (`with_files`) or leaving them.
    fn drop_catalog(&mut self, index: usize, with_files: bool) {
        if index >= self.settings.catalogs.len() || !self.queue.idle() {
            return;
        }
        let dropping = self
            .dropping
            .take()
            .filter(|dropping| dropping.index == index);
        if with_files && let Some(Dropping { ids, removal, .. }) = &dropping {
            let paths: Vec<&str> = removal.gone.iter().map(|want| want.path.as_str()).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            tracing::info!("files of the catalog removed: {paths:?}");
            if let Err(why) = shelf::remove(&self.models_folder(), &paths, &ids) {
                self.catalog_trouble = Some(format!("削除できませんでした: {why}"));
            }
        }
        let entry = self.settings.catalogs.remove(index);
        tracing::info!("catalog {entry} removed");
        self.keep();
        self.added.remove(index);
        if let Source::Web(url) = Source::of(&entry, &self.settings_folder()) {
            let _ = std::fs::remove_file(self.copy_of(&url));
        }
        self.join_catalogs();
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
        let families = families_in_order().filter_map(|family| {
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
        });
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
                    .children(families)
                    .children(self.tools_part(theme, cx))
                    .child(self.catalogs_part(theme, window, cx)),
            )
    }

    /// The tools of the catalogs under their heading, installed as the models are; none when
    /// the catalogs have none.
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

    /// The question before the added catalog `entry` is taken out while files of its models are
    /// there: what of them would go and what stays, and the three answers.
    fn confirm_drop(
        &self,
        entry: &str,
        asked: &Dropping,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let index = asked.index;
        let answers = row()
            .child(
                button(theme, "drop-with-files", "ファイルも消して外す", true).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.drop_catalog(index, true);
                        cx.notify();
                    }),
                ),
            )
            .child(
                button(theme, "drop-alone", "カタログだけ外す", true).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.drop_catalog(index, false);
                        cx.notify();
                    },
                )),
            )
            .child(
                button(theme, "drop-cancel", "やめる", true).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.dropping = None;
                        cx.notify();
                    },
                )),
            );
        self.question(
            theme,
            "confirm-drop",
            "追加カタログを外す確認",
            format!("{entry} を外しますか？ このカタログのモデルのファイルがあります。"),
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

    /// The catalogs added: each with how it went and its button, then the field and the buttons
    /// that add one.
    fn catalogs_part(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entries: Vec<_> = self
            .settings
            .catalogs
            .iter()
            .zip(&self.joined)
            .enumerate()
            .map(|(index, (entry, joined))| self.catalog_entry(index, entry, joined, theme, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(SP_2)
            .child(subheading(theme, "追加カタログ"))
            .children(entries)
            .child(self.catalog_adding(theme, window, cx))
            .children(
                self.catalog_trouble
                    .clone()
                    .map(|why| trouble(theme, "catalog", why)),
            )
    }

    /// An added catalog: where it is read from and its button, how it went, and the question
    /// before it is taken out.
    fn catalog_entry(
        &self,
        index: usize,
        entry: &str,
        joined: &Joined,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let can_remove = self.queue.idle() && self.dropping.is_none();
        let copied =
            |ids: &[String]| format!("前回読めた内容で表示しています（モデル {} 件）", ids.len());
        let (said, why) = match joined {
            Joined::Reading => (Some("読み込み中".to_owned()), None),
            Joined::Added(ids) => (Some(format!("モデル {} 件を追加しました", ids.len())), None),
            Joined::Copied { ids, why: None } => {
                (Some(format!("読み込み中。{}", copied(ids))), None)
            }
            Joined::Copied {
                ids,
                why: Some(why),
            } => (Some(copied(ids)), Some(why)),
            Joined::Left(why) => (None, Some(why)),
        };
        let confirm = self
            .dropping
            .as_ref()
            .filter(|asked| asked.index == index)
            .map(|asked| self.confirm_drop(entry, asked, theme, cx));
        div()
            .flex()
            .flex_col()
            .gap(SP_1)
            .child(
                row()
                    .child(path_box(theme, &format!("catalog-{index}"), entry))
                    .child(
                        button(
                            theme,
                            &format!("remove-catalog-{index}"),
                            "削除",
                            can_remove,
                        )
                        .when(can_remove, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.remove_catalog(index, cx);
                            }))
                        }),
                    ),
            )
            .children(why.map(|why| {
                // in a few words, and in full in the log that opens from under it
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(SP_1)
                    .child(trouble(
                        theme,
                        &format!("catalog-{index}"),
                        format!("{}（詳しくはログ）", why.short),
                    ))
                    .child(
                        button(theme, &format!("catalog-log-{index}"), "ログを開く", true)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.machine.open(&this.models_log(), cx);
                            })),
                    )
            }))
            .children(said.map(|said| note_line(theme, said)))
            .children(confirm)
    }

    /// The field a catalog is typed or pasted into, and the buttons that add one.
    fn catalog_adding(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let can_pick = !self.picking_catalog;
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
            .child(
                button(theme, "add-catalog", "追加", true).on_click(
                    cx.listener(|this, _, window, cx| this.add_typed_catalog(window, cx)),
                ),
            )
            .child(
                button(theme, "pick-catalog", "ファイルを選ぶ…", can_pick).when(can_pick, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.pick_catalog(cx)))
                }),
            )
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
