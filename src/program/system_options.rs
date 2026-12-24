// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sys.c. The Git history records each
// change and its date.
//
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2008.
// NetHack may be freely redistributed.  See license for details.

//! What the system's configuration file (`sysconf`) says about all games.
//! C: sys.c

/// The settings of `sysconf`. A few others are with what they change:
/// `Options::live_log_kinds`, `Options::bones_pools` and `Options::dump_log_format`.
/// C: struct sysopt_s
#[derive(Clone, Debug)]
pub(crate) struct SystemOptions {
    /// Whom to ask for help, in words.
    pub(crate) support: Option<String>,
    /// How to recover a game that broke off.
    pub(crate) recover: Option<String>,
    /// Users who may use wizard mode, explore mode and a shell: their names
    /// with spaces between, or "*".
    pub(crate) wizards: Option<String>,
    /// The users of `WIZARDS` as words, unless it names everyone.
    /// C: fmtd_wizard_list
    pub(crate) formatted_wizards: Option<String>,
    pub(crate) explorers: Option<String>,
    /// C: shellers
    pub(crate) shell_users: Option<String>,
    /// Names of shared accounts, whose name is not the player's.
    /// C: genericusers
    pub(crate) generic_users: Option<String>,
    /// A program to run on each message.
    /// C: msghandler
    pub(crate) message_handler: Option<String>,
    /// Where to report crashes.
    /// C: crashreporturl
    pub(crate) crash_report_url: Option<String>,
    /// How many games can run at once; 0 for any number.
    /// C: maxplayers
    pub(crate) max_players: i32,
    /// How many characters a new game rerolls in a second before it asks
    /// whether to go on; 0 for no limit.
    /// C: maxrerollrate
    pub(crate) max_reroll_rate: i32,
    /// Only the user who saved a game can restore it.
    /// C: check_save_uid
    pub(crate) checks_save_owner: bool,
    /// Ask who the user is by the player's name, not the account's.
    /// C: check_plname
    pub(crate) checks_player_name: bool,
    /// The help menu has no list of command line options.
    /// C: hideusage
    pub(crate) hides_usage: bool,
    /// Succubi and incubi seduce.
    pub(crate) seduce: bool,
    /// How many entries of one player the score file keeps.
    /// C: persmax
    pub(crate) entries_per_player: i32,
    /// Players are told apart by user id, not by name.
    /// C: pers_is_uid
    pub(crate) player_is_user: bool,
    /// C: entrymax
    pub(crate) most_entries: i32,
    /// C: pointsmin
    pub(crate) least_points: i32,
    /// Statues and corpses are named after the players of this many best
    /// scores.
    /// C: tt_oname_maxrank
    pub(crate) ranks_for_names: i32,
    /// Symbols for the hero and pets that screen readers know.
    pub(crate) accessibility: bool,
}

impl Default for SystemOptions {
    /// C: sys.c:sys_early_init()
    fn default() -> Self {
        Self {
            support: None,
            recover: None,
            wizards: None,
            formatted_wizards: None,
            explorers: None,
            shell_users: None,
            generic_users: None,
            message_handler: None,
            crash_report_url: None,
            max_players: 0,
            max_reroll_rate: 0,
            checks_save_owner: true,
            checks_player_name: false,
            hides_usage: false,
            seduce: true,
            entries_per_player: 3,
            player_is_user: true,
            most_entries: 100,
            least_points: 1,
            ranks_for_names: 10,
            accessibility: false,
        }
    }
}
