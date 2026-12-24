//! Pack editor: opens, saves and checks packs from the app's pack folder.

use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;
use svoyak_core::{Pack, Problem};
use tauri::{
    State,
    ipc::{InvokeBody, Request},
};

use crate::library::Library;

const NEW_PACK: &str = "format: 1\ntitle: \"\"\nrounds: []\n";

#[derive(Debug, Serialize)]
pub struct Opened {
    /// Full path of the pack folder, for showing its media.
    dir: Option<PathBuf>,
    pack: Pack,
    problems: Vec<Problem>,
}

#[derive(Debug, Serialize)]
pub struct Saved {
    folder: String,
    dir: PathBuf,
    problems: Vec<Problem>,
}

/// Without a folder, returns an empty pack that is not saved yet.
#[tauri::command]
pub fn load_pack(library: State<'_, Library>, folder: Option<String>) -> Result<Opened, String> {
    open(library.dir(), folder.as_deref())
}

/// Saves an unfinished pack too. A new pack gets a folder named after its title.
#[tauri::command]
pub fn save_pack(
    library: State<'_, Library>,
    folder: Option<String>,
    pack: Pack,
) -> Result<Saved, String> {
    save(library.dir(), folder, &pack)
}

/// Stores a file from the request body and returns its path inside the pack.
/// The `folder` and `name` headers are percent-encoded.
#[tauri::command]
pub fn add_media(library: State<'_, Library>, request: Request<'_>) -> Result<String, String> {
    let header = |name: &str| {
        let value = request.headers().get(name).map(|v| v.as_bytes());
        value.map(decode_percent).unwrap_or_default()
    };
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("файл не передан".into());
    };
    store_media(library.dir(), &header("folder"), &header("name"), bytes)
}

fn open(packs: &Path, folder: Option<&str>) -> Result<Opened, String> {
    let (source, dir) = match folder {
        Some(folder) => {
            let root = pack_root(packs, folder)?;
            let source = fs::read_to_string(root.join("pack.yaml"))
                .map_err(|e| format!("не удалось открыть пак: {e}"))?;
            (source, Some(root))
        }
        None => (NEW_PACK.to_owned(), None),
    };
    let pack = Pack::parse(&source).map_err(|e| e.to_string())?;
    let problems = pack.problems_in(dir.as_deref().unwrap_or(packs));
    Ok(Opened {
        dir,
        pack,
        problems,
    })
}

fn save(packs: &Path, folder: Option<String>, pack: &Pack) -> Result<Saved, String> {
    let failed = |e: std::io::Error| format!("не удалось сохранить пак: {e}");
    let source = pack.to_yaml().map_err(|e| e.to_string())?;
    let folder = match folder {
        Some(folder) => folder,
        None => {
            let name = safe_name(&pack.title, "Новый пак");
            let folder = free_name(packs, &name, "");
            fs::create_dir_all(packs.join(&folder)).map_err(failed)?;
            folder
        }
    };
    let root = pack_root(packs, &folder)?;
    // Replacing the file in one step keeps the old pack if writing fails halfway.
    let draft = root.join("pack.yaml.tmp");
    fs::write(&draft, source).map_err(failed)?;
    fs::rename(&draft, root.join("pack.yaml")).map_err(failed)?;
    Ok(Saved {
        folder,
        problems: pack.problems_in(&root),
        dir: root,
    })
}

fn store_media(packs: &Path, folder: &str, name: &str, bytes: &[u8]) -> Result<String, String> {
    let root = pack_root(packs, folder)?;
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let extension: String = extension
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if extension.is_empty() {
        return Err("у файла нет расширения".into());
    }
    let suffix = format!(".{}", extension.to_lowercase());
    let name = free_name(&root, &safe_name(stem, "file"), &suffix);
    fs::write(root.join(&name), bytes).map_err(|e| format!("не удалось добавить файл: {e}"))?;
    Ok(name)
}

/// The folder name comes from the window, so it must not lead outside `packs`.
fn pack_root(packs: &Path, folder: &str) -> Result<PathBuf, String> {
    let mut parts = Path::new(folder).components();
    let single = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    );
    let root = packs.join(folder);
    if single && root.is_dir() {
        Ok(root)
    } else {
        Err(format!("нет пака «{folder}»"))
    }
}

/// Keeps letters, digits, spaces and dashes, which every file system accepts.
fn safe_name(text: &str, fallback: &str) -> String {
    let kept: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = kept.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(60).collect();
    match name.trim() {
        "" => fallback.to_owned(),
        name => name.to_owned(),
    }
}

/// Adds a number if the name is taken.
fn free_name(dir: &Path, stem: &str, suffix: &str) -> String {
    std::iter::once(format!("{stem}{suffix}"))
        .chain((2..).map(|n| format!("{stem} {n}{suffix}")))
        .find(|name| !dir.join(name).exists())
        .expect("the sequence of names is endless")
}

fn decode_percent(value: &[u8]) -> String {
    let mut out = Vec::with_capacity(value.len());
    let mut rest = value;
    while let [first, tail @ ..] = rest {
        let hex = (*first == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        out.push(hex.unwrap_or(*first));
        rest = if hex.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Packs(PathBuf);

    impl Packs {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("svoyak-{test}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Packs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn unfinished_pack_is_saved_and_opened_again() {
        let packs = Packs::new("draft");
        let mut pack = open(&packs.0, None).unwrap().pack;
        pack.title = "Кино: 90-е / 00-е".into();
        let saved = save(&packs.0, None, &pack).unwrap();
        assert_eq!(saved.folder, "Кино 90-е 00-е");
        assert_eq!(saved.problems.len(), 1);
        let opened = open(&packs.0, Some(&saved.folder)).unwrap();
        assert_eq!(opened.pack, pack);

        // Renaming the pack keeps its folder, a namesake gets another one.
        pack.author = Some("Аня".into());
        let again = save(&packs.0, Some(saved.folder.clone()), &pack).unwrap();
        assert_eq!(again.folder, saved.folder);
        assert_eq!(
            save(&packs.0, None, &pack).unwrap().folder,
            "Кино 90-е 00-е 2"
        );
    }

    #[test]
    fn media_gets_a_safe_unique_name() {
        let packs = Packs::new("media");
        let pack = open(&packs.0, None).unwrap().pack;
        let folder = save(&packs.0, None, &pack).unwrap().folder;
        let store = |name: &str| store_media(&packs.0, &folder, name, b"data");
        assert_eq!(store("../Кот.PNG").unwrap(), "Кот.png");
        assert_eq!(store("Кот.png").unwrap(), "Кот 2.png");
        assert!(store("pack").is_err());
        assert_eq!(
            fs::read(packs.0.join(&folder).join("Кот.png")).unwrap(),
            b"data"
        );
    }

    #[test]
    fn folder_cannot_leave_the_pack_directory() {
        let packs = Packs::new("escape");
        for folder in ["..", ".", "", "/", "../..", "a/b", "missing"] {
            assert!(open(&packs.0, Some(folder)).is_err(), "{folder}");
            assert!(
                store_media(&packs.0, folder, "a.png", b"").is_err(),
                "{folder}"
            );
        }
    }

    #[test]
    fn percent_encoding_is_decoded() {
        assert_eq!(
            decode_percent(b"%D0%9A%D0%BE%D1%82%20100%.png"),
            "Кот 100%.png"
        );
    }
}
