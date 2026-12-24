//! Validates a pack: `cargo run -p svoyak-core --example check_pack -- path/to/pack`

use std::process::ExitCode;

use svoyak_core::Pack;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("Укажите папку пака или файл .yaml");
        return ExitCode::FAILURE;
    };
    match Pack::load(path) {
        Ok(pack) => {
            println!(
                "«{}»: ошибок нет, раундов: {}",
                pack.title,
                pack.rounds.len()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
