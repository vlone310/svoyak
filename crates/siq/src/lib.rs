//! Imports SIGame packs (`.siq`) into the application's own format.
//!
//! Usually [`import`] is all you need: it creates a new folder with `pack.yaml` and
//! media among the packs and returns warnings about everything that was not carried over exactly.

mod archive;
mod convert;
mod model;
mod parse;
mod warning;

use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use svoyak_core::{Pack, PackError};

pub use archive::{Limits, MediaError, SiqArchive, SiqError};
pub use model::*;
pub use warning::Warning;
use warning::Warnings;

#[derive(Debug)]
pub struct Imported {
    /// New pack folder, ready for [`Pack::load`].
    pub dir: PathBuf,
    pub pack: Pack,
    /// What was not carried over exactly.
    pub warnings: Vec<Warning>,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Siq(#[from] SiqError),
    #[error("в паке нет ни одного вопроса")]
    NoQuestions,
    #[error("не удалось сохранить пак: {0}")]
    Save(#[from] io::Error),
    #[error("пак не прошёл проверку: {0}")]
    Pack(#[from] PackError),
}

/// Imports a `.siq` into a new folder inside `packs_dir`. Existing packs are never touched,
/// and the new folder is removed on failure.
pub fn import(siq: &Path, packs_dir: &Path) -> Result<Imported, ImportError> {
    import_with_limits(siq, packs_dir, Limits::default())
}

pub fn import_with_limits(
    siq: &Path,
    packs_dir: &Path,
    limits: Limits,
) -> Result<Imported, ImportError> {
    let file = File::open(siq).map_err(SiqError::Io)?;
    let mut archive = SiqArchive::open(io::BufReader::new(file), limits)?;
    let (package, warnings) = archive.read_package()?;
    let mut warnings = Warnings {
        list: warnings,
        ..Warnings::default()
    };

    let dir = create_dir(packs_dir, &package.name)?;
    let result = (|| {
        let pack = convert::convert(&mut archive, package, &dir, &mut warnings)?;
        fs::write(dir.join("pack.yaml"), pack.to_yaml()?)?;
        // Check the result with the same code the game uses to open it.
        Ok(Pack::load(&dir)?)
    })();
    match result {
        Ok(pack) => Ok(Imported {
            dir,
            pack,
            warnings: warnings.list,
        }),
        Err(error) => {
            // We have just created this folder, so nothing in it belongs to anyone else.
            let _ = fs::remove_dir_all(&dir);
            Err(error)
        }
    }
}

/// Creates a folder named after the pack. The title is untrusted, so only letters,
/// digits and spaces are taken from it.
fn create_dir(parent: &Path, title: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let safe: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let words: Vec<_> = safe.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(50).collect();
    let name = if name.is_empty() {
        "Пак SIGame"
    } else {
        name.trim_end()
    };

    let mut number = 1;
    loop {
        let dir = parent.join(if number == 1 {
            name.to_owned()
        } else {
            format!("{name} {number}")
        });
        match fs::create_dir(&dir) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            result => return result.map(|()| dir),
        }
    }
}

impl<R: Read + Seek> SiqArchive<R> {
    /// Reads the pack description and warnings about the parts that could not be understood.
    pub fn read_package(&mut self) -> Result<(Package, Vec<Warning>), SiqError> {
        let content = self.content_xml()?;
        let directories = self.legacy_directories()?;
        let mut warnings = Warnings::default();
        let package = parse::parse_package(&content, &directories, &mut warnings)?;
        Ok((package, warnings.list))
    }
}
