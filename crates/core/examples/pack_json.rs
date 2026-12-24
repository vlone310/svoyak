//! Backend for the editor's browser test: reads a pack from standard input
//! (JSON, or YAML with the `yaml` argument) and prints it with its problems as JSON.

use std::io::Read;

use svoyak_core::Pack;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut source = String::new();
    std::io::stdin().read_to_string(&mut source)?;
    let pack: Pack = if std::env::args().nth(1).as_deref() == Some("yaml") {
        Pack::parse(&source)?
    } else {
        serde_json::from_str(&source)?
    };
    // What the editor sends must survive being written to a file.
    assert_eq!(Pack::parse(&pack.to_yaml()?)?, pack);
    println!(
        "{}",
        serde_json::json!({ "problems": pack.problems(), "pack": pack })
    );
    Ok(())
}
