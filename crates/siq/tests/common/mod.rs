#![allow(dead_code)]

use std::io::{Cursor, Write};

use svoyak_siq::{Limits, Package, SiqArchive, SiqError, Warning};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

pub type Archive = SiqArchive<Cursor<Vec<u8>>>;

pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

pub fn open(files: &[(&str, &[u8])]) -> Archive {
    SiqArchive::open(Cursor::new(zip(files)), Limits::default()).unwrap()
}

pub fn read(content: &str) -> Result<(Package, Vec<Warning>), SiqError> {
    open(&[("content.xml", content.as_bytes())]).read_package()
}

/// A pack with a single round and a single theme.
pub fn package(version: u32, questions: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
        <package name="Проба" version="{version}" xmlns="urn:any"><rounds><round name="Первый">
        <themes><theme name="Тема"><questions>{questions}</questions></theme></themes>
        </round></rounds></package>"#
    )
}
