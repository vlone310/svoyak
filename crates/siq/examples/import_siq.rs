//! Imports a SIGame pack: `cargo run -p svoyak-siq --example import_siq -- pack.siq packs`

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [siq, packs] = &args[..] else {
        eprintln!("Укажите файл .siq и папку, куда положить пак");
        return ExitCode::FAILURE;
    };
    match svoyak_siq::import(Path::new(siq), Path::new(packs)) {
        Ok(imported) => {
            println!(
                "«{}» сохранён в {}",
                imported.pack.title,
                imported.dir.display()
            );
            for warning in &imported.warnings {
                println!("  {warning}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
