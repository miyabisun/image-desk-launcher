//! What the models folder holds of the files of a catalog. A file lies at its catalog path in the
//! folder; while it comes, its part lies beside it (`fetch::part`). Once a file is checked
//! against its SHA-256, a mark under `.marks/checked/` keeps the SHA-256 with the size and the
//! time of last change the file had then, so that it is known again without reading it whole: a
//! file whose size or time changed since is checked again. A mark under `.marks/asked/` keeps
//! each model the user asked for until it is removed. ComfyUI looks in the folders of the roles
//! alone, so it never lists the marks or the parts.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use image_desk_catalog::{Catalog, Role, folders};

use crate::fetch::part;

/// How a file of a catalog stands in the models folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Nothing of it is there.
    Missing,
    /// So many bytes of it have come into its part.
    Part(u64),
    /// A file is in its place, not known to be the one of the catalog.
    Unchecked,
    /// The file in its place is the one of the catalog.
    Checked,
}

/// The mark of a file checked against its SHA-256: the size and the time of last change (in
/// nanoseconds since 1970) it had then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub sha256: String,
    pub size: u64,
    pub modified: u128,
}

impl Mark {
    /// The text of the mark, a line for each of what it keeps.
    #[must_use]
    pub fn text(&self) -> String {
        format!(
            "sha256 {}\nsize {}\nmodified {}\n",
            self.sha256, self.size, self.modified
        )
    }

    /// The mark `text` holds, if it is one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut value = |key: &str| {
            lines
                .next()
                .and_then(|line| line.strip_prefix(key))
                .and_then(|rest| rest.strip_prefix(' '))
        };
        let sha256 = value("sha256")?.to_owned();
        let size = value("size")?.parse().ok()?;
        let modified = value("modified")?.parse().ok()?;
        Some(Self {
            sha256,
            size,
            modified,
        })
    }
}

/// How a file of `sha256` stands, by its mark, the size and the time of last change of what is
/// `found` in its place, and the length of its part.
#[must_use]
pub fn held(
    sha256: &str,
    mark: Option<&Mark>,
    found: Option<(u64, u128)>,
    part: Option<u64>,
) -> Held {
    match (found, part) {
        (Some((size, modified)), _) => {
            let marked = mark.is_some_and(|mark| {
                mark.sha256 == sha256 && mark.size == size && mark.modified == modified
            });
            if marked {
                Held::Checked
            } else {
                Held::Unchecked
            }
        }
        (None, Some(length)) => Held::Part(length),
        (None, None) => Held::Missing,
    }
}

/// What the models folder holds: how each file of the catalog stands (missing if not named),
/// and the models the user asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shelf {
    pub files: BTreeMap<String, Held>,
    pub asked: BTreeSet<String>,
}

impl Shelf {
    /// How the file at `path` stands.
    #[must_use]
    pub fn held(&self, path: &str) -> Held {
        self.files.get(path).copied().unwrap_or(Held::Missing)
    }

    /// Whether the user asked for the model of `id`, and has not removed it since.
    #[must_use]
    pub fn asked(&self, id: &str) -> bool {
        self.asked.contains(id)
    }

    /// What the models folder `models` holds of the files of `catalog`.
    #[must_use]
    pub fn look(models: &Path, catalog: &Catalog) -> Self {
        let files = catalog
            .files
            .iter()
            .map(|(path, file)| (path.clone(), held_at(models, path, &file.sha256)))
            .collect();
        let asked = std::fs::read_dir(models.join(MARKS).join("asked"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        Self { files, asked }
    }
}

/// How the file of the catalog `path`, of `sha256`, stands in the models folder `models`.
#[must_use]
pub fn held_at(models: &Path, path: &str, sha256: &str) -> Held {
    let place = place(models, path);
    let mark = std::fs::read_to_string(mark_of(models, path))
        .ok()
        .and_then(|text| Mark::parse(&text));
    let found = std::fs::metadata(&place)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|meta| (meta.len(), modified(&meta)));
    let part = std::fs::metadata(part(&place)).ok().map(|meta| meta.len());
    held(sha256, mark.as_ref(), found, part)
}

/// Where the marks lie in the models folder.
const MARKS: &str = ".marks";

/// Where the file of the catalog `path` lies in the models folder `models`.
#[must_use]
pub fn place(models: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(models.to_path_buf(), |at, part| at.join(part))
}

/// Where the mark of the file of `path` lies.
fn mark_of(models: &Path, path: &str) -> PathBuf {
    place(&models.join(MARKS).join("checked"), path)
}

/// Where the mark of the model of `id` the user asked for lies.
fn asked_of(models: &Path, id: &str) -> PathBuf {
    models.join(MARKS).join("asked").join(id)
}

/// The time of last change of a file, in nanoseconds since 1970 (0 where the system keeps none).
fn modified(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos())
}

/// Marks the file of `path` in its place as checked to be of `sha256`.
///
/// # Errors
///
/// Tells what could not be read or written, with its path.
pub fn mark(models: &Path, path: &str, sha256: &str) -> Result<(), String> {
    let place = place(models, path);
    let meta = std::fs::metadata(&place).map_err(|error| at(&place, &error))?;
    let mark = Mark {
        sha256: sha256.to_owned(),
        size: meta.len(),
        modified: modified(&meta),
    };
    written(&mark_of(models, path), &mark.text())
}

/// Keeps that the user asked for the model of `id`.
///
/// # Errors
///
/// Tells what could not be written, with its path.
pub fn ask(models: &Path, id: &str) -> Result<(), String> {
    written(&asked_of(models, id), "")
}

/// Forgets that the user asked for the model of `id`.
///
/// # Errors
///
/// Tells what could not be removed, with its path.
pub fn unask(models: &Path, id: &str) -> Result<(), String> {
    let mark = asked_of(models, id);
    match std::fs::remove_file(&mark) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(at(&mark, &error)),
        _ => Ok(()),
    }
}

/// Removes the files of `paths` (each in its place, its part and its mark) and that the user
/// asked for the models of `ids`; a folder of a role left empty inside stays, its empty folders
/// go.
///
/// # Errors
///
/// Tells what could not be removed, with its path.
pub fn remove(models: &Path, paths: &[&str], ids: &[&str]) -> Result<(), String> {
    let mut failed = Vec::new();
    for path in paths {
        let place = place(models, path);
        for file in [part(&place), mark_of(models, path), place.clone()] {
            match std::fs::remove_file(&file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    failed.push(at(&file, &error));
                }
                _ => {}
            }
        }
        prune(models, path);
    }
    failed.extend(ids.iter().filter_map(|id| unask(models, id).err()));
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("、"))
    }
}

/// Removes the folders of `path` below its role's folder that are left empty.
fn prune(models: &Path, path: &str) {
    let parts: Vec<&str> = path.split('/').collect();
    let roles: BTreeSet<&str> = Role::ALL
        .into_iter()
        .flat_map(|role| folders(role).iter().copied())
        .collect();
    if !parts.first().is_some_and(|first| roles.contains(first)) {
        return;
    }
    // from the deepest folder up to the one below the role's
    for depth in (2..parts.len()).rev() {
        let folder = place(models, &parts[..depth].join("/"));
        if std::fs::remove_dir(&folder).is_err() {
            break;
        }
    }
}

/// Writes `text` to `path` whole, making its folder.
fn written(path: &Path, text: &str) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|error| at(folder, &error))?;
    }
    let new = part(path);
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, path))
        .map_err(|error| at(path, &error))
}

fn at(path: &Path, error: &std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const OTHER: &str = "f123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn mark(size: u64, modified: u128) -> Mark {
        Mark {
            sha256: SUM.to_owned(),
            size,
            modified,
        }
    }

    #[test]
    fn a_mark_is_read_back_from_its_text_and_nothing_else_is_a_mark() {
        let kept = mark(4_182_230_656, 1_796_300_000_123_456_789);
        assert_eq!(Mark::parse(&kept.text()), Some(kept));
        for text in [
            "",
            "sha256 x\n",
            "size 1\nsha256 x\nmodified 1\n",
            "sha256 x\nsize many\nmodified 1\n",
            "sha256 x\nsize 1\nmodified\n",
        ] {
            assert_eq!(Mark::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_file_is_checked_while_it_has_the_size_and_time_of_its_mark() {
        let kept = mark(100, 7);
        assert_eq!(held(SUM, Some(&kept), Some((100, 7)), None), Held::Checked);
        for (mark, found) in [
            (Some(&kept), (101, 7)),
            (Some(&kept), (100, 8)),
            (None, (100, 7)),
        ] {
            assert_eq!(
                held(SUM, mark, Some(found), None),
                Held::Unchecked,
                "{mark:?} {found:?}"
            );
        }
        // a mark of another file of this path, from another catalog
        assert_eq!(
            held(OTHER, Some(&kept), Some((100, 7)), None),
            Held::Unchecked
        );
    }

    #[test]
    fn what_has_come_of_a_file_not_in_its_place_is_its_part() {
        assert_eq!(held(SUM, None, None, Some(4096)), Held::Part(4096));
        assert_eq!(held(SUM, None, None, None), Held::Missing);
        assert_eq!(
            held(SUM, Some(&mark(100, 7)), None, None),
            Held::Missing,
            "a mark without its file"
        );
        assert_eq!(
            held(SUM, Some(&mark(100, 7)), Some((100, 7)), Some(10)),
            Held::Checked,
            "a file in its place counts before a part"
        );
    }

    /// A catalog of one model with a file in a folder of its own and a shared one.
    fn catalog() -> Catalog {
        image_desk_catalog::parse(&format!(
            "\
files:
  diffusion_models/sample.safetensors:
    url: https://example.com/sample.safetensors
    sha256: {SUM}
    size: 5
    role: model
  loras/Sample/style.safetensors:
    url: https://example.com/style.safetensors
    sha256: {OTHER}
    size: 3
    role: lora
models:
  - id: sample
    family: anima
    name: Sample
    files:
      - path: diffusion_models/sample.safetensors
      - path: loras/Sample/style.safetensors
    recommended: {{width: 1024, height: 1024, steps: 8, cfg: 1, sampler: euler, scheduler: simple}}
    gacha: {{cut: 0.375}}
"
        ))
        .unwrap()
    }

    #[test]
    fn the_folder_is_looked_at_for_the_files_their_parts_and_their_marks() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path();
        let catalog = catalog();
        assert_eq!(
            Shelf::look(models, &catalog),
            Shelf {
                files: [
                    (
                        "diffusion_models/sample.safetensors".to_owned(),
                        Held::Missing
                    ),
                    ("loras/Sample/style.safetensors".to_owned(), Held::Missing),
                ]
                .into(),
                asked: BTreeSet::new(),
            },
            "an empty folder, or none"
        );

        let model = place(models, "diffusion_models/sample.safetensors");
        let lora = place(models, "loras/Sample/style.safetensors");
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::create_dir_all(lora.parent().unwrap()).unwrap();
        std::fs::write(&model, b"model").unwrap();
        super::mark(models, "diffusion_models/sample.safetensors", SUM).unwrap();
        std::fs::write(part(&lora), b"st").unwrap();
        ask(models, "sample").unwrap();
        let shelf = Shelf::look(models, &catalog);
        assert_eq!(
            shelf.held("diffusion_models/sample.safetensors"),
            Held::Checked
        );
        assert_eq!(shelf.held("loras/Sample/style.safetensors"), Held::Part(2));
        assert!(shelf.asked("sample") && !shelf.asked("other"));

        // written again since it was checked
        std::fs::write(&model, b"other").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&model)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(
            Shelf::look(models, &catalog).held("diffusion_models/sample.safetensors"),
            Held::Unchecked
        );
    }

    #[test]
    fn a_removed_file_goes_with_its_part_its_mark_and_its_empty_folders() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path();
        let catalog = catalog();
        let model = place(models, "diffusion_models/sample.safetensors");
        let lora = place(models, "loras/Sample/style.safetensors");
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::create_dir_all(lora.parent().unwrap()).unwrap();
        std::fs::write(&model, b"model").unwrap();
        super::mark(models, "diffusion_models/sample.safetensors", SUM).unwrap();
        std::fs::write(&lora, b"sty").unwrap();
        std::fs::write(part(&lora), b"st").unwrap();
        ask(models, "sample").unwrap();

        remove(
            models,
            &[
                "diffusion_models/sample.safetensors",
                "loras/Sample/style.safetensors",
            ],
            &["sample"],
        )
        .unwrap();
        assert_eq!(Shelf::look(models, &catalog), {
            let mut empty = Shelf::look(tempfile::tempdir().unwrap().path(), &catalog);
            empty.asked.clear();
            empty
        });
        assert!(!lora.parent().unwrap().exists(), "its own folder goes");
        assert!(
            models.join("loras").is_dir() && models.join("diffusion_models").is_dir(),
            "the folders of the roles stay"
        );
        assert!(
            !models
                .join(".marks/checked/diffusion_models/sample.safetensors")
                .exists(),
            "its mark goes"
        );
        // nothing left to remove is no failure
        remove(
            models,
            &["diffusion_models/sample.safetensors"],
            &["sample"],
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_cannot_be_removed_is_told_with_its_path() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let models = dir.path();
        let model = place(models, "diffusion_models/sample.safetensors");
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, b"model").unwrap();
        let folder = model.parent().unwrap();
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let removed = remove(
            models,
            &["diffusion_models/sample.safetensors"],
            &["sample"],
        );
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let why = removed.unwrap_err();
        assert!(why.contains(&model.display().to_string()), "{why}");
    }

    #[test]
    fn a_file_lies_at_its_catalog_path_in_the_models_folder() {
        assert_eq!(
            place(
                Path::new("/desk/models"),
                "loras/MOSS-Image/dmd.safetensors"
            ),
            Path::new("/desk/models")
                .join("loras")
                .join("MOSS-Image")
                .join("dmd.safetensors")
        );
    }
}
