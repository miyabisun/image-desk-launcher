//! The catalogs the window offers models of: the one built in, and those the settings add, each
//! named by an address on the web or a file (`image_desk_catalog::Source`). Of one on the web, a
//! copy of the text read last is kept beside the settings, and shown while it is read anew or
//! when it cannot be. One that cannot be read (with no copy), is not a catalog or clashes with
//! one before it is left out, with why, and the others are offered all the same.

use std::path::{Path, PathBuf};

use image_desk_catalog::{BUILT_IN, Catalog, Source};

use crate::fetch::Why;

/// What became of reading an added catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// It is being read from the web.
    Reading,
    Text(String),
    /// It could not be read, with why.
    Failed(Why),
}

/// An added catalog: what became of reading it, and the copy kept of the text read last from
/// the web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub read: Read,
    pub copy: Option<String>,
}

/// How an added catalog stands among the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    Reading,
    /// It added the models of these ids.
    Added(Vec<String>),
    /// Its copy added the models of these ids: it is being read anew (no why), or it could not
    /// be, with why.
    Copied {
        ids: Vec<String>,
        why: Option<Why>,
    },
    /// It was left out, with why.
    Left(Why),
}

impl Joined {
    /// The ids of the models it added.
    #[must_use]
    pub fn ids(&self) -> &[String] {
        match self {
            Self::Added(ids) | Self::Copied { ids, .. } => ids,
            Self::Reading | Self::Left(_) => &[],
        }
    }
}

/// The built-in catalog with those `listed` joined after it in their order, and how each went.
///
/// # Panics
///
/// When the built-in catalog is no catalog, which its tests rule out.
#[must_use]
pub fn join(listed: &[Listed]) -> (Catalog, Vec<Joined>) {
    let mut catalog = image_desk_catalog::parse(BUILT_IN).expect("the built-in catalog is one");
    let joined = listed
        .iter()
        .map(|listed| {
            // what is read now, or why it is not; and failing that the copy, if there is one
            let now = match &listed.read {
                Read::Reading => Err(None),
                Read::Failed(why) => Err(Some(Why {
                    short: format!("読み込めませんでした。{}", why.short),
                    full: why.full.clone(),
                })),
                Read::Text(text) => image_desk_catalog::parse(text).map_err(|why| {
                    Some(Why {
                        short: "カタログの形式に合いません".to_owned(),
                        full: why,
                    })
                }),
            };
            let (more, copied) = match now {
                Ok(more) => (more, None),
                Err(why) => match listed
                    .copy
                    .as_deref()
                    .and_then(|copy| image_desk_catalog::parse(copy).ok())
                {
                    Some(more) => (more, Some(why)),
                    None => return why.map_or(Joined::Reading, Joined::Left),
                },
            };
            let ids = more.models.iter().map(|model| model.id.clone()).collect();
            match (catalog.merge(more), copied) {
                (Err(why), _) => Joined::Left(Why {
                    short: "ほかのカタログとぶつかります".to_owned(),
                    full: why,
                }),
                (Ok(()), None) => Joined::Added(ids),
                (Ok(()), Some(why)) => Joined::Copied { ids, why },
            }
        })
        .collect();
    (catalog, joined)
}

/// Whether `text` read from the web is a catalog to keep a copy of.
#[must_use]
pub fn keeps(text: &str) -> bool {
    image_desk_catalog::parse(text).is_ok()
}

/// The file the copy of the catalog at the address `url` is kept in, in the folder of the
/// settings `folder`.
#[must_use]
pub fn copy_of(folder: &Path, url: &str) -> PathBuf {
    use sha2::{Digest as _, Sha256};

    // named by the address, which may hold anything a file name cannot
    let name = crate::fetch::hex(&Sha256::digest(url.as_bytes()));
    folder
        .join("catalogs")
        .join(format!("{}.yaml", &name[..16]))
}

/// The entry `text` names, as the user typed or pasted it: an address on the web, or the
/// absolute path of a file (in quotes, as Windows copies a path); one not listed already.
///
/// # Errors
///
/// Tells what is wrong with it.
pub fn entry(text: &str, listed: &[String]) -> Result<String, String> {
    let text = text.trim();
    let text = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text);
    if text.is_empty() {
        return Err("カタログの URL かファイルのパスを入れてください".to_owned());
    }
    let web = matches!(Source::of(text, Path::new("")), Source::Web(_));
    if !web && !Path::new(text).is_absolute() {
        return Err(
            "http:// か https:// で始まる URL か、ファイルの絶対パスを入れてください".to_owned(),
        );
    }
    if web && image_desk_catalog::web_checked(text).is_err() {
        return Err(
            "https:// で始まる URL にしてください（http はこの PC の 127.0.0.1・localhost だけ）"
                .to_owned(),
        );
    }
    if listed.iter().any(|entry| entry == text) {
        return Err("このカタログは追加してあります".to_owned());
    }
    Ok(text.to_owned())
}

/// The catalog in the file at `path`.
#[must_use]
pub fn read_file(path: &Path) -> Read {
    match std::fs::read_to_string(path) {
        Ok(text) => Read::Text(text),
        Err(error) => Read::Failed(Why {
            short: if error.kind() == std::io::ErrorKind::NotFound {
                "ファイルがありません"
            } else {
                "ファイルを読めません"
            }
            .to_owned(),
            full: format!("{}: {error}", path.display()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// A catalog of made-up models `ids`, each with a checkpoint of its own.
    fn extra(ids: &[&str]) -> String {
        let mut files = String::from("files:\n");
        let mut models = String::from("models:\n");
        for id in ids {
            let _ = write!(
                files,
                "  checkpoints/{id}.safetensors:\n    url: https://example.com/{id}.safetensors\n    sha256: {SUM}\n    size: 100\n    role: model\n"
            );
            let _ = write!(
                models,
                "  - id: {id}\n    family: sdxl\n    name: Extra {id}\n    files:\n      - path: checkpoints/{id}.safetensors\n    recommended: {{width: 1024, height: 1024, steps: 20, cfg: 5, sampler: euler, scheduler: normal}}\n    gacha: {{cut: 0.3}}\n"
            );
        }
        files + &models
    }

    fn ids(catalog: &Catalog) -> Vec<&str> {
        catalog
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect()
    }

    fn built_in() -> Catalog {
        image_desk_catalog::parse(BUILT_IN).unwrap()
    }

    /// A reason in a few words, and in full as the tests write it.
    fn why(short: &str) -> Why {
        Why {
            short: short.to_owned(),
            full: format!(
                "the full story of {}",
                short
                    .trim_start_matches("配布元が ")
                    .trim_end_matches(" を返しました")
            ),
        }
    }

    fn read(text: String) -> Listed {
        Listed {
            read: Read::Text(text),
            copy: None,
        }
    }

    fn owned(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_added_catalogs_follow_the_built_in_one_in_their_order() {
        let (catalog, joined) = join(&[read(extra(&["two-a", "two-b"])), read(extra(&["one"]))]);
        let mut expected = ids(&built_in())
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        expected.extend(["two-a", "two-b", "one"].map(str::to_owned));
        assert_eq!(ids(&catalog), expected);
        assert_eq!(
            joined,
            [
                Joined::Added(owned(&["two-a", "two-b"])),
                Joined::Added(owned(&["one"]))
            ]
        );
        assert_eq!(joined[0].ids(), ["two-a", "two-b"]);
        assert_eq!(join(&[]), (built_in(), Vec::new()), "the built-in alone");
    }

    #[test]
    fn a_catalog_that_cannot_be_read_or_used_is_left_out_with_why_and_the_others_stay() {
        let built_in = built_in();
        let (catalog, joined) = join(&[
            Listed {
                read: Read::Failed(why("配布元が HTTP 404 を返しました")),
                copy: None,
            },
            read("models: [".to_owned()),
            read(extra(&[&built_in.models[0].id])),
            Listed {
                read: Read::Reading,
                copy: None,
            },
            read(extra(&["kept"])),
        ]);
        assert_eq!(ids(&catalog).last(), Some(&"kept"));
        assert_eq!(catalog.models.len(), built_in.models.len() + 1);
        let whys: Vec<_> = joined
            .iter()
            .map(|joined| match joined {
                Joined::Left(why) => (why.short.as_str(), why.full.as_str()),
                Joined::Reading => ("reading", ""),
                Joined::Added(_) => ("added", ""),
                Joined::Copied { .. } => ("copied", ""),
            })
            .collect();
        assert_eq!(
            whys[0],
            (
                "読み込めませんでした。配布元が HTTP 404 を返しました",
                "the full story of HTTP 404"
            )
        );
        assert_eq!(whys[1].0, "カタログの形式に合いません", "in a few words");
        assert!(!whys[1].1.is_empty(), "and what is wrong with it in full");
        assert_eq!(whys[2].0, "ほかのカタログとぶつかります");
        assert!(whys[2].1.contains(&built_in.models[0].id), "{}", whys[2].1);
        assert_eq!(whys[3..], [("reading", ""), ("added", "")]);
        assert!(joined[0].ids().is_empty() && joined[3].ids().is_empty());
    }

    #[test]
    fn a_catalog_of_the_web_not_read_now_is_shown_from_its_copy_with_why() {
        let copy = Some(extra(&["copied"]));
        for (read, why) in [
            (Read::Reading, None),
            (
                Read::Failed(why("配布元が HTTP 503 を返しました")),
                Some(Why {
                    short: "読み込めませんでした。配布元が HTTP 503 を返しました".to_owned(),
                    full: "the full story of HTTP 503".to_owned(),
                }),
            ),
        ] {
            let (catalog, joined) = join(&[Listed {
                read,
                copy: copy.clone(),
            }]);
            assert_eq!(ids(&catalog).last(), Some(&"copied"));
            assert_eq!(
                joined,
                [Joined::Copied {
                    ids: owned(&["copied"]),
                    why
                }]
            );
        }
        // what came now is no catalog: the copy is shown, and why
        let (catalog, joined) = join(&[Listed {
            read: Read::Text("models: [".to_owned()),
            copy: copy.clone(),
        }]);
        assert_eq!(ids(&catalog).last(), Some(&"copied"));
        assert!(
            matches!(&joined[0], Joined::Copied { why: Some(why), .. } if why.short == "カタログの形式に合いません"),
            "{joined:?}"
        );
        // what came now is shown, not the copy
        let (catalog, joined) = join(&[Listed {
            read: Read::Text(extra(&["anew"])),
            copy,
        }]);
        assert_eq!(ids(&catalog).last(), Some(&"anew"));
        assert_eq!(joined, [Joined::Added(owned(&["anew"]))]);
    }

    #[test]
    fn a_copy_is_kept_of_a_catalog_alone_and_each_address_has_its_own() {
        assert!(keeps(&extra(&["kept"])));
        assert!(!keeps("models: ["));
        assert!(!keeps("<html>not found</html>"));
        let folder = Path::new("/home/someone/.config/image-desk");
        let one = copy_of(folder, "https://example.com/models.yaml");
        let other = copy_of(folder, "https://example.com/more.yaml");
        assert_ne!(one, other);
        assert_eq!(one, copy_of(folder, "https://example.com/models.yaml"));
        assert!(
            one.starts_with(folder.join("catalogs")),
            "{}",
            one.display()
        );
        assert_eq!(one.extension().unwrap(), "yaml");
    }

    #[test]
    fn an_entry_is_an_address_on_the_web_or_an_absolute_file_named_once() {
        let file = std::env::temp_dir().join("catalog.yaml");
        let file = file.to_str().unwrap();
        assert_eq!(
            entry("  https://example.com/models.yaml\n", &[]),
            Ok("https://example.com/models.yaml".to_owned())
        );
        assert_eq!(entry(file, &[]), Ok(file.to_owned()));
        assert_eq!(
            entry(&format!("\"{file}\""), &[]),
            Ok(file.to_owned()),
            "a path Windows copied, in quotes"
        );
        for (text, why) in [
            ("", "URL"),
            ("   ", "URL"),
            ("models.yaml", "絶対パス"),
            ("ftp://example.com/models.yaml", "絶対パス"),
            ("http://example.com/models.yaml", "https"),
        ] {
            let error = entry(text, &[]).unwrap_err();
            assert!(error.contains(why), "{text:?}: {error}");
        }
        let error = entry(file, &[file.to_owned()]).unwrap_err();
        assert!(error.contains("追加してあります"), "{error}");
    }

    #[test]
    fn a_file_that_cannot_be_read_says_which_and_why() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.yaml");
        let Read::Failed(why) = read_file(&path) else {
            panic!("not read");
        };
        assert_eq!(why.short, "ファイルがありません");
        assert!(
            why.full.starts_with(&path.display().to_string()),
            "{}",
            why.full
        );
        let Read::Failed(why) = read_file(dir.path()) else {
            panic!("a folder is no file");
        };
        assert_eq!(why.short, "ファイルを読めません");
        std::fs::write(&path, "files: {}\n").unwrap();
        assert_eq!(read_file(&path), Read::Text("files: {}\n".to_owned()));
    }
}
