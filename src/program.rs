// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from decl.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2007.
// NetHack may be freely redistributed.  See license for details.

//! The program around the game: how it starts, what it asks of the system,
//! its files and configuration, its version, and mail.

pub mod command_line;
pub mod configuration;
pub mod data_library;
pub(crate) mod mail;
pub(crate) mod playground;
pub mod startup;
pub(crate) mod system_options;
pub mod unix;
pub mod version;

/// What belongs to the running program rather than to the game's world: where
/// the program is in its run, its files and lock, the process, the mailbox
/// and what the program exits with.
pub struct Program {
    pub state: crate::game::ProgramState,
    /// The start of this game's level file names, if the number of games is
    /// limited: "alock" for the first of them.
    /// C: gl.lock, if gl.locknum
    pub(crate) numbered_lock: Option<String>,
    /// Where the game's data files (`dat/`) are: the current directory, as
    /// C opens them, unless the caller says otherwise.
    pub data_dir: std::path::PathBuf,
    /// Data files built from `data_dir` as C's `makedefs` builds them, by
    /// name, read when first needed.
    pub(crate) data_files: std::collections::HashMap<String, std::rc::Rc<Vec<u8>>>,
    /// What the game knows of the `rumors` file.
    pub(crate) rumor_file: crate::rumors::RumorFile,
    /// The files of the game and those it shares with others.
    pub playground: playground::Playground,
    /// In level files, so that a game uses only its own.
    /// C: svh.hackpid
    pub(crate) process_id: i32,
    /// The player's mailbox.
    pub(crate) mail: mail::MailState,
    /// This game's id, which its bones name as their ancestor. Empty in a
    /// new game, as in the C build the port is compared with (see the
    /// compatibility baseline).
    /// C: svn.nhuuid
    pub(crate) game_id: String,
    /// Numbers that C saves but does not use.
    /// C: svw.wreserve, svw.wtreserved
    pub(crate) reserved: (i64, i32),
    /// What the program was started as, without its directory.
    /// C: gh.hname
    pub(crate) name: String,
    /// What the program ends with.
    pub(crate) exit_status: i32,
    /// The save file was converted by C's `sfctool`.
    /// C: gc.converted_savefile_loaded
    pub(crate) converted_save_loaded: bool,
    /// New ids of the things and monsters of bones being read.
    /// C: gi.id_map
    pub(crate) bones_ids: std::collections::HashMap<u32, u32>,
    /// The game's seed when C has a strong one, which it reseeds from on
    /// each level change.
    pub strong_seed: Option<u64>,
}

impl Default for Program {
    fn default() -> Self {
        Self {
            state: crate::game::ProgramState::default(),
            numbered_lock: None,
            data_dir: std::path::PathBuf::from("."),
            data_files: std::collections::HashMap::new(),
            rumor_file: Default::default(),
            playground: Default::default(),
            process_id: std::process::id() as i32,
            mail: Default::default(),
            game_id: String::new(),
            reserved: (0, 100),
            name: "nethack".to_owned(),
            exit_status: 0,
            converted_save_loaded: false,
            bones_ids: Default::default(),
            strong_seed: None,
        }
    }
}
