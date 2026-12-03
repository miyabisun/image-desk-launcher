//! How ComfyUI is laid out in the install folder, the stages that install it there, in order,
//! and how it is started. Nothing here touches the disk: the stages are carried out by
//! `install`, which keeps a mark of each stage done (`Plan::marks`) and goes on from the first
//! stage without one (`Plan::first_pending`).

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use image_desk_paths::System;
use sha2::{Digest as _, Sha256};

use super::pins::{self, Archive, COMFYUI_VERSION, NODES, PYTHON, TORCH, TORCH_INDEX, Uv};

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

    /// ComfyUI itself, unpacked from its release.
    #[must_use]
    pub fn comfyui(&self) -> PathBuf {
        self.root.join("comfyui")
    }

    /// Where the models go: the `models` folder of ComfyUI.
    #[must_use]
    pub fn models(&self) -> PathBuf {
        self.comfyui().join("models")
    }

    #[must_use]
    pub fn custom_node(&self, name: &str) -> PathBuf {
        self.comfyui().join("custom_nodes").join(name)
    }

    /// The uv executable.
    #[must_use]
    pub fn uv(&self) -> PathBuf {
        self.root.join("tools").join(self.executable("uv"))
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

    /// The archives while they are fetched and unpacked.
    #[must_use]
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// What the install and ComfyUI write out.
    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// The environment uv runs in: its cache and the Pythons it fetches stay in the install
    /// folder, and nothing of the user's (configuration files, the Windows registry, the
    /// executables in the user's bin folder) is read or written.
    #[must_use]
    pub fn uv_env(&self) -> Vec<(OsString, OsString)> {
        let python = self.root.join("python");
        [
            ("UV_CACHE_DIR", self.cache().join("uv").into_os_string()),
            ("UV_PYTHON_INSTALL_DIR", python.clone().into_os_string()),
            ("UV_PYTHON_BIN_DIR", python.join("bin").into_os_string()),
            ("UV_NO_CONFIG", "1".into()),
            ("UV_NO_PROGRESS", "1".into()),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
    }

    fn executable(&self, name: &str) -> String {
        match self.system {
            System::Windows => format!("{name}.exe"),
            System::Unix => name.to_owned(),
        }
    }

    fn uv_archive(&self) -> Uv {
        match self.system {
            System::Windows => pins::UV_WINDOWS,
            System::Unix => pins::UV_LINUX,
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
    /// Runs uv with these arguments, in the install folder.
    Uv(Vec<OsString>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The name of its mark.
    pub id: &'static str,
    /// What it does, as the window names it.
    pub label: String,
    pub work: Work,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub stages: Vec<Stage>,
}

/// The stages that install ComfyUI into `layout`: uv, ComfyUI and its custom nodes, then Python,
/// its environment, PyTorch and the packages ComfyUI and the nodes need.
#[must_use]
pub fn plan(layout: &Layout) -> Plan {
    let tool = layout.uv_archive();
    let python = layout.python().into_os_string();
    let mut stages = vec![
        Stage {
            id: "uv",
            label: format!("uv {} の取得", pins::UV_VERSION),
            work: Work::Unpack {
                archive: tool.archive,
                pick: Pick::File(tool.entry),
                into: layout
                    .uv()
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default(),
            },
        },
        Stage {
            id: "comfyui",
            label: format!("ComfyUI {COMFYUI_VERSION} の取得"),
            work: Work::Unpack {
                archive: pins::COMFYUI,
                pick: Pick::Tree,
                into: layout.comfyui(),
            },
        },
    ];
    stages.extend(NODES.iter().map(|node| Stage {
        id: node.name,
        label: format!("{} の取得", node.name),
        work: Work::Unpack {
            archive: node.archive,
            pick: Pick::Tree,
            into: layout.custom_node(node.name),
        },
    }));
    let mut requirements = vec![
        OsString::from("-r"),
        layout.comfyui().join("requirements.txt").into_os_string(),
    ];
    for node in &NODES {
        requirements.push("-r".into());
        requirements.push(
            layout
                .custom_node(node.name)
                .join("requirements.txt")
                .into(),
        );
    }
    stages.extend([
        Stage {
            id: "python",
            label: format!("Python {PYTHON} の取得"),
            work: uv(["python", "install", PYTHON, "--no-bin", "--no-registry"]),
        },
        Stage {
            id: "venv",
            label: "Python の環境の作成".to_owned(),
            work: Work::Uv(args(
                ["venv", "--python", PYTHON, "--managed-python", "--clear"],
                [layout.venv().into_os_string()],
            )),
        },
        Stage {
            id: "torch",
            label: "PyTorch（CUDA 13.0）の導入".to_owned(),
            work: Work::Uv(args(
                ["pip", "install", "--python"],
                [python.clone(), "--index-url".into(), TORCH_INDEX.into()]
                    .into_iter()
                    .chain(TORCH.map(OsString::from)),
            )),
        },
        Stage {
            id: "packages",
            label: "ComfyUI が使うパッケージの導入".to_owned(),
            work: Work::Uv(args(
                ["pip", "install", "--python"],
                std::iter::once(python).chain(requirements),
            )),
        },
    ]);
    Plan { stages }
}

fn uv<const N: usize>(words: [&str; N]) -> Work {
    Work::Uv(args(words, []))
}

fn args<const N: usize>(
    words: [&str; N],
    rest: impl IntoIterator<Item = OsString>,
) -> Vec<OsString> {
    words.into_iter().map(OsString::from).chain(rest).collect()
}

impl Plan {
    /// What each stage's mark holds once it is done: a digest of the stage and of every stage
    /// before it, so that a stage changed (another version, another folder) is done again with
    /// every stage after it.
    #[must_use]
    pub fn marks(&self) -> Vec<String> {
        let mut last = String::new();
        self.stages
            .iter()
            .map(|stage| {
                let mut digest = Sha256::new();
                digest.update(last.as_bytes());
                digest.update(b"\0");
                digest.update(stage.id.as_bytes());
                digest.update(key(&stage.work).as_encoded_bytes());
                last = hex(&digest.finalize());
                last.clone()
            })
            .collect()
    }

    /// The first stage not done yet, by the marks `kept` holds for each stage's id: none when
    /// all are done.
    #[must_use]
    pub fn first_pending(&self, kept: impl Fn(&str) -> Option<String>) -> Option<usize> {
        self.stages
            .iter()
            .zip(self.marks())
            .position(|(stage, mark)| kept(stage.id).as_deref() != Some(mark.as_str()))
    }
}

/// All that makes a stage what it is.
fn key(work: &Work) -> OsString {
    let mut key = OsString::new();
    let mut part = |text: &std::ffi::OsStr| {
        key.push("\0");
        key.push(text);
    };
    match work {
        Work::Unpack {
            archive,
            pick,
            into,
        } => {
            for text in [archive.url, archive.sha256, &archive.size.to_string()] {
                part(text.as_ref());
            }
            match pick {
                Pick::Tree => part("tree".as_ref()),
                Pick::File(entry) => part(format!("file {entry}").as_ref()),
            }
            part(into.as_os_str());
        }
        Work::Uv(args) => {
            part("uv".as_ref());
            for arg in args {
                part(arg);
            }
        }
    }
    key
}

/// The lowercase hexadecimal of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A program to run: what, with what, where, with which variables added to the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub dir: PathBuf,
    pub env: Vec<(OsString, OsString)>,
}

impl Layout {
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
}

/// ComfyUI as the launcher starts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub run: Run,
    /// Where it answers.
    pub url: String,
    /// What it writes out is kept here.
    pub log: PathBuf,
}

/// ComfyUI of `layout`, answering on this machine alone at `port`.
#[must_use]
pub fn launch(layout: &Layout, port: u16) -> Launch {
    let comfyui = layout.comfyui();
    Launch {
        run: Run {
            program: layout.python(),
            // -s: nothing of the user's own site-packages
            args: args(["-s"], [comfyui.join("main.py").into_os_string()])
                .into_iter()
                .chain(
                    [
                        "--listen",
                        "127.0.0.1",
                        "--port",
                        &port.to_string(),
                        "--disable-auto-launch",
                    ]
                    .map(OsString::from),
                )
                .collect(),
            dir: comfyui,
            // what it writes reaches the log at once, in UTF-8 on Windows as well
            env: [("PYTHONUNBUFFERED", "1"), ("PYTHONIOENCODING", "utf-8")]
                .map(|(key, value)| (key.into(), value.into()))
                .to_vec(),
        },
        url: format!("http://127.0.0.1:{port}"),
        log: layout.logs().join("comfyui.log"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux() -> Layout {
        Layout::new(PathBuf::from("/data/image-desk"), System::Unix)
    }

    fn windows() -> Layout {
        Layout::new(PathBuf::from(r"D:\image-desk"), System::Windows)
    }

    fn ids(plan: &Plan) -> Vec<&str> {
        plan.stages.iter().map(|stage| stage.id).collect()
    }

    fn uv_args(stage: &Stage) -> Vec<String> {
        match &stage.work {
            Work::Uv(args) => args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
            Work::Unpack { .. } => panic!("{} runs no uv", stage.id),
        }
    }

    fn stage<'a>(plan: &'a Plan, id: &str) -> &'a Stage {
        plan.stages.iter().find(|stage| stage.id == id).unwrap()
    }

    #[test]
    fn the_stages_fetch_uv_comfyui_and_its_nodes_then_python_and_the_packages() {
        assert_eq!(
            ids(&plan(&linux())),
            [
                "uv",
                "comfyui",
                "ComfyUI-GGUF",
                "python",
                "venv",
                "torch",
                "packages"
            ]
        );
        for stage in plan(&linux()).stages {
            assert!(!stage.label.is_empty(), "{}", stage.id);
        }
    }

    #[test]
    fn every_archive_is_pinned_by_its_checksum_and_size() {
        for layout in [linux(), windows()] {
            for stage in plan(&layout).stages {
                if let Work::Unpack { archive, .. } = stage.work {
                    assert!(archive.url.starts_with("https://"), "{}", archive.url);
                    assert_eq!(archive.sha256.len(), 64, "{}", archive.url);
                    assert!(
                        archive
                            .sha256
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                        "{}",
                        archive.url
                    );
                    assert!(archive.size > 0, "{}", archive.url);
                }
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
            Work::Uv(_) => panic!("uv is unpacked"),
        };
        let (archive, pick, into) = unpacked(&windows());
        assert_eq!(archive, pins::UV_WINDOWS.archive);
        assert_eq!(pick, Pick::File("uv.exe"));
        assert_eq!(into, PathBuf::from(r"D:\image-desk").join("tools"));
        assert_eq!(windows().uv(), into.join("uv.exe"));

        let (archive, pick, into) = unpacked(&linux());
        assert_eq!(archive, pins::UV_LINUX.archive);
        assert_eq!(pick, Pick::File("uv-x86_64-unknown-linux-gnu/uv"));
        assert_eq!(linux().uv(), into.join("uv"));
    }

    #[test]
    fn comfyui_and_its_nodes_are_unpacked_whole_with_the_models_in_comfyui() {
        let plan = plan(&linux());
        assert_eq!(
            stage(&plan, "comfyui").work,
            Work::Unpack {
                archive: pins::COMFYUI,
                pick: Pick::Tree,
                into: PathBuf::from("/data/image-desk/comfyui"),
            }
        );
        assert_eq!(
            stage(&plan, "ComfyUI-GGUF").work,
            Work::Unpack {
                archive: NODES[0].archive,
                pick: Pick::Tree,
                into: PathBuf::from("/data/image-desk/comfyui/custom_nodes/ComfyUI-GGUF"),
            }
        );
        assert_eq!(
            linux().models(),
            PathBuf::from("/data/image-desk/comfyui/models")
        );
    }

    #[test]
    fn python_and_its_environment_are_made_by_uv_in_the_install_folder() {
        let plan = plan(&linux());
        assert_eq!(
            uv_args(stage(&plan, "python")),
            ["python", "install", "3.12.14", "--no-bin", "--no-registry"]
        );
        assert_eq!(
            uv_args(stage(&plan, "venv")),
            [
                "venv",
                "--python",
                "3.12.14",
                "--managed-python",
                "--clear",
                "/data/image-desk/venv"
            ]
        );
        let env: Vec<_> = linux()
            .uv_env()
            .into_iter()
            .map(|(key, value)| (key.into_string().unwrap(), value.into_string().unwrap()))
            .collect();
        for expected in [
            ("UV_CACHE_DIR", "/data/image-desk/cache/uv"),
            ("UV_PYTHON_INSTALL_DIR", "/data/image-desk/python"),
            ("UV_PYTHON_BIN_DIR", "/data/image-desk/python/bin"),
            ("UV_NO_CONFIG", "1"),
        ] {
            assert!(
                env.contains(&(expected.0.to_owned(), expected.1.to_owned())),
                "{expected:?} in {env:?}"
            );
        }
        let run = linux().run_uv(&[OsString::from("--version")]);
        assert_eq!(run.program, PathBuf::from("/data/image-desk/tools/uv"));
        assert_eq!(run.dir, PathBuf::from("/data/image-desk"));
        assert_eq!(run.env, linux().uv_env());
    }

    #[test]
    fn pytorch_for_cuda_and_the_packages_go_into_the_environment() {
        let plan = plan(&linux());
        assert_eq!(
            uv_args(stage(&plan, "torch")),
            [
                "pip",
                "install",
                "--python",
                "/data/image-desk/venv/bin/python",
                "--index-url",
                "https://download.pytorch.org/whl/cu130",
                "torch==2.14.1+cu130",
                "torchvision==0.29.1+cu130",
                "torchaudio==2.11.0+cu130",
            ]
        );
        assert_eq!(
            uv_args(stage(&plan, "packages")),
            [
                "pip",
                "install",
                "--python",
                "/data/image-desk/venv/bin/python",
                "-r",
                "/data/image-desk/comfyui/requirements.txt",
                "-r",
                "/data/image-desk/comfyui/custom_nodes/ComfyUI-GGUF/requirements.txt",
            ]
        );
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
    fn with_no_marks_it_begins_at_the_first_stage_and_with_all_it_is_done() {
        let plan = plan(&linux());
        assert_eq!(plan.first_pending(|_| None), Some(0));
        let marks: Vec<_> = plan.marks();
        assert_eq!(marks.len(), plan.stages.len());
        let all = |id: &str| {
            let at = plan.stages.iter().position(|stage| stage.id == id)?;
            Some(marks[at].clone())
        };
        assert_eq!(plan.first_pending(all), None);
    }

    #[test]
    fn after_a_stop_it_goes_on_from_the_first_stage_without_its_mark() {
        let plan = plan(&linux());
        let marks = plan.marks();
        // stopped while PyTorch was being installed: the stages before it are done
        let torch = plan
            .stages
            .iter()
            .position(|stage| stage.id == "torch")
            .unwrap();
        let kept = |id: &str| {
            let at = plan.stages.iter().position(|stage| stage.id == id)?;
            (at < torch).then(|| marks[at].clone())
        };
        assert_eq!(plan.first_pending(kept), Some(torch));

        // a mark that is there after one missing does not count
        let gap = |id: &str| {
            let at = plan.stages.iter().position(|stage| stage.id == id)?;
            (at != 1).then(|| marks[at].clone())
        };
        assert_eq!(plan.first_pending(gap), Some(1));

        // nor does one that holds anything else
        assert_eq!(plan.first_pending(|_| Some("done".to_owned())), Some(0));
    }

    #[test]
    fn a_stage_changed_is_done_again_with_every_stage_after_it() {
        let before = plan(&linux());
        let marks = before.marks();
        let kept = |id: &str| {
            let at = before.stages.iter().position(|stage| stage.id == id)?;
            Some(marks[at].clone())
        };
        let mut after = before.clone();
        let venv = after
            .stages
            .iter()
            .position(|stage| stage.id == "venv")
            .unwrap();
        after.stages[venv].work = uv(["venv", "--python", "3.13.0"]);
        assert_eq!(after.first_pending(kept), Some(venv));
        let changed = after.marks();
        assert_eq!(
            changed[..venv],
            marks[..venv],
            "the stages before are as they were"
        );
        for at in venv..marks.len() {
            assert_ne!(changed[at], marks[at], "{}", after.stages[at].id);
        }

        // another install folder is another install
        let elsewhere = plan(&Layout::new(PathBuf::from("/elsewhere"), System::Unix));
        assert_eq!(elsewhere.first_pending(kept), Some(0));
    }

    #[test]
    fn comfyui_starts_from_its_folder_in_the_environment_on_this_machine_alone() {
        let launch = launch(&linux(), 8190);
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
                "/data/image-desk/comfyui/main.py",
                "--listen",
                "127.0.0.1",
                "--port",
                "8190",
                "--disable-auto-launch",
            ]
        );
        assert_eq!(launch.run.dir, PathBuf::from("/data/image-desk/comfyui"));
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
        assert_eq!(
            super::launch(&windows(), 8188).run.program,
            PathBuf::from(r"D:\image-desk")
                .join("venv")
                .join("Scripts")
                .join("python.exe")
        );
    }
}
