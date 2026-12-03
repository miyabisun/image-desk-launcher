//! The window's group of the models: those of the catalogs by family, each with how it stands in
//! the models folder, its size and the room it takes, fetched, stopped and removed one by one;
//! the room left on the drive; and the catalogs added to the built-in one, added by address or
//! file and removed.

use std::{path::PathBuf, sync::Arc, time::Instant};

use gpui::{
    Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _, px,
};
use image_desk_catalog::{Family, Model, Source};

use super::{
    Launcher,
    theme::{BUTTON_PAD_X, BUTTON_PAD_Y, FS_BODY, FS_LABEL, FS_SM, RADIUS_SM, SP_1, SP_2, SP_3},
    widgets::{button, group, note, progress, row, text, trouble},
};
use crate::{
    machine::Outcome,
    models::{
        catalogs::{self, Joined, Read},
        download::{Event, Job},
        plan::{Removal, standing, to_come, total, wants},
        queue::{Asked, amount, role_name},
        shelf::{self, Held, Shelf, place},
    },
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
    }
}

const FAMILIES: [Family; 4] = [
    Family::Sdxl,
    Family::Anima,
    Family::Krea2,
    Family::MossImage,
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
        let folder = self
            .places
            .settings
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default();
        let read = match Source::of(&entry, &folder) {
            Source::File(path) => catalogs::read_file(&path),
            Source::Web(url) => {
                self.read_web(entry.clone(), url, cx);
                Read::Reading
            }
        };
        self.added.push((entry, read));
    }

    /// Reads the catalog of `entry` at `url` on a thread of the machine.
    fn read_web(&mut self, entry: String, url: String, cx: &mut Context<Self>) {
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
                    let read = match text {
                        Ok(text) => Read::Text(text),
                        Err(why) => Read::Failed(why),
                    };
                    this.catalog_read(&entry, read);
                    this.join_catalogs();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// What became of reading the catalog of `entry`, while it is listed.
    fn catalog_read(&mut self, entry: &str, read: Read) {
        if let Some((_, was)) = self.added.iter_mut().find(|(listed, _)| listed == entry) {
            *was = read;
        }
    }

    /// Joins the catalogs read so far to the built-in one, and looks at the models folder anew.
    fn join_catalogs(&mut self) {
        let read: Vec<Read> = self.added.iter().map(|(_, read)| read.clone()).collect();
        (self.catalog, self.joined) = catalogs::join(&read);
        self.look_at_models();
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
        let Some(model) = self.catalog.model(id) else {
            return;
        };
        let busy: Vec<&Model> = self
            .queue
            .busy_ids()
            .into_iter()
            .filter_map(|busy| self.catalog.model(busy))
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
        let Some(model) = self.catalog.model(&id) else {
            return;
        };
        let job = Job {
            wants: wants(&self.catalog, model),
            id,
            models: self.models_folder(),
        };
        tracing::info!("model {} is fetched into {}", job.id, job.models.display());
        self.queue.begin(&job);
        self.fetch_generation += 1;
        let generation = self.fetch_generation;
        let (send, events) = async_channel::unbounded::<Event>();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let heeded = this.update(cx, |this, cx| {
                    if this.fetch_generation == generation {
                        this.heed_fetch(&event, cx);
                        cx.notify();
                    }
                });
                if heeded.is_err() {
                    break;
                }
            }
        })
        .detach();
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
                if let Some(model) = ended.and_then(|id| self.catalog.model(&id))
                    && self.shelf.asked(&model.id)
                    && model
                        .files
                        .iter()
                        .all(|used| self.shelf.held(&used.path) == Held::Missing)
                {
                    let _ = shelf::unask(&self.models_folder(), &model.id);
                    self.look_at_models();
                }
                // a model whose catalog was let go meanwhile is passed over
                while let Some(id) = next.take() {
                    if self.catalog.model(&id).is_some() {
                        self.begin_fetch(id, cx);
                    } else {
                        next = self.queue.ended(&Outcome::Stopped);
                    }
                }
            }
            Event::File(_) | Event::Checking | Event::Fetched(_) => {}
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
        let Some(model) = self.catalog.model(id) else {
            return;
        };
        let busy = self.queue.busy_ids();
        self.removing = Some(Removing {
            id: id.to_owned(),
            removal: crate::models::plan::removal(&self.catalog, model, &self.shelf, &busy),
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
        if let Err(why) = shelf::remove(&self.models_folder(), &paths, &id) {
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

    /// Removes the added catalog at `index` from the list, and keeps the list.
    fn remove_catalog(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.settings.catalogs.len() || !self.queue.idle() {
            return;
        }
        let entry = self.settings.catalogs.remove(index);
        tracing::info!("catalog {entry} removed");
        self.keep();
        self.added.remove(index);
        self.join_catalogs();
        cx.notify();
    }

    pub(super) fn models_group(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let any_there = self.catalog.models.iter().any(|model| {
            standing(model, &self.shelf) != crate::models::plan::Standing::Absent
                || self.queue.busy(&model.id)
        });
        let free = match &self.free {
            Ok(free) => format!("インストール先の空き {}", amount(*free)),
            Err(why) => format!("インストール先の空きを調べられません: {why}"),
        };
        let families = FAMILIES.into_iter().filter_map(|family| {
            let models: Vec<&Model> = self
                .catalog
                .models
                .iter()
                .filter(|model| model.family == family)
                .collect();
            (!models.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(SP_3)
                    .child(subheading(theme, family_name(family)))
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
                    .child(self.catalogs_part(theme, window, cx)),
            )
    }

    /// A model: its name and buttons, how it stands, how far it has come, why it failed, and
    /// the question before it is removed.
    fn model_item(
        &self,
        model: &Model,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = model.id.clone();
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
            .map(|asked| self.confirm_remove(model, asked, theme, cx));
        div()
            .id(SharedString::from(format!("model-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("model-{id}")
            })
            .role(Role::Group)
            .aria_label(format!("{}: {line}", model.name))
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
                            .child(text(model.name.clone())),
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
            .children(
                self.queue
                    .trouble(&id)
                    .map(|why| trouble(theme, &format!("model-{id}"), why.to_owned())),
            )
            .children(confirm)
    }

    /// The question before a model is removed: what goes, what stays and who needs it, and the
    /// two answers.
    fn confirm_remove(
        &self,
        model: &Model,
        asked: &Removing,
        theme: &super::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let models = self.models_folder();
        let line = |text_: String| div().text_color(theme.muted).child(text(text_));
        let title = |title: &str| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text(title.to_owned()))
        };
        let gone: Vec<_> = if asked.removal.gone.is_empty() {
            vec![line("なし".to_owned())]
        } else {
            asked
                .removal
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
        let kept: Vec<_> = asked
            .removal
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
            .id("confirm-remove")
            .debug_selector(|| "confirm-remove".to_owned())
            .role(Role::Group)
            .aria_label("モデルの削除の確認")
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
            .child(text(format!("{} を削除しますか？", model.name)))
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
            .child(
                row()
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
                    ),
            )
    }

    /// The catalogs added: each with how it went and its button, then the field and the buttons
    /// that add one.
    fn catalogs_part(
        &self,
        theme: &super::Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let can_remove = self.queue.idle();
        let entries = self
            .settings
            .catalogs
            .iter()
            .zip(&self.joined)
            .enumerate()
            .map(|(index, (entry, joined))| {
                let said = match joined {
                    Joined::Reading => Ok("読み込み中".to_owned()),
                    Joined::Added(count) => Ok(format!("モデル {count} 件を追加しました")),
                    Joined::Left(why) => Err(why.clone()),
                };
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
                    .child(match said {
                        Ok(said) => note_line(theme, said).into_any_element(),
                        Err(why) => {
                            trouble(theme, &format!("catalog-{index}"), why).into_any_element()
                        }
                    })
            });
        let can_pick = !self.picking_catalog;
        div()
            .flex()
            .flex_col()
            .gap(SP_2)
            .child(subheading(theme, "追加カタログ"))
            .children(entries)
            .child(
                row()
                    .child(
                        div()
                            .id("catalog-field")
                            .debug_selector(|| "catalog-field".to_owned())
                            .flex_grow(1.)
                            .flex_basis(px(220.))
                            .min_w(px(0.))
                            .px(BUTTON_PAD_X)
                            .py(BUTTON_PAD_Y)
                            .border_1()
                            .border_color(
                                if self.catalog_field.focus_handle(cx).is_focused(window) {
                                    theme.accent
                                } else {
                                    theme.border
                                },
                            )
                            .rounded(RADIUS_SM)
                            .bg(theme.surface_raised)
                            .text_size(FS_LABEL)
                            .line_height(gpui::relative(1.2))
                            .overflow_hidden()
                            .child(self.catalog_field.clone()),
                    )
                    .child(button(theme, "add-catalog", "追加", true).on_click(
                        cx.listener(|this, _, window, cx| this.add_typed_catalog(window, cx)),
                    ))
                    .child(
                        button(theme, "pick-catalog", "ファイルを選ぶ…", can_pick)
                            .when(can_pick, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| this.pick_catalog(cx)))
                            }),
                    ),
            )
            .children(
                self.catalog_trouble
                    .clone()
                    .map(|why| trouble(theme, "catalog", why)),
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
