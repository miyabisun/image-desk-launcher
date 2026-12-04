//! What ComfyUI is installed from, pinned: each archive by where it is fetched from, its size
//! and its SHA-256, the Python uv fetches, and the packages of the environment, locked with the
//! hashes of their files (`locks/`). ComfyUI is the version image-desk's graphs are drawn with,
//! and PyTorch is built for the same CUDA line as there.
//!
//! The locks are made from these pins by `cargo run -p image-desk-launcher --example lock`,
//! which is run again whenever ComfyUI, a custom node or PyTorch changes: each lock names in its
//! first lines what it was made from, and the tests check that against the pins.

use crate::fetch::Pin;

/// How an archive is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    TarGz,
}

/// A file fetched from its publisher and checked before it is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Archive {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    pub kind: Kind,
}

impl Archive {
    /// The archive as it is fetched and checked.
    #[must_use]
    pub fn pin(&self) -> Pin<'static> {
        Pin {
            url: self.url,
            sha256: self.sha256,
            size: self.size,
        }
    }

    /// The name the archive is kept under while it is fetched and unpacked: the last part of its
    /// URL.
    #[must_use]
    pub fn file_name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or(self.url)
    }
}

/// The uv of one system: its archive and the path of the executable in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uv {
    pub archive: Archive,
    pub entry: &'static str,
}

/// A custom node of ComfyUI, put into `custom_nodes/<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub name: &'static str,
    pub archive: Archive,
    /// Whether it needs packages (its `requirements.txt`), which the lock of the packages takes
    /// in; one that needs none takes no part in the lock, nor is the environment changed for it.
    pub requirements: bool,
}

/// Everything an install is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pins {
    pub uv_version: &'static str,
    /// The single executable that fetches Python and installs the packages.
    pub uv_windows: Uv,
    pub uv_linux: Uv,
    pub comfyui_version: &'static str,
    /// The source of the tagged release: every file of ComfyUI under one top folder.
    pub comfyui: Archive,
    pub nodes: &'static [Node],
    /// The Python uv fetches (a build of python-build-standalone) and makes the environment of.
    pub python: &'static str,
    /// PyTorch for CUDA 13.0, from its own index; the packages it needs come from PyPI, which
    /// is looked in first (`index_args`).
    pub torch_index: &'static str,
    pub torch: &'static [&'static str],
    /// The lock of PyTorch and what it needs, for every system, from `torch_index` and PyPI.
    pub torch_lock: &'static str,
    /// The lock of the packages ComfyUI and its custom nodes need but PyTorch, for every system,
    /// from PyPI and agreeing with `torch_lock`.
    pub packages_lock: &'static str,
}

/// What the launcher installs.
pub const PINS: Pins = Pins {
    uv_version: "0.12.10",
    uv_windows: Uv {
        archive: Archive {
            url: "https://github.com/astral-sh/uv/releases/download/0.12.10/uv-x86_64-pc-windows-msvc.zip",
            sha256: "f65744f94072152b1f86ba2aace4d01f1124d9a8ecb235805039e3718c36cac2",
            size: 16_989_876,
            kind: Kind::Zip,
        },
        entry: "uv.exe",
    },
    uv_linux: Uv {
        archive: Archive {
            url: "https://github.com/astral-sh/uv/releases/download/0.12.10/uv-x86_64-unknown-linux-gnu.tar.gz",
            sha256: "173d95a0c32d18c896c46ba6fafbf3cf9c14ab74b033f81b76c883ef492a976b",
            size: 19_339_402,
            kind: Kind::TarGz,
        },
        entry: "uv-x86_64-unknown-linux-gnu/uv",
    },
    comfyui_version: "v0.47.1",
    comfyui: Archive {
        url: "https://github.com/Comfy-Org/ComfyUI/archive/refs/tags/v0.47.1.zip",
        sha256: "bd6507c4d9a723e97d01fa27e6d0950ec0d0d2b860653664c2b4b980dd45f504",
        size: 13_723_970,
        kind: Kind::Zip,
    },
    nodes: &NODES,
    python: "3.12.14",
    torch_index: "https://download.pytorch.org/whl/cu130",
    torch: &[
        "torch==2.14.1+cu130",
        "torchvision==0.29.1+cu130",
        "torchaudio==2.11.0+cu130",
    ],
    torch_lock: include_str!("../../locks/torch.txt"),
    packages_lock: include_str!("../../locks/packages.txt"),
};

/// The custom nodes the graphs of image-desk use: ComfyUI-GGUF loads a model or a text encoder
/// kept as GGUF (`UnetLoaderGGUF`, `CLIPLoaderGGUF`); Inpaint Crop and Stitch crops a picture
/// round its mask to be drawn again and puts it back (`InpaintCropImproved`,
/// `InpaintStitchImproved`), the commit agent-hub's ComfyUI has. Pure Python: nothing is
/// compiled, and the second needs no package beyond ComfyUI's.
const NODES: [Node; 2] = [
    Node {
        name: "ComfyUI-GGUF",
        archive: Archive {
            url: "https://github.com/molbal/ComfyUI-GGUF/archive/61843db580f8549a85b0a1ed850d550079fadfee.zip",
            sha256: "ebe122a26e410015126cc8b42fd63edb7bb37d5c5f2c31527210c10e5b2c1549",
            size: 970_184,
            kind: Kind::Zip,
        },
        requirements: true,
    },
    Node {
        name: "ComfyUI-Inpaint-CropAndStitch",
        archive: Archive {
            url: "https://github.com/lquesada/ComfyUI-Inpaint-CropAndStitch/archive/6005efc02f7745649118edd89cdd084c2b9bd3ae.zip",
            sha256: "eb85ab14b454b66877d97b7c32462cda5f987a702baeb851fd2f82742cbc929b",
            size: 12_507_790,
            kind: Kind::Zip,
        },
        requirements: false,
    },
];

/// PyPI, where every package but PyTorch's own comes from.
pub const PYPI: &str = "https://pypi.org/simple";

impl Pins {
    /// How uv is told where PyTorch and what it needs come from, as it locks and as it installs
    /// them: a version is taken from PyPI when it is there (the copies on PyTorch's index do not
    /// all match the hashes listed for them), and from PyTorch's index when it is there alone.
    #[must_use]
    pub fn index_args(&self) -> [&'static str; 6] {
        [
            "--index-url",
            self.torch_index,
            "--extra-index-url",
            PYPI,
            "--index-strategy",
            "unsafe-best-match",
        ]
    }

    /// The names of the packages of PyTorch (`torch`), which the lock of the packages leaves
    /// out.
    pub fn torch_names(&self) -> impl Iterator<Item = &'static str> + use<> {
        self.torch
            .iter()
            .map(|spec| spec.split("==").next().unwrap_or(spec))
    }

    /// The first lines of the lock of PyTorch: what it was made from.
    #[must_use]
    pub fn torch_lock_header(&self) -> String {
        format!(
            "# PyTorch for ComfyUI, locked for every system with the hashes of its files by\n\
             #   cargo run -p image-desk-launcher --example lock\n\
             # from {} at {} and {PYPI}\n",
            self.torch.join(" "),
            self.torch_index
        )
    }

    /// The first lines of the lock of the packages: what it was made from, the lock of PyTorch
    /// among them.
    #[must_use]
    pub fn packages_lock_header(&self) -> String {
        use std::fmt::Write as _;

        let mut from = format!(
            "# from ComfyUI {} (sha256 {})\n",
            self.comfyui_version, self.comfyui.sha256
        );
        for node in self.nodes.iter().filter(|node| node.requirements) {
            let _ = writeln!(from, "# and {} (sha256 {})", node.name, node.archive.sha256);
        }
        format!(
            "# The packages ComfyUI and its custom nodes need but PyTorch, locked for every system\n\
             # with the hashes of their files by\n\
             #   cargo run -p image-desk-launcher --example lock\n\
             {from}\
             # agreeing with the lock of PyTorch (sha256 {})\n",
            sha256(self.torch_lock)
        )
    }
}

/// The SHA-256 of `text`, in lowercase hexadecimal.
#[must_use]
pub fn sha256(text: &str) -> String {
    use sha2::{Digest as _, Sha256};
    crate::fetch::hex(&Sha256::digest(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_that_needs_no_package_takes_no_part_in_the_lock() {
        let header = PINS.packages_lock_header();
        for node in PINS.nodes {
            assert_eq!(
                header.contains(node.name),
                node.requirements,
                "{}",
                node.name
            );
        }
        assert!(PINS.nodes.iter().any(|node| !node.requirements));
    }

    #[test]
    fn every_archive_is_pinned_by_its_checksum_and_size() {
        let archives = [PINS.uv_windows.archive, PINS.uv_linux.archive, PINS.comfyui]
            .into_iter()
            .chain(PINS.nodes.iter().map(|node| node.archive));
        for archive in archives {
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

    /// A lock made from other pins would install something else than they say: the lock is
    /// made again whenever they change.
    #[test]
    fn the_locks_were_made_from_the_pins_as_they_are() {
        assert!(
            PINS.torch_lock.starts_with(&PINS.torch_lock_header()),
            "run `cargo run -p image-desk-launcher --example lock`"
        );
        assert!(
            PINS.packages_lock.starts_with(&PINS.packages_lock_header()),
            "run `cargo run -p image-desk-launcher --example lock`"
        );
    }

    #[test]
    fn the_locks_pin_every_package_with_the_hashes_of_its_files() {
        for spec in PINS.torch {
            assert!(PINS.torch_lock.contains(&format!("\n{spec} ")), "{spec}");
        }
        for lock in [PINS.torch_lock, PINS.packages_lock] {
            let packages = lock
                .lines()
                .filter(|line| line.starts_with(|c: char| c.is_ascii_alphanumeric()));
            let mut count = 0;
            for line in packages {
                count += 1;
                assert!(line.contains("=="), "{line}");
            }
            assert!(count > 0);
            assert!(lock.contains("--hash=sha256:"));
        }
        for name in PINS.torch_names() {
            assert!(
                !PINS.packages_lock.contains(&format!("\n{name}==")),
                "{name} comes from the lock of PyTorch alone"
            );
        }
    }

    #[test]
    fn the_names_of_the_packages_of_pytorch_are_taken_from_their_pins() {
        assert_eq!(
            PINS.torch_names().collect::<Vec<_>>(),
            ["torch", "torchvision", "torchaudio"]
        );
    }
}
