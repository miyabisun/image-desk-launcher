//! What to fetch, keep and let go of the models of a catalog, and the room it takes, worked out
//! from the catalog and what the models folder holds (`Shelf`). Nothing here touches the disk.
//!
//! A model is installed when every file it loads is checked, those it can do without as well,
//! as they are fetched with it. It is drawn with once those it cannot do without are (usable).
//! Removing a model lets go of its files but those another model needs: one that is usable, that
//! the user asked for, or that is being fetched. A tool of the catalog is installed, used and
//! removed as a model is (an [`Entry`] of either).

use std::collections::BTreeSet;

use image_desk_catalog::{Bundle, Catalog, Entry, Role};

use super::shelf::{Held, Shelf};
use crate::fetch::Pin;

/// A file of a model as it is fetched: its path in the models folder, its pin and its role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub path: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub role: Role,
}

impl Want {
    #[must_use]
    pub fn pin(&self) -> Pin<'_> {
        Pin {
            url: &self.url,
            sha256: &self.sha256,
            size: self.size,
        }
    }
}

/// How a model stands in the models folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Not asked for, and not every file of it is there.
    Absent,
    /// Asked for, and some of its files are there, not every one yet.
    Partly,
    /// Every file of it is there, checked.
    Installed,
}

/// What removing a model lets go of its files in the models folder, and what it leaves, with
/// the names of the models that need each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub gone: Vec<Want>,
    pub kept: Vec<(Want, Vec<String>)>,
}

/// The files `model` loads, those it can do without as well, in the order the catalog lists
/// them.
#[must_use]
pub fn wants(catalog: &Catalog, model: Entry<'_>) -> Vec<Want> {
    model
        .files
        .iter()
        .filter_map(|used| {
            let file = catalog.file(&used.path)?;
            Some(Want {
                path: used.path.clone(),
                url: file.url.clone(),
                sha256: file.sha256.clone(),
                size: file.size,
                role: file.role,
            })
        })
        .collect()
}

/// The bytes of all the files of `model`.
#[must_use]
pub fn total(catalog: &Catalog, model: Entry<'_>) -> u64 {
    wants(catalog, model).iter().map(|want| want.size).sum()
}

/// How `model` stands by what `shelf` holds.
#[must_use]
pub fn standing(model: Entry<'_>, shelf: &Shelf) -> Standing {
    let held =
        |wanted: Held| move |used: &image_desk_catalog::Use| shelf.held(&used.path) == wanted;
    if model.files.iter().all(held(Held::Checked)) {
        Standing::Installed
    } else if shelf.asked(model.id) && !model.files.iter().all(held(Held::Missing)) {
        Standing::Partly
    } else {
        Standing::Absent
    }
}

/// Whether `model` can be drawn with: every file it cannot do without is checked.
#[must_use]
pub fn usable(model: Entry<'_>, shelf: &Shelf) -> bool {
    model
        .missing(|path| shelf.held(path) == Held::Checked)
        .is_empty()
}

/// The bytes still to come for `models`, a file several of them load counted once: of each file
/// not checked, what its part does not hold yet.
#[must_use]
pub fn to_come<'a>(
    catalog: &Catalog,
    models: impl IntoIterator<Item = Entry<'a>>,
    shelf: &Shelf,
) -> u64 {
    let paths: BTreeSet<&str> = models
        .into_iter()
        .flat_map(|model| model.files.iter().map(|used| used.path.as_str()))
        .collect();
    paths
        .into_iter()
        .filter_map(|path| {
            let size = catalog.file(path)?.size;
            Some(match shelf.held(path) {
                Held::Checked => 0,
                Held::Part(come) => size.saturating_sub(come),
                Held::Missing | Held::Unchecked => size,
            })
        })
        .sum()
}

/// What removing the models `removing` (one, or those of a catalog) lets go and what it leaves,
/// the models of `busy` (being fetched or waiting to be) needing their files.
#[must_use]
pub fn removal(catalog: &Catalog, removing: &[Entry<'_>], shelf: &Shelf, busy: &[&str]) -> Removal {
    let staying: Vec<Entry<'_>> = catalog
        .entries()
        .filter(|other| {
            !removing.iter().any(|model| model.id == other.id)
                && (usable(*other, shelf) || shelf.asked(other.id) || busy.contains(&other.id))
        })
        .collect();
    let mut removal = Removal {
        gone: Vec::new(),
        kept: Vec::new(),
    };
    let mut seen = BTreeSet::new();
    for want in removing.iter().flat_map(|model| wants(catalog, *model)) {
        if shelf.held(&want.path) == Held::Missing || !seen.insert(want.path.clone()) {
            continue;
        }
        let by: Vec<String> = staying
            .iter()
            .filter(|other| other.files.iter().any(|used| used.path == want.path))
            .map(|other| other.name.to_owned())
            .collect();
        if by.is_empty() {
            removal.gone.push(want);
        } else {
            removal.kept.push((want, by));
        }
    }
    removal
}

/// How `bundle` stands in `shelf`: `Installed` when all entries are installed, `Absent` when
/// every entry is absent, and `Partly` otherwise.
#[must_use]
pub fn bundle_standing(bundle: &Bundle, catalog: &Catalog, shelf: &Shelf) -> Standing {
    let entries: Vec<Entry<'_>> = bundle
        .entries
        .iter()
        .filter_map(|id| catalog.entry(id))
        .collect();
    if entries.is_empty() {
        return Standing::Absent;
    }
    let mut installed = 0usize;
    let mut absent = 0usize;
    for entry in &entries {
        match standing(*entry, shelf) {
            Standing::Installed => installed += 1,
            Standing::Absent => absent += 1,
            Standing::Partly => {}
        }
    }
    if installed == entries.len() {
        Standing::Installed
    } else if absent == entries.len() {
        Standing::Absent
    } else {
        Standing::Partly
    }
}

/// Returns `(installed_count, total_count)` of entries in `bundle`.
#[must_use]
pub fn bundle_installed_count(bundle: &Bundle, catalog: &Catalog, shelf: &Shelf) -> (usize, usize) {
    let entries: Vec<Entry<'_>> = bundle
        .entries
        .iter()
        .filter_map(|id| catalog.entry(id))
        .collect();
    let installed = entries
        .iter()
        .filter(|entry| standing(**entry, shelf) == Standing::Installed)
        .count();
    (installed, entries.len())
}

/// Total size in bytes of all unique files referenced by `bundle`, deduplicating files shared
/// across entries.
#[must_use]
pub fn bundle_total_size(bundle: &Bundle, catalog: &Catalog) -> u64 {
    let paths: BTreeSet<&str> = bundle
        .entries
        .iter()
        .filter_map(|id| catalog.entry(id))
        .flat_map(|entry| entry.files.iter().map(|used| used.path.as_str()))
        .collect();
    paths
        .into_iter()
        .filter_map(|path| catalog.file(path).map(|file| file.size))
        .sum()
}

/// Remaining bytes to download for `bundle`, deduplicating shared files and subtracting already
/// checked or partial files.
#[must_use]
pub fn bundle_to_come(bundle: &Bundle, catalog: &Catalog, shelf: &Shelf) -> u64 {
    let entries = bundle.entries.iter().filter_map(|id| catalog.entry(id));
    to_come(catalog, entries, shelf)
}

/// Entry IDs in `bundle` that are not yet `Standing::Installed`, in bundle order.
#[must_use]
pub fn bundle_missing_entries<'a>(
    bundle: &'a Bundle,
    catalog: &Catalog,
    shelf: &Shelf,
) -> Vec<&'a str> {
    bundle
        .entries
        .iter()
        .filter(|id| {
            catalog
                .entry(id)
                .is_some_and(|entry| standing(entry, shelf) != Standing::Installed)
        })
        .map(String::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// Two models of one family sharing their text encoder, VAE and tiny autoencoder, one of
    /// another family sharing the VAE and the tiny autoencoder, and one that is the first with
    /// a LoRA.
    fn catalog() -> Catalog {
        let file = |path: &str, size: u64, role: &str| {
            format!(
                "  {path}:\n    url: https://example.com/{path}\n    sha256: {SUM}\n    size: {size}\n    role: {role}\n"
            )
        };
        let model = |id: &str, family: &str, files: &[&str]| {
            let mut text =
                format!("  - id: {id}\n    family: {family}\n    name: {id} model\n    files:\n");
            for path in files {
                if path.starts_with("vae_approx/") {
                    let _ = writeln!(text, "      - {{path: {path}, optional: true}}");
                } else {
                    let _ = writeln!(text, "      - path: {path}");
                }
            }
            text.push_str("    recommended: {width: 1024, height: 1024, steps: 8, cfg: 1, sampler: euler, scheduler: simple}\n    gacha: {cut: 0.375}\n");
            text
        };
        let text = [
            "files:\n".to_owned(),
            file("diffusion_models/turbo.safetensors", 400, "model"),
            file("diffusion_models/fine.safetensors", 400, "model"),
            file("diffusion_models/other.safetensors", 900, "model"),
            file("text_encoders/te.safetensors", 100, "text_encoder"),
            file("text_encoders/other-te.safetensors", 200, "text_encoder"),
            file("vae/vae.safetensors", 30, "vae"),
            file("vae_approx/tae.safetensors", 5, "taesd"),
            file("loras/Sample/style.safetensors", 50, "lora"),
            "models:\n".to_owned(),
            model("turbo", "anima", &[TURBO, TE, VAE, TAE]),
            model("fine", "anima", &[FINE, TE, VAE, TAE]),
            model("other", "krea2", &[OTHER, OTHER_TE, VAE, TAE]),
            model("styled", "anima", &[TURBO, LORA, TE, VAE, TAE]),
        ]
        .concat();
        image_desk_catalog::parse(&text).unwrap()
    }

    const TURBO: &str = "diffusion_models/turbo.safetensors";
    const FINE: &str = "diffusion_models/fine.safetensors";
    const OTHER: &str = "diffusion_models/other.safetensors";
    const TE: &str = "text_encoders/te.safetensors";
    const OTHER_TE: &str = "text_encoders/other-te.safetensors";
    const VAE: &str = "vae/vae.safetensors";
    const TAE: &str = "vae_approx/tae.safetensors";
    const LORA: &str = "loras/Sample/style.safetensors";
    const SR: &str = "diffusion_models/sr.safetensors";

    fn shelf(held: &[(&str, Held)], asked: &[&str]) -> Shelf {
        Shelf {
            files: held
                .iter()
                .map(|(path, held)| ((*path).to_owned(), *held))
                .collect(),
            asked: asked.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    /// Every file of `paths` checked.
    fn checked(paths: &[&str]) -> Vec<(&'static str, Held)> {
        paths
            .iter()
            .map(|path| {
                (
                    Box::leak((*path).to_owned().into_boxed_str()) as &str,
                    Held::Checked,
                )
            })
            .collect()
    }

    fn model<'a>(catalog: &'a Catalog, id: &str) -> Entry<'a> {
        catalog.entry(id).unwrap()
    }

    fn paths(wants: &[Want]) -> Vec<&str> {
        wants.iter().map(|want| want.path.as_str()).collect()
    }

    /// `catalog()` with a tool that loads the VAE its models load.
    fn tooled() -> Catalog {
        let mut catalog = catalog();
        let tools = image_desk_catalog::parse(&format!(
            "files:\n  diffusion_models/sr.safetensors:\n    url: https://example.com/sr\n    sha256: {SUM}\n    size: 700\n    role: model\n  {VAE}:\n    url: https://example.com/{VAE}\n    sha256: {SUM}\n    size: 30\n    role: vae\ntools:\n  - id: sr\n    kind: kandinsky-imagesr\n    name: SR\n    files:\n      - path: diffusion_models/sr.safetensors\n      - path: {VAE}\n"
        ))
        .unwrap();
        catalog.merge(tools).unwrap();
        catalog
    }

    #[test]
    fn a_tool_is_installed_as_a_model_is_and_keeps_the_files_it_shares_with_one() {
        let catalog = tooled();
        let sr = model(&catalog, "sr");
        assert_eq!(paths(&wants(&catalog, sr)), [SR, VAE]);
        assert_eq!(total(&catalog, sr), 730);
        let all = shelf(&checked(&[TURBO, TE, VAE, TAE, SR]), &["turbo", "sr"]);
        assert_eq!(standing(sr, &all), Standing::Installed);
        assert!(usable(sr, &all));
        // the model goes, and the VAE the tool loads stays
        let removal = removal(&catalog, &[model(&catalog, "turbo")], &all, &[]);
        assert_eq!(paths(&removal.gone), [TURBO, TE, TAE]);
        let kept: Vec<_> = removal
            .kept
            .iter()
            .map(|(want, by)| (want.path.as_str(), by.clone()))
            .collect();
        assert_eq!(kept, [(VAE, vec!["SR".to_owned()])]);
        // and the tool goes, keeping it for the model
        let removal = super::removal(&catalog, &[sr], &all, &[]);
        assert_eq!(paths(&removal.gone), [SR]);
    }

    #[test]
    fn a_model_wants_every_file_it_loads_in_its_order_and_their_sizes_add_up() {
        let catalog = catalog();
        let styled = model(&catalog, "styled");
        let wants = wants(&catalog, styled);
        assert_eq!(paths(&wants), [TURBO, LORA, TE, VAE, TAE]);
        assert_eq!(
            wants[1],
            Want {
                path: LORA.to_owned(),
                url: format!("https://example.com/{LORA}"),
                sha256: SUM.to_owned(),
                size: 50,
                role: Role::Lora,
            }
        );
        assert_eq!(wants[1].pin().url, wants[1].url);
        assert_eq!(total(&catalog, styled), 400 + 50 + 100 + 30 + 5);
    }

    #[test]
    fn a_model_is_installed_with_all_its_files_and_partly_while_it_is_asked_for() {
        let catalog = catalog();
        let turbo = model(&catalog, "turbo");
        assert_eq!(standing(turbo, &Shelf::default()), Standing::Absent);
        assert_eq!(
            standing(turbo, &shelf(&checked(&[TURBO, TE, VAE, TAE]), &[])),
            Standing::Installed,
            "fetched along with another"
        );
        assert_eq!(
            standing(turbo, &shelf(&[], &["turbo"])),
            Standing::Absent,
            "asked for, nothing of it came"
        );
        assert_eq!(
            standing(turbo, &shelf(&[(TURBO, Held::Part(10))], &["turbo"])),
            Standing::Partly
        );
        assert_eq!(
            standing(
                turbo,
                &shelf(&[(TURBO, Held::Part(10)), (TE, Held::Checked)], &["turbo"])
            ),
            Standing::Partly
        );
        // what another model fetched makes it no more than absent
        let fine = model(&catalog, "fine");
        assert_eq!(
            standing(fine, &shelf(&checked(&[TURBO, TE, VAE, TAE]), &["turbo"])),
            Standing::Absent
        );
        // a file in its place that is not checked is not installed
        let unchecked = shelf(
            &[
                (TURBO, Held::Unchecked),
                (TE, Held::Checked),
                (VAE, Held::Checked),
                (TAE, Held::Checked),
            ],
            &["turbo"],
        );
        assert_eq!(standing(turbo, &unchecked), Standing::Partly);
    }

    #[test]
    fn a_model_is_usable_once_the_files_it_cannot_do_without_are_checked() {
        let catalog = catalog();
        let turbo = model(&catalog, "turbo");
        let without = shelf(&checked(&[TURBO, TE, VAE]), &["turbo"]);
        assert!(usable(turbo, &without));
        assert_eq!(
            standing(turbo, &without),
            Standing::Partly,
            "its tiny autoencoder is still to come"
        );
        assert!(!usable(
            turbo,
            &shelf(&checked(&[TURBO, TE, TAE]), &["turbo"])
        ));
    }

    #[test]
    fn what_is_to_come_leaves_out_what_is_checked_or_has_come_and_counts_a_shared_file_once() {
        let catalog = catalog();
        let (turbo, fine) = (model(&catalog, "turbo"), model(&catalog, "fine"));
        let empty = Shelf::default();
        assert_eq!(to_come(&catalog, [turbo], &empty), 535);
        assert_eq!(
            to_come(&catalog, [turbo, fine], &empty),
            535 + 400,
            "the text encoder, the VAE and the tiny autoencoder once"
        );
        let some = shelf(
            &[
                (TURBO, Held::Part(150)),
                (TE, Held::Checked),
                (VAE, Held::Unchecked),
            ],
            &["turbo"],
        );
        assert_eq!(
            to_come(&catalog, [turbo], &some),
            250 + 30 + 5,
            "a file not checked may have to come whole"
        );
        assert_eq!(
            to_come(
                &catalog,
                [fine],
                &shelf(&checked(&[TURBO, TE, VAE, TAE]), &[])
            ),
            400,
            "the files it shares are there"
        );
        assert_eq!(to_come(&catalog, [], &empty), 0);
    }

    #[test]
    fn removing_a_model_keeps_the_files_a_model_that_is_usable_needs() {
        let catalog = catalog();
        let all = shelf(&checked(&[TURBO, FINE, TE, VAE, TAE]), &["turbo"]);
        let removal = removal(&catalog, &[model(&catalog, "turbo")], &all, &[]);
        assert_eq!(paths(&removal.gone), [TURBO]);
        let kept: Vec<_> = removal
            .kept
            .iter()
            .map(|(want, by)| (want.path.as_str(), by.clone()))
            .collect();
        assert_eq!(
            kept,
            [
                (TE, vec!["fine model".to_owned()]),
                (VAE, vec!["fine model".to_owned()]),
                (TAE, vec!["fine model".to_owned()]),
            ]
        );

        // then the other family alone needs the VAE and the tiny autoencoder
        let rest = shelf(
            &checked(&[FINE, OTHER, TE, OTHER_TE, VAE, TAE]),
            &["fine", "other"],
        );
        let removal = super::removal(&catalog, &[model(&catalog, "fine")], &rest, &[]);
        assert_eq!(paths(&removal.gone), [FINE, TE]);
        assert_eq!(
            removal
                .kept
                .iter()
                .map(|(want, by)| (want.path.as_str(), by.clone()))
                .collect::<Vec<_>>(),
            [
                (VAE, vec!["other model".to_owned()]),
                (TAE, vec!["other model".to_owned()])
            ]
        );
    }

    #[test]
    fn removing_a_model_keeps_what_a_model_asked_for_or_being_fetched_needs() {
        let catalog = catalog();
        let turbo = model(&catalog, "turbo");
        let files = checked(&[TURBO, TE, VAE, TAE]);
        // fine is fetched now, or was asked for and stopped
        for (asked, busy) in [
            (vec!["turbo"], vec!["fine"]),
            (vec!["turbo", "fine"], vec![]),
        ] {
            let removal = removal(&catalog, &[turbo], &shelf(&files, &asked), &busy);
            assert_eq!(paths(&removal.gone), [TURBO], "{asked:?} {busy:?}");
            assert_eq!(removal.kept.len(), 3, "{asked:?} {busy:?}");
        }
        // nobody needs them: fine was asked for, and nothing of it came
        let removal = removal(&catalog, &[turbo], &shelf(&files, &["turbo"]), &[]);
        assert_eq!(paths(&removal.gone), [TURBO, TE, VAE, TAE]);
        assert!(removal.kept.is_empty());
        let other = model(&catalog, "other");
        let removal = super::removal(
            &catalog,
            &[other],
            &shelf(&checked(&[OTHER, OTHER_TE, VAE, TAE]), &["other", "turbo"]),
            &[],
        );
        assert_eq!(
            paths(&removal.gone),
            [OTHER, OTHER_TE],
            "turbo, asked for, has some of its files there"
        );
    }

    #[test]
    fn removing_a_model_lets_go_of_its_parts_and_names_nothing_that_is_not_there() {
        let catalog = catalog();
        let some = shelf(
            &[
                (TURBO, Held::Part(150)),
                (TE, Held::Checked),
                (VAE, Held::Unchecked),
            ],
            &["turbo"],
        );
        let removal = removal(&catalog, &[model(&catalog, "turbo")], &some, &[]);
        assert_eq!(paths(&removal.gone), [TURBO, TE, VAE]);
        assert!(removal.kept.is_empty());
        let nothing = super::removal(
            &catalog,
            &[model(&catalog, "turbo")],
            &shelf(&[], &["turbo"]),
            &[],
        );
        assert!(nothing.gone.is_empty() && nothing.kept.is_empty());
    }

    #[test]
    fn removing_the_models_of_a_catalog_names_each_file_once_and_keeps_what_others_need() {
        let catalog = catalog();
        let all = shelf(
            &checked(&[TURBO, FINE, LORA, TE, VAE, TAE, OTHER, OTHER_TE]),
            &[],
        );
        let removing = [model(&catalog, "turbo"), model(&catalog, "styled")];
        let removal = super::removal(&catalog, &removing, &all, &[]);
        assert_eq!(paths(&removal.gone), [TURBO, LORA], "once each");
        let kept: Vec<_> = removal
            .kept
            .iter()
            .map(|(want, by)| (want.path.as_str(), by.len()))
            .collect();
        assert_eq!(
            kept,
            [(TE, 1), (VAE, 2), (TAE, 2)],
            "fine and other need them, not the models removed"
        );
    }

    #[test]
    fn a_model_that_shares_its_model_file_keeps_it_while_the_other_is_usable() {
        let catalog = catalog();
        let all = shelf(&checked(&[TURBO, LORA, TE, VAE, TAE]), &["styled"]);
        // turbo is usable with what styled fetched
        let removal = removal(&catalog, &[model(&catalog, "styled")], &all, &[]);
        assert_eq!(paths(&removal.gone), [LORA]);
        assert_eq!(removal.kept.len(), 4);
        // with its LoRA gone, styled is no more usable, nor asked for
        let after = shelf(&checked(&[TURBO, TE, VAE, TAE]), &[]);
        let removal = super::removal(&catalog, &[model(&catalog, "turbo")], &after, &[]);
        assert_eq!(paths(&removal.gone), [TURBO, TE, VAE, TAE]);
    }

    #[test]
    fn bundle_plan_deduplicates_shared_files_and_tracks_standing() {
        let catalog = catalog();
        let bundle = Bundle {
            id: "anima-set".to_owned(),
            name: "Anima セット".to_owned(),
            summary: String::new(),
            entries: vec!["turbo".to_owned(), "fine".to_owned(), "styled".to_owned()],
            nodes: Vec::new(),
        };
        // Shared files: TE (100), VAE (30), TAE (5), TURBO (400) shared by turbo & styled,
        // FINE (400), LORA (50) => 400 + 400 + 50 + 100 + 30 + 5 = 985
        assert_eq!(bundle_total_size(&bundle, &catalog), 985);
        let empty = Shelf::default();
        assert_eq!(bundle_standing(&bundle, &catalog, &empty), Standing::Absent);
        assert_eq!(bundle_installed_count(&bundle, &catalog, &empty), (0, 3));
        assert_eq!(bundle_to_come(&bundle, &catalog, &empty), 985);
        assert_eq!(
            bundle_missing_entries(&bundle, &catalog, &empty),
            vec!["turbo", "fine", "styled"]
        );

        // Only turbo is installed => Partly (1/3), remaining is FINE (400) + LORA (50) = 450
        let one = shelf(&checked(&[TURBO, TE, VAE, TAE]), &["turbo"]);
        assert_eq!(bundle_standing(&bundle, &catalog, &one), Standing::Partly);
        assert_eq!(bundle_installed_count(&bundle, &catalog, &one), (1, 3));
        assert_eq!(bundle_to_come(&bundle, &catalog, &one), 450);
        assert_eq!(
            bundle_missing_entries(&bundle, &catalog, &one),
            vec!["fine", "styled"]
        );

        // All installed => Installed (3/3), remaining = 0, missing = []
        let all = shelf(
            &checked(&[TURBO, FINE, LORA, TE, VAE, TAE]),
            &["turbo", "fine", "styled"],
        );
        assert_eq!(
            bundle_standing(&bundle, &catalog, &all),
            Standing::Installed
        );
        assert_eq!(bundle_installed_count(&bundle, &catalog, &all), (3, 3));
        assert_eq!(bundle_to_come(&bundle, &catalog, &all), 0);
        assert!(bundle_missing_entries(&bundle, &catalog, &all).is_empty());
    }
}
