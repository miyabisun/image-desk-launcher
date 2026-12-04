# image-desk-launcher

A window for Windows that sets up and runs [image-desk](https://github.com/miyabi-sunny-side/image-desk),
a small web server for drawing still pictures in quick rounds with
[ComfyUI](https://github.com/comfyanonymous/ComfyUI). It installs ComfyUI with everything it
runs in, fetches the models of image-desk's catalog, installs the server, starts and stops
ComfyUI and the server, opens the page in the browser, and updates the server and itself, each
from the releases of its own repository.

The launcher is drawn with [GPUI](https://www.gpui.rs/) in pure Rust and needs no WebView. It
needs neither Git nor Python nor a compiler on the machine: it fetches what it installs from
where it is published, each file pinned to its version and checked against its SHA-256. What the
server and its page do is told in [image-desk's README](https://github.com/miyabi-sunny-side/image-desk#readme).

## Install

Download `image-desk-launcher-windows-x86_64.zip` and its `.sha256` file from the
[Releases](https://github.com/miyabisun/image-desk-launcher/releases) page. The archive holds:

| File | What it is |
| --- | --- |
| `image-desk-launcher.exe` | The launcher |
| `LICENSE` | Its license |

The launcher installs the server from
[image-desk's releases](https://github.com/miyabi-sunny-side/image-desk/releases) as it is first
started (see [First start](#first-start)).

In PowerShell, compare the printed hash with the one in the `.sha256` file, then unpack the
archive.

```powershell
Get-FileHash image-desk-launcher-windows-x86_64.zip -Algorithm SHA256
Expand-Archive image-desk-launcher-windows-x86_64.zip -DestinationPath image-desk
```

It runs on Windows x86-64. ComfyUI is installed with PyTorch for CUDA 13.0, which needs an
NVIDIA GPU and a driver for CUDA 13.0, and takes about 7 GB besides the models.

## First start

`image-desk-launcher.exe` opens a window, with no console window beside it, and needs no
settings. The first time, with nothing installed yet:

1. Open `image-desk-launcher.exe` from the unpacked folder.
2. Press **更新** at the top. It installs the server of image-desk's latest release beside the
   launcher, which then starts again. Do this first: an update waits while ComfyUI is installed
   or a model is fetched.
3. Press **導入** under **ComfyUI**. While it installs (some minutes on a fast line), press
   **取得** on a model under **モデル**; Anima Turbo v1.2 (5.67 GB) is one of the smallest.
4. When both are done, press **まとめて起動** at the top. ComfyUI answers after some seconds.
5. When both lamps say 稼働中, press **ブラウザで開く** and draw a gacha on the page.

Until the page can be opened, the line under the lamps says what to do next.

## The window

The top of the window stays in view while the rest scrolls. It shows a lamp for ComfyUI and one
for the server, each with its state in words: 稼働中 (it answers, in green), 起動しています
(started, not answering yet), 応答なし (started, and it does not answer now), 異常終了 (it ended
on its own) or 停止中. The launcher asks both every two seconds, so a ComfyUI or a server started
by another hand on the same ports is lit as well. **まとめて起動** starts ComfyUI and the server,
those of them not started yet. It cannot be pressed while the server or ComfyUI is not installed
or ComfyUI is 要更新; when no model can be drawn with yet, it starts them all the same.
**ブラウザで開く** opens the page in the browser of the system once both answer. Until then, a
line under them says what stands in the way or comes next: to install the server with **更新**,
to install ComfyUI and fetch a model (a model can be fetched while ComfyUI installs), to update
ComfyUI, to press **まとめて起動**, or that both have to be 稼働中.

A box of lines follows the new ones while it is scrolled to its end, also as the window is
resized; scrolled up to read, it stays where it is. The wheel over a box scrolls the box, and the
page only once the box is at its end.

## ComfyUI

**ComfyUI** shows where ComfyUI stands: 未導入 (not installed), 要更新 (installed by an earlier
launcher with other versions), 導入中 (being installed), 停止中 (stopped), 起動しています
(started, not answering yet), 稼働中 (it answers), 異常終了 (it ended on its own, with its exit
code and, when it failed, the last error it wrote) or 削除中 (being removed). **導入** installs
ComfyUI into the install folder in ten stages, showing the stage, how much of each download has
come and how long the stage has taken.

1. [uv](https://github.com/astral-sh/uv) 0.12.10, a single executable that installs the rest
2. ComfyUI v0.47.1, from the source archive of its release
3. The custom node [ComfyUI-GGUF](https://github.com/molbal/ComfyUI-GGUF), which loads models
   kept as GGUF; it is pure Python
4. The custom node [Inpaint Crop and Stitch](https://github.com/lquesada/ComfyUI-Inpaint-CropAndStitch)
   (commit `6005efc`, GPL-3.0), whose `InpaintCropImproved` and `InpaintStitchImproved` the
   server's inpainting draws with; it is pure Python and needs no package beyond ComfyUI's
5. The custom node [ComfyUI-KSR-Unofficial](https://github.com/the-aSak/ComfyUI-KSR-Unofficial)
   (commit `d4d6038`, MIT), whose `KandinskySRModelLoader` and `KandinskySRUpscale` run the
   server's [upscale](https://github.com/miyabi-sunny-side/image-desk#upscales-and-cutouts); it
   is pure Python and needs no package beyond ComfyUI's
6. image-desk's own node of the
   [cutout](https://github.com/miyabi-sunny-side/image-desk#upscales-and-cutouts)
   (`image-desk-ben3`), built into the launcher from the commit of image-desk it is built with
   and written from it, so it is always the one of the launcher's release; it needs
   transformers and OpenCV
7. Python 3.12.14, a standalone build fetched by uv
8. A Python environment for ComfyUI
9. PyTorch 2.14.1 for CUDA 13.0, from the PyTorch index
10. The packages ComfyUI and its custom nodes need

PyTorch and the packages are installed from locks that pin every package to its version and to
the SHA-256 of its files ([`locks/`](locks)), so an install made months later gets the same
files. A download of an archive that is cut off is asked again by itself, as a model's is (see
[Models](#models)), and the wait is told among the lines of the install. **停止** stops an
install; it goes on from the stage it stopped at when **続きから導入** is pressed, also after a
failure or after the launcher was closed. A newer launcher that installs other versions, or more
(such as a custom node pinned anew), shows 要更新, and **更新** does what changed or is new alone,
with what builds on it: a custom node that needs no package leaves the environment as it is. The
custom nodes of others are fetched from their publishers as ComfyUI is, not carried in the
launcher.

**起動** starts ComfyUI on this machine alone, at `http://127.0.0.1:8188`, and **停止** stops it
with every process it started. The window shows the last lines the install or ComfyUI wrote out,
and **ログを開く** opens the whole log, also the one written before the launcher was opened.
ComfyUI stops when the launcher is closed. The install writes nothing outside the install folder.

**アンインストール** removes the program (ComfyUI, Python, its environment, uv and the record of
the install) after telling what goes and what stays, and asking. The models, ComfyUI's own data,
the logs, the launcher's settings, and the server's settings and data (the pictures and their
history) stay. It cannot be pressed while ComfyUI runs.

## The server

**サーバー** starts the server (`image-desk.exe` beside the launcher, which **更新** installs; see
[Updates](#updates)) and shows where it stands as ComfyUI's group does: 停止中, 起動しています,
稼働中 (it answers), 停止しています or 異常終了, with why: a port taken by another program is
named, with **設定** to choose another, and otherwise the exit code with the last error the
server wrote. A server not installed yet is told with the path it was looked for at. The server
listens on this machine alone (`HOST=127.0.0.1`), so that Windows asks nothing of its firewall,
on port 5020, with the
[restricted categories](https://github.com/miyabi-sunny-side/image-desk#restricted-categories)
on, unless **設定** says otherwise. It is given neither `--config` nor `--state`: it reads the
settings file the launcher writes into and keeps the pictures in its own state directory, so
they stay where they are when the install folder changes. **停止** stops it, **ログを開く** opens
`logs/server.log`, and the window shows the last lines it wrote. The server stops when the
launcher is closed.

The launcher keeps four settings of the server in the server's
[settings file](https://github.com/miyabi-sunny-side/image-desk#files), so that the server,
started by hand as well, draws with what the launcher set up: `comfyui`, the address of the
ComfyUI it manages (`http://127.0.0.1:8188`, or the port of `comfyui_port`); `catalogs`, the
catalogs it lists; `comfyui_models`, the `models` folder of the install folder, which the server
puts the [LoRAs](https://github.com/miyabi-sunny-side/image-desk#loras) it installs into; and
`llm`, the LLM of **設定** (none when none is set there, which takes away an `llm` written into
the file by hand; its `timeout` is left to the server's default). A file is told by its path,
and a catalog of the web by the copy the launcher keeps of it, so that the server starts with the
same models without the web; one never read yet is left out. The launcher writes them as it
opens and whenever they change (`comfyui_models` follows the install folder), keeps the other
settings of the file, and leaves the file as it is when it says them already. A file it cannot
read is not changed: the window says why, with its path, and writes it once it is set right and
something changes.

## Models

**モデル** lists the models of the catalogs by family, those that draw first and those that edit
pictures after them, their headings marked （加工）, and then their tools under
**道具（2 倍化・背景の切り抜き）**, each named with what it does; a tool is fetched, stopped and
removed as a model is. The catalog built in is image-desk's
([`catalog.yaml`](https://github.com/miyabi-sunny-side/image-desk/blob/main/catalog.yaml)) of the
commit the launcher is built with; its form is told in
[image-desk's README](https://github.com/miyabi-sunny-side/image-desk#models).

Each model shows 未導入 (not there), 取得中 (being fetched, with the file, how much of it has
come and how fast), 取得待ち (waiting for the one before it) or 導入済み (installed), with the
size of all its files and the free space fetching it takes, which leaves out the files it shares
with models already there. The free space left in the install folder is shown above the list.
**取得** fetches every file of a model (the model itself, its text encoder, VAE, LoRA and tiny
autoencoder) from where it is published, into `models/` at its path in the catalog. ComfyUI need
not be installed or running. One file comes at a time; models asked for meanwhile wait their
turn. A model that does not fit in the free space, counting what those before it still take, is
not begun, and the window says how much is missing.

Each file comes into a `.part` file beside its place and takes its place only once its size and
SHA-256 match the catalog; a file that does not match is not kept. **中止** stops a fetch and keeps
what came, and **続きから取得** goes on from there, also after a failure or after the launcher was
closed; the window shows how much of the `.part` file has been read to check it. The rest is
asked of the publisher by range, through its redirects (Hugging Face hands the file on to its
CDN). When the connection fails, is cut off or stalls, or the publisher fails for a moment (HTTP
5xx), the launcher asks again by itself after 2, 4, 8, 16 and 30 seconds, going on from what came,
and says when; it gives up after five tries in a row that bring nothing more, keeping what came.
A refusal of the publisher (such as a login it asks for, or no such file), a file that does not
match, or one that cannot be written stops the fetch at once. The model then says in a few words
which file failed and why, and **ログを開く** under it opens `logs/models.log`, which has every
fetch with the addresses, the checksums and the bytes. A file once checked is marked with its
size and time of last change, so the window knows it again without reading it whole; a file
found in its place unmarked is checked before it is fetched over.

**削除** removes a model after telling which of its files go and which stay: a file another model
needs stays (one that can be drawn with, one asked for and partly fetched, or one being fetched),
with the names of those models.

**追加カタログ** adds catalogs of the same form to the built-in one, by their address
(`https://`, or `http://` to this machine alone) or the path of a file, typed or pasted into the
field or chosen with **ファイルを選ぶ…**. Their models join the list. A catalog that cannot be
read, is not a catalog or clashes with another is shown with a short reason, and **ログを開く**
under it opens `logs/models.log`, which has the error in full; the others are listed all the
same. The added catalogs are kept in the settings file and read again at every start. Of a
catalog on the web, a copy of what was read last is kept in `catalogs/` beside the settings file:
while it is read again, or when it cannot be, its models are listed from the copy, saying so.

**削除** of a catalog takes it out of the list, except while a model is being fetched. When files
of its models are in `models/`, it first tells which of them would go and which stay because
another model needs them, and asks: **ファイルも消して外す**, **カタログだけ外す** (the files stay)
or **やめる**. Its copy goes with it.

## Updates

The launcher and the server are published apart, each with versions of its own: the launcher in
the [releases of this repository](https://github.com/miyabisun/image-desk-launcher/releases), the
server in [image-desk's](https://github.com/miyabi-sunny-side/image-desk/releases). Under the
lamps, the top says the launcher's version and the version of the server beside it, which the
launcher asks it (`image-desk.exe --version`), or that no server is installed, and which of them
has a newer release. It asks and looks them up as the window opens and with **更新を確認**. The
latest release of each is told by where its repository's `/releases/latest` page sends to, not by
GitHub's API, whose 60 requests an hour without a token are counted for every machine behind one
address. A repository with no release yet is no failure: there is nothing to take from it. A
lookup that fails (no connection, a refusal) is told quietly beside the versions, with why, and
stands in the way of nothing.

**更新** takes what is newer, the server, the launcher or both, and installs the server of the
latest release when none is beside the launcher (a new launcher brings the catalog and the pins of
ComfyUI built into it):

1. The archive of each is fetched into `update/` of the install folder, going on from what came
   before and asked again by itself when it is cut off, as a model's file is, and checked against
   the SHA-256 published beside it (`.sha256`): `image-desk-windows-x86_64.zip` of image-desk's
   release, and `image-desk-launcher-windows-x86_64.zip` of the launcher's. **中止** stops it.
2. Its executable is unpacked into `image-desk-update\` beside the running ones and asked its
   version, which has to be the version of its release: `image-desk <version>` for the server,
   `image-desk-launcher <version>` for the launcher. An archive that does not check, lacks its
   executable or holds one of another version takes no place, and the top says why.
3. ComfyUI and the server are stopped, if they run.
4. The server is put aside as `image-desk.exe.old`, when one is there, and the new one put in its
   place, then the launcher likewise (a running executable cannot be written over on Windows, but
   can be renamed), of those the update takes.
5. The launcher starts again and this one ends. It removes what was put aside, starts again what
   ran before, and says what was updated.

Each step of 4 is written to `update/record.yaml` once done. When an update is cut off (a
failure, the launcher ended, the power gone), the next start mends it: the launcher the update
leaves finishes the steps left, and the one before it takes back those done, so the launcher and
the server start as they were or as the update leaves them. An update cannot be begun while
ComfyUI is installed or removed or a model is fetched.

A launcher built for Linux, to try the desk out, installs and updates the server from image-desk's
Linux archive (`image-desk-linux-x86_64.tar.gz`, the server `image-desk`). The launcher's releases
have the Windows archive alone, so on Linux the launcher looks up and takes the server's releases
alone. To try an update made on this machine, `IMAGE_DESK_UPDATE_FROM` names a place to look for
both repositories in place of `https://github.com`, laid out as GitHub's pages are
(`<place>/miyabisun/image-desk-launcher/releases/…` and
`<place>/miyabi-sunny-side/image-desk/releases/…`), to a launcher built with debug assertions
(`cargo build` without `--release`); a release build looks on GitHub whatever it names, and logs
that it did.

## Settings

**設定** in the top opens the settings in place of the page, and pressed again goes back. Its
first group, **サーバーの起動**, says how the server and ComfyUI are started:

- **成人向けカテゴリの辞書** turns the
  [restricted categories](https://github.com/miyabi-sunny-side/image-desk#restricted-categories)
  on (the default) or off.
- **サーバーのポート** (5020) and **ComfyUI のポート** (8188), each from 1 to 65535 and not the
  same. A port another program takes is told as the server or ComfyUI starts.
- **サーバーの待ち受け先**: **この PC だけ** (`127.0.0.1`, the default) or **家の中の機器からも開く**
  (every interface), which tells that Windows asks for leave through its firewall and that the
  server has no login, so that it is for the home's LAN alone, and the address the other
  machines open it at (this machine's address and the port). **ブラウザで開く** still opens it at
  `127.0.0.1`, and ComfyUI listens on this machine alone either way.
- **LLM の接続先**: the address of an API like OpenAI's that
  [converts prompts](https://github.com/miyabi-sunny-side/image-desk#converting-prompts) between
  tags and words, empty (the default) for none, and once one is typed, the name of its model and
  its key, both if it needs them. The key is shown as dots and not copied, and the launcher writes
  it into no log; it is kept as written in `launcher.yaml` and in the server's settings file,
  which the server reads it from.

**保存** checks each field and says beside it what is wrong; nothing is kept until all of them
check. **元に戻す** puts back what is kept. What is kept is used from the next start of the server
or ComfyUI: while one of them runs otherwise than the settings now say (other values than it was
started with, or than its settings file told as the server read it), the settings and its group
say that a restart brings them in, and **再起動** stops it and starts it again. A user who changes
nothing starts both with **まとめて起動** as before.

In the settings too, **インストール先** is the install folder, where ComfyUI and the models are
placed. **変更…** opens the folder picker of Windows to choose another folder, for example on a
drive with more free space, and **既定に戻す** puts the default back. A folder is taken only if the
launcher can write in it. The folder cannot be changed while ComfyUI is being installed or runs,
or while a model is being fetched. Changing it moves nothing: the window shows how far ComfyUI is
installed in the folder chosen.

The theme of the window, the last group of the settings, follows Windows (自動), or is light or
dark as chosen.

The launcher writes its settings file whenever a choice changes. A missing file means the
defaults. A file it cannot read is reported in the window, which opens with the defaults and
replaces the file on the next change. A setting the launcher does not know (one an earlier
launcher wrote) is passed over, and left out when the file is written again.

```yaml
theme: dark                   # auto when not set
install_folder: D:\image-desk # the default when not set
comfyui_port: 8190            # 8188 when not set
catalogs:                     # the catalogs added in the window, in their order
  - https://example.com/models.yaml
  - D:\catalogs\more.yaml
server_port: 5021             # 5020 when not set
restricted_categories: false  # true when not set
open_to_lan: true             # false (this machine alone) when not set
llm:                          # none when not set
  url: http://192.168.1.10:8000/v1
  model: sample               # both as the LLM needs them
  api_key: secret             #   (kept as written)
```

## Files and logs

| | Windows | Linux |
| --- | --- | --- |
| Settings file | `%APPDATA%\image-desk\launcher.yaml` | `$XDG_CONFIG_HOME/image-desk/launcher.yaml` (default `~/.config/image-desk/launcher.yaml`) |
| Default install folder | `%LOCALAPPDATA%\image-desk` | `$XDG_DATA_HOME/image-desk` (default `~/.local/share/image-desk`) |
| Log of the launcher | `%LOCALAPPDATA%\image-desk\launcher.log` | `$XDG_STATE_HOME/image-desk/launcher.log` (default `~/.local/state/image-desk/launcher.log`) |

The install folder holds the following. The program is kept apart from what is the user's, so
that it can be replaced or removed without touching the models.

```text
models/                    # the models, a file of a catalog at its path in it
  .marks/                  #   a mark for each file checked, and for each model asked for
comfyui-data/              # ComfyUI's user folder (settings, workflows, database),
                           #   input, output, temp and previews
logs/                      # install.log, comfyui.log, server.log and models.log
update/                    # an update being fetched, and the record of its steps
comfyui/                   # the program: ComfyUI, replaced whole when it changes
  custom_nodes/ComfyUI-GGUF/
  custom_nodes/ComfyUI-Inpaint-CropAndStitch/
python/                    #   the Python uv fetched
venv/                      #   the environment ComfyUI runs in
tools/                     #   uv
setup/                     #   a mark for each stage done, naming what it was done with
extra_model_paths.yaml     #   written as ComfyUI starts: it reads the models from models/
```

`cache/` and `downloads/` hold what is fetched while an install goes on, and are removed once it
is done. Every log the launcher writes (`launcher.log`, and `install.log`, `comfyui.log`,
`server.log` and `models.log` in `logs/`) is begun anew once it has grown past 1 MiB, the one
before kept as `<name>.old.log`. The launcher's own log also records any crash of the launcher;
on Windows a crash is shown in a message box as well.

On Windows the default install folder, `%LOCALAPPDATA%\image-desk`, is also the state directory
of the server and the folder of the launcher's log, so the three share it without sharing a
name:

```text
%LOCALAPPDATA%\image-desk\
  models\ comfyui-data\ logs\ comfyui\ python\ venv\ tools\ setup\ ...   # the launcher's install
  launcher.log, launcher.old.log                                        # the launcher's log
  image-desk.sqlite3, pictures\, inbox\, tags.sqlite3, tags-fetch\       # the server's state
```

## Build from source

You need Rust 1.96.0 (the checked-in `rust-toolchain.toml` selects it through `rustup`).

```sh
cargo build --locked --release
```

The executable is `target/release/image-desk-launcher.exe` on Windows. Cargo fetches the crates
it shares with the server from [image-desk](https://github.com/miyabi-sunny-side/image-desk) at
the commit `Cargo.toml` names (see [The image-desk it is built with](#the-image-desk-it-is-built-with)).
The launcher starts the server it finds beside itself (`image-desk.exe`, or `image-desk` on
Linux), which **更新** installs there from image-desk's latest release, beside a build as well. A
server built as [image-desk's README](https://github.com/miyabi-sunny-side/image-desk#build-from-source)
tells can be put there instead.

It also builds and runs on Linux, where it needs the development files of libxcb, libxkbcommon
and libxkbcommon-x11 to build, and an X11 or Wayland session to run.

## Verify changes

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
```

Run them before every commit: no push runs them on GitHub Actions. The tests of the window run in
GPUI's test platform, with no display.

To look at the window as GPUI draws it, run the following on Linux. It lays the window out with
the real text system, draws it in the dark and light themes, at its smallest size and tall enough
for the whole page with the real renderer (Vulkan or OpenGL), and writes the pictures as PNG
files into the folder given.

```sh
cargo run --example screenshot -- /tmp/launcher-pictures
```

To try an update against the real releases on GitHub, run the following. It takes the update with
the calls **更新** makes: it looks up the latest releases, fetches the archive of what is newer (and
of the server when none is in the folder), checks it against its SHA-256, unpacks its executable,
asks its version, and puts it in place in the folder given. As the launcher does, it fetches into
and leaves the record of the update in `update/` of this user's default install folder, which the
launcher mends as it starts: point `LOCALAPPDATA` (`XDG_DATA_HOME` on Linux) at an empty folder
to keep it apart from an install. On Windows, given a version older than the launcher's latest
release, it takes the launcher as well, as an update from that launcher would. It fails unless the
server in the folder then tells the version of image-desk's latest release.

```sh
cargo run --example update -- /tmp/launcher-folder [VERSION]
```

### On Windows

The checks above run on Linux. The workflow
[`.github/workflows/windows.yml`](.github/workflows/windows.yml), run by hand, tries the launcher
on a Windows runner of GitHub Actions:

1. `cargo clippy` and `cargo test` as above, on the code as Windows builds it. The tests that run
   fake programs as scripts of the shell run on Unix alone; steps 2 and 3 run the real ones.
2. The server installed into an empty folder with `examples/update.rs` from image-desk's latest
   release, and its `image-desk.exe --version` compared with that release.
3. The launcher built as it is released, started from that folder with `APPDATA`, `LOCALAPPDATA`
   and `USERPROFILE` in a temporary folder. It has to run for 40 seconds and log its start, the
   install it mended and the version the server told, with no panic. While it runs,
   `examples/update.rs` takes the launcher's latest release as from an older launcher: the
   running executable is put aside as `.old` and the new one put in its place, then the new one
   is started, and has to remove the one put aside once the old one has ended.

Pictures of the launcher's window, as it first opens and after the update, are kept as the
artifact `launcher-window` for a week. It runs on no push and gates no release: run it before
releasing a change to what the launcher does on Windows (its processes, files and update).

```sh
gh workflow run windows.yml
```

## Locks of ComfyUI's packages

The versions the launcher installs are pinned in
[`src/comfyui/pins.rs`](src/comfyui/pins.rs). When ComfyUI, a custom node or PyTorch is pinned
anew, make the locks again with `cargo run --example lock`, which needs
[uv](https://github.com/astral-sh/uv) on the PATH. The tests check that each lock names the pins
it was made from. A custom node that needs no package (no `requirements.txt`) is pinned with
`requirements: false` and takes no part in the lock.

## The image-desk it is built with

The launcher takes four crates from [image-desk](https://github.com/miyabi-sunny-side/image-desk),
all at one commit (`rev` in `Cargo.toml`): `image-desk-catalog` (the catalog of the models built
in, and the reading of catalogs), `image-desk-config` (the server's settings file),
`image-desk-paths` (where the server and the launcher keep their files) and `image-desk-nodes`
(the files of image-desk's node of the cutout). The server itself comes from image-desk's releases,
with versions of its own (see [Updates](#updates)).

To take a newer image-desk, set `rev` of the four crates to a commit pushed to image-desk's
`main`, write it into `Cargo.lock`, run the checks, and commit:

```sh
cargo update image-desk-catalog image-desk-config image-desk-nodes image-desk-paths
```

The next release of the launcher builds in the catalog and the node of that commit.

## Releases

Pushing a tag `vX.Y.Z` that matches `version` in `Cargo.toml` runs
[`.github/workflows/release.yml`](.github/workflows/release.yml). On Windows it builds the
launcher, checks that `image-desk-launcher.exe --version` reports the tag's version, and
publishes `image-desk-launcher-windows-x86_64.zip` (`LICENSE` and `image-desk-launcher.exe`) with
its `.sha256` file on a GitHub Release. Run by hand (`workflow_dispatch`), it builds the archive as
a workflow artifact only. The server is released from image-desk's repository.

## Repository layout

```text
.
├── .github/workflows/  # The release build for Windows, and the checks on Windows run by hand
├── examples/           # screenshot.rs (pictures of the window), lock.rs (the locks) and
│                       #   update.rs (an update from the real releases)
├── locks/              # PyTorch and the packages ComfyUI is installed with, with the hashes of their files
├── src/
│   ├── child/          # Programs started and stopped with what they start, and the lines they write
│   ├── comfyui/        # The install of ComfyUI: its pins, plan, stages and archives
│   ├── models/         # The models of the catalogs: what to fetch, the queue, the download, removal
│   ├── server/         # The start of the server, its options and settings, and the lamps
│   ├── ui/             # The window: its groups, parts, theme and tests
│   ├── update/         # The releases of both, the fetch of an update, the swap of the executables
│   └── *.rs            # Settings, logging, fetches with retries, folders and free space
├── Cargo.toml          # The package, and the commit of image-desk it takes its crates from
└── DESIGN.md           # The design rules of the window
```

## License

[MIT](LICENSE). The custom nodes of ComfyUI that the launcher installs come under their own
licenses: Inpaint Crop and Stitch under GPL-3.0, KSR-Unofficial under MIT, and image-desk's node
of the cutout, which follows BEN3's architecture, with both notices in its `LICENSE`, written
into its folder as it is installed.
