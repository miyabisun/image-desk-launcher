//! The catalogs the window offers models of: the one built in, and those the settings add, each
//! named by an address on the web or a file (`image_desk_catalog::Source`). One that cannot be
//! read, is not a catalog or clashes with one before it is left out, with why, and the others
//! are offered all the same.

use std::path::Path;

use image_desk_catalog::{BUILT_IN, Catalog, Source};

/// What became of reading an added catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// It is being read from the web.
    Reading,
    Text(String),
    /// It could not be read, with why.
    Failed(String),
}

/// How an added catalog stands among the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    Reading,
    /// It added so many models.
    Added(usize),
    /// It was left out, with why.
    Left(String),
}

/// The built-in catalog with those `read` joined after it in their order, and how each went.
///
/// # Panics
///
/// When the built-in catalog is no catalog, which its tests rule out.
#[must_use]
pub fn join(read: &[Read]) -> (Catalog, Vec<Joined>) {
    let mut catalog = image_desk_catalog::parse(BUILT_IN).expect("the built-in catalog is one");
    let joined = read
        .iter()
        .map(|read| match read {
            Read::Reading => Joined::Reading,
            Read::Failed(why) => Joined::Left(format!("読み込めませんでした: {why}")),
            Read::Text(text) => match image_desk_catalog::parse(text) {
                Err(why) => Joined::Left(format!("カタログの形式に合いません: {why}")),
                Ok(more) => {
                    let count = more.models.len();
                    match catalog.merge(more) {
                        Ok(()) => Joined::Added(count),
                        Err(why) => Joined::Left(format!("ほかのカタログとぶつかります: {why}")),
                    }
                }
            },
        })
        .collect();
    (catalog, joined)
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
        Err(error) => Read::Failed(format!("{}: {error}", path.display())),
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

    #[test]
    fn the_added_catalogs_follow_the_built_in_one_in_their_order() {
        let (catalog, joined) = join(&[
            Read::Text(extra(&["two-a", "two-b"])),
            Read::Text(extra(&["one"])),
        ]);
        let mut expected = ids(&built_in())
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        expected.extend(["two-a", "two-b", "one"].map(str::to_owned));
        assert_eq!(ids(&catalog), expected);
        assert_eq!(joined, [Joined::Added(2), Joined::Added(1)]);
        assert_eq!(join(&[]), (built_in(), Vec::new()), "the built-in alone");
    }

    #[test]
    fn a_catalog_that_cannot_be_read_or_used_is_left_out_with_why_and_the_others_stay() {
        let built_in = built_in();
        let (catalog, joined) = join(&[
            Read::Failed("HTTP 404".to_owned()),
            Read::Text("models: [".to_owned()),
            Read::Text(extra(&[&built_in.models[0].id])),
            Read::Reading,
            Read::Text(extra(&["kept"])),
        ]);
        assert_eq!(ids(&catalog).last(), Some(&"kept"));
        assert_eq!(catalog.models.len(), built_in.models.len() + 1);
        let whys: Vec<_> = joined
            .iter()
            .map(|joined| match joined {
                Joined::Left(why) => why.as_str(),
                Joined::Reading => "reading",
                Joined::Added(_) => "added",
            })
            .collect();
        assert!(
            whys[0].starts_with("読み込めませんでした: ") && whys[0].contains("404"),
            "{}",
            whys[0]
        );
        assert!(
            whys[1].starts_with("カタログの形式に合いません: "),
            "{}",
            whys[1]
        );
        assert!(
            whys[2].starts_with("ほかのカタログとぶつかります: "),
            "{}",
            whys[2]
        );
        assert!(whys[2].contains(&built_in.models[0].id), "{}", whys[2]);
        assert_eq!(whys[3..], ["reading", "added"]);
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
        assert!(why.starts_with(&path.display().to_string()), "{why}");
        std::fs::write(&path, "files: {}\n").unwrap();
        assert_eq!(read_file(&path), Read::Text("files: {}\n".to_owned()));
    }
}
