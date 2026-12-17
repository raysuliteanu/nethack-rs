//! The files of a game: its level files, the save file, bones and score
//! files, in a directory shared with other games, or in memory for tests and
//! replays that need no files ([ADR 0009](../docs/adr/0009-save-codec.md)).
//! C: files.c

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::game::Game;

/// Where a game keeps its files.
#[derive(Clone, Debug)]
pub enum Playground {
    /// The files by name, which are gone when the game ends.
    Memory(BTreeMap<String, Vec<u8>>),
    Directory(PathBuf),
}

impl Default for Playground {
    /// An empty one in memory.
    fn default() -> Self {
        Self::Memory(BTreeMap::new())
    }
}

/// The permissions of files that the game makes.
/// C: FCMASK
#[cfg(unix)]
const FILE_MODE: u32 = 0o660;

/// The program that compresses save and bones files.
/// C: COMPRESS
const COMPRESS: &str = "/usr/bin/compress";
/// C: COMPRESS_EXTENSION
const COMPRESS_EXTENSION: &str = ".Z";

fn missing() -> std::io::Error {
    std::io::Error::from(std::io::ErrorKind::NotFound)
}

impl Playground {
    /// The path of `name`, if the files are in a directory.
    fn path(&self, name: &str) -> Option<PathBuf> {
        match self {
            Self::Memory(_) => None,
            Self::Directory(directory) => Some(directory.join(name)),
        }
    }

    pub fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Memory(files) => files.get(name).cloned().ok_or_else(missing),
            Self::Directory(directory) => std::fs::read(directory.join(name)),
        }
    }

    /// Makes file `name`, or replaces it.
    pub fn write(&mut self, name: &str, contents: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => {
                files.insert(name.to_owned(), contents.to_vec());
                Ok(())
            }
            Self::Directory(directory) => {
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create(true).truncate(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, FILE_MODE);
                options.open(directory.join(name))?.write_all(contents)
            }
        }
    }

    /// Adds to the end of file `name`; `create` makes it if it is missing.
    pub fn append(&mut self, name: &str, text: &[u8], create: bool) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => {
                if !create && !files.contains_key(name) {
                    return Err(missing());
                }
                files.entry(name.to_owned()).or_default().extend(text);
                Ok(())
            }
            Self::Directory(directory) => std::fs::OpenOptions::new()
                .append(true)
                .create(create)
                .open(directory.join(name))?
                .write_all(text),
        }
    }

    pub fn remove(&mut self, name: &str) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => files.remove(name).map(drop).ok_or_else(missing),
            Self::Directory(directory) => std::fs::remove_file(directory.join(name)),
        }
    }

    pub fn rename(&mut self, from: &str, to: &str) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => {
                let contents = files.remove(from).ok_or_else(missing)?;
                files.insert(to.to_owned(), contents);
                Ok(())
            }
            Self::Directory(directory) => std::fs::rename(directory.join(from), directory.join(to)),
        }
    }

    /// Compresses file `name`, as C does with a program of the system. If that
    /// fails, the file stays as it is.
    /// C: files.c:nh_compress()
    /// C: files.c:docompress_file()
    /// C: files.c:redirect()
    pub fn compress(&self, name: &str) {
        let Some(path) = self.path(name) else {
            return;
        };
        let compressed = self.read(name).ok().and_then(|contents| {
            (!contents.is_empty()).then_some(())?;
            run_compression(&path, false)
        });
        if let Some(compressed) = compressed {
            replace(&path, &compressed_path(&path), &compressed);
        }
    }

    /// Undoes [`Playground::compress`].
    /// C: files.c:nh_uncompress()
    pub fn uncompress(&self, name: &str) {
        let Some(path) = self.path(name) else {
            return;
        };
        let compressed = compressed_path(&path);
        if compressed.exists()
            && let Some(contents) = run_compression(&compressed, true)
        {
            replace(&compressed, &path, &contents);
        }
    }

    /// Keeps other games from reading file `name`, or lets them again.
    pub fn set_readable(&self, name: &str, readable: bool) {
        #[cfg(unix)]
        if let Some(path) = self.path(name) {
            use std::os::unix::fs::PermissionsExt;
            let mode = if readable { FILE_MODE } else { 0 };
            // Like C, play goes on if the system refuses.
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        }
    }
}

fn compressed_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(COMPRESS_EXTENSION);
    name.into()
}

/// What the compression program makes of file `path`, unless it fails.
fn run_compression(path: &Path, undo: bool) -> Option<Vec<u8>> {
    let mut command = std::process::Command::new(COMPRESS);
    if undo {
        command.arg("-d");
    }
    let output = command
        .stdin(std::fs::File::open(path).ok()?)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
}

/// Puts `contents` in file `to`, which takes the place of `from`.
fn replace(from: &Path, to: &Path, contents: &[u8]) {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, FILE_MODE);
    let written = options.open(to).and_then(|mut f| f.write_all(contents));
    // Never lose the only good copy.
    let _ = std::fs::remove_file(if written.is_ok() { from } else { to });
}

/// Replaces what would make trouble in a file's name.
/// C: regularize(), of sys/unix/unixunix.c
fn regularize(name: &str) -> String {
    name.replace(['.', '/', ' '], "_")
}

/// The id of the user that runs the game.
pub fn user_id() -> u32 {
    unsafe extern "C" {
        safe fn getuid() -> u32;
    }
    getuid()
}

/// The number of levels that have flags: the most dungeons times the most
/// levels of each.
/// C: MAXLINFO
pub const MAX_LEVELS: usize = 16 * 32;
/// In `Game::level_info`: the hero has been on the level.
/// C: VISITED
pub const VISITED: u8 = 0x01;
/// In `Game::level_info`: the level has a level file.
/// C: LFILE_EXISTS
pub const HAS_FILE: u8 = 0x04;

/// The version that the paniclog names.
const VERSION: &str = "5.0.0";

impl Game {
    /// The start of this game's level file names.
    /// C: gl.lock
    fn lock_name(&self) -> String {
        regularize(&format!("{}{}", user_id(), self.player_name))
    }

    /// C: files.c:set_levelfile_name()
    pub(crate) fn level_file_name(&self, ledger: i32) -> String {
        format!("{}.{ledger}", self.lock_name())
    }

    /// Makes the file that marks the game as being played.
    /// C: getlock(), of sys/unix/unixunix.c
    pub fn start_level_files(&mut self) {
        let process_id = self.process_id.to_le_bytes();
        if let Err(why) = self.write_level_file(0, &process_id) {
            panic!("{why}");
        }
    }

    /// Writes the file of level `ledger`, or says why it can't.
    /// C: files.c:create_levelfile()
    pub(crate) fn write_level_file(&mut self, ledger: i32, contents: &[u8]) -> Result<(), String> {
        let name = self.level_file_name(ledger);
        match self.playground.write(&name, contents) {
            Ok(()) => {
                self.level_info[ledger as usize] |= HAS_FILE;
                Ok(())
            }
            Err(error) => Err(format!(
                "Cannot create file \"{name}\" for level {ledger} (errno {}).",
                error.raw_os_error().unwrap_or(0)
            )),
        }
    }

    /// Reads the file of level `ledger`, or says why it can't.
    /// C: files.c:open_levelfile()
    pub(crate) fn read_level_file(&self, ledger: i32) -> Result<Vec<u8>, String> {
        let name = self.level_file_name(ledger);
        self.playground.read(&name).map_err(|error| {
            format!(
                "Cannot open file \"{name}\" for level {ledger} (errno {}).",
                error.raw_os_error().unwrap_or(0)
            )
        })
    }

    /// C: files.c:delete_levelfile()
    pub(crate) fn delete_level_file(&mut self, ledger: i32) {
        // Level 0 might have been made by the code that starts a game.
        if ledger == 0 || self.level_info[ledger as usize] & HAS_FILE != 0 {
            let name = self.level_file_name(ledger);
            let _ = self.playground.remove(&name);
            self.level_info[ledger as usize] &= !HAS_FILE;
        }
    }

    /// Deletes all level files, once the game is over.
    /// C: files.c:clearlocks()
    pub(crate) fn delete_level_files(&mut self) {
        for ledger in (0..=self.topology.max_ledger_number()).rev() {
            self.delete_level_file(ledger);
        }
    }

    /// Names the save file after the player.
    /// C: files.c:set_savefile_name()
    pub fn save_file_name(&self) -> String {
        format!("save/{}", self.lock_name())
    }

    /// C: files.c:delete_savefile()
    pub(crate) fn delete_save_file(&mut self) {
        let name = self.save_file_name();
        let _ = self.playground.remove(&name);
    }

    /// Adds a line about trouble of kind `kind` to the paniclog.
    /// C: files.c:paniclog()
    pub(crate) fn log_trouble(&mut self, kind: &str, reason: &str) {
        let now = crate::calendar::LocalTime::from_epoch(self.now);
        let mode = self.play_mode_letter();
        let line = format!(
            "{VERSION} {:08} {:06} {} {mode}: {kind} {reason}\n",
            crate::calendar::yyyymmdd(&now),
            crate::calendar::hhmmss(&now),
            user_id(),
        );
        // Only C's own files need to be there already; like C, trouble with
        // the log itself is not told.
        let _ = self.playground.append("paniclog", line.as_bytes(), true);
    }

    /// `D` for wizard mode, `X` for explore mode, `-` for a normal game.
    pub(crate) fn play_mode_letter(&self) -> char {
        if self.wizard_mode {
            'D'
        } else if self.flags.explore {
            'X'
        } else {
            '-'
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_in_memory_behave_like_files() {
        let mut files = Playground::default();
        assert!(files.read("a").is_err());
        assert!(files.append("a", b"x", false).is_err());
        files.write("a", b"x").expect("write");
        files.append("a", b"y", false).expect("append");
        files.rename("a", "b").expect("rename");
        assert_eq!(files.read("b").expect("read"), b"xy");
        assert!(files.remove("a").is_err());
    }

    #[test]
    fn names_have_no_dots_slashes_or_spaces() {
        assert_eq!(regularize("501A. b/c"), "501A__b_c");
    }
}
