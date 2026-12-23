//! Writes the game's data archive, `nhdat`, from the files in `data/`, as C's
//! build writes it: `data_archive DATA_DIRECTORY ARCHIVE`.
//!
//! `DATA_DIRECTORY/archive.txt` names the files of the archive in their order.
//! Each is taken from `DATA_DIRECTORY/<system>/` (`macos` or `linux`) if it is
//! there, as the list of build options is, and else from
//! `DATA_DIRECTORY/archive/`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [data, archive] = &arguments[..] else {
        eprintln!("usage: data_archive DATA_DIRECTORY ARCHIVE");
        return ExitCode::from(2);
    };
    match members(data).and_then(|members| {
        let contents = nethack_rs::program::data_library::write_archive(&members);
        std::fs::write(archive, contents).map_err(|error| format!("{}: {error}", archive.display()))
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("data_archive: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The names and contents of the archive's files, in their order.
fn members(data: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let read =
        |path: &Path| std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()));
    let list = read(&data.join("archive.txt"))?;
    let system = data.join(std::env::consts::OS);
    String::from_utf8_lossy(&list)
        .lines()
        .map(|name| {
            let own = system.join(name);
            let path = if own.is_file() {
                own
            } else {
                data.join("archive").join(name)
            };
            Ok((name.to_owned(), read(&path)?))
        })
        .collect()
}
