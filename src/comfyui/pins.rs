//! What ComfyUI is installed from, pinned: each archive by where it is fetched from, its size
//! and its SHA-256, and the versions uv installs. ComfyUI is the version image-desk's graphs are
//! drawn with, and PyTorch is built for the same CUDA line as there.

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
}

pub const UV_VERSION: &str = "0.12.10";

/// The single executable that fetches Python and installs the packages.
pub const UV_WINDOWS: Uv = Uv {
    archive: Archive {
        url: "https://github.com/astral-sh/uv/releases/download/0.12.10/uv-x86_64-pc-windows-msvc.zip",
        sha256: "f65744f94072152b1f86ba2aace4d01f1124d9a8ecb235805039e3718c36cac2",
        size: 16_989_876,
        kind: Kind::Zip,
    },
    entry: "uv.exe",
};

pub const UV_LINUX: Uv = Uv {
    archive: Archive {
        url: "https://github.com/astral-sh/uv/releases/download/0.12.10/uv-x86_64-unknown-linux-gnu.tar.gz",
        sha256: "173d95a0c32d18c896c46ba6fafbf3cf9c14ab74b033f81b76c883ef492a976b",
        size: 19_339_402,
        kind: Kind::TarGz,
    },
    entry: "uv-x86_64-unknown-linux-gnu/uv",
};

pub const COMFYUI_VERSION: &str = "v0.47.1";

/// The source of the tagged release: every file of ComfyUI under one top folder.
pub const COMFYUI: Archive = Archive {
    url: "https://github.com/Comfy-Org/ComfyUI/archive/refs/tags/v0.47.1.zip",
    sha256: "bd6507c4d9a723e97d01fa27e6d0950ec0d0d2b860653664c2b4b980dd45f504",
    size: 13_723_970,
    kind: Kind::Zip,
};

/// The custom nodes the graphs of image-desk use: ComfyUI-GGUF loads a model or a text encoder
/// kept as GGUF (`UnetLoaderGGUF`, `CLIPLoaderGGUF`). Pure Python: nothing is compiled.
pub const NODES: [Node; 1] = [Node {
    name: "ComfyUI-GGUF",
    archive: Archive {
        url: "https://github.com/molbal/ComfyUI-GGUF/archive/61843db580f8549a85b0a1ed850d550079fadfee.zip",
        sha256: "ebe122a26e410015126cc8b42fd63edb7bb37d5c5f2c31527210c10e5b2c1549",
        size: 970_184,
        kind: Kind::Zip,
    },
}];

/// The Python uv fetches (a build of python-build-standalone) and makes the environment of.
pub const PYTHON: &str = "3.12.14";

/// PyTorch for CUDA 13.0, from its own index with the packages it needs.
pub const TORCH_INDEX: &str = "https://download.pytorch.org/whl/cu130";
pub const TORCH: [&str; 3] = [
    "torch==2.14.1+cu130",
    "torchvision==0.29.1+cu130",
    "torchaudio==2.11.0+cu130",
];
