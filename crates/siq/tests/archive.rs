mod common;

use std::io::Cursor;

use common::{open, package, read, zip};
use svoyak_siq::{Limits, MediaError, MediaKind, SiqArchive, SiqError};

fn media(
    archive: &mut common::Archive,
    kind: MediaKind,
    name: &str,
) -> Result<Vec<u8>, MediaError> {
    let mut out = Vec::new();
    archive.copy_media(kind, name, &mut out).map(|_| out)
}

#[test]
fn finds_media_by_plain_and_escaped_names() {
    let xml = package(5, "");
    let mut archive = open(&[
        ("content.xml", xml.as_bytes()),
        ("Images/%D0%BA%D0%BE%D1%82%20(1).png", b"cat"),
        ("Audio/звук.mp3", b"sound"),
    ]);
    assert_eq!(
        media(&mut archive, MediaKind::Image, "кот (1).png").unwrap(),
        b"cat"
    );
    assert_eq!(
        media(
            &mut archive,
            MediaKind::Image,
            "%D0%BA%D0%BE%D1%82%20(1).png"
        )
        .unwrap(),
        b"cat"
    );
    assert_eq!(
        media(&mut archive, MediaKind::Audio, "звук.mp3").unwrap(),
        b"sound"
    );
    assert!(matches!(
        media(&mut archive, MediaKind::Video, "звук.mp3"),
        Err(MediaError::Missing)
    ));
}

#[test]
fn rejects_what_is_not_a_package() {
    let open = |bytes: Vec<u8>| SiqArchive::open(Cursor::new(bytes), Limits::default()).err();
    assert!(matches!(
        open(b"hello".to_vec()),
        Some(SiqError::BadArchive(_))
    ));
    assert!(matches!(open(Vec::new()), Some(SiqError::BadArchive(_))));
    assert!(matches!(
        open(zip(&[("a.txt", b"")])),
        Some(SiqError::NoContent)
    ));
    assert!(matches!(read("<package"), Err(SiqError::BadXml(_))));
    assert!(matches!(read("<html/>"), Err(SiqError::BadXml(_))));
    assert!(matches!(
        read(&package(6, "")),
        Err(SiqError::UnsupportedVersion(_))
    ));
}

#[test]
fn stops_unpacking_bombs() {
    let zeros = vec![0; 1 << 20];
    let bytes = zip(&[
        ("content.xml", &zeros),
        ("Images/big.png", &zeros),
        ("Images/a.png", &zeros[..600]),
        ("Images/b.png", &zeros[..600]),
    ]);
    assert!(bytes.len() < 10_000);

    let limits = Limits {
        max_entries: 4,
        max_xml_bytes: 1000,
        max_media_file_bytes: 700,
        max_media_total_bytes: 1000,
    };
    let mut archive = SiqArchive::open(Cursor::new(bytes.clone()), limits).unwrap();
    assert!(matches!(archive.read_package(), Err(SiqError::TooLarge(_))));

    let mut out = Vec::new();
    let result = archive.copy_media(MediaKind::Image, "big.png", &mut out);
    assert!(matches!(result, Err(MediaError::TooLarge)));
    assert!(out.len() <= 700);
    assert_eq!(
        media(&mut archive, MediaKind::Image, "a.png")
            .unwrap()
            .len(),
        600
    );
    assert!(matches!(
        media(&mut archive, MediaKind::Image, "b.png"),
        Err(MediaError::TotalTooLarge)
    ));

    let limits = Limits {
        max_entries: 3,
        ..limits
    };
    assert!(matches!(
        SiqArchive::open(Cursor::new(bytes), limits),
        Err(SiqError::TooLarge(_))
    ));
}

#[test]
fn rejects_entity_expansion_and_survives_deep_nesting() {
    let bomb = r#"<!DOCTYPE p [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><package name="&b;"/>"#;
    assert!(matches!(read(bomb), Err(SiqError::BadXml(_))));

    let deep = format!(
        "<package>{}{}</package>",
        "<a>".repeat(200_000),
        "</a>".repeat(200_000)
    );
    let _ = read(&deep);
}
