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
    pub origin: Origin,
    /// Whether it needs packages (its `requirements.txt`), which the lock of the packages takes
    /// in; one that needs none takes no part in the lock, nor is the environment changed for it.
    pub requirements: bool,
}

/// Where a custom node comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Its publisher's archive, at a commit.
    Fetched(Archive),
    /// The launcher itself, which carries its files (`image-desk-nodes`): always of the
    /// launcher's version, and fetched from nowhere.
    Carried(&'static [Carried]),
}

/// A file of a node the launcher carries: its name in the node's folder, and what it holds.
pub use image_desk_nodes::File as Carried;

impl Origin {
    /// What a mark names it by: the archive's checksum, or that of the files carried.
    #[must_use]
    pub fn checksum(&self) -> String {
        match self {
            Self::Fetched(archive) => archive.sha256.to_owned(),
            Self::Carried(files) => carried_checksum(files),
        }
    }
}

impl Node {
    /// What a carried node lists in its `requirements.txt`; none for a node fetched, whose
    /// archive holds its own.
    #[must_use]
    pub fn requirements_text(&self) -> Option<&'static str> {
        match self.origin {
            Origin::Fetched(_) => None,
            Origin::Carried(files) => files
                .iter()
                .find(|file| file.name == "requirements.txt")
                .map(|file| file.text),
        }
    }

    /// What the lock of the packages names it by: the archive it takes the requirements from,
    /// or the requirements a carried node lists, so that the lock stands while its code alone
    /// changes.
    #[must_use]
    pub fn lock_checksum(&self) -> String {
        match (self.origin, self.requirements_text()) {
            (Origin::Carried(_), Some(text)) => carried_checksum(&[Carried {
                name: "requirements.txt",
                text,
            }]),
            (origin, _) => origin.checksum(),
        }
    }
}

/// The SHA-256 of carried files, of their names and what they hold, the same on every system:
/// Git on Windows may check a file out with its lines ended by CR LF.
#[must_use]
pub fn carried_checksum(files: &[Carried]) -> String {
    use sha2::{Digest as _, Sha256};

    let mut hash = Sha256::new();
    for file in files {
        hash.update(file.name.as_bytes());
        hash.update([0]);
        hash.update(file.text.replace('\r', "").as_bytes());
        hash.update([0]);
    }
    crate::fetch::hex(&hash.finalize())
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
/// `InpaintStitchImproved`); KSR-Unofficial runs Kandinsky `ImageSR` 2.0, the tool that makes a
/// picture twice as large (`KandinskySRModelLoader`, `KandinskySRUpscale`), each at the commit
/// image-desk's graphs are made and tried with; and image-desk's own node of BEN3, the tool that
/// takes a picture's background out (`BEN3RemoveBackground`), carried in the launcher. Pure
/// Python: nothing is compiled. Inpaint Crop and Stitch and KSR-Unofficial need no package beyond
/// ComfyUI's (KSR-Unofficial's `pyproject.toml` lists none, and its README says so); the node of
/// BEN3 needs transformers' `DINOv3ViTModel` and `OpenCV`.
const NODES: [Node; 4] = [
    Node {
        name: "ComfyUI-GGUF",
        origin: Origin::Fetched(Archive {
            url: "https://github.com/molbal/ComfyUI-GGUF/archive/61843db580f8549a85b0a1ed850d550079fadfee.zip",
            sha256: "ebe122a26e410015126cc8b42fd63edb7bb37d5c5f2c31527210c10e5b2c1549",
            size: 970_184,
            kind: Kind::Zip,
        }),
        requirements: true,
    },
    Node {
        name: "ComfyUI-Inpaint-CropAndStitch",
        origin: Origin::Fetched(Archive {
            url: "https://github.com/lquesada/ComfyUI-Inpaint-CropAndStitch/archive/6005efc02f7745649118edd89cdd084c2b9bd3ae.zip",
            sha256: "eb85ab14b454b66877d97b7c32462cda5f987a702baeb851fd2f82742cbc929b",
            size: 12_507_790,
            kind: Kind::Zip,
        }),
        requirements: false,
    },
    Node {
        name: "ComfyUI-KSR-Unofficial",
        origin: Origin::Fetched(Archive {
            url: "https://github.com/the-aSak/ComfyUI-KSR-Unofficial/archive/d4d6038c91edf41ce6785ab36b848fe557d4c55e.zip",
            sha256: "7bd90e30ecfe57372daeaabbfb21c6e7c7f8368007971abece0ce358f3a045e6",
            size: 2_263_583,
            kind: Kind::Zip,
        }),
        requirements: false,
    },
    Node {
        name: image_desk_nodes::BEN3.name,
        origin: Origin::Carried(image_desk_nodes::BEN3.files),
        requirements: true,
    },
];

/// An optional custom node installed on demand when a user installs a bundle that needs it.
/// Kept out of the default ComfyUI install so users who do not use 3D features stay lightweight
/// and isolated from optional dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionalNode {
    pub node: Node,
    /// Stage id used for the optional package installation mark.
    pub packages_stage_id: &'static str,
    /// File name written under `downloads/` while running `uv pip install`.
    pub lock_file_name: &'static str,
    /// Hash-locked requirements compatible with `PINS.torch_lock`, or `None` when the node needs
    /// no extra packages.
    pub packages_lock: Option<&'static str>,
    /// Explicit reason when Windows binary wheels are unavailable; `None` when installable.
    pub unavailable: Option<&'static str>,
}

/// Optional 3D / pose custom nodes, pinned by commit archive SHA-256 and hash-locked packages.
///
/// Only custom nodes that run cleanly inside the launcher's isolated Windows Python 3.12 venv
/// without `comfy-env`/`pixi`, `git`, Blender (`bpy`), or CUDA compilation (`nvcc`) are marked
/// installable (`unavailable: None`). Nodes superseded by ComfyUI `v0.47.1` core nodes or
/// requiring unsupported toolchains carry an explicit `unavailable` reason.
pub const OPTIONAL_NODES: [OptionalNode; 7] = [
    OptionalNode {
        node: Node {
            name: "ComfyUI-OrbitX2V",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/OrientLuna/ComfyUI-OrbitX2V/archive/db90cf62ea7555850404285af5f97d8863bd66ad.zip",
                sha256: "497d420327de098a9e87ff26b5e84352e4a156a374bfa93fda16e50901d71aef",
                size: 28_971,
                kind: Kind::Zip,
            }),
            requirements: true,
        },
        packages_stage_id: "packages-ComfyUI-OrbitX2V",
        lock_file_name: "optional-ComfyUI-OrbitX2V.txt",
        packages_lock: Some(include_str!("../../locks/optional/ComfyUI-OrbitX2V.txt")),
        unavailable: None,
    },
    OptionalNode {
        node: Node {
            name: "ComfyUI-SAM3DBody",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/PozzettiAndrea/ComfyUI-SAM3DBody/archive/6800ef98f25e407f46ad06e5ab8bb5c62e8cec8e.zip",
                sha256: "67bd7923957417fbcc6a13269c331e6b8ac359999ab6ddca7d92ee8ad0fbcf6e",
                size: 14_248_057,
                kind: Kind::Zip,
            }),
            requirements: false,
        },
        packages_stage_id: "packages-ComfyUI-SAM3DBody",
        lock_file_name: "optional-ComfyUI-SAM3DBody.txt",
        packages_lock: None,
        unavailable: Some(
            "SAM 3D Body は ComfyUI v0.47.1 標準ノードで動作します（カスタムノード版は comfy-env・pixi・bpy・CUDA 拡張を要求するためランチャー単体では導入できません）",
        ),
    },
    OptionalNode {
        node: Node {
            name: "ComfyUI-TRELLIS2",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/PozzettiAndrea/ComfyUI-TRELLIS2/archive/3e696f2cf174dba141c9efce0205e9a2d87e908a.zip",
                sha256: "06a4e4e86e8c437da31a07cc6ec98765bd80a448111ba67edd929b470ab2fbc2",
                size: 23_542_999,
                kind: Kind::Zip,
            }),
            requirements: false,
        },
        packages_stage_id: "packages-ComfyUI-TRELLIS2",
        lock_file_name: "optional-ComfyUI-TRELLIS2.txt",
        packages_lock: None,
        unavailable: Some(
            "TRELLIS.2 は ComfyUI v0.47.1 標準ノードで動作します（カスタムノード版は comfy-env・pixi・flex_gemm / cumesh 等の CUDA 拡張を要求するためランチャー単体では導入できません）",
        ),
    },
    OptionalNode {
        node: Node {
            name: "ComfyUI-Hunyuan3DWrapper",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/kijai/ComfyUI-Hunyuan3DWrapper/archive/2609efa38f6a98292476f714839b7c1e5f9b699a.zip",
                sha256: "ce0fb736e27e2d77f646a95cd9970e7ff9d3256507d83f443e70a062adb0b9db",
                size: 6_739_999,
                kind: Kind::Zip,
            }),
            requirements: false,
        },
        packages_stage_id: "packages-ComfyUI-Hunyuan3DWrapper",
        lock_file_name: "optional-ComfyUI-Hunyuan3DWrapper.txt",
        packages_lock: None,
        unavailable: Some(
            "Hunyuan3D は ComfyUI v0.47.1 標準ノードで動作します（カスタムノード版は PyTorch 2.6 + CUDA 12.6 専用 custom_rasterizer / nvcc ビルドを要求するためランチャー単体では導入できません）",
        ),
    },
    OptionalNode {
        node: Node {
            name: "ComfyUI-UniRig",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/PozzettiAndrea/ComfyUI-UniRig/archive/69ee59dc459d2da7cb0291930c1f944886c31d7c.zip",
                sha256: "66bfd0f8ee417eca6fb6685baafa0fb3c3796f14892e6536e6912c9d05dc3fe3",
                size: 28_997_346,
                kind: Kind::Zip,
            }),
            requirements: false,
        },
        packages_stage_id: "packages-ComfyUI-UniRig",
        lock_file_name: "optional-ComfyUI-UniRig.txt",
        packages_lock: None,
        unavailable: Some(
            "comfy-env（pixi）・Blender bpy・C コンパイラ・torch-scatter / spconv 等の CUDA 拡張が必要なためランチャー単体では導入できません",
        ),
    },
    OptionalNode {
        node: Node {
            name: "ComfyUI_Make-It-Animatable",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/speige/ComfyUI_Make-It-Animatable/archive/486409c0843b66bd548a787516f0f987effe9aa1.zip",
                sha256: "4d4030a8c64e14276c066e82a75fe5f34ee135f1fc7f75f66da8626afea0d9c9",
                size: 17_272,
                kind: Kind::Zip,
            }),
            requirements: false,
        },
        packages_stage_id: "packages-ComfyUI_Make-It-Animatable",
        lock_file_name: "optional-ComfyUI_Make-It-Animatable.txt",
        packages_lock: None,
        unavailable: Some(
            "実行時に git clone・Python 3.11 別 venv・Blender・認証必須の Mixamo データセットを要求するためランチャー単体では導入できません",
        ),
    },
    OptionalNode {
        node: Node {
            name: "camera-comfyUI",
            origin: Origin::Fetched(Archive {
                url: "https://github.com/Alexankharin/camera-comfyUI/archive/a2f48da1a4a282eae08966c58ca243658a4f7e84.zip",
                sha256: "0c75f8bf51cf96bc3cdf1bbe165691410eb8b35f92016b613501523bc37b4a7e",
                size: 76_947_421,
                kind: Kind::Zip,
            }),
            requirements: false,
        },
        packages_stage_id: "packages-camera-comfyUI",
        lock_file_name: "optional-camera-comfyUI.txt",
        packages_lock: None,
        unavailable: Some(
            "VGGT は PyPI 未公開のため git / install.py を要求し、transformers==4.50.0 固定が基本環境と競合するためランチャー単体では導入できません",
        ),
    },
];

/// Looks up an optional custom node by its catalog node ID.
#[must_use]
pub fn optional_node(id: &str) -> Option<&'static OptionalNode> {
    OPTIONAL_NODES.iter().find(|opt| opt.node.name == id)
}

/// Expected header of an optional node's lock file against `pins`.
#[must_use]
pub fn optional_packages_lock_header_of(pins: &Pins, opt: &OptionalNode) -> String {
    format!(
        "# Optional custom node packages for {}, locked for every system with hashes by\n\
         #   cargo run -p image-desk-launcher --example lock\n\
         # from {} (sha256 {})\n\
         # agreeing with the lock of PyTorch (sha256 {})\n\
         # and the lock of packages (sha256 {})\n",
        opt.node.name,
        opt.node.name,
        opt.node.lock_checksum(),
        sha256(pins.torch_lock),
        sha256(pins.packages_lock),
    )
}

/// Expected header of an optional node's lock file against [`PINS`].
#[must_use]
pub fn optional_packages_lock_header(opt: &OptionalNode) -> String {
    optional_packages_lock_header_of(&PINS, opt)
}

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
            let _ = writeln!(
                from,
                "# and {} (sha256 {})",
                node.name,
                node.lock_checksum()
            );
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
    fn a_node_carried_in_the_launcher_is_known_by_its_files_alike_on_every_system() {
        let one = [Carried {
            name: "__init__.py",
            text: "a = 1\nb = 2\n",
        }];
        let checksum = carried_checksum(&one);
        assert_eq!(checksum.len(), 64);
        let changed = [Carried {
            name: "__init__.py",
            text: "a = 1\nb = 3\n",
        }];
        assert_ne!(carried_checksum(&changed), checksum);
        let renamed = [Carried {
            name: "nodes.py",
            ..one[0]
        }];
        assert_ne!(carried_checksum(&renamed), checksum);
        // as Git on Windows may check it out, each line ended by CR LF
        let windows = [Carried {
            name: "__init__.py",
            text: "a = 1\r\nb = 2\r\n",
        }];
        assert_eq!(carried_checksum(&windows), checksum);
    }

    #[test]
    fn a_carried_node_takes_part_in_the_lock_by_its_requirements_alone() {
        let ben3 = PINS
            .nodes
            .iter()
            .find(|node| node.name == "image-desk-ben3")
            .expect("the node of the cutout is carried");
        assert!(matches!(ben3.origin, Origin::Carried(_)) && ben3.requirements);
        let requirements = ben3.requirements_text().expect("it lists what it needs");
        assert!(PINS.packages_lock_header().contains(&format!(
            "# and image-desk-ben3 (sha256 {})",
            carried_checksum(&[Carried {
                name: "requirements.txt",
                text: requirements
            }])
        )));
        // what it needs is locked
        for line in requirements.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let name = line
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .next()
                .unwrap_or(line);
            assert!(
                PINS.packages_lock.contains(&format!("\n{name}==")),
                "{name} is locked"
            );
        }
    }

    #[test]
    fn every_archive_is_pinned_by_its_checksum_and_size() {
        let archives = [PINS.uv_windows.archive, PINS.uv_linux.archive, PINS.comfyui]
            .into_iter()
            .chain(PINS.nodes.iter().filter_map(|node| match node.origin {
                Origin::Fetched(archive) => Some(archive),
                Origin::Carried(_) => None,
            }));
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

    fn parse_locked_versions(lock: &str) -> std::collections::BTreeMap<String, String> {
        let mut versions = std::collections::BTreeMap::new();
        for line in lock.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('#')
                || !trimmed.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                continue;
            }
            if let Some((name, rest)) = trimmed.split_once("==") {
                let version = rest
                    .split([' ', ';', '\\'])
                    .next()
                    .unwrap_or_default()
                    .trim();
                versions.insert(name.to_ascii_lowercase(), version.to_owned());
            }
        }
        versions
    }

    #[test]
    fn optional_nodes_are_pinned_and_hash_locked_consistently() {
        let base_torch = parse_locked_versions(PINS.torch_lock);
        let base_pkgs = parse_locked_versions(PINS.packages_lock);
        for opt in &OPTIONAL_NODES {
            let Origin::Fetched(archive) = opt.node.origin else {
                panic!("optional node {} should be fetched", opt.node.name);
            };
            assert!(archive.url.starts_with("https://"), "{}", archive.url);
            assert_eq!(archive.sha256.len(), 64, "{}", opt.node.name);
            assert!(archive.size > 0, "{}", opt.node.name);
            assert_eq!(
                opt.packages_lock.is_some(),
                opt.node.requirements,
                "{}",
                opt.node.name
            );
            if opt.unavailable.is_some() {
                assert!(
                    opt.packages_lock.is_none() && !opt.node.requirements,
                    "unavailable optional node {} must not carry an unused lock",
                    opt.node.name
                );
            }
            if let Some(lock) = opt.packages_lock {
                assert!(
                    lock.starts_with(&optional_packages_lock_header(opt)),
                    "optional lock header mismatch for {} (run `cargo run -p image-desk-launcher --example lock -- --optional-only`)",
                    opt.node.name
                );
                assert!(
                    lock.contains("--hash=sha256:"),
                    "missing hashes in {}",
                    opt.node.name
                );
                for (name, ver) in parse_locked_versions(lock) {
                    assert!(
                        !base_torch.contains_key(&name),
                        "{name}=={ver} in {} duplicates/conflicts with locks/torch.txt",
                        opt.node.name
                    );
                    assert!(
                        !base_pkgs.contains_key(&name),
                        "{name}=={ver} in {} duplicates/conflicts with locks/packages.txt",
                        opt.node.name
                    );
                }
            }
        }
        assert!(
            optional_node("ComfyUI-OrbitX2V")
                .is_some_and(|opt| opt.unavailable.is_none() && opt.packages_lock.is_some()),
            "ComfyUI-OrbitX2V is installable and hash-locked"
        );
        for unavailable_name in [
            "ComfyUI-SAM3DBody",
            "ComfyUI-TRELLIS2",
            "ComfyUI-Hunyuan3DWrapper",
            "ComfyUI-UniRig",
            "ComfyUI_Make-It-Animatable",
            "camera-comfyUI",
        ] {
            assert!(
                optional_node(unavailable_name).is_some_and(|opt| opt.unavailable.is_some()),
                "{unavailable_name} must be explicitly marked unavailable"
            );
        }
        assert!(optional_node("unknown-node").is_none());
    }
}
