//! How the desk is laid out in the install folder, the stages that install ComfyUI there, and how
//! it is started. Nothing here touches the disk: the stages are carried out by `install`.
//!
//! The program (ComfyUI, its custom nodes, Python, the environment, uv) is kept apart from what
//! is the user's (the models, ComfyUI's own data, the logs), so that the program can be replaced
//! or removed without touching them. Each stage done leaves a mark that names what it was done
//! with (its pin) and with what the stages it builds on were: a stage whose pin changed is done
//! again, and so is every stage that builds on one done again.

use std::{
    ffi::OsString,
    fmt::Write as _,
    path::{Path, PathBuf},
};

use image_desk_catalog::{Role, folders};
use image_desk_paths::System;

use super::pins::{Archive, OptionalNode, Origin, PINS, Pins, Uv, optional_node, sha256};
pub use crate::child::{Launch, Run};

/// The folders and files of the desk in the install folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    root: PathBuf,
    system: System,
}

impl Layout {
    #[must_use]
    pub fn new(root: PathBuf, system: System) -> Self {
        Self { root, system }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// ComfyUI itself, unpacked from its release and replaced whole.
    #[must_use]
    pub fn comfyui(&self) -> PathBuf {
        self.root.join("comfyui")
    }

    #[must_use]
    pub fn custom_node(&self, name: &str) -> PathBuf {
        self.comfyui().join("custom_nodes").join(name)
    }

    /// Where the models go, apart from ComfyUI: a file of a catalog lies at its path in it.
    #[must_use]
    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }

    /// What ComfyUI keeps of its own: its user folder (settings, workflows, database), its
    /// input, output, temporary and preview folders.
    #[must_use]
    pub fn data(&self) -> PathBuf {
        self.root.join("comfyui-data")
    }

    /// The uv executable.
    #[must_use]
    pub fn uv(&self) -> PathBuf {
        self.tools().join(self.executable("uv"))
    }

    fn tools(&self) -> PathBuf {
        self.root.join("tools")
    }

    /// The Pythons uv fetched.
    #[must_use]
    pub fn pythons(&self) -> PathBuf {
        self.root.join("python")
    }

    /// The Python environment ComfyUI runs in.
    #[must_use]
    pub fn venv(&self) -> PathBuf {
        self.root.join("venv")
    }

    /// The Python of the environment.
    #[must_use]
    pub fn python(&self) -> PathBuf {
        match self.system {
            System::Windows => self.venv().join("Scripts").join("python.exe"),
            System::Unix => self.venv().join("bin").join("python"),
        }
    }

    /// The marks of the stages done, a file for each.
    #[must_use]
    pub fn marks(&self) -> PathBuf {
        self.root.join("setup")
    }

    /// What uv keeps while it installs.
    #[must_use]
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    /// The archives and locks while an install goes on.
    #[must_use]
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// What the install and ComfyUI write out.
    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// Where an update of the launcher and the server is fetched to, and its record kept.
    #[must_use]
    pub fn update(&self) -> PathBuf {
        self.root.join("update")
    }

    /// The record of an update under way, read at a start to mend one cut off.
    #[must_use]
    pub fn update_record(&self) -> PathBuf {
        self.update().join("record.yaml")
    }

    /// Where ComfyUI is told the models are, written as it starts.
    #[must_use]
    pub fn model_paths(&self) -> PathBuf {
        self.root.join("extra_model_paths.yaml")
    }

    /// What an uninstall removes, by name: the program and what was kept to install it.
    #[must_use]
    pub fn program(&self) -> Vec<(&'static str, PathBuf)> {
        vec![
            ("導入の記録", self.marks()),
            ("ComfyUI", self.comfyui()),
            ("Python の環境", self.venv()),
            ("Python", self.pythons()),
            ("uv", self.tools()),
            ("導入中の一時ファイル", self.cache()),
            ("導入中の取得ファイル", self.downloads()),
            ("モデルの置き場の指定", self.model_paths()),
        ]
    }

    /// What an uninstall leaves, by name: what is the user's.
    #[must_use]
    pub fn kept(&self) -> Vec<(&'static str, PathBuf)> {
        vec![
            ("モデル", self.models()),
            ("ComfyUI の利用者データ", self.data()),
            ("ログ", self.logs()),
        ]
    }

    /// The environment uv runs in: its cache and the Pythons it fetches stay in the install
    /// folder, and nothing of the user's (configuration files, the Windows registry, the
    /// executables in the user's bin folder) is read or written.
    #[must_use]
    pub fn uv_env(&self) -> Vec<(OsString, OsString)> {
        [
            ("UV_CACHE_DIR", self.cache().join("uv").into_os_string()),
            ("UV_PYTHON_INSTALL_DIR", self.pythons().into_os_string()),
            (
                "UV_PYTHON_BIN_DIR",
                self.pythons().join("bin").into_os_string(),
            ),
            ("UV_NO_CONFIG", "1".into()),
            ("UV_NO_PROGRESS", "1".into()),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
    }

    /// uv run with `args` in the install folder.
    #[must_use]
    pub fn run_uv(&self, args: &[OsString]) -> Run {
        Run {
            program: self.uv(),
            args: args.to_vec(),
            dir: self.root.clone(),
            env: self.uv_env(),
        }
    }

    fn executable(&self, name: &str) -> String {
        match self.system {
            System::Windows => format!("{name}.exe"),
            System::Unix => name.to_owned(),
        }
    }

    fn uv_of(&self, pins: &Pins) -> Uv {
        match self.system {
            System::Windows => pins.uv_windows,
            System::Unix => pins.uv_linux,
        }
    }
}

/// What of an archive is unpacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Everything in its one top folder, into the folder named.
    Tree,
    /// The one file at this path in it, into the folder named under its own name.
    File(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    /// Fetches the archive, checks it and unpacks it into `into`.
    Unpack {
        archive: Archive,
        pick: Pick,
        into: PathBuf,
    },
    /// Writes `files` and runs uv with these arguments, in the install folder.
    Uv {
        args: Vec<OsString>,
        files: Vec<(PathBuf, &'static str)>,
    },
    /// Writes `files`, which the launcher carries.
    Write { files: Vec<(PathBuf, &'static str)> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The name of its mark.
    pub id: &'static str,
    /// What it does, as the window names it.
    pub label: String,
    /// What it is done with: the version and the checksum of what it installs.
    pub pin: String,
    /// The stages it builds on: done again, they have it done again.
    pub after: &'static [&'static str],
    /// The folder it fills alone, emptied before it is done.
    pub clears: Option<PathBuf>,
    pub work: Work,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub stages: Vec<Stage>,
}

/// How a stage stands by its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Done,
    /// No mark: never done, or begun and not finished.
    Missing,
    /// Done with other pins than now.
    Changed,
}

/// How far ComfyUI is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    Nothing,
    /// Some stages are done, others never were or did not finish.
    Partly,
    /// Done to its end with other pins than now: some stages changed, or are new.
    Outdated,
    Whole,
}

/// The stages that install ComfyUI into `layout` as pinned now.
#[must_use]
pub fn plan(layout: &Layout) -> Plan {
    plan_of(layout, &PINS)
}

/// The stages that install ComfyUI into `layout` as `pins` say: uv, ComfyUI and its custom
/// nodes, then Python, its environment, PyTorch and the packages, from their locks.
#[must_use]
pub fn plan_of(layout: &Layout, pins: &Pins) -> Plan {
    let mut stages = fetched(layout, pins);
    stages.extend(environment(layout, pins));
    Plan { stages }
}

/// Builds an install plan for the requested optional custom nodes (`node_ids`) into `layout`,
/// pinned to the current `comfyui` and `venv` stage marks.
///
/// # Errors
///
/// Tells when a requested node is unknown or unavailable on Windows (e.g. missing binary wheels),
/// without affecting any other node's lock.
pub fn optional_nodes_plan(layout: &Layout, node_ids: &[&str]) -> Result<Plan, String> {
    optional_nodes_plan_of(layout, &PINS, node_ids)
}

/// Builds an install plan for the requested optional custom nodes (`node_ids`) into `layout`
/// against `pins`, embedding the `comfyui` and `venv` stage mark hashes so updates or venv
/// recreation invalidate wiped optional nodes.
///
/// # Errors
///
/// Tells when a requested node is unknown or unavailable on Windows (e.g. missing binary wheels),
/// without affecting any other node's lock.
pub fn optional_nodes_plan_of(
    layout: &Layout,
    pins: &Pins,
    node_ids: &[&str],
) -> Result<Plan, String> {
    let mut resolved: Vec<&'static OptionalNode> = Vec::with_capacity(node_ids.len());
    for id in node_ids {
        let Some(opt) = optional_node(id) else {
            return Err(format!(
                "カスタムノード「{id}」はこのバージョンのランチャーでは導入に対応していません"
            ));
        };
        if let Some(reason) = opt.unavailable {
            return Err(format!("カスタムノード「{id}」を導入できません: {reason}"));
        }
        if !resolved.iter().any(|seen| seen.node.name == opt.node.name) {
            resolved.push(opt);
        }
    }
    let base = plan_of(layout, pins);
    let comfyui_hash = sha256(&base.mark_of("comfyui").unwrap_or_default());
    let venv_hash = sha256(&base.mark_of("venv").unwrap_or_default());
    let python = layout.python().into_os_string();
    let mut stages = Vec::new();
    for opt in resolved {
        let into = layout.custom_node(opt.node.name);
        let (label, pin, work) = match opt.node.origin {
            Origin::Fetched(archive) => (
                format!("{} の取得", opt.node.name),
                format!(
                    "{} {} comfyui:{comfyui_hash}",
                    opt.node.name,
                    pinned(&archive)
                ),
                Work::Unpack {
                    archive,
                    pick: Pick::Tree,
                    into: into.clone(),
                },
            ),
            Origin::Carried(files) => (
                format!("{} の配置", opt.node.name),
                format!(
                    "{} carried sha256:{} comfyui:{comfyui_hash}",
                    opt.node.name,
                    opt.node.origin.checksum()
                ),
                Work::Write {
                    files: files
                        .iter()
                        .map(|file| (into.join(file.name), file.text))
                        .collect(),
                },
            ),
        };
        stages.push(Stage {
            id: opt.node.name,
            label,
            pin,
            after: &[],
            clears: Some(into),
            work,
        });
        if let Some(lock) = opt.packages_lock {
            let lock_path = layout.downloads().join(opt.lock_file_name);
            let mut args = words(["pip", "install", "--python"]);
            args.push(python.clone());
            args.extend(words(["--require-hashes", "--no-deps"]));
            args.push("-r".into());
            args.push(lock_path.clone().into_os_string());
            stages.push(Stage {
                id: opt.packages_stage_id,
                label: format!("{} が使うパッケージの導入", opt.node.name),
                pin: format!(
                    "{} packages lock sha256:{} venv:{venv_hash}",
                    opt.node.name,
                    sha256(lock)
                ),
                after: &[],
                clears: None,
                work: Work::Uv {
                    args,
                    files: vec![(lock_path, lock)],
                },
            });
        }
    }
    Ok(Plan { stages })
}

/// Whether optional custom node `id` is installed in `layout` according to its stage marks and
/// the `comfyui` / `venv` marks it depends on.
#[must_use]
pub fn optional_node_installed(
    layout: &Layout,
    id: &str,
    kept: impl Fn(&str) -> Option<String>,
) -> bool {
    optional_node_installed_of(layout, &PINS, id, kept)
}

/// Whether optional custom node `id` is installed in `layout` for `pins`, requiring matching
/// `comfyui` (and `venv` when the node installs packages) base stage marks as well as the node's
/// own stage marks.
#[must_use]
pub fn optional_node_installed_of(
    layout: &Layout,
    pins: &Pins,
    id: &str,
    kept: impl Fn(&str) -> Option<String>,
) -> bool {
    let Ok(opt_plan) = optional_nodes_plan_of(layout, pins, &[id]) else {
        return false;
    };
    let base = plan_of(layout, pins);
    let comfyui_ok = base
        .mark_of("comfyui")
        .is_some_and(|mark| kept("comfyui").as_deref() == Some(mark.as_str()));
    if !comfyui_ok {
        return false;
    }
    let needs_venv = opt_plan
        .stages
        .iter()
        .any(|stage| matches!(stage.work, Work::Uv { .. }));
    if needs_venv {
        let venv_ok = base
            .mark_of("venv")
            .is_some_and(|mark| kept("venv").as_deref() == Some(mark.as_str()));
        if !venv_ok {
            return false;
        }
    }
    opt_plan.pending(kept).is_empty()
}

/// The stages that fetch and unpack: uv, ComfyUI and its custom nodes.
fn fetched(layout: &Layout, pins: &Pins) -> Vec<Stage> {
    let tool = layout.uv_of(pins);
    let mut stages = vec![
        Stage {
            id: "uv",
            label: format!("uv {} の取得", pins.uv_version),
            pin: format!("uv {} {}", pins.uv_version, pinned(&tool.archive)),
            after: &[],
            // the one file is written over
            clears: None,
            work: Work::Unpack {
                archive: tool.archive,
                pick: Pick::File(tool.entry),
                into: layout.tools(),
            },
        },
        Stage {
            id: "comfyui",
            label: format!("ComfyUI {} の取得", pins.comfyui_version),
            pin: format!("ComfyUI {} {}", pins.comfyui_version, pinned(&pins.comfyui)),
            after: &[],
            clears: Some(layout.comfyui()),
            work: Work::Unpack {
                archive: pins.comfyui,
                pick: Pick::Tree,
                into: layout.comfyui(),
            },
        },
    ];
    stages.extend(pins.nodes.iter().map(|node| {
        let into = layout.custom_node(node.name);
        let (label, pin, work) = match node.origin {
            Origin::Fetched(archive) => (
                format!("{} の取得", node.name),
                format!("{} {}", node.name, pinned(&archive)),
                Work::Unpack {
                    archive,
                    pick: Pick::Tree,
                    into: into.clone(),
                },
            ),
            Origin::Carried(files) => (
                format!("{} の配置", node.name),
                format!("{} carried sha256:{}", node.name, node.origin.checksum()),
                Work::Write {
                    files: files
                        .iter()
                        .map(|file| (into.join(file.name), file.text))
                        .collect(),
                },
            ),
        };
        Stage {
            id: node.name,
            label,
            pin,
            // it lies in ComfyUI's folder
            after: &["comfyui"],
            clears: Some(into),
            work,
        }
    }));
    stages
}

/// The stages uv does: Python, its environment, and PyTorch and the packages from their locks.
fn environment(layout: &Layout, pins: &Pins) -> [Stage; 4] {
    let python = layout.python().into_os_string();
    let locked = |name: &str| layout.downloads().join(name);
    let install = |lock: &str, indexes: &[&str]| {
        let mut args = words(["pip", "install", "--python"]);
        args.push(python.clone());
        args.extend(words(["--require-hashes", "--no-deps"]));
        args.extend(indexes.iter().map(OsString::from));
        args.push("-r".into());
        args.push(locked(lock).into_os_string());
        args
    };
    let mut venv = words([
        "venv",
        "--python",
        pins.python,
        "--managed-python",
        "--clear",
    ]);
    venv.push(layout.venv().into_os_string());
    [
        Stage {
            id: "python",
            label: format!("Python {} の取得", pins.python),
            pin: format!("Python {}", pins.python),
            after: &[],
            clears: Some(layout.pythons()),
            work: Work::Uv {
                args: words([
                    "python",
                    "install",
                    pins.python,
                    "--no-bin",
                    "--no-registry",
                ]),
                files: Vec::new(),
            },
        },
        Stage {
            id: "venv",
            label: "Python の環境の作成".to_owned(),
            // the environment names where its Python is
            pin: format!(
                "environment of Python {} at {}",
                pins.python,
                layout.venv().display()
            ),
            after: &["python"],
            clears: None,
            work: Work::Uv {
                args: venv,
                files: Vec::new(),
            },
        },
        Stage {
            id: "torch",
            label: "PyTorch（CUDA 13.0）の導入".to_owned(),
            pin: format!(
                "{} lock sha256:{}",
                pins.torch.join(" "),
                sha256(pins.torch_lock)
            ),
            after: &["venv"],
            clears: None,
            work: Work::Uv {
                args: install("torch.txt", &pins.index_args()),
                files: vec![(locked("torch.txt"), pins.torch_lock)],
            },
        },
        Stage {
            id: "packages",
            label: "ComfyUI が使うパッケージの導入".to_owned(),
            pin: format!("packages lock sha256:{}", sha256(pins.packages_lock)),
            after: &["venv"],
            clears: None,
            work: Work::Uv {
                args: install("packages.txt", &[]),
                files: vec![(locked("packages.txt"), pins.packages_lock)],
            },
        },
    ]
}

/// An archive as a mark names it.
fn pinned(archive: &Archive) -> String {
    format!("{} sha256:{}", archive.url, archive.sha256)
}

fn words<const N: usize>(words: [&str; N]) -> Vec<OsString> {
    words.into_iter().map(OsString::from).collect()
}

impl Plan {
    /// What the mark of the stage at `index` holds once it is done: its pin and those of the
    /// stages it builds on, each on a line of its own.
    #[must_use]
    pub fn mark(&self, index: usize) -> String {
        // the stage and those it builds on, near and far, in the order they are done
        let mut with = vec![false; self.stages.len()];
        with[index] = true;
        for at in (0..=index).rev() {
            if with[at] {
                for before in self.stages[at].after {
                    if let Some(found) = self.position(before) {
                        with[found] = true;
                    }
                }
            }
        }
        self.stages.iter().zip(with).filter(|(_, with)| *with).fold(
            String::new(),
            |mut mark, (stage, _)| {
                let _ = writeln!(mark, "{}: {}", stage.id, stage.pin);
                mark
            },
        )
    }

    /// The mark of the stage named `id`, if present in this plan.
    #[must_use]
    pub fn mark_of(&self, id: &str) -> Option<String> {
        self.position(id).map(|index| self.mark(index))
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.stages.iter().position(|stage| stage.id == id)
    }

    /// How each stage stands by the marks `kept` holds for each stage's id.
    #[must_use]
    pub fn states(&self, kept: impl Fn(&str) -> Option<String>) -> Vec<State> {
        self.stages
            .iter()
            .enumerate()
            .map(|(index, stage)| match kept(stage.id) {
                None => State::Missing,
                Some(mark) if mark == self.mark(index) => State::Done,
                Some(_) => State::Changed,
            })
            .collect()
    }

    /// The stages to do, in order: each not done, and each that builds on one of those.
    #[must_use]
    pub fn pending(&self, kept: impl Fn(&str) -> Option<String>) -> Vec<usize> {
        let mut to_do: Vec<bool> = self
            .states(kept)
            .into_iter()
            .map(|state| state != State::Done)
            .collect();
        // a stage comes after those it builds on: one pass in order reaches them all
        for (index, stage) in self.stages.iter().enumerate() {
            if stage
                .after
                .iter()
                .any(|before| self.position(before).is_some_and(|at| to_do[at]))
            {
                to_do[index] = true;
            }
        }
        (0..self.stages.len())
            .filter(|index| to_do[*index])
            .collect()
    }

    /// How far ComfyUI is installed, by the marks `kept` holds.
    #[must_use]
    pub fn installed(&self, kept: impl Fn(&str) -> Option<String>) -> Installed {
        let states = self.states(kept);
        // the stages are done in order: an install whose last stage was done went to its end,
        // with the stages pinned then, and one whose last is missing stopped before it
        let finished = states.last().is_some_and(|last| *last != State::Missing);
        if states.iter().all(|state| *state == State::Done) {
            Installed::Whole
        } else if states.iter().all(|state| *state == State::Missing) {
            Installed::Nothing
        } else if finished {
            Installed::Outdated
        } else {
            Installed::Partly
        }
    }
}

/// ComfyUI of `layout`, answering on this machine alone at `port`, with its models and its data
/// apart from it.
#[must_use]
pub fn launch(layout: &Layout, port: u16) -> Launch {
    let comfyui = layout.comfyui();
    let data = layout.data();
    let mut args = vec![
        OsString::from("-s"),
        comfyui.join("main.py").into_os_string(),
    ];
    args.extend(words([
        "--listen",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--disable-auto-launch",
    ]));
    for (flag, path) in [
        ("--extra-model-paths-config", layout.model_paths()),
        ("--user-directory", data.join("user")),
        ("--input-directory", data.join("input")),
        ("--output-directory", data.join("output")),
        // ComfyUI puts its temporary folder into this one
        ("--temp-directory", data.clone()),
        ("--previews-directory", data.join("previews")),
    ] {
        args.push(flag.into());
        args.push(path.into_os_string());
    }
    let mut folders: Vec<PathBuf> = ["user", "input", "output", "previews"]
        .into_iter()
        .map(|name| data.join(name))
        .collect();
    folders.extend(
        Role::ALL
            .into_iter()
            .flat_map(folders_of)
            .map(|folder| layout.models().join(folder)),
    );
    Launch {
        run: Run {
            program: layout.python(),
            // -s: nothing of the user's own site-packages
            args,
            dir: comfyui,
            // what it writes reaches the log at once, in UTF-8 on Windows as well
            env: [("PYTHONUNBUFFERED", "1"), ("PYTHONIOENCODING", "utf-8")]
                .map(|(key, value)| (key.into(), value.into()))
                .to_vec(),
        },
        url: format!("http://127.0.0.1:{port}"),
        probe: format!("http://127.0.0.1:{port}/system_stats"),
        log: layout.logs().join("comfyui.log"),
        folders,
        files: vec![(layout.model_paths(), model_paths(layout))],
    }
}

fn folders_of(role: Role) -> impl Iterator<Item = &'static str> {
    folders(role).iter().copied()
}

/// What tells ComfyUI where the models are: the folders of every role of a catalog file, in
/// the models folder of `layout`, first among the places it looks in.
#[must_use]
pub fn model_paths(layout: &Layout) -> String {
    // a single-quoted YAML string takes a path as it is, with a quote doubled
    let base = layout.models().display().to_string().replace('\'', "''");
    let mut yaml = format!(
        "# Written by image-desk-launcher as it starts ComfyUI: the models lie apart from it.\n\
         image-desk:\n  base_path: '{base}'\n  is_default: true\n"
    );
    for folder in Role::ALL.into_iter().flat_map(folders_of) {
        let _ = writeln!(yaml, "  {folder}: {folder}");
    }
    yaml
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comfyui::pins::{Node, carried_checksum};

    fn linux() -> Layout {
        Layout::new(PathBuf::from("/data/image-desk"), System::Unix)
    }

    /// The path `parts` in the install folder of `linux()`, as this system writes it out: its
    /// separator joins the parts that the layout joins.
    fn linux_at(parts: &[&str]) -> String {
        parts
            .iter()
            .fold(PathBuf::from("/data/image-desk"), |path, part| {
                path.join(part)
            })
            .display()
            .to_string()
    }

    fn windows() -> Layout {
        Layout::new(PathBuf::from(r"D:\image-desk"), System::Windows)
    }

    fn ids(plan: &Plan) -> Vec<&str> {
        plan.stages.iter().map(|stage| stage.id).collect()
    }

    fn uv_args(stage: &Stage) -> Vec<String> {
        match &stage.work {
            Work::Uv { args, .. } => args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
            Work::Unpack { .. } | Work::Write { .. } => panic!("{} runs no uv", stage.id),
        }
    }

    fn stage<'a>(plan: &'a Plan, id: &str) -> &'a Stage {
        plan.stages.iter().find(|stage| stage.id == id).unwrap()
    }

    fn at(plan: &Plan, id: &str) -> usize {
        plan.stages.iter().position(|stage| stage.id == id).unwrap()
    }

    /// The marks of `plan` once every stage is done, as the install folder keeps them.
    fn done(plan: &Plan) -> impl Fn(&str) -> Option<String> + use<> {
        let marks: Vec<_> = plan
            .stages
            .iter()
            .enumerate()
            .map(|(index, stage)| (stage.id, plan.mark(index)))
            .collect();
        move |id| {
            marks
                .iter()
                .find(|(of, _)| *of == id)
                .map(|(_, mark)| mark.clone())
        }
    }

    /// The ids of the stages of `plan` at `indices`.
    fn named(plan: &Plan, indices: &[usize]) -> Vec<&'static str> {
        indices.iter().map(|index| plan.stages[*index].id).collect()
    }

    #[test]
    fn the_stages_fetch_uv_comfyui_and_its_nodes_then_python_and_the_packages() {
        let plan = plan(&linux());
        assert_eq!(
            ids(&plan),
            [
                "uv",
                "comfyui",
                "ComfyUI-GGUF",
                "ComfyUI-Inpaint-CropAndStitch",
                "ComfyUI-KSR-Unofficial",
                "image-desk-ben3",
                "python",
                "venv",
                "torch",
                "packages"
            ]
        );
        for stage in &plan.stages {
            assert!(!stage.label.is_empty(), "{}", stage.id);
        }
        // each stage comes after those it builds on
        for (index, stage) in plan.stages.iter().enumerate() {
            for before in stage.after {
                assert!(at(&plan, before) < index, "{} after {before}", stage.id);
            }
        }
    }

    /// On Windows the server's state directory is by default the launcher's install folder and
    /// the folder of its log too: none of their names may be another's, nor begin it (as
    /// `image-desk.sqlite3-wal` begins with `image-desk.sqlite3`).
    #[test]
    fn the_install_folder_shares_no_name_with_the_server_s_state() {
        let layout = windows();
        let mut ours: Vec<String> = layout
            .program()
            .into_iter()
            .chain(layout.kept())
            .map(|(_, path)| {
                let inside = path.strip_prefix(layout.root()).expect("inside");
                inside.iter().next().unwrap().to_string_lossy().into_owned()
            })
            .collect();
        let log = image_desk_paths::launcher_log(System::Windows, |key| {
            (key == "LOCALAPPDATA").then(|| r"C:\Users\you\AppData\Local".into())
        })
        .unwrap();
        let log = log.file_name().unwrap().to_string_lossy().into_owned();
        ours.push(log.replace(".log", ".old.log"));
        ours.push(log);
        ours.push(
            layout
                .update()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        );
        // the executables, when they are put in the install folder, and what an update leaves
        // beside them
        for program in ["image-desk.exe", "image-desk-launcher.exe"] {
            ours.push(program.to_owned());
            ours.push(
                crate::update::swap::aside(Path::new(program))
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        ours.push(crate::update::swap::STAGED.to_owned());
        assert!(ours.len() > 10, "{ours:?}");
        let clashes = |a: &str, b: &str| {
            a == b || a.starts_with(&format!("{b}.")) || a.starts_with(&format!("{b}-"))
        };
        for server in image_desk_paths::in_state::ALL {
            for name in &ours {
                assert!(
                    !clashes(name, server) && !clashes(server, name),
                    "{name} and the server's {server}"
                );
            }
        }
    }

    #[test]
    fn the_program_the_models_and_the_data_lie_apart() {
        let layout = linux();
        assert_eq!(layout.comfyui(), PathBuf::from("/data/image-desk/comfyui"));
        assert_eq!(layout.models(), PathBuf::from("/data/image-desk/models"));
        assert_eq!(
            layout.data(),
            PathBuf::from("/data/image-desk/comfyui-data")
        );
        assert_eq!(layout.logs(), PathBuf::from("/data/image-desk/logs"));
        for (_, kept) in layout.kept() {
            for (_, removed) in layout.program() {
                assert!(
                    !kept.starts_with(&removed) && !removed.starts_with(&kept),
                    "{} and {}",
                    kept.display(),
                    removed.display()
                );
            }
        }
    }

    #[test]
    fn uv_is_the_build_of_the_system_and_lands_in_the_tools_folder() {
        let unpacked = |layout: &Layout| match stage(&plan(layout), "uv").work.clone() {
            Work::Unpack {
                archive,
                pick,
                into,
            } => (archive, pick, into),
            Work::Uv { .. } | Work::Write { .. } => panic!("uv is unpacked"),
        };
        let (archive, pick, into) = unpacked(&windows());
        assert_eq!(archive, PINS.uv_windows.archive);
        assert_eq!(pick, Pick::File("uv.exe"));
        assert_eq!(windows().uv(), into.join("uv.exe"));

        let (archive, pick, into) = unpacked(&linux());
        assert_eq!(archive, PINS.uv_linux.archive);
        assert_eq!(pick, Pick::File("uv-x86_64-unknown-linux-gnu/uv"));
        assert_eq!(linux().uv(), into.join("uv"));
        assert_eq!(
            stage(&plan(&linux()), "uv").clears,
            None,
            "it is written over"
        );
    }

    #[test]
    fn comfyui_and_its_nodes_are_unpacked_into_folders_emptied_first() {
        let plan = plan(&linux());
        let comfyui = stage(&plan, "comfyui");
        assert_eq!(
            comfyui.work,
            Work::Unpack {
                archive: PINS.comfyui,
                pick: Pick::Tree,
                into: linux().comfyui(),
            }
        );
        assert_eq!(comfyui.clears, Some(linux().comfyui()));
        let node = stage(&plan, "ComfyUI-GGUF");
        let folder = PathBuf::from("/data/image-desk/comfyui/custom_nodes/ComfyUI-GGUF");
        assert_eq!(
            node.work,
            Work::Unpack {
                archive: fetched(&PINS.nodes[0]),
                pick: Pick::Tree,
                into: folder.clone(),
            }
        );
        assert_eq!(node.clears, Some(folder));
        assert_eq!(node.after, ["comfyui"], "it lies in ComfyUI's folder");
    }

    /// The archive of a node fetched from its publisher.
    fn fetched(node: &Node) -> Archive {
        match node.origin {
            Origin::Fetched(archive) => archive,
            Origin::Carried(_) => panic!("{} is carried", node.name),
        }
    }

    #[test]
    fn a_node_the_launcher_carries_is_written_into_a_folder_emptied_first_as_its_files_are() {
        let plan = plan(&linux());
        let node = stage(&plan, "image-desk-ben3");
        let folder = PathBuf::from("/data/image-desk/comfyui/custom_nodes/image-desk-ben3");
        let Work::Write { files } = &node.work else {
            panic!("{:?}", node.work);
        };
        let names: Vec<_> = files
            .iter()
            .map(|(path, _)| path.strip_prefix(&folder).unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "__init__.py",
                "compat.py",
                "model.py",
                "requirements.txt",
                "LICENSE"
            ]
        );
        assert_eq!(node.clears, Some(folder));
        assert_eq!(node.after, ["comfyui"], "it lies in ComfyUI's folder");
        let Origin::Carried(carried) = PINS.nodes[at(&plan, "image-desk-ben3") - 2].origin else {
            panic!("it is carried");
        };
        assert!(
            node.pin.contains(&carried_checksum(carried)),
            "{}: done again when its files change",
            node.pin
        );
    }

    #[test]
    fn python_and_its_environment_are_made_by_uv_in_the_install_folder() {
        let plan = plan(&linux());
        let python = stage(&plan, "python");
        assert_eq!(
            uv_args(python),
            ["python", "install", "3.12.14", "--no-bin", "--no-registry"]
        );
        assert_eq!(python.clears, Some(linux().pythons()));
        let venv = stage(&plan, "venv");
        assert_eq!(
            uv_args(venv),
            [
                "venv",
                "--python",
                "3.12.14",
                "--managed-python",
                "--clear",
                &linux_at(&["venv"]),
            ]
        );
        assert_eq!(venv.after, ["python"]);
        let env: Vec<_> = linux()
            .uv_env()
            .into_iter()
            .map(|(key, value)| (key.into_string().unwrap(), value.into_string().unwrap()))
            .collect();
        for expected in [
            ("UV_CACHE_DIR", linux_at(&["cache", "uv"])),
            ("UV_PYTHON_INSTALL_DIR", linux_at(&["python"])),
            ("UV_PYTHON_BIN_DIR", linux_at(&["python", "bin"])),
            ("UV_NO_CONFIG", "1".to_owned()),
        ] {
            assert!(
                env.contains(&(expected.0.to_owned(), expected.1.clone())),
                "{expected:?} in {env:?}"
            );
        }
        let run = linux().run_uv(&[OsString::from("--version")]);
        assert_eq!(run.program, PathBuf::from("/data/image-desk/tools/uv"));
        assert_eq!(run.dir, PathBuf::from("/data/image-desk"));
        assert_eq!(run.env, linux().uv_env());
    }

    #[test]
    fn pytorch_and_the_packages_are_installed_from_their_locks_alone() {
        let plan = plan(&linux());
        let lock = |name: &str| PathBuf::from("/data/image-desk/downloads").join(name);
        let torch = stage(&plan, "torch");
        assert_eq!(
            uv_args(torch),
            [
                "pip",
                "install",
                "--python",
                &linux_at(&["venv", "bin", "python"]),
                "--require-hashes",
                "--no-deps",
                "--index-url",
                "https://download.pytorch.org/whl/cu130",
                "--extra-index-url",
                "https://pypi.org/simple",
                "--index-strategy",
                "unsafe-best-match",
                "-r",
                &linux_at(&["downloads", "torch.txt"]),
            ]
        );
        let Work::Uv { files, .. } = &torch.work else {
            unreachable!()
        };
        assert_eq!(*files, [(lock("torch.txt"), PINS.torch_lock)]);
        assert_eq!(torch.after, ["venv"]);

        let packages = stage(&plan, "packages");
        assert_eq!(
            uv_args(packages),
            [
                "pip",
                "install",
                "--python",
                &linux_at(&["venv", "bin", "python"]),
                "--require-hashes",
                "--no-deps",
                "-r",
                &linux_at(&["downloads", "packages.txt"]),
            ]
        );
        let Work::Uv { files, .. } = &packages.work else {
            unreachable!()
        };
        assert_eq!(*files, [(lock("packages.txt"), PINS.packages_lock)]);
        assert_eq!(packages.after, ["venv"]);

        let windows = super::plan(&windows());
        let python = &uv_args(stage(&windows, "torch"))[3];
        assert_eq!(
            PathBuf::from(python),
            PathBuf::from(r"D:\image-desk")
                .join("venv")
                .join("Scripts")
                .join("python.exe")
        );
    }

    #[test]
    fn a_mark_names_the_pins_of_the_stage_and_of_those_it_builds_on() {
        let plan = plan(&linux());
        let node = plan.mark(at(&plan, "ComfyUI-GGUF"));
        assert_eq!(node.lines().count(), 2, "{node}");
        for text in [
            "comfyui: ",
            "v0.47.1",
            PINS.comfyui.sha256,
            "ComfyUI-GGUF: ",
            fetched(&PINS.nodes[0]).sha256,
        ] {
            assert!(node.contains(text), "{text} in {node}");
        }
        let torch = plan.mark(at(&plan, "torch"));
        for text in [
            "python: Python 3.12.14",
            "venv: ",
            &linux_at(&["venv"]),
            "torch: ",
            "torch==2.14.1+cu130",
            &sha256(PINS.torch_lock),
        ] {
            assert!(torch.contains(text), "{text} in {torch}");
        }
        assert!(!torch.contains("comfyui"), "{torch}");
        let packages = plan.mark(at(&plan, "packages"));
        assert!(packages.contains(&sha256(PINS.packages_lock)), "{packages}");
        assert!(
            plan.mark(at(&plan, "uv"))
                .contains(PINS.uv_linux.archive.sha256)
        );
    }

    #[test]
    fn with_no_marks_everything_is_to_do_and_with_all_nothing() {
        let plan = plan(&linux());
        let all: Vec<_> = (0..plan.stages.len()).collect();
        assert_eq!(plan.pending(|_| None), all);
        assert_eq!(plan.installed(|_| None), Installed::Nothing);
        assert_eq!(plan.states(|_| None), vec![State::Missing; all.len()]);
        assert_eq!(plan.pending(done(&plan)), Vec::<usize>::new());
        assert_eq!(plan.installed(done(&plan)), Installed::Whole);
        // a mark of anything else does not count
        assert_eq!(plan.pending(|_| Some("done".to_owned())), all);
    }

    #[test]
    fn after_a_stop_the_stages_not_finished_and_those_built_on_them_are_done() {
        let plan = plan(&linux());
        let marks = done(&plan);
        // stopped while PyTorch was being installed again: the install went to its end before
        let stopped = |id: &str| (id != "torch").then(|| marks(id)).flatten();
        assert_eq!(named(&plan, &plan.pending(stopped)), ["torch"]);
        assert_eq!(plan.installed(stopped), Installed::Outdated);
        // a first install stopped there: nothing after it was done
        let first = |id: &str| {
            (!["torch", "packages"].contains(&id))
                .then(|| marks(id))
                .flatten()
        };
        assert_eq!(named(&plan, &plan.pending(first)), ["torch", "packages"]);
        assert_eq!(plan.installed(first), Installed::Partly);

        // the environment was made anew: what was installed into it is installed again
        let venv = |id: &str| (id != "venv").then(|| marks(id)).flatten();
        assert_eq!(
            named(&plan, &plan.pending(venv)),
            ["venv", "torch", "packages"]
        );

        // ComfyUI was unpacked anew: its custom nodes are unpacked into it again
        let comfyui = |id: &str| (id != "comfyui").then(|| marks(id)).flatten();
        assert_eq!(
            named(&plan, &plan.pending(comfyui)),
            [
                "comfyui",
                "ComfyUI-GGUF",
                "ComfyUI-Inpaint-CropAndStitch",
                "ComfyUI-KSR-Unofficial",
                "image-desk-ben3"
            ]
        );
    }

    #[test]
    fn a_pin_changed_has_its_stage_and_those_built_on_it_done_again_alone() {
        let before = plan(&linux());
        let marks = done(&before);
        let changed = |pins: Pins| {
            let after = plan_of(&linux(), &pins);
            let states = after.states(&marks);
            (
                named(&after, &after.pending(&marks)),
                states,
                after.installed(&marks),
            )
        };

        let (pending, states, installed) = changed(Pins {
            comfyui_version: "v0.48.0",
            comfyui: Archive {
                url: "https://example.com/v0.48.0.zip",
                ..PINS.comfyui
            },
            ..PINS
        });
        assert_eq!(
            pending,
            [
                "comfyui",
                "ComfyUI-GGUF",
                "ComfyUI-Inpaint-CropAndStitch",
                "ComfyUI-KSR-Unofficial",
                "image-desk-ben3"
            ]
        );
        assert_eq!(states[1], State::Changed);
        assert_eq!(installed, Installed::Outdated);

        let (pending, ..) = changed(Pins {
            torch_lock: "# another lock\n",
            ..PINS
        });
        assert_eq!(pending, ["torch"]);

        let (pending, ..) = changed(Pins {
            packages_lock: "# another lock\n",
            ..PINS
        });
        assert_eq!(pending, ["packages"]);

        let (pending, ..) = changed(Pins {
            python: "3.12.15",
            ..PINS
        });
        assert_eq!(pending, ["python", "venv", "torch", "packages"]);

        let (pending, ..) = changed(Pins {
            uv_linux: Uv {
                archive: Archive {
                    sha256: "0000000000000000000000000000000000000000000000000000000000000000",
                    ..PINS.uv_linux.archive
                },
                ..PINS.uv_linux
            },
            ..PINS
        });
        assert_eq!(pending, ["uv"]);

        // a mark missing besides one changed: not finished
        let after = plan_of(
            &linux(),
            &Pins {
                python: "3.12.15",
                ..PINS
            },
        );
        let gap = |id: &str| (id != "packages").then(|| marks(id)).flatten();
        assert_eq!(after.installed(gap), Installed::Partly);
    }

    #[test]
    fn nodes_pinned_anew_are_the_stages_to_do_of_an_install_done_before_and_it_is_outdated() {
        let after = plan(&linux());
        // an install done whole while the first nodes alone were pinned, by an earlier launcher
        for pinned in 1..PINS.nodes.len() {
            let before = plan_of(
                &linux(),
                &Pins {
                    nodes: &PINS.nodes[..pinned],
                    ..PINS
                },
            );
            let marks = done(&before);
            let anew: Vec<_> = PINS.nodes[pinned..].iter().map(|node| node.name).collect();
            assert_eq!(
                named(&after, &after.pending(&marks)),
                anew,
                "with the packages locked as they were, each node alone"
            );
            assert_eq!(after.installed(&marks), Installed::Outdated);

            // one stopped before its last stage, with the nodes still to come, goes on
            let stopped = |id: &str| (id != "packages").then(|| marks(id)).flatten();
            assert_eq!(after.installed(stopped), Installed::Partly);
        }
        assert!(
            PINS.nodes
                .iter()
                .any(|node| node.name == "ComfyUI-KSR-Unofficial"),
            "the node that makes a picture twice as large"
        );
    }

    #[test]
    fn another_install_folder_is_another_environment() {
        let here = plan(&linux());
        let marks = done(&here);
        let elsewhere = plan(&Layout::new(PathBuf::from("/elsewhere"), System::Unix));
        assert_eq!(
            named(&elsewhere, &elsewhere.pending(marks)),
            ["venv", "torch", "packages"],
            "the environment names where its Python is"
        );
    }

    #[test]
    fn comfyui_starts_with_the_models_and_its_data_apart_on_this_machine_alone() {
        let layout = linux();
        let launch = launch(&layout, 8190);
        assert_eq!(
            launch.run.program,
            PathBuf::from("/data/image-desk/venv/bin/python")
        );
        let args: Vec<_> = launch
            .run
            .args
            .iter()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "-s",
                &linux_at(&["comfyui", "main.py"]),
                "--listen",
                "127.0.0.1",
                "--port",
                "8190",
                "--disable-auto-launch",
                "--extra-model-paths-config",
                &linux_at(&["extra_model_paths.yaml"]),
                "--user-directory",
                &linux_at(&["comfyui-data", "user"]),
                "--input-directory",
                &linux_at(&["comfyui-data", "input"]),
                "--output-directory",
                &linux_at(&["comfyui-data", "output"]),
                "--temp-directory",
                &linux_at(&["comfyui-data"]),
                "--previews-directory",
                &linux_at(&["comfyui-data", "previews"]),
            ]
        );
        assert_eq!(launch.run.dir, layout.comfyui());
        assert_eq!(launch.url, "http://127.0.0.1:8190");
        assert_eq!(
            launch.log,
            PathBuf::from("/data/image-desk/logs/comfyui.log")
        );
        for expected in [("PYTHONUNBUFFERED", "1"), ("PYTHONIOENCODING", "utf-8")] {
            assert!(
                launch
                    .run
                    .env
                    .contains(&(expected.0.into(), expected.1.into())),
                "{expected:?}"
            );
        }
        assert_eq!(launch.files, [(layout.model_paths(), model_paths(&layout))]);
        // the user folder has to be there; and every folder of a catalog file
        for folder in [
            "comfyui-data/user",
            "comfyui-data/input",
            "comfyui-data/output",
            "models/diffusion_models",
            "models/text_encoders",
            "models/vae_approx",
            "models/checkpoints",
            "models/loras",
        ] {
            assert!(
                launch.folders.contains(&layout.root().join(folder)),
                "{folder}"
            );
        }
        assert_eq!(
            super::launch(&windows(), 8188).run.program,
            PathBuf::from(r"D:\image-desk")
                .join("venv")
                .join("Scripts")
                .join("python.exe")
        );
    }

    #[test]
    fn comfyui_is_told_the_folder_of_every_role_in_the_models_folder_first() {
        let yaml = model_paths(&linux());
        let parsed: serde_norway::Value = serde_norway::from_str(&yaml).unwrap();
        let entry = &parsed["image-desk"];
        assert_eq!(
            entry["base_path"].as_str(),
            Some(linux_at(&["models"]).as_str())
        );
        assert_eq!(entry["is_default"].as_bool(), Some(true));
        for role in Role::ALL {
            for folder in folders(role) {
                assert_eq!(entry[*folder].as_str(), Some(*folder), "{folder}");
            }
        }
        // a path with a quote in it stays one path
        let odd = PathBuf::from("/data/it's here");
        let parsed: serde_norway::Value =
            serde_norway::from_str(&model_paths(&Layout::new(odd.clone(), System::Unix))).unwrap();
        assert_eq!(
            parsed["image-desk"]["base_path"].as_str(),
            Some(odd.join("models").display().to_string().as_str())
        );
        // New pose / 3D model folders are automatically emitted from Role::ALL.
        for folder in [
            "controlnet",
            "sam3d_body",
            "vggt",
            "trellis2",
            "hunyuan3d",
            "unirig",
            "make_it_animatable",
        ] {
            assert_eq!(
                entry[folder].as_str(),
                Some(folder),
                "extra_model_paths.yaml should include {folder}"
            );
        }
    }

    #[test]
    fn optional_nodes_plan_builds_isolated_stages_and_rejects_unknown_nodes() {
        let layout = linux();
        // Default ComfyUI plan does not bundle optional 3D nodes.
        let default_plan = plan(&layout);
        let default_ids = ids(&default_plan);
        assert!(!default_ids.contains(&"ComfyUI-SAM3DBody"));
        assert!(!default_ids.contains(&"ComfyUI-OrbitX2V"));

        // Optional plan for a node with requirements has unpack + uv package stages.
        let opt = optional_nodes_plan(
            &layout,
            &[
                "ComfyUI-SAM3DBody",
                "ComfyUI_Make-It-Animatable",
                "ComfyUI-SAM3DBody",
            ],
        )
        .unwrap();
        assert_eq!(
            ids(&opt),
            [
                "ComfyUI-SAM3DBody",
                "packages-ComfyUI-SAM3DBody",
                "ComfyUI_Make-It-Animatable"
            ]
        );
        assert!(!optional_node_installed(
            &layout,
            "ComfyUI-SAM3DBody",
            |_| None
        ));
        // Without comfyui and venv marks, optional node marks alone do not count as installed.
        let opt_only = done(&opt);
        assert!(!optional_node_installed(
            &layout,
            "ComfyUI-SAM3DBody",
            &opt_only
        ));
        let base_marks = done(&default_plan);
        let both = |id: &str| base_marks(id).or_else(|| opt_only(id));
        assert!(optional_node_installed(&layout, "ComfyUI-SAM3DBody", both));
        assert!(optional_node_installed(
            &layout,
            "ComfyUI_Make-It-Animatable",
            both
        ));

        // Unknown node fails cleanly with an explicit reason.
        let err = optional_nodes_plan(&layout, &["ComfyUI-NoSuchNode"]).unwrap_err();
        assert!(err.contains("ComfyUI-NoSuchNode"), "{err}");
    }

    #[test]
    fn optional_nodes_require_matching_comfyui_and_venv_marks() {
        let layout = linux();
        let base_marks = done(&plan(&layout));
        let opt_marks = done(
            &optional_nodes_plan(
                &layout,
                &["ComfyUI-SAM3DBody", "ComfyUI_Make-It-Animatable"],
            )
            .unwrap(),
        );
        let all = |id: &str| base_marks(id).or_else(|| opt_marks(id));
        assert!(optional_node_installed(&layout, "ComfyUI-SAM3DBody", all));

        // Missing comfyui mark invalidates both nodes.
        let no_comfyui = |id: &str| (id != "comfyui").then(|| all(id)).flatten();
        assert!(!optional_node_installed(
            &layout,
            "ComfyUI-SAM3DBody",
            no_comfyui
        ));
        assert!(!optional_node_installed(
            &layout,
            "ComfyUI_Make-It-Animatable",
            no_comfyui
        ));

        // Missing venv mark invalidates package-using nodes, but not pure-file nodes.
        let no_venv = |id: &str| (id != "venv").then(|| all(id)).flatten();
        assert!(!optional_node_installed(
            &layout,
            "ComfyUI-SAM3DBody",
            no_venv
        ));
        assert!(optional_node_installed(
            &layout,
            "ComfyUI_Make-It-Animatable",
            no_venv
        ));
    }

    #[test]
    fn optional_nodes_require_reinstall_after_comfyui_update_or_venv_recreation() {
        let layout = linux();
        let opt_marks = done(
            &optional_nodes_plan(
                &layout,
                &["ComfyUI-SAM3DBody", "ComfyUI_Make-It-Animatable"],
            )
            .unwrap(),
        );

        // Updating ComfyUI pin invalidates node unpack stages (even after base comfyui updates).
        let updated_comfy = Pins {
            comfyui_version: "v0.48.0",
            comfyui: Archive {
                url: "https://example.com/v0.48.0.zip",
                ..PINS.comfyui
            },
            ..PINS
        };
        let base_updated_comfy = done(&plan_of(&layout, &updated_comfy));
        let after_comfy_update = |id: &str| base_updated_comfy(id).or_else(|| opt_marks(id));
        let opt_after_comfy = optional_nodes_plan_of(
            &layout,
            &updated_comfy,
            &["ComfyUI-SAM3DBody", "ComfyUI_Make-It-Animatable"],
        )
        .unwrap();
        assert_eq!(
            named(
                &opt_after_comfy,
                &opt_after_comfy.pending(after_comfy_update)
            ),
            ["ComfyUI-SAM3DBody", "ComfyUI_Make-It-Animatable"],
            "node archives must unpack again; unchanged venv packages stay done"
        );
        assert!(!optional_node_installed_of(
            &layout,
            &updated_comfy,
            "ComfyUI-SAM3DBody",
            after_comfy_update
        ));

        // Updating Python pin (recreating venv) invalidates optional package stages.
        let updated_python = Pins {
            python: "3.12.15",
            ..PINS
        };
        let base_updated_python = done(&plan_of(&layout, &updated_python));
        let after_venv_update = |id: &str| base_updated_python(id).or_else(|| opt_marks(id));
        let opt_after_venv = optional_nodes_plan_of(
            &layout,
            &updated_python,
            &["ComfyUI-SAM3DBody", "ComfyUI_Make-It-Animatable"],
        )
        .unwrap();
        assert_eq!(
            named(&opt_after_venv, &opt_after_venv.pending(after_venv_update)),
            ["packages-ComfyUI-SAM3DBody"],
            "venv recreation requires reinstalling optional packages"
        );
        assert!(!optional_node_installed_of(
            &layout,
            &updated_python,
            "ComfyUI-SAM3DBody",
            after_venv_update
        ));
        assert!(optional_node_installed_of(
            &layout,
            &updated_python,
            "ComfyUI_Make-It-Animatable",
            after_venv_update
        ));

        // Moving to another install folder changes the venv mark too.
        let elsewhere = Layout::new(PathBuf::from("/elsewhere"), System::Unix);
        let base_elsewhere = done(&plan(&elsewhere));
        let after_move = |id: &str| base_elsewhere(id).or_else(|| opt_marks(id));
        assert!(!optional_node_installed(
            &elsewhere,
            "ComfyUI-SAM3DBody",
            after_move
        ));
    }
}
