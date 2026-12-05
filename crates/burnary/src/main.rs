mod paths;

use std::error::Error;
use std::io::{IsTerminal, Write, stderr};
use std::ops::ControlFlow;
use std::process::ExitCode;

use burnary_core::collect::{Progress, import};
use burnary_core::store::Store;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => match run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("burnary: {error}");
                ExitCode::FAILURE
            }
        },
        ["--version" | "-V"] => {
            println!("burnary {}", burnary_core::VERSION);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: burnary [--version]");
            ExitCode::from(2)
        }
    }
}

/// Imports everything not imported yet: the whole history on first launch.
fn run() -> Result<(), Box<dyn Error>> {
    let environment = paths::Environment::read()?;
    let database = environment.database();
    if !database.exists() {
        println!("First launch: importing the available history.");
    }
    paths::create_private(&database)?;
    let mut store = Store::open(&database)?;

    let terminal = stderr().is_terminal();
    let summary = import(&mut store, &environment.sources(), |progress| {
        if terminal {
            show(progress);
        }
        ControlFlow::Continue(())
    })?;
    if terminal {
        eprint!("\r\x1b[K");
    }

    for entry in &summary.sources {
        let name = entry.source.provider.as_str();
        let root = entry.source.root.display();
        match &entry.outcome {
            Ok(r) => println!(
                "{name} ({root}): {} files read, {} unchanged, {} unreadable, {} invalid lines",
                r.files_read, r.files_unchanged, r.unreadable, r.invalid_lines
            ),
            Err(error) => println!("{name} ({root}): unavailable ({})", error.kind()),
        }
    }
    println!("Database: {}", database.display());
    Ok(())
}

fn show(progress: Progress) {
    let percent = (progress.bytes_done * 100)
        .checked_div(progress.bytes_total)
        .unwrap_or(100);
    // A progress line that cannot be written is not worth failing the import.
    let _ = write!(
        stderr(),
        "\rImporting: {}/{} files, {percent}%",
        progress.files_done,
        progress.files_total
    );
}
