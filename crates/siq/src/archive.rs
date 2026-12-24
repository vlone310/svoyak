//! Reads the `.siq` archive.
//!
//! The archive is treated as hostile: unpacked bytes are counted as they come rather than
//! taken from headers, and names from the archive never become paths on disk.

use std::collections::HashMap;
use std::io::{self, Read, Seek, Write};

use percent_encoding::percent_decode_str;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::model::MediaKind;

const CONTENT_FILE: &str = "content.xml";

/// Limits that stop the import when exceeded.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_entries: usize,
    pub max_xml_bytes: u64,
    pub max_media_file_bytes: u64,
    pub max_media_total_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 20_000,
            max_xml_bytes: 32 << 20,
            max_media_file_bytes: 512 << 20,
            max_media_total_bytes: 4 << 30,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SiqError {
    #[error("не удалось прочитать файл: {0}")]
    Io(#[from] io::Error),
    #[error("это не пак SIGame: файл не является архивом .siq или повреждён")]
    BadArchive(#[source] ZipError),
    #[error("это не пак SIGame: в архиве нет content.xml")]
    NoContent,
    #[error("описание пака повреждено: {0}")]
    BadXml(String),
    #[error("версия пака {0} новее, чем поддерживается (до 5)")]
    UnsupportedVersion(f64),
    #[error("пак слишком большой: {0}")]
    TooLarge(&'static str),
}

/// Why a single media file could not be extracted. The import goes on without it.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("файла нет в паке")]
    Missing,
    #[error("файл повреждён или зашифрован")]
    Unreadable,
    #[error("файл слишком большой")]
    TooLarge,
    /// Does not fit into the total limit for the pack.
    #[error("превышен общий размер медиа в паке")]
    TotalTooLarge,
    #[error(transparent)]
    Write(io::Error),
}

pub struct SiqArchive<R> {
    zip: ZipArchive<R>,
    limits: Limits,
    media_read: u64,
    /// (folder, name) -> entry index.
    names: HashMap<(String, String), usize>,
    content: usize,
    authors: Option<usize>,
    sources: Option<usize>,
}

impl<R: Read + Seek> SiqArchive<R> {
    pub fn open(reader: R, limits: Limits) -> Result<Self, SiqError> {
        let mut zip = ZipArchive::new(reader).map_err(zip_error)?;
        if zip.len() > limits.max_entries {
            return Err(SiqError::TooLarge("слишком много файлов в архиве"));
        }

        let mut names = HashMap::new();
        let mut content = None;
        for index in 0..zip.len() {
            let entry = zip.by_index_raw(index).map_err(zip_error)?;
            if entry.is_dir() {
                continue;
            }
            // Without the UTF-8 flag the zip crate assumes CP437, while .NET assumes UTF-8.
            let name = match std::str::from_utf8(entry.name_raw()) {
                Ok(name) => name.replace('\\', "/"),
                Err(_) => match entry.name() {
                    Ok(name) => name.replace('\\', "/"),
                    Err(_) => continue,
                },
            };
            if name == CONTENT_FILE {
                content = Some(index);
            } else if let Some((folder, _)) = name.split_once('/') {
                // Same as SIGame: top-level folder plus the last name segment, percent-decoded.
                let base = name.rsplit('/').next().unwrap_or_default();
                names.insert((folder.to_owned(), decode(base)), index);
            }
        }

        let text = |name: &str| names.get(&("Texts".to_owned(), name.to_owned())).copied();
        let (authors, sources) = (text("authors.xml"), text("sources.xml"));
        let content = content.ok_or(SiqError::NoContent)?;
        Ok(Self {
            zip,
            limits,
            media_read: 0,
            names,
            content,
            authors,
            sources,
        })
    }

    pub(crate) fn content_xml(&mut self) -> Result<String, SiqError> {
        self.xml(self.content)
    }

    /// Author and source directories, which were separate files before version 5.
    pub(crate) fn legacy_directories(&mut self) -> Result<Vec<String>, SiqError> {
        [self.authors, self.sources]
            .into_iter()
            .flatten()
            .map(|index| self.xml(index))
            .collect()
    }

    fn xml(&mut self, index: usize) -> Result<String, SiqError> {
        let max = self.limits.max_xml_bytes;
        let entry = self.zip.by_index(index).map_err(zip_error)?;
        let mut bytes = Vec::new();
        entry
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| SiqError::BadXml(error.to_string()))?;
        if bytes.len() as u64 > max {
            return Err(SiqError::TooLarge("описание вопросов больше допустимого"));
        }
        decode_xml(bytes)
    }

    /// Whether the pack contains this file.
    pub fn has_media(&self, kind: MediaKind, name: &str) -> bool {
        self.find(kind, name).is_some()
    }

    /// Entry index of the file, the same for every reference to it.
    pub(crate) fn find(&self, kind: MediaKind, name: &str) -> Option<usize> {
        let folder = match kind {
            MediaKind::Image => "Images",
            MediaKind::Audio => "Audio",
            MediaKind::Video => "Video",
            MediaKind::Html => "Html",
        };
        let get = |name: String| self.names.get(&(folder.to_owned(), name)).copied();
        get(name.to_owned()).or_else(|| get(decode(name)))
    }

    /// Unpacks a media file into `out`. On failure `out` may hold a part of the file.
    pub fn copy_media(
        &mut self,
        kind: MediaKind,
        name: &str,
        out: &mut impl Write,
    ) -> Result<u64, MediaError> {
        let index = self.find(kind, name).ok_or(MediaError::Missing)?;
        let total_left = self.limits.max_media_total_bytes - self.media_read;
        let max = self.limits.max_media_file_bytes.min(total_left);
        let entry = self
            .zip
            .by_index(index)
            .map_err(|_| MediaError::Unreadable)?;

        let mut entry = entry.take(max + 1);
        let mut buffer = vec![0; 64 << 10];
        let mut written = 0;
        loop {
            let read = match entry.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(MediaError::Unreadable),
            };
            written += read as u64;
            if written > max {
                return Err(if max == total_left {
                    MediaError::TotalTooLarge
                } else {
                    MediaError::TooLarge
                });
            }
            out.write_all(&buffer[..read]).map_err(MediaError::Write)?;
        }
        self.media_read += written;
        Ok(written)
    }
}

fn zip_error(error: ZipError) -> SiqError {
    match error {
        ZipError::Io(error) if error.kind() != io::ErrorKind::UnexpectedEof => SiqError::Io(error),
        error => SiqError::BadArchive(error),
    }
}

fn decode(name: &str) -> String {
    percent_decode_str(name)
        .decode_utf8()
        .map_or_else(|_| name.to_owned(), Into::into)
}

fn decode_xml(bytes: Vec<u8>) -> Result<String, SiqError> {
    let bad = || SiqError::BadXml("неизвестная кодировка".to_owned());
    let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units = bytes.as_chunks::<2>().0.iter().map(|pair| read(*pair));
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| bad())
    };
    match bytes.as_slice() {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).map_err(|_| bad()),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8(bytes).map_err(|_| bad()),
    }
}
