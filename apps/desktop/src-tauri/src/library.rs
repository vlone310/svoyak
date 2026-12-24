//! Packs on disk: one folder per pack inside the application data folder, plus the bundled demo.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use svoyak_core::{Pack, PackError};
use svoyak_siq::{ImportError, Warning};

/// Id of the bundled pack. Folder names cannot contain a slash, so ids never clash.
const DEMO: &str = "/demo";

#[derive(Debug, Clone)]
pub struct Library {
    dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PackInfo {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub description: Option<String>,
    /// Including the final.
    pub rounds: usize,
    pub questions: usize,
    pub bundled: bool,
    /// Whether the editor can open the pack: the bundled one and unreadable ones cannot be edited.
    pub editable: bool,
    /// Why the pack cannot be played.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportReport {
    pub id: String,
    pub title: String,
    /// What was not carried over exactly.
    pub warnings: Vec<Warning>,
}

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("пак не найден")]
    NotFound,
    #[error(transparent)]
    Pack(#[from] PackError),
}

pub fn demo_pack() -> Pack {
    Pack::from_yaml(include_str!("../demo/pack.yaml")).expect("bundled pack is valid")
}

impl Library {
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The user's packs by title, then the bundled one. A broken pack is listed with its error.
    pub fn list(&self) -> io::Result<Vec<PackInfo>> {
        let mut packs = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            let Some(id) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if path.join("pack.yaml").is_file() {
                let source = fs::read_to_string(path.join("pack.yaml"));
                let pack = source
                    .map_err(PackError::from)
                    .and_then(|source| Pack::parse(&source));
                packs.push(match pack {
                    Ok(pack) => {
                        let problems = pack.problems_in(&path).len();
                        PackInfo {
                            editable: true,
                            error: (problems > 0).then(|| format!("Осталось доделать: {problems}")),
                            ..info(id, &pack)
                        }
                    }
                    Err(error) => broken(id, &error),
                });
            }
        }
        packs.sort_by_key(|pack| pack.title.to_lowercase());
        packs.push(PackInfo {
            bundled: true,
            ..info(DEMO, &demo_pack())
        });
        Ok(packs)
    }

    /// The pack and its folder; the bundled pack has no folder.
    pub fn open(&self, id: &str) -> Result<(Pack, Option<PathBuf>), LibraryError> {
        if id == DEMO {
            return Ok((demo_pack(), None));
        }
        let dir = self.pack_dir(id).ok_or(LibraryError::NotFound)?;
        Ok((Pack::load(&dir)?, Some(dir)))
    }

    /// The pack chosen last time, or the bundled one if it is gone or broken.
    pub fn last(&self) -> (Pack, Option<PathBuf>) {
        fs::read_to_string(self.last_file())
            .ok()
            .and_then(|id| self.open(&id).ok())
            .unwrap_or_else(|| (demo_pack(), None))
    }

    pub fn remember(&self, id: &str) -> io::Result<()> {
        fs::write(self.last_file(), id)
    }

    fn last_file(&self) -> PathBuf {
        self.dir.with_file_name("last-pack")
    }

    pub fn import_siq(&self, siq: &Path) -> Result<ImportReport, ImportError> {
        let imported = svoyak_siq::import(siq, &self.dir)?;
        Ok(ImportReport {
            id: imported
                .dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            title: imported.pack.title,
            warnings: imported.warnings,
        })
    }

    /// Folder of an existing pack. An id is a plain folder name, never a path.
    fn pack_dir(&self, id: &str) -> Option<PathBuf> {
        let name = Path::new(id).file_name()?;
        let dir = self.dir.join(name);
        (name == id && dir.join("pack.yaml").is_file()).then_some(dir)
    }
}

fn info(id: &str, pack: &Pack) -> PackInfo {
    let themes = pack.rounds.iter().flat_map(|round| &round.themes);
    PackInfo {
        id: id.to_owned(),
        title: match pack.title.trim() {
            "" => id.to_owned(),
            title => title.to_owned(),
        },
        author: pack.author.clone(),
        description: pack.description.clone(),
        rounds: pack.rounds.len() + usize::from(pack.final_round.is_some()),
        questions: themes.map(|theme| theme.questions.len()).sum(),
        bundled: false,
        editable: false,
        error: None,
    }
}

fn broken(id: &str, error: &PackError) -> PackInfo {
    PackInfo {
        id: id.to_owned(),
        title: id.to_owned(),
        author: None,
        description: None,
        rounds: 0,
        questions: 0,
        bundled: false,
        editable: false,
        error: Some(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, Library) {
        let root = tempfile::tempdir().unwrap();
        let library = Library::new(root.path().join("packs")).unwrap();
        (root, library)
    }

    fn add(library: &Library, id: &str, yaml: &str) {
        let dir = library.dir().join(id);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("pack.yaml"), yaml).unwrap();
    }

    #[test]
    fn lists_own_packs_before_the_bundled_one() {
        let (_root, library) = library();
        let yaml = demo_pack().to_yaml().unwrap();
        add(&library, "b", &yaml.replace("Демо-пак", "Яблоко"));
        add(&library, "a", &yaml.replace("Демо-пак", "Арбуз"));
        fs::create_dir(library.dir().join("not a pack")).unwrap();
        let packs = library.list().unwrap();
        let titles: Vec<_> = packs.iter().map(|pack| pack.title.as_str()).collect();
        assert_eq!(titles, ["Арбуз", "Яблоко", "Демо-пак"]);
        assert_eq!(packs[0].questions, 30);
        assert!(packs[2].bundled);
    }

    #[test]
    fn broken_pack_is_listed_with_its_error_and_does_not_open() {
        let (_root, library) = library();
        add(&library, "bad", "format: 1\ntitle: Без раундов\n");
        add(
            &library,
            "draft",
            "format: 1\ntitle: Черновик\nrounds: []\n",
        );
        let packs = library.list().unwrap();
        assert_eq!(packs[0].id, "bad");
        assert!(packs[0].error.is_some());
        assert!(!packs[0].editable);
        assert!(library.open("bad").is_err());
        // An unfinished pack opens only in the editor.
        assert_eq!(packs[1].error.as_deref(), Some("Осталось доделать: 1"));
        assert!(packs[1].editable);
        assert!(library.open("draft").is_err());
    }

    #[test]
    fn remembers_the_last_pack_until_it_breaks() {
        let (_root, library) = library();
        assert_eq!(library.last().0.title, "Демо-пак");
        let yaml = demo_pack().to_yaml().unwrap();
        add(&library, "mine", &yaml.replace("Демо-пак", "Мой пак"));
        library.remember("mine").unwrap();
        assert_eq!(library.last().0.title, "Мой пак");
        fs::write(library.dir().join("mine/pack.yaml"), "broken").unwrap();
        assert_eq!(library.last().0.title, "Демо-пак");
    }

    #[test]
    fn id_cannot_escape_the_library() {
        let (root, library) = library();
        fs::write(
            root.path().join("pack.yaml"),
            demo_pack().to_yaml().unwrap(),
        )
        .unwrap();
        for id in ["..", "../", ".", "", "/", "../packs"] {
            assert!(library.open(id).is_err(), "{id:?} must be rejected");
        }
        assert!(library.open(DEMO).is_ok());
    }
}
