// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from files.c, cfgfiles.c, unixunix.c and
// version.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Michael Allison, 2018.
// NetHack may be freely redistributed.  See license for details.

//! The files of a game: its level files, the save file, bones and score
//! files, in a directory shared with other games, or in memory for tests and
//! replays that need no files ([ADR 0009](../../docs/adr/0009-save-codec.md)).
//! C: files.c

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::dungeon::LevelAddress;
use crate::flags::Flags;
use crate::game::Options;
use crate::game::{Game, HeroExtras};
use crate::program::Program;

/// Where a game keeps its files.
#[derive(Clone, Debug)]
pub enum Playground {
    /// The files by name, which are gone when the game ends.
    Memory(BTreeMap<String, Vec<u8>>),
    /// The files in directory `root`, but for the kinds that `prefixes` puts
    /// elsewhere.
    Directory {
        root: PathBuf,
        prefixes: FilePrefixes,
    },
}

/// The kinds of file that can each have a directory of their own, in C's
/// order.
/// C: HACKPREFIX, LEVELPREFIX, ..., TROUBLEPREFIX
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileKind {
    Hack,
    Level,
    Save,
    Bones,
    Data,
    Score,
    Lock,
    SystemConfig,
    Config,
    Trouble,
}

impl FileKind {
    pub(crate) const ALL: [Self; 10] = [
        Self::Hack,
        Self::Level,
        Self::Save,
        Self::Bones,
        Self::Data,
        Self::Score,
        Self::Lock,
        Self::SystemConfig,
        Self::Config,
        Self::Trouble,
    ];

    /// The name that `--showpaths`, the options and the configuration use.
    /// C: fqn_prefix_names[]
    pub(crate) fn name(self) -> &'static str {
        [
            "hackdir",
            "leveldir",
            "savedir",
            "bonesdir",
            "datadir",
            "scoredir",
            "lockdir",
            "sysconfdir",
            "configdir",
            "troubledir",
        ][self as usize]
    }

    /// The kind of the playground's file `name`, by the names that the game
    /// gives its files; `None` for those that stay in the playground itself.
    fn of(name: &str) -> Option<Self> {
        let is_level = name
            .rsplit_once('.')
            .is_some_and(|(_, end)| !end.is_empty() && end.bytes().all(|b| b.is_ascii_digit()));
        match name {
            "record" | "logfile" | "xlogfile" | "livelog" => Some(Self::Score),
            "perm" => Some(Self::Lock),
            "paniclog" => Some(Self::Trouble),
            _ if name.starts_with("save/") => Some(Self::Save),
            _ if name.starts_with("bon") || name.ends_with(".bn") => Some(Self::Bones),
            _ if is_level => Some(Self::Level),
            _ => None,
        }
    }
}

/// The directory of each kind of file, ending with a slash, if it has one.
/// C: gf.fqn_prefix[]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FilePrefixes(pub(crate) Box<[Option<String>; 10]>);

impl FilePrefixes {
    pub(crate) fn get(&self, kind: FileKind) -> Option<&str> {
        self.0[kind as usize].as_deref()
    }

    pub(super) fn set(&mut self, kind: FileKind, directory: &str) {
        let mut prefix = directory.to_owned();
        if !prefix.ends_with('/') {
            prefix.push('/');
        }
        self.0[kind as usize] = Some(prefix);
    }

    /// Sets the directory of `kind` from a line of the configuration, which
    /// may end with an old ";n" that does not count.
    /// C: cfgfiles.c:adjust_prefix()
    pub(super) fn set_from_configuration(&mut self, kind: FileKind, value: &str) {
        let value = value.split(';').next().unwrap_or_default();
        if !value.is_empty() {
            self.set(kind, value);
        }
    }

    /// Whether any kind has a directory of its own.
    /// C: PREFIXES_IN_USE
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn in_use(&self) -> bool {
        self.0.iter().any(Option::is_some)
    }
}

/// The directory that C's `VAR_PLAYGROUND` names, given at build time as
/// `NETHACK_VAR_PLAYGROUND`: where the files that games change go, apart from
/// the game and its data.
/// C: VAR_PLAYGROUND
pub(super) const VARIABLE_PLAYGROUND: Option<&str> = option_env!("NETHACK_VAR_PLAYGROUND");

/// Whether the configuration may say where each kind of file goes
/// (`LEVELDIR`, `SAVEDIR`, ...), given at build time as
/// `NETHACK_NOCWD_ASSUMPTIONS`. C's Unix hints leave it off.
/// C: NOCWD_ASSUMPTIONS
pub(super) const NOCWD_ASSUMPTIONS: bool = option_env!("NETHACK_NOCWD_ASSUMPTIONS").is_some();

/// Whether the game was built to put kinds of file in directories of their
/// own, which shows in `--showpaths` and the options.
/// C: PREFIXES_IN_USE
pub(crate) const PREFIXES_IN_USE: bool = VARIABLE_PLAYGROUND.is_some() || NOCWD_ASSUMPTIONS;

impl Default for Playground {
    /// One in memory, with only the file that games lock when they start.
    fn default() -> Self {
        Self::Memory(BTreeMap::from([("perm".to_owned(), Vec::new())]))
    }
}

/// The permissions of files that the game makes.
/// C: FCMASK
#[cfg(unix)]
const FILE_MODE: u32 = 0o660;

/// The program that compresses save and bones files, and the end of their
/// names, as C's hints file for the system sets them.
/// C: COMPRESS, COMPRESS_EXTENSION
#[cfg(target_os = "linux")]
const COMPRESS: (&str, &str) = ("/bin/gzip", ".gz");
#[cfg(not(target_os = "linux"))]
const COMPRESS: (&str, &str) = ("/usr/bin/compress", ".Z");

/// Gives the files that this process makes from now on C's permissions: only
/// the user and their group can use them.
pub(super) fn share_files_with_group() {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            // `mode_t` is 16 bits wide on macOS; either way this passes the same.
            safe fn umask(mask: u32) -> u32;
        }
        umask(0o777 & !FILE_MODE);
    }
}

fn missing() -> std::io::Error {
    std::io::Error::from(std::io::ErrorKind::NotFound)
}

impl Playground {
    /// The files in `root`, with no kind put elsewhere.
    pub(super) fn directory(root: impl Into<PathBuf>) -> Self {
        Self::Directory {
            root: root.into(),
            prefixes: FilePrefixes::default(),
        }
    }

    /// The directories of the kinds of file, if the files are in directories.
    pub(super) fn prefixes_mut(&mut self) -> Option<&mut FilePrefixes> {
        match self {
            Self::Memory(_) => None,
            Self::Directory { prefixes, .. } => Some(prefixes),
        }
    }

    /// The directories of the kinds of file; none for files in memory.
    pub(crate) fn prefixes(&self) -> FilePrefixes {
        match self {
            Self::Memory(_) => FilePrefixes::default(),
            Self::Directory { prefixes, .. } => prefixes.clone(),
        }
    }

    /// The path of `name`, if the files are in a directory.
    /// C: files.c:fqname()
    pub(crate) fn path(&self, name: &str) -> Option<PathBuf> {
        match self {
            Self::Memory(_) => None,
            Self::Directory { root, prefixes } => Some(
                match FileKind::of(name).and_then(|kind| prefixes.get(kind)) {
                    Some(prefix) => PathBuf::from(format!("{prefix}{name}")),
                    None => root.join(name),
                },
            ),
        }
    }

    /// The path of `name` in the playground itself, whatever its kind.
    pub(crate) fn path_in_root(&self, name: &str) -> Option<PathBuf> {
        match self {
            Self::Memory(_) => None,
            Self::Directory { root, .. } => Some(root.join(name)),
        }
    }

    /// `name` as messages show it: with the directory of its kind, if that
    /// has one.
    /// C: files.c:fqname()
    pub(crate) fn qualified_name(&self, name: &str) -> String {
        let prefixes = self.prefixes();
        match FileKind::of(name).and_then(|kind| prefixes.get(kind)) {
            Some(prefix) => format!("{prefix}{name}"),
            None => name.to_owned(),
        }
    }

    pub fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Memory(files) => files.get(name).cloned().ok_or_else(missing),
            Self::Directory { .. } => std::fs::read(
                self.path(name)
                    .expect("path() names the files of a directory"),
            ),
        }
    }

    /// Makes file `name`, or replaces it.
    pub fn write(&mut self, name: &str, contents: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => {
                files.insert(name.to_owned(), contents.to_vec());
                Ok(())
            }
            Self::Directory { .. } => {
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create(true).truncate(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, FILE_MODE);
                let path = self
                    .path(name)
                    .expect("path() names the files of a directory");
                options.open(path)?.write_all(contents)
            }
        }
    }

    /// Adds to the end of file `name`; `create` makes it if it is missing.
    pub(crate) fn append(&mut self, name: &str, text: &[u8], create: bool) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => {
                if !create && !files.contains_key(name) {
                    return Err(missing());
                }
                files.entry(name.to_owned()).or_default().extend(text);
                Ok(())
            }
            Self::Directory { .. } => std::fs::OpenOptions::new()
                .append(true)
                .create(create)
                .open(
                    self.path(name)
                        .expect("path() names the files of a directory"),
                )?
                .write_all(text),
        }
    }

    pub(crate) fn remove(&mut self, name: &str) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => files.remove(name).map(drop).ok_or_else(missing),
            Self::Directory { .. } => std::fs::remove_file(
                self.path(name)
                    .expect("path() names the files of a directory"),
            ),
        }
    }

    pub(crate) fn rename(&mut self, from: &str, to: &str) -> std::io::Result<()> {
        match self {
            Self::Memory(files) => {
                let contents = files.remove(from).ok_or_else(missing)?;
                files.insert(to.to_owned(), contents);
                Ok(())
            }
            Self::Directory { .. } => std::fs::rename(
                self.path(from)
                    .expect("path() names the files of a directory"),
                self.path(to)
                    .expect("path() names the files of a directory"),
            ),
        }
    }

    /// Compresses file `name`, as C does with a program of the system. If that
    /// fails, the file stays as it is.
    /// C: files.c:nh_compress()
    /// C: files.c:docompress_file()
    /// C: files.c:redirect()
    fn compress(&self, name: &str, says_line: bool) {
        let Some(path) = self.path(name) else {
            return;
        };
        if says_line {
            say_empty_line();
        }
        let compressed = self.read(name).ok().and_then(|contents| {
            (!contents.is_empty()).then_some(())?;
            run_compression(&path, false)
        });
        if let Some(compressed) = compressed {
            replace(&path, &compressed_path(&path), &compressed);
        }
    }

    /// Undoes [`Playground::compress`]; false if it fails.
    /// C: files.c:nh_uncompress()
    #[must_use]
    fn uncompress(&self, name: &str, says_line: bool) -> bool {
        let Some(path) = self.path(name) else {
            return true;
        };
        let compressed = compressed_path(&path);
        if !compressed.exists() {
            return true;
        }
        if says_line {
            say_empty_line();
        }
        let Some(contents) = run_compression(&compressed, true) else {
            return false;
        };
        replace(&compressed, &path, &contents);
        true
    }

    /// Keeps other games from reading file `name`, or lets them again.
    pub(crate) fn set_readable(&self, name: &str, readable: bool) {
        #[cfg(unix)]
        if let Some(path) = self.path(name) {
            use std::os::unix::fs::PermissionsExt;
            let mode = if readable { FILE_MODE } else { 0 };
            // Like C, play goes on if the system refuses.
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        }
    }
}

/// What C's compression child prints on a terminal before it runs the
/// program, so that complaints of the program come after the first line.
fn say_empty_line() {
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

fn compressed_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(COMPRESS.1);
    name.into()
}

/// What the compression program makes of file `path`, unless it fails.
fn run_compression(path: &Path, undo: bool) -> Option<Vec<u8>> {
    let mut command = std::process::Command::new(COMPRESS.0);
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

/// Whether the file at `path`, which marks that a game runs, is older than
/// three days. The game may run on another machine, so its process id does not
/// tell.
/// C: unixunix.c:veryold()
fn is_very_old(path: &Path) -> bool {
    const THREE_DAYS: std::time::Duration = std::time::Duration::from_secs(3 * 24 * 60 * 60);
    let Ok(about) = std::fs::metadata(path) else {
        return false;
    };
    let age = about.modified().ok().and_then(|at| at.elapsed().ok());
    // A file of another size is not such a file.
    about.len() == size_of::<i32>() as u64 && age.is_some_and(|age| age >= THREE_DAYS)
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
/// C: unixunix.c:regularize()
fn regularize(name: &str) -> String {
    name.replace(['.', '/', ' '], "_")
}

/// The end of the names of compressed files.
/// C: COMPRESS_EXTENSION
pub(super) const COMPRESSED_END: &str = COMPRESS.1;

/// `name` without the end that compressed files have.
pub(crate) fn without_compression(name: &str) -> String {
    name.strip_suffix(COMPRESS.1).unwrap_or(name).to_owned()
}

/// The id of the user that runs the game.
pub(crate) fn user_id() -> u32 {
    unsafe extern "C" {
        safe fn getuid() -> u32;
    }
    getuid()
}

/// The number of levels that have flags: the most dungeons times the most
/// levels of each.
/// C: MAXLINFO
pub(crate) const MAX_LEVELS: usize = 16 * 32;
/// In `DungeonState::level_info`: the hero has been on the level.
/// C: VISITED
pub(crate) const VISITED: u8 = 0x01;
/// In `DungeonState::level_info`: the level has a level file.
/// C: LFILE_EXISTS
pub(crate) const HAS_FILE: u8 = 0x04;

/// The most bones pools.
const MAX_BONES_POOLS: i64 = 10;

/// The version that the paniclog and the dumplog name.
pub(crate) const VERSION: &str = "5.0.1";

impl Game {
    /// Makes the file that marks the game as being played. If there is one
    /// already, the player decides about that game, unless it is very old.
    /// With sysconf's MAXPLAYERS, the files have names by number, and there is no
    /// game if all are taken.
    /// C: unixunix.c:getlock()
    pub fn start_level_files(&mut self) {
        // Keeps characters from being rolled again and again by a program;
        // output can still be copied with tee.
        // SAFETY: isatty() only asks about a descriptor.
        if self.window.name() == "tty" && unsafe { libc::isatty(0) } == 0 {
            self.fail_to_start("You must play from a terminal.");
        }
        // No other game may look for such a file meanwhile.
        let Some(lock) = self.lock_file("perm", 10) else {
            self.window.wait_synch();
            self.fail_to_start("");
        };
        let most = self.options.system.max_players.clamp(0, 25) as u8;
        if most != 0 {
            let is_free = |letter| {
                self.program.numbered_lock = Some(format!("{}lock", char::from(letter)));
                let name = self.program.level_file_name(&self.hero_extras, 0);
                self.program.playground.path(&name).is_none_or(|path| {
                    !path.exists()
                        || (is_very_old(&path) && self.program.erase_old_game(&self.hero_extras))
                })
            };
            if !(b'a'..b'a' + most).any(is_free) {
                drop(lock);
                self.fail_to_start("Too many hacks running now.");
            }
            return self.mark_game_as_running();
        }
        let name = self.program.level_file_name(&self.hero_extras, 0);
        if let Some(path) = self.program.playground.path(&name)
            && path.exists()
            && !(is_very_old(&path) && self.program.erase_old_game(&self.hero_extras))
        {
            drop(lock); // Others can play while the player decides.
            let query = "There is already a game in progress under your name.  \
                         Destroy old game?";
            if self.ask_yes_no(query, "yn", b'n', true) != b'y' {
                self.fail_to_start("");
            }
            if !self.program.erase_old_game(&self.hero_extras) {
                self.fail_to_start("Couldn't destroy old game.");
            }
        }
        self.mark_game_as_running();
    }

    /// Writes the level file that says which process plays the game.
    /// C: unixunix.c:getlock()
    fn mark_game_as_running(&mut self) {
        let process_id = self.program.process_id.to_le_bytes();
        if let Err(why) = self.write_level_file(0, &process_id) {
            crate::end_of_game::game_panic(why);
        }
    }

    /// Ends the program before the game has begun, and says why.
    /// C: error(), of sys/unix/unixunix.c
    fn fail_to_start(&mut self, why: &str) -> ! {
        self.window.exit_windows(None);
        if !why.is_empty() {
            self.window.raw_print(why);
        }
        self.end_program();
    }

    /// Writes the file of level `ledger`, or says why it can't.
    /// C: files.c:create_levelfile()
    pub(crate) fn write_level_file(&mut self, ledger: i32, contents: &[u8]) -> Result<(), String> {
        let name = self.program.level_file_name(&self.hero_extras, ledger);
        match self.program.playground.write(&name, contents) {
            Ok(()) => {
                self.dungeon_state.level_info[ledger as usize] |= HAS_FILE;
                Ok(())
            }
            Err(error) => Err(format!(
                "Cannot create file \"{name}\" for level {ledger} (errno {}).",
                error.raw_os_error().unwrap_or(0)
            )),
        }
    }

    /// C: files.c:delete_levelfile()
    pub(crate) fn delete_level_file(&mut self, ledger: i32) {
        // Level 0 might have been made by the code that starts a game.
        if ledger == 0 || self.dungeon_state.level_info[ledger as usize] & HAS_FILE != 0 {
            let name = self.program.level_file_name(&self.hero_extras, ledger);
            let _ = self.program.playground.remove(&name);
            self.dungeon_state.level_info[ledger as usize] &= !HAS_FILE;
        }
    }

    /// Deletes all level files, once the game is over.
    /// C: files.c:clearlocks()
    pub(crate) fn delete_level_files(&mut self) {
        // Before there is a dungeon, there is only the file of ledger 0.
        let last = if self.topology.dungeons.is_empty() {
            0
        } else {
            self.topology.max_ledger_number()
        };
        for ledger in (0..=last).rev() {
            self.delete_level_file(ledger);
        }
    }

    /// The file for bones on `level`, and the part of its name that the file
    /// repeats: the dungeon's letter, the role's code in the Quest, and the
    /// level's number or letter.
    /// C: files.c:set_bonesfile_name()
    pub fn bones_file_name(&self, level: LevelAddress) -> (String, String) {
        let pool = if self.options.bones_pools > 1 {
            (self.clock.birthday as u32 as i64 % self.options.bones_pools.min(MAX_BONES_POOLS))
                .to_string()
        } else {
            String::new()
        };
        let dungeon = &self.topology.dungeon(level).definition;
        let letter = dungeon.bone_id.unwrap_or('\0');
        let role = if self.topology.in_quest(level) {
            self.hero_extras.role.file_code.unwrap_or_default()
        } else {
            "0"
        };
        let special = self.topology.special_levels.iter();
        let place = match special.clone().find(|s| s.address == level) {
            Some(special) => special
                .definition
                .bone_id
                .map_or(String::new(), String::from),
            None => level.level.to_string(),
        };
        let id = format!("{letter}{role}.{place}");
        (format!("bon{pool}{id}"), id)
    }

    /// Compresses file `name`.
    /// C: files.c:nh_compress()
    pub(crate) fn compress_file(&mut self, name: &str) {
        let says_line = self.before_compression();
        self.program.playground.compress(name, says_line);
    }

    /// Gets the screen ready for the compression program: whether, as in C's
    /// tty game, an empty line comes first.
    /// C: files.c:docompress_file()
    fn before_compression(&mut self) -> bool {
        let is_terminal = self.window.name() == "tty";
        if is_terminal {
            self.window.mark_synch();
        }
        is_terminal
    }

    /// Makes file `name` readable if it is compressed, or says that it can't.
    /// C: files.c:nh_uncompress()
    /// C: files.c:docompress_file()
    pub(crate) fn uncompress_file(&mut self, name: &str) {
        let says_line = self.before_compression();
        if !self.program.playground.uncompress(name, says_line) {
            self.window
                .raw_print(&format!("Unable to uncompress {name}"));
        }
    }

    /// Adds a line about trouble of kind `kind` to the paniclog.
    /// C: files.c:paniclog()
    /// C: version.c:version_string()
    pub(crate) fn log_trouble(&mut self, kind: &str, reason: &str) {
        let now = nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now);
        let mode = self.options.play_mode_letter(&self.flags);
        let line = format!(
            "{VERSION} {:08} {:06} {} {mode}: {kind} {reason}\n",
            nethack_data::support::calendar::yyyymmdd(&now),
            nethack_data::support::calendar::hhmmss(&now),
            user_id(),
        );
        // Only C's own files need to be there already; like C, trouble with
        // the log itself is not told.
        let _ = self
            .program
            .playground
            .append("paniclog", line.as_bytes(), true);
    }
}

impl Options {
    /// `D` for wizard mode, `X` for explore mode, `-` for a normal game.
    pub(crate) fn play_mode_letter(&self, flags: &Flags) -> char {
        if self.wizard_mode {
            'D'
        } else if flags.explore {
            'X'
        } else {
            '-'
        }
    }
}

impl Program {
    /// The start of this game's level file names.
    /// C: gl.lock
    fn lock_name(&self, hero_extras: &HeroExtras) -> String {
        match &self.numbered_lock {
            Some(name) => name.clone(),
            None => hero_extras.player_file_name(),
        }
    }

    /// C: files.c:set_levelfile_name()
    fn level_file_name(&self, hero_extras: &HeroExtras, ledger: i32) -> String {
        format!("{}.{ledger}", self.lock_name(hero_extras))
    }

    /// Deletes the level files of an old game under this name; false if the
    /// file that marks it is still there.
    /// C: unixunix.c:eraseoldlocks()
    fn erase_old_game(&mut self, hero_extras: &HeroExtras) -> bool {
        for ledger in (1..MAX_LEVELS as i32).chain([0]) {
            let name = self.level_file_name(hero_extras, ledger);
            let removed = self.playground.remove(&name);
            if ledger == 0 {
                return removed.is_ok();
            }
        }
        unreachable!("the loop ends with ledger 0, which returns")
    }

    /// Reads the file of level `ledger`, or says why it can't.
    /// C: files.c:open_levelfile()
    pub(crate) fn read_level_file(
        &self,
        hero_extras: &HeroExtras,
        ledger: i32,
    ) -> Result<Vec<u8>, String> {
        let name = self.level_file_name(hero_extras, ledger);
        self.playground.read(&name).map_err(|error| {
            format!(
                "Cannot open file \"{name}\" for level {ledger} (errno {}).",
                error.raw_os_error().unwrap_or(0)
            )
        })
    }

    /// Names the save file after the player, with `.e` if the program
    /// failed.
    /// C: files.c:set_savefile_name()
    /// C: files.c:set_error_savefile()
    pub fn save_file_name(&self, hero_extras: &HeroExtras) -> String {
        let error = if self.state.error_save { ".e" } else { "" };
        format!("save/{}{error}", hero_extras.player_file_name())
    }

    /// C: files.c:delete_savefile()
    pub(crate) fn delete_save_file(&mut self, hero_extras: &HeroExtras) {
        let name = self.save_file_name(hero_extras);
        let _ = self.playground.remove(&name);
    }

    /// The name bones have until they are complete.
    /// C: files.c:set_bonestemp_name()
    pub(crate) fn bones_draft_name(&self, hero_extras: &HeroExtras) -> String {
        format!("{}.bn", self.lock_name(hero_extras))
    }
}

impl HeroExtras {
    /// What files of the player are named after.
    fn player_file_name(&self) -> String {
        regularize(&format!("{}{}", user_id(), self.player_name))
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
