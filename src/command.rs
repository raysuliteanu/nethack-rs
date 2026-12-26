// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from cmd.c, hacklib.c, end.c and stairs.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) 2024 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Reading and running commands.
//!
//! C: cmd.c

pub(crate) mod chronicle;
mod context_menus;
pub(crate) mod enlightenment;
mod help;
pub(crate) mod item_actions;
pub(crate) mod look;
mod look_lists;
pub(crate) mod naming;
pub(crate) mod wizard_commands;
mod wizard_reports;

use crate::game::{Context, Game, Hero, Options};
pub(crate) use crate::interface::key_bindings::KeyBindings;
use crate::interface::key_bindings::{SpecialKey, command_info};
use crate::interface::window::{Input, Signal};
use crate::object::creation::is_container;
use crate::program::Program;
use nethack_data::support::coord::Coord;
use nethack_data::tables::EXTCMDLIST;

/// A command no key may be bound to.
/// C: INTERNALCMD
pub(crate) const INTERNALCMD: u32 = 0x0040;

/// The commands for moving in each direction, by walking, running and
/// rushing; up and down have only one.
/// C: move_funcs[][]
pub(crate) const MOVE_CMDS: [[&str; 3]; 10] = [
    ["movewest", "runwest", "rushwest"],
    ["movenorthwest", "runnorthwest", "rushnorthwest"],
    ["movenorth", "runnorth", "rushnorth"],
    ["movenortheast", "runnortheast", "rushnortheast"],
    ["moveeast", "runeast", "rusheast"],
    ["movesoutheast", "runsoutheast", "rushsoutheast"],
    ["movesouth", "runsouth", "rushsouth"],
    ["movesouthwest", "runsouthwest", "rushsouthwest"],
    ["down", "down", "down"],
    ["up", "up", "up"],
];

/// The function of the command named `name`.
pub(crate) fn command_function(name: &str) -> u16 {
    EXTCMDLIST
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| unreachable!("no command {name}: callers name commands of the table"))
        .function
}

/// How key `c` is shown: `^X` for a control key, `M-x` for a meta key.
/// C: hacklib.c:visctrl()
pub(crate) fn visible_control(c: u8) -> String {
    let mut s = String::new();
    if c & 0o200 != 0 {
        s.push_str("M-");
    }
    let c = c & 0o177;
    if c < 0o40 {
        s.push('^');
        s.push((c | 0o100) as char);
    } else if c == 0o177 {
        s.push('^');
        s.push((c & !0o100) as char);
    } else {
        s.push(c as char);
    }
    s
}

/// One entry of a command queue.
/// C: struct _cmd_queue
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QueuedCommand {
    /// A command, by index in `EXTCMDLIST`.
    Command(usize),
    Key(u8),
    Dir(i8, i8, i8),
    /// The player answers here.
    UserInput,
    Int(i32),
}

bitflags::bitflags! {
    /// What a command did: none of the flags when it is done and took no
    /// time. It holds any `int` C can return from a command.
    /// C: ECMD_*
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub(crate) struct CommandResult: i32 {
        /// The command took time: it uses up a move.
        /// C: ECMD_TIME
        const TIME = 0x01;
        /// The player cancelled the command.
        /// C: ECMD_CANCEL
        const CANCEL = 0x02;
        /// The command failed to finish.
        /// C: ECMD_FAIL
        const FAIL = 0x04;
        const _ = !0;
    }
}

impl CommandResult {
    /// The command is done and took no time.
    /// C: ECMD_OK
    pub(crate) const OK: Self = Self::empty();
}

/// Command flags.
/// C: WIZMODECMD, GENERALCMD and the other flags of `func_tab.h`
pub(crate) const IFBURIED: u32 = 0x0001;
pub(crate) const AUTOCOMPLETE: u32 = 0x0002;
const WIZMODECMD: u32 = 0x0004;
const GENERALCMD: u32 = 0x0008;
pub(crate) const CMD_NOT_AVAILABLE: u32 = 0x0010;
pub(crate) const CMD_M_PREFIX: u32 = 0x0080;
const PREFIXCMD: u32 = 0x0200;
pub(crate) const MOVEMENTCMD: u32 = 0x0400;
const CMD_GGF_PREFIX: u32 = 0x0100;
const CMD_INSANE: u32 = 0x1000;

use crate::hero::movement::{DOMOVE_RUSH, DOMOVE_WALK};

/// The text of command `command`'s occupation, for the commands that have
/// one.
/// C: f_text
fn occupation_text(command: usize) -> Option<&'static str> {
    match command_info(command).name {
        "search" => Some("searching"),
        "wait" => Some("waiting"),
        _ => None,
    }
}

/// The occupation function of a command with occupation text.
fn occupation_fn(command: usize) -> crate::game_loop::OccupationAction {
    match command_info(command).name {
        "search" => crate::game_loop::OccupationAction::Search,
        _ => crate::game_loop::OccupationAction::Wait,
    }
}

/// C: LARGEST_INT
pub(crate) const LARGEST_INT: i64 = 32767;
/// Flags of `get_count()`.
/// C: GC_SAVEHIST, GC_CONDHIST, GC_ECHOFIRST
pub(crate) const GC_SAVEHIST: u32 = 0x01;
pub(crate) const GC_CONDHIST: u32 = 0x02;
pub(crate) const GC_ECHOFIRST: u32 = 0x04;

/// The default escape key.
/// C: NHKF_ESC
const ESC: u8 = 0x1b;

impl Game {
    /// Whether the hero may use command `extended_command` now, saying why not.
    /// C: cmd.c:can_do_extcmd()
    fn can_do_extended_command(&mut self, extended_command: usize) -> bool {
        let command = command_info(extended_command);
        if !self.core_allows_command(command.name) {
            return false;
        }
        if !self.options.wizard_mode && command.flags & WIZMODECMD != 0 {
            self.print_message(&format!("Unavailable command '{}'.", command.name));
            return false;
        }
        // C also refuses some commands to its fuzzer.
        if self.hero.buried && command.flags & IFBURIED == 0 {
            self.you_cant("do that while you are buried!");
            return false;
        }
        true
    }

    /// Reads and runs one command, after any prefixes; `key` 0 reads it,
    /// else `key` repeats the last command for a count.
    /// C: cmd.c:rhack()
    pub(crate) fn run_command(&mut self, key: u8) {
        let first_time = key == 0;
        let mut key = key;
        let mut prefix_seen: Option<usize> = None;
        let mut was_m_prefix = false;
        self.options.instance_flags.menu_requested = false;
        self.context.action.no_pickup = false;
        loop {
            // got_prefix_input:
            let mut queued_command = None;
            if let Some(entry) = self.context.pop_queued_command() {
                match entry {
                    QueuedCommand::Command(command) => queued_command = Some(command),
                    QueuedCommand::Key(k) => key = k,
                    _ => key = 0,
                }
            } else if first_time {
                key = self.parse();
                // A click gives a command, not a key.
                if key == 0 && !self.context.loop_state.canned_queue.is_empty() {
                    continue;
                }
            }
            // Nothing to do but reset.
            let escape = self.options.key_bindings.special_key(SpecialKey::Escape);
            if queued_command.is_none() && (key == 0 || key == 0xff || key == escape) {
                if key == escape {
                    self.options.instance_flags.sanity_no_check =
                        self.options.instance_flags.sanity_check;
                } else {
                    self.window.ring_bell();
                }
                self.context.reset_command_state(&mut self.options, true);
                return;
            }
            // Most movement commands.
            if queued_command.is_none() {
                self.context.action.travel = false;
                self.context.action.travel_first_step = false;
            }
            let bound = queued_command.or_else(|| {
                let binding = self.options.key_bindings.get(key);
                let binding = binding.map(|at| &self.options.key_bindings.bindings[at]);
                self.context.loop_state.command_parameter =
                    binding.and_then(|binding| binding.parameter.clone());
                binding.and_then(|binding| binding.command)
            });
            let Some(mut prefix_text) = bound else {
                self.custom_message(
                    crate::interface::message::SUPPRESS_HISTORY,
                    &format!("Unknown command '{}'.", visible_control(key)),
                );
                self.context.loop_state.canned_queue.clear();
                self.context.loop_state.repeat_queue.clear();
                self.options.instance_flags.sanity_no_check =
                    self.options.instance_flags.sanity_check;
                self.context.action.hero_moved = false;
                self.context.multi_turn = 0;
                return;
            };
            let mut flags = command_info(prefix_text).flags;
            let result;
            if !self.can_do_extended_command(prefix_text) {
                self.context.reset_command_state(&mut self.options, true);
                result = CommandResult::OK;
            } else if let Some(prefix) = prefix_seen
                && flags & PREFIXCMD == 0
                && flags
                    & (if was_m_prefix {
                        CMD_M_PREFIX
                    } else {
                        CMD_GGF_PREFIX
                    })
                    == 0
            {
                // A prefix before a command that takes none.
                let prefix_index = self
                    .options
                    .key_bindings
                    .command_by_function(command_info(prefix).function);
                let which = if prefix_index != 0 {
                    visible_control(prefix_index)
                } else if command_info(prefix).function == command_function("reqmenu") {
                    "move-no-pickup or request-menu".to_owned()
                } else {
                    command_info(prefix).name.to_owned()
                };
                if was_m_prefix {
                    self.custom_message(
                        crate::interface::message::SUPPRESS_HISTORY,
                        &format!(
                            "The {} command does not accept '{which}' prefix.",
                            command_info(prefix_text).name
                        ),
                    );
                } else {
                    let ch = command_info(prefix_text).key;
                    let c_function = command_info(prefix_text).function;
                    let up = ch == b'<' || c_function == command_function("up");
                    let down = ch == b'>' || c_function == command_function("down");
                    self.print_message(&format!(
                        "The '{which}' prefix should be followed by a movement command{}.",
                        if up || down {
                            " other than up or down"
                        } else {
                            ""
                        }
                    ));
                }
                result = CommandResult::FAIL;
            } else {
                if let Some(text) = occupation_text(prefix_text)
                    && self.context.loop_state.occupation.is_none()
                    && self.context.multi_turn != 0
                {
                    self.context.set_occupation(
                        occupation_fn(prefix_text),
                        text,
                        self.context.multi_turn,
                    );
                }
                let name = command_info(prefix_text).name;
                if !self.context.loop_state.repeating_command && name != "repeat" && name != "#" {
                    if prefix_seen.is_none() {
                        self.context.loop_state.repeat_queue.clear();
                    }
                    self.context
                        .loop_state
                        .repeat_queue
                        .push_back(QueuedCommand::Command(prefix_text));
                } else if name == "#" {
                    self.context.loop_state.repeat_queue.clear();
                }
                if flags & CMD_INSANE != 0 {
                    self.options.instance_flags.sanity_no_check =
                        self.options.instance_flags.sanity_check;
                }
                self.context.loop_state.extended_command = None;
                let r = self.run_extended_command(prefix_text);
                if let Some(extended) = self.context.loop_state.extended_command.take() {
                    // '#' says which command it ran, which goes first in
                    // what ^A repeats.
                    prefix_text = extended;
                    flags = command_info(prefix_text).flags;
                    self.context
                        .loop_state
                        .repeat_queue
                        .push_front(QueuedCommand::Command(prefix_text));
                }
                if flags & PREFIXCMD != 0 {
                    // A prefix: mark it and read another command.
                    if r.contains(CommandResult::CANCEL) {
                        // Prefixes cancel when pressed twice.
                        self.context.reset_command_state(&mut self.options, true);
                        return;
                    }
                    prefix_seen = Some(prefix_text);
                    if command_info(prefix_text).function == command_function("reqmenu") {
                        was_m_prefix = true;
                    }
                    continue;
                } else if flags & MOVEMENTCMD == 0 && self.context.move_attempt != 0 {
                    // Not a movement command after a movement prefix.
                } else if self.context.move_attempt & (DOMOVE_RUSH | DOMOVE_WALK) != 0
                    && !self.context.action.travel
                    && !self.hero.direction_allows_move()
                {
                    // A grid bug moving diagonally.
                    self.you_cant("get there from here...");
                    self.context.reset_command_state(&mut self.options, true);
                    return;
                } else if self.context.move_attempt & DOMOVE_WALK != 0 {
                    if self.context.multi_turn != 0 {
                        self.context.action.multi_turn_move = true;
                    }
                    self.move_hero();
                    self.context.action.force_fight = false;
                    self.options.instance_flags.menu_requested = false;
                    return;
                } else if self.context.move_attempt & DOMOVE_RUSH != 0 {
                    if first_time {
                        if self.context.multi_turn == 0 {
                            self.context.multi_turn = crate::dungeon::level::COLNO
                                .max(crate::dungeon::level::ROWNO)
                                as i32;
                        }
                        self.hero.running_turn = 0;
                    }
                    self.context.action.multi_turn_move = true;
                    self.move_hero();
                    self.options.instance_flags.menu_requested = false;
                    return;
                }
                result = r;
            }
            // Time used takes precedence over cancelling.
            if result.intersects(CommandResult::CANCEL | CommandResult::FAIL) {
                self.context.reset_command_state(&mut self.options, true);
            } else if result & (CommandResult::OK | CommandResult::TIME) == CommandResult::OK {
                self.context
                    .reset_command_state(&mut self.options, self.context.multi_turn < 0);
            }
            // reset_cmd_vars() clears context.move.
            if result.contains(CommandResult::TIME) {
                self.context.action.hero_moved = true;
                if command_info(prefix_text).name != "kick" {
                    // So pets need not avoid the kicked spot.
                    self.context.loop_state.kicked_location =
                        nethack_data::support::coord::Coord { x: 0, y: 0 };
                }
            }
            return;
        }
    }

    /// Sets the direction of a movement command, and how it moves.
    /// C: cmd.c:set_move_cmd()
    pub(crate) fn set_move_command(&mut self, direction: usize, run: u32) {
        self.hero.dz = i32::from(ZDIR[direction]);
        self.hero.dx = i32::from(XDIR[direction]);
        self.hero.dy = i32::from(YDIR[direction]);
        // The m prefix disables autopickup while moving.
        if self.options.instance_flags.menu_requested {
            self.context.action.no_pickup = true;
        }
        self.context.action.travel = false;
        self.context.action.travel_first_step = false;
        if self.context.move_attempt == 0 && self.hero.dz == 0 {
            self.context.action.run_mode = run;
            self.context.move_attempt |= if run == 0 { DOMOVE_WALK } else { DOMOVE_RUSH };
        }
    }

    /// The `_` command: travel to a spot picked with the cursor.
    /// C: cmd.c:dotravel()
    fn travel_command(&mut self) -> CommandResult {
        let mut destination = self.options.instance_flags.travel_destination;
        if destination.x == 0 && destination.y == 0 {
            // No cached destination: start from the hero's spot.
            destination = self.hero.position;
        }
        self.options.instance_flags.location_travel_mode = true;
        if self.options.instance_flags.menu_requested {
            let Some(picked) = self.pick_interesting_position() else {
                self.options.instance_flags.location_travel_mode = false;
                return CommandResult::OK;
            };
            destination = picked;
        } else {
            self.print_message("Where do you want to travel to?");
            if self.get_position(&mut destination, true, Some("the desired destination")) < 0 {
                // ESC.
                self.options.instance_flags.location_travel_mode = false;
                return CommandResult::CANCEL;
            }
        }
        self.options.instance_flags.travel_destination = destination;
        self.hero.travel_goal.x = destination.x;
        self.hero.travel_goal.y = destination.y;
        self.travel_target()
    }

    /// Travels to `iflags.travelcc`.
    /// C: cmd.c:dotravel_target()
    fn travel_target(&mut self) -> CommandResult {
        let destination = self.options.instance_flags.travel_destination;
        if !crate::dungeon::level::is_on_map(destination.x, destination.y) {
            // <0,0>, set when travel reaches its destination.
            self.print_message("No travel destination set.");
            return CommandResult::OK;
        } else if self.hero.is_at(destination.x, destination.y) {
            self.you("are already here.");
            self.options.instance_flags.travel_destination =
                nethack_data::support::coord::Coord { x: 0, y: 0 };
            return CommandResult::OK;
        }
        self.options.instance_flags.location_travel_mode = false;
        self.context.action.travel = true;
        self.context.action.travel_first_step = true;
        self.context.action.run_mode = 8;
        self.context.action.no_pickup = true;
        self.context.move_attempt |= DOMOVE_RUSH;
        if self.context.multi_turn == 0 {
            self.context.multi_turn =
                crate::dungeon::level::COLNO.max(crate::dungeon::level::ROWNO) as i32;
        }
        self.hero.running_turn = 0;
        self.context.action.multi_turn_move = true;
        self.move_hero();
        CommandResult::TIME
    }

    /// The `m` prefix: the next command asks with a menu, or a move
    /// picks nothing up.
    /// C: cmd.c:do_reqmenu()
    fn request_menu_prefix(&mut self) -> CommandResult {
        if self.options.instance_flags.menu_requested {
            let key = visible_control(
                self.options
                    .key_bindings
                    .command_by_function(command_function("reqmenu")),
            );
            self.message_no_repeat(&format!("Double {key} prefix, canceled."));
            self.options.instance_flags.menu_requested = false;
            return CommandResult::CANCEL;
        }
        self.options.instance_flags.menu_requested = true;
        CommandResult::OK
    }

    /// The `^A` command: repeats the last one.
    /// C: cmd.c:do_repeat()
    fn do_repeat(&mut self) -> CommandResult {
        if self.context.loop_state.repeating_command {
            return CommandResult::OK;
        }
        if self.context.loop_state.repeat_queue.is_empty() {
            self.message_no_repeat("There is no command available to repeat.");
            return CommandResult::FAIL;
        }
        let copy = self.context.loop_state.repeat_queue.clone();
        self.context.loop_state.repeating_command = true;
        self.run_command(0);
        self.context.loop_state.repeating_command = false;
        self.context.loop_state.repeat_queue = copy;
        self.options.instance_flags.menu_requested = false;
        if self.context.action.hero_moved {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// The `#` command: runs a command by name.
    /// C: cmd.c:doextcmd()
    fn extended_command(&mut self) -> CommandResult {
        // Keep asking after the list of commands (#?).
        loop {
            let name = self.ask_extended_command();
            let found = (name.as_ref())
                .and_then(|name| EXTCMDLIST.iter().position(|command| command.name == name));
            let Some(index) = found else {
                if let Some(name) = name.filter(|_| self.window.asks_itself()) {
                    let key = visible_control(
                        self.options
                            .key_bindings
                            .command_by_function(command_function("#")),
                    );
                    let name = &name[..name.floor_char_boundary(60)];
                    self.print_message(&format!("{key}{name}: unknown extended command."));
                }
                return CommandResult::OK;
            };
            if !self.can_do_extended_command(index) {
                return CommandResult::OK;
            }
            let flags = command_info(index).flags;
            if self.options.instance_flags.menu_requested && flags & CMD_M_PREFIX == 0 {
                let key = visible_control(
                    self.options
                        .key_bindings
                        .command_by_function(command_function("reqmenu")),
                );
                self.print_message(&format!(
                    "'{key}' prefix has no effect for the {} command.",
                    command_info(index).name
                ));
                self.options.instance_flags.menu_requested = false;
            }
            self.context.loop_state.extended_command = Some(index);
            let result = self.run_extended_command(index);
            if command_info(index).name != "?" {
                return result;
            }
        }
    }

    /// The rush prefix.
    /// C: cmd.c:do_rush()
    fn do_rush(&mut self) -> CommandResult {
        if self.context.move_attempt & DOMOVE_RUSH != 0 {
            self.message_no_repeat("Double rush prefix, canceled.");
            self.context.action.run_mode = 0;
            self.context.move_attempt = 0;
            return CommandResult::CANCEL;
        }
        self.context.action.run_mode = 2;
        self.context.move_attempt |= DOMOVE_RUSH;
        CommandResult::OK
    }

    /// The run prefix.
    /// C: cmd.c:do_run()
    fn do_run(&mut self) -> CommandResult {
        if self.context.move_attempt & DOMOVE_RUSH != 0 {
            self.message_no_repeat("Double run prefix, canceled.");
            self.context.action.run_mode = 0;
            self.context.move_attempt = 0;
            return CommandResult::CANCEL;
        }
        self.context.action.run_mode = 3;
        self.context.move_attempt |= DOMOVE_RUSH;
        CommandResult::OK
    }

    /// The fight prefix.
    /// C: cmd.c:do_fight()
    fn do_fight(&mut self) -> CommandResult {
        if self.context.action.force_fight {
            self.message_no_repeat("Double fight prefix, canceled.");
            self.context.action.force_fight = false;
            self.context.move_attempt = 0;
            return CommandResult::CANCEL;
        }
        self.context.action.force_fight = true;
        self.context.move_attempt |= DOMOVE_WALK;
        CommandResult::OK
    }

    /// Asks for a direction, as `prompt` says: false if there is none.
    /// Sets the hero's `dx`, `dy` and `dz`.
    /// C: cmd.c:getdir()
    /// C: cmd.c:redraw_cmd()
    pub(crate) fn get_direction(&mut self, prompt: Option<&str>) -> bool {
        let mut queued = match self.context.pop_queued_command() {
            Some(QueuedCommand::Dir(dx, dy, dz)) => Some(if dz != 0 {
                self.options.key_bindings.direction_keys[if dz > 0 { DIR_DOWN } else { DIR_UP }]
            } else {
                // A spot further away goes by its signs.
                let (dx, dy) = (i32::from(dx.signum()), i32::from(dy.signum()));
                direction_from_delta(dx, dy).map_or(0, |direction| {
                    self.options.key_bindings.direction_keys[direction]
                })
            }),
            Some(QueuedCommand::Key(key)) => Some(key),
            Some(_) => {
                self.context.loop_state.canned_queue.clear();
                self.impossible("getdir: command queue had no dir?");
                Some(0)
            }
            None => None,
        };
        loop {
            let symbol = match queued.take() {
                Some(key) => key,
                None => {
                    let query = prompt
                        .filter(|p| !p.starts_with('^'))
                        .unwrap_or("In what direction?");
                    let symbol = self.ask_yes_no(query, "", 0, false);
                    let win = self.interface.windows.message;
                    self.clear_window(win);
                    const REDRAW: u8 = 0x12;
                    if symbol == REDRAW {
                        self.redraw_screen_with_flags(crate::display::redraw::DOCRT_REFRESH);
                        continue;
                    }
                    if !self.context.loop_state.repeating_command {
                        self.context
                            .loop_state
                            .repeat_queue
                            .push_back(QueuedCommand::Key(symbol));
                    }
                    symbol
                }
            };
            let is = |key| symbol == self.options.key_bindings.special_key(key);
            let is_help = is(SpecialKey::DirectionHelp);
            match symbol {
                _ if is(SpecialKey::DirectionSelf) || is(SpecialKey::DirectionSelfToo) => {
                    self.hero.dx = 0;
                    self.hero.dy = 0;
                    self.hero.dz = 0;
                }
                _ if is(SpecialKey::DirectionMouse) => return self.direction_by_position(),
                _ => {
                    let moves = self.hero.movement_command(&self.options, symbol, MV_ANY);
                    if moves && !self.hero.direction_allows_move() {
                        self.you_cant("orient yourself that direction.");
                        return false;
                    }
                    if !moves && self.hero.dz == 0 {
                        if matches!(symbol, 0 | b' ' | b'\r' | b'\n' | 0x1b) {
                            return false;
                        }
                        let help = is_help;
                        if help || self.options.instance_flags.cmdassist {
                            let typed = prompt.filter(|p| p.starts_with('^')).map(|_| symbol);
                            let error = (!help).then_some("Invalid direction key!");
                            self.direction_help(typed, error);
                            if help {
                                continue;
                            }
                        } else {
                            self.print_message("What a strange direction!");
                        }
                        return false;
                    }
                }
            }
            if self.hero.dz == 0 {
                self.hero.confused_direction(&mut self.rng, false);
            }
            return true;
        }
    }

    /// The player points at a place instead of giving a direction, as if
    /// clicking there.
    /// C: cmd.c:getdir()
    fn direction_by_position(&mut self) -> bool {
        const CLICK_1: i32 = 1;
        const CLICK_2: i32 = 2;
        let hero = self.hero.position;
        let mut at = hero;
        let goal = "desired location, then type ',' for left click, '.' for right";
        let way = self.get_position(&mut at, true, Some(goal));
        (self.hero.dx, self.hero.dy, self.hero.dz) = (0, 0, 0);
        let clicks = &mut self.options.instance_flags.get_direction_click;
        if way < 0 {
            *clicks = 0;
            return false;
        }
        // The caller expects a click to be relative to the hero's spot, and
        // next to it unless it said otherwise.
        let (mut dx, mut dy) = (i32::from(at.x - hero.x), i32::from(at.y - hero.y));
        if *clicks == 0 {
            (dx, dy) = (dx.signum(), dy.signum());
        } else {
            *clicks = if matches!(way, 1 | 2) {
                CLICK_1
            } else {
                CLICK_2
            };
        }
        (self.hero.dx, self.hero.dy) = (dx, dy);
        true
    }

    /// Shows the direction keys, with `msg` if the player did not ask. If
    /// `symbol` is a letter, the player may have meant the control key.
    /// C: cmd.c:help_dir()
    fn direction_help(&mut self, symbol: Option<u8>, msg: Option<&str>) {
        const WIZARD_ONLY: &[u8] = b"EFGIVW";
        let win = self
            .window
            .create_window(crate::interface::window::WindowKind::Text);
        let put = |g: &mut Game, text: &str| {
            g.window
                .put_string(win, crate::interface::window::TextAttribute::NONE, text);
        };
        if let Some(msg) = msg {
            put(self, &format!("cmdassist: {msg}"));
            put(self, "");
        }
        if let Some(symbol) = symbol.map(|s| s.to_ascii_uppercase())
            && (b'@'..=b'[').contains(&symbol)
            && let Some(explanation) = self.hero.key_help(&self.options, symbol - b'@')
        {
            let for_wizards = WIZARD_ONLY.contains(&symbol);
            if !for_wizards || self.options.wizard_mode {
                let symbol = char::from(symbol);
                let source = if for_wizards {
                    ""
                } else {
                    " as specified in the Guidebook"
                };
                put(self, &format!("Are you trying to use ^{symbol}{source}?"));
                put(self, "");
                put(self, &explanation);
                put(self, "");
                put(
                    self,
                    "To use that command, hold down the <Ctrl> key as a shift",
                );
                put(self, &format!("and press the <{symbol}> key."));
                put(self, "");
            }
        }
        // A grid bug can't go diagonally.
        let straight = self.hero.current_species == nethack_data::tables::ids::PM_GRID_BUG;
        let form = if straight {
            " in your current form"
        } else {
            ""
        };
        put(self, &format!("Valid direction keys{form} are:"));
        self.put_direction_keys(win, '.', straight);
        put(self, "");
        put(self, "          <  up");
        put(self, "          >  down");
        let hero_key = if self.options.key_bindings.num_pad {
            SpecialKey::DirectionSelfToo
        } else {
            SpecialKey::DirectionSelf
        };
        let hero_key = visible_control(self.options.key_bindings.special_key(hero_key));
        put(self, &format!("       {hero_key:>4}  direct at yourself"));
        if msg.is_some() {
            put(self, "");
            put(
                self,
                "(Suppress this message with !cmdassist in config file.)",
            );
        }
        self.window.display_window(win, false);
        self.destroy_window(win);
    }

    /// The `^P` command: shows an earlier message again.
    /// C: cmd.c:doprev_message()
    fn previous_message_command(&mut self) -> CommandResult {
        self.window.show_previous_message();
        self.redraw_for_port();
        CommandResult::OK
    }

    /// Runs command `command`'s function.
    /// C: ef_funct
    /// C: cmd.c:do_move_east()
    /// C: cmd.c:do_move_north()
    /// C: cmd.c:do_move_northeast()
    /// C: cmd.c:do_move_northwest()
    /// C: cmd.c:do_move_south()
    /// C: cmd.c:do_move_southeast()
    /// C: cmd.c:do_move_southwest()
    /// C: cmd.c:do_move_west()
    /// C: cmd.c:do_run_east()
    /// C: cmd.c:do_run_north()
    /// C: cmd.c:do_run_northeast()
    /// C: cmd.c:do_run_northwest()
    /// C: cmd.c:do_run_south()
    /// C: cmd.c:do_run_southeast()
    /// C: cmd.c:do_run_southwest()
    /// C: cmd.c:do_run_west()
    /// C: cmd.c:do_rush_east()
    /// C: cmd.c:do_rush_north()
    /// C: cmd.c:do_rush_northeast()
    /// C: cmd.c:do_rush_northwest()
    /// C: cmd.c:do_rush_south()
    /// C: cmd.c:do_rush_southeast()
    /// C: cmd.c:do_rush_southwest()
    /// C: cmd.c:do_rush_west()
    fn run_extended_command(&mut self, command: usize) -> CommandResult {
        let name = command_info(command).name;
        // The movement commands: C do_move_west() and the rest.
        for (direction, funcs) in MOVE_CMDS.iter().enumerate().take(N_DIRS) {
            if let Some(mode) = funcs.iter().position(|&f| f == name) {
                // Walking is run mode 0, running 1 and rushing 3.
                self.set_move_command(direction, [0, 1, 3][mode]);
                return CommandResult::TIME;
            }
        }
        match name {
            "travel" => self.travel_command(),
            "apply" => self.apply_command(),
            "#" => self.extended_command(),
            "repeat" => self.do_repeat(),
            "down" => self.down_command(),
            "up" => self.up_command(),
            "search" => self.search_command(),
            "wait" => self.wait_command(),
            "rush" => self.do_rush(),
            "run" => self.do_run(),
            "fight" => self.do_fight(),
            "reqmenu" => self.request_menu_prefix(),
            "look" => self.look_here_command(),
            "glance" => self.quick_what_is_command(),
            "whatis" => self.what_is_command(),
            "showtrap" => self.identify_trap_command(),
            "terrain" => self.terrain_command(),
            "inventory" => self.inventory_command(),
            "loot" => self.loot_command(),
            "open" => self.open_command(),
            "throw" => self.throw_command(),
            "fire" => self.fire_command(),
            "kick" => self.kick_command(),
            "close" => self.close_command(),
            "force" => self.force_command(),
            "chat" => self.chat_command(),
            "untrap" => self.untrap_command(),
            "teleport" => self.teleport_command(),
            "tip" => self.tip_command(),
            "call" | "name" => self.call_command(),
            "adjust" => self.organize_command(),
            "altadjust" => self.adjust_split(),
            "inventtype" => self.type_inventory_command(),
            "seeamulet" => self.print_amulet_command(),
            "seearmor" => self.print_armor_command(),
            "showgold" => self.print_gold_command(),
            "seerings" => self.print_rings_command(),
            "seetools" => self.print_tools_command(),
            "seeweapon" => self.print_weapon_command(),
            "seeall" => self.print_in_use_command(),
            "engrave" => self.engrave_command(),
            "autopickup" => self.toggle_autopickup_command(),
            "wield" => self.wield_command(),
            "swap" => self.swap_weapon_command(),
            "quiver" => self.quiver_command(),
            "twoweapon" => self.two_weapon_command(),
            "wear" => self.wear_command(),
            "takeoff" => self.take_off_command(),
            "puton" => self.put_on_command(),
            "remove" => self.remove_command(),
            "takeoffall" => self.multi_take_off_command(),
            "alttakeoff" => self.item_action_take_off(),
            "altunwield" => self.take_off_swap_weapon(),
            "eat" => self.eat_command(),
            "zap" => self.zap_command(),
            "enhance" => self.enhance_weapon_skill(),
            "jump" => self.jump(0),
            "ride" => self.ride_command(),
            "sit" => self.sit_command(),
            "pray" => self.pray_command(),
            "offer" => self.offer_command(),
            "turn" => self.turn_undead_command(),
            "rub" => self.rub_command(),
            "wipe" => self.wipe_command(),
            "read" => self.read_command(),
            "cast" => self.cast_command(),
            "showspells" => self.view_spells_command(),
            "quaff" => self.drink_command(),
            "dip" => self.dip_command(),
            "altdip" => self.dip_into(),
            "pickup" => self.pickup_command(),
            "drop" => self.drop_command(),
            "pay" => self.pay_command(),
            "attributes" => self.attributes_command(),
            "chronicle" => self.chronicle_command(),
            "conduct" => self.conduct_command(),
            "vanquished" => self.vanquished_command(),
            "genocided" => self.genocided_command(),
            "overview" => self.overview_command(),
            "annotate" => self.annotate_command(),
            "droptype" => self.multi_drop_command(),
            "monster" => self.monster_ability_command(),
            "invoke" => self.invoke_command(),
            "known" => self.discoveries_command(),
            "knownclass" => self.class_discoveries_command(),
            "debugfuzzer" => self.fuzzer_command(),
            "levelchange" => self.change_experience_level_command(),
            "lightsources" => self.show_lights_command(),
            "migratemons" => self.list_migrating_command(),
            "panic" => self.panic_command(),
            "polyself" => self.polymorph_command(),
            "stats" => self.show_memory_command(),
            "timeout" => self.show_timers_command(),
            "vision" => self.show_vision_command(),
            "wizborn" => self.show_births_command(),
            "wizbury" => self.bury_command(),
            "wizcast" => self.cast_any_command(),
            "wizcustom" => self.show_custom_glyphs_command(),
            "wizdetect" => self.detect_hidden_command(),
            "wizdispmacros" => self.check_glyphs_command(),
            "wizfliplevel" => self.flip_level_command(),
            "wizgenesis" => self.genesis_command(),
            "wizidentify" => self.identify_command(),
            "wizintrinsic" => self.intrinsic_command(),
            "wizkill" => self.kill_command(),
            "wizlevelport" => self.level_teleport_command(),
            "wizloaddes" => self.load_level_script_command(),
            "wizloadlua" => self.load_script_command(),
            "wizobjprobs" => self.show_object_odds_command(),
            "wizmakemap" => self.remake_level_command(),
            "wizmap" => self.map_command(),
            "wizmondiff" => self.show_monster_difficulties_command(),
            "wizrumorcheck" => self.check_rumors_command(),
            "wizseenv" => self.show_seen_angles_command(),
            "wizsmell" => self.smell_command(),
            "wiztelekinesis" => self.telekinesis_command(),
            "wizthrowranges" => self.show_throw_ranges_command(),
            "wizwhere" => self.show_dungeon_command(),
            "wizwish" => self.wish_command(),
            "wmode" => self.show_wall_modes_command(),
            "?" => self.extended_command_list(),
            "help" => self.help_command(),
            "history" => self.history_command(),
            "whatdoes" => self.what_does_command(),
            "herecmdmenu" => self.here_menu_command(),
            "therecmdmenu" => self.there_menu_command(),
            "lookaround" => self.look_around_command(),
            "clicklook" => self.look_at_click_command(),
            "retravel" => self.travel_target(),
            "exploremode" => self.explore_mode_command(),
            "save" => self.save_command(),
            "quit" => self.quit_command(),
            "redraw" => self.redraw_command(),
            "prevmsg" => self.previous_message_command(),
            "options" => self.options_command(),
            "optionsfull" => self.all_options_command(),
            "toggle" => self.toggle_option_command(),
            "mouseaction" => self.mouse_command(),
            "perminv" => self.permanent_inventory_command(),
            "version" => self.build_options_command(),
            "versionshort" => self.version_command(),
            "wizshownhuuid" => self.show_game_id_command(),
            "bugreport" => self.report_bug_command(),
            "shell" => self.shell_command(),
            "suspend" => self.suspend_command(),
            name => unreachable!("every command of the table is matched above, not {name}"),
        }
    }

    /// Reads a command key, after any count.
    /// C: cmd.c:parse()
    fn parse(&mut self) -> u8 {
        self.options.instance_flags.in_parse = true;
        self.context.command_count = 0;
        // Assume the next command takes game time.
        self.context.action.hero_moved = true;
        self.flush_screen(true);
        // ESC can start a meta key here, with option `altmeta`.
        self.program.state.input_state = InputState::Command;
        let mut key = 0;
        // With number_pad, only a key of its own starts a count.
        let counts = !self.options.key_bindings.num_pad || {
            key = self.read_command_char();
            key == self.options.key_bindings.special_key(SpecialKey::Count)
        };
        if counts {
            self.program.state.input_state = InputState::Command;
            (key, self.context.command_count) = self.get_count(None, 0, LARGEST_INT, 0);
        }
        self.context.last_command_count = self.context.command_count;
        let repeatish = self
            .options
            .key_bindings
            .command_of(key)
            .is_some_and(|c| matches!(command_info(c).name, "repeat" | "prevmsg" | "#"));
        if key == self.options.key_bindings.special_key(SpecialKey::Escape) {
            // ESC cancels the count.
            let win = self.interface.windows.message;
            self.clear_window(win);
            self.context.command_count = 0;
            self.context.last_command_count = 0;
        } else if self.context.loop_state.repeating_command || (key != 0 && repeatish) {
            self.context.command_count = self.context.last_command_count;
        }
        self.context.multi_turn = self.context.command_count;
        if self.context.multi_turn != 0 {
            self.context.multi_turn -= 1;
        }
        self.context.command_key = key;
        let win = self.interface.windows.message;
        self.clear_window(win);
        self.options.instance_flags.in_parse = false;
        self.context.command_key
    }

    /// Reads a count and the key after it, which must be in `allowed_keys`
    /// if given; `first_key` is a first digit already read. The count is at
    /// most `max_count` if that is positive.
    /// C: cmd.c:get_count()
    /// C macro: integer.h:AppendLongDigit()
    pub(crate) fn get_count(
        &mut self,
        allowed_keys: Option<&[u8]>,
        first_key: u8,
        max_count: i64,
        count_flags: u32,
    ) -> (u8, i32) {
        // The erase character the port would know.
        const STANDBY_ERASE_CHAR: u8 = 0x7f;
        let echo_always = count_flags & GC_ECHOFIRST != 0;
        let mut first_key = first_key;
        let first = if first_key != 0 {
            i32::from(first_key) - i32::from(b'0')
        } else {
            0
        };
        let mut number: i64 = 0;
        let mut count = 0;
        let mut backspaced = false;
        let mut show_zero = true;
        let key = loop {
            let key = if first_key != 0 {
                std::mem::take(&mut first_key)
            } else {
                self.read_command_char()
            };
            if key.is_ascii_digit() {
                number = number
                    .checked_mul(10)
                    .and_then(|c| c.checked_add(i64::from(key - b'0')))
                    .unwrap_or(-1);
                if number < 0 {
                    number = 0;
                } else if max_count > 0 && number > max_count {
                    number = max_count;
                }
                // Backed up to nothing, then typed 0: show that 0.
                show_zero = key == b'0';
            } else if key == b'\x08' || key == STANDBY_ERASE_CHAR {
                if number == 0 && !echo_always {
                    break key;
                }
                show_zero = false;
                number /= 10;
                backspaced = true;
            } else if key == self.options.key_bindings.special_key(SpecialKey::Escape) {
                break key;
            } else if allowed_keys.is_none_or(|a| a.contains(&key)) {
                count = number as i32;
                break key;
            }
            if number > 9 || backspaced || echo_always {
                let win = self.interface.windows.message;
                self.clear_window(win);
                let question = if backspaced && number == 0 && !show_zero {
                    "Count: ".to_owned()
                } else {
                    backspaced = false;
                    format!("Count: {number}")
                };
                self.custom_message(crate::interface::message::SUPPRESS_HISTORY, &question);
                self.window.mark_synch();
            }
        };
        if count_flags & GC_SAVEHIST != 0 || (count_flags & GC_CONDHIST != 0 && count != first) {
            let question = format!(
                "Count: {count} {}",
                crate::interface::window_helpers::key_text(key)
            );
            self.window.put_message_history(Some(&question), false);
        }
        (key, count)
    }

    /// Reads a key, or 0 for a click, which puts the command that the mouse
    /// button runs in the queue.
    /// C: cmd.c:readchar()
    pub(crate) fn read_command_char(&mut self) -> u8 {
        match self.read_input() {
            Input::Key(key) => key,
            Input::Click { x, y, button } => {
                self.context
                    .click_to_command(&mut self.options, Coord { x, y }, button);
                0
            }
        }
    }

    /// Reads a key or a click while the player picks a position. Like C, the
    /// click also runs its command, but later.
    /// C: cmd.c:readchar_poskey()
    pub(crate) fn read_position_input(&mut self) -> Input {
        self.program.state.input_state = InputState::Position;
        let input = self.read_input();
        if let Input::Click { x, y, button } = input {
            self.context
                .click_to_command(&mut self.options, Coord { x, y }, button);
        }
        input
    }

    /// The next key or click, after dealing with what else comes from the
    /// terminal.
    /// C: end.c:done1()
    fn poll_key(&mut self) -> Input {
        loop {
            let input = self.window.poll_key();
            match self.window.take_signal() {
                Some(signal) if self.program.state.ending => {
                    self.program.stop_report(signal);
                    return input;
                }
                Some(Signal::Interrupt) if self.flags.ignintr => {
                    let messages = self.interface.windows.message;
                    self.clear_window(messages);
                    self.cursor_on_hero();
                    self.window.wait_synch();
                    if self.context.multi_turn > 0 {
                        self.set_multi_turn(0);
                    }
                }
                Some(Signal::Interrupt) => {
                    self.quit_command();
                }
                Some(Signal::HangUp) => self.end_of_input(),
                None => return input,
            }
        }
    }

    /// The terminal is gone: saves the game and ends the program.
    /// C: cmd.c:end_of_input()
    fn end_of_input(&mut self) -> ! {
        self.program.state.hung_up = true;
        if self.hero.level.dungeon == self.topology.special_dungeons.tutorial {
            self.program.state.something_worth_saving = false;
        }
        if self.program.state.something_worth_saving {
            self.save_game();
        }
        self.window.exit_windows(None);
        self.delete_level_files();
        self.end_program();
    }

    /// Asks for an extended command with menus, one letter of its name at a
    /// time (the `extmenu` option): its name, or nothing.
    /// C: cmd.c:extcmd_via_menu()
    pub(crate) fn extended_command_menu(&mut self) -> Option<String> {
        use crate::interface::window::WindowKind;
        let mut typed = String::new();
        loop {
            let choices: Vec<&'static nethack_data::tables::Command> = EXTCMDLIST
                .iter()
                .enumerate()
                .filter(|&(at, command)| {
                    command.flags & (CMD_NOT_AVAILABLE | INTERNALCMD) == 0
                        && self.options.key_bindings.completes(at)
                        && (self.options.wizard_mode || command.flags & WIZMODECMD == 0)
                        && command.name.starts_with(&typed)
                })
                .map(|(_, command)| command)
                .collect();
            if choices.len() <= 1 {
                return choices.first().map(|command| command.name.to_owned());
            }
            let description =
                |command: &nethack_data::tables::Command| command.description.unwrap_or("");
            let widest = choices
                .iter()
                .map(|c| description(c).len())
                .max()
                .unwrap_or(0);
            let window = self.window.create_window(WindowKind::Menu);
            self.window.start_menu(
                window,
                crate::interface::window_helpers::MENU_BEHAVE_STANDARD,
            );
            // Two lines of heading and one of prompt.
            let one_per_line = choices.len() < crate::dungeon::level::ROWNO - 3;
            let mut letters = Vec::new();
            let mut line = String::new();
            let mut previous = 0;
            let mut on_line = 0;
            let mut too_long = false;
            let mut flush = |game: &mut Self, line: &str, letter: u8| {
                let text = format!("{line:<width$}", width = widest + 15);
                game.add_menu(
                    window,
                    crate::display::NO_GLYPH,
                    letter,
                    0,
                    crate::interface::window::TextAttribute::NONE.0,
                    crate::interface::window_helpers::NO_COLOR,
                    &text,
                    crate::interface::window_helpers::MENU_ITEMFLAGS_NONE,
                    true,
                );
                letters.push(letter);
            };
            for (at, command) in choices.iter().enumerate() {
                let letter = command.name.as_bytes()[typed.len()];
                let new_letter = letter != previous || one_per_line;
                if new_letter {
                    too_long = false;
                }
                // One space, "x - " and one space take 6 of the 80 columns
                // (C's buffer of 128 is wider).
                let full = on_line >= 2 && line.len() + 4 + command.name.len() >= 80 - 6;
                if (new_letter || full) && on_line != 0 {
                    flush(self, &line, previous);
                    on_line = 0;
                    if !new_letter {
                        too_long = true;
                    }
                }
                previous = letter;
                let or = if too_long { "or " } else { "" };
                if on_line == 0 || one_per_line {
                    line = format!("{or}{} [{}]", command.name, description(command));
                } else if on_line == 1 {
                    line = format!("{or}{} or {}", choices[at - 1].name, command.name);
                } else {
                    line.push_str(" or ");
                    line.push_str(command.name);
                }
                on_line += 1;
            }
            if on_line != 0 {
                flush(self, &line, previous);
            }
            let prompt = format!("Extended Command: {typed}");
            self.window.end_menu(window, Some(&prompt));
            let picks = self.select_menu(window, crate::interface::window_helpers::PICK_ONE);
            self.destroy_window(window);
            match picks.as_deref() {
                Some([pick]) => typed.push(letters[pick.line] as char),
                _ if !typed.is_empty() => typed.clear(),
                _ => return None,
            }
        }
    }

    /// Reads a key or a click from the window port.
    /// C: cmd.c:readchar_core()
    fn read_input(&mut self) -> Input {
        if let Some(mut hook) = self.interface.input_hook.take() {
            hook(self);
            self.interface.input_hook = Some(hook);
        }
        let mut input = if self.context.loop_state.repeating_command {
            Input::Key(self.read_raw_key())
        } else {
            self.poll_key()
        };
        let state = std::mem::take(&mut self.program.state.input_state);
        if input == Input::Key(ESC)
            && self.options.instance_flags.altmeta
            && state != InputState::Other
        {
            // "ESC c" means M-c.
            input = match self.read_raw_key() {
                0 | ESC => Input::Key(ESC),
                key => Input::Key(key | 0x80),
            };
        }
        if let Input::Click { .. } = input {
            self.context.loop_state.click_position =
                nethack_data::support::coord::Coord { x: -1, y: -1 };
        }
        input
    }

    /// Reads a key without regard to what it might start.
    /// C: cmd.c:pgetchar()
    pub(crate) fn read_raw_key(&mut self) -> u8 {
        self.window.read_char().unwrap_or(ESC)
    }

    /// The `#mouseaction` command: does what seems right where the player
    /// clicked.
    /// C: cmd.c:domouseaction()
    /// C: stairs.c:On_stairs_up()
    /// C: stairs.c:On_stairs_dn()
    fn mouse_command(&mut self) -> CommandResult {
        use crate::dungeon::level::Terrain;
        let click = self.context.loop_state.click_position;
        let hero = self.hero.position;
        let (mut x, mut y) = (i32::from(click.x - hero.x), i32::from(click.y - hero.y));
        if !self.flags.travel_command {
            // Sloppy clicks are fine.
            (x, y) = if x > 2 * y.abs() {
                (1, 0)
            } else if y > 2 * x.abs() {
                (0, 1)
            } else if x < -2 * y.abs() {
                (-1, 0)
            } else if y < -2 * x.abs() {
                (0, -1)
            } else {
                (x.signum(), y.signum())
            };
            let name = match direction_from_delta(x, y) {
                Some(direction) => MOVE_CMDS[direction][MV_WALK],
                None => "wait",
            };
            self.context.queue_command(name);
            return CommandResult::OK;
        }
        if x.abs() > 1 || y.abs() > 1 {
            self.options.instance_flags.travel_destination = click;
            self.hero.travel_goal = Coord {
                x: click.x,
                y: click.y,
            };
            self.context.queue_command("retravel");
            return CommandResult::OK;
        }
        let Some(direction) = direction_from_delta(x, y) else {
            let terrain = self.level.terrain_at(hero.x, hero.y);
            let stairs = self.level.stairway_at(hero.x, hero.y);
            let stairs = stairs.map(|at| self.level.stairs[at].up);
            let name = if matches!(terrain, Terrain::Fountain | Terrain::Sink) {
                "quaff"
            } else if terrain == Terrain::Throne {
                "sit"
            } else if stairs == Some(true) {
                "up"
            } else if stairs == Some(false) {
                "down"
            } else if let Some(object) = self.level.visible_object_at(hero.x, hero.y) {
                if is_container(self.objects.get(object).kind) {
                    "loot"
                } else {
                    "pickup"
                }
            } else {
                "wait"
            };
            self.context.queue_command(name);
            return CommandResult::OK;
        };
        let mut name = MOVE_CMDS[direction][MV_WALK];
        if self.level.monster_at[crate::dungeon::level::cell_index(click.x, click.y)].is_none()
            && !self.test_move(
                hero.x,
                hero.y,
                x as i16,
                y as i16,
                crate::hero::movement::TEST_MOVE,
            )
        {
            let terrain = self.level.terrain_at(click.x, click.y);
            let door = if terrain == Terrain::Door || terrain == Terrain::SecretDoor {
                self.level.door_flags_at(click.x, click.y)
            } else {
                0
            };
            if terrain == Terrain::Door && door & crate::dungeon::level::D_LOCKED != 0 {
                name = "kick";
            } else if terrain == Terrain::Door && door & crate::dungeon::level::D_CLOSED != 0 {
                name = "open";
            } else if terrain <= Terrain::SecretCorridor {
                name = "search";
            }
        }
        self.context.queue_command(name);
        CommandResult::OK
    }

    /// The `#toggle` command, which a key has to be bound to with the name of
    /// an option.
    /// C: cmd.c:dotoggleoption()
    fn toggle_option_command(&mut self) -> CommandResult {
        match self.context.loop_state.command_parameter.clone() {
            Some(name) => self.toggle_option(&name),
            None => {
                self.print_message("Use #optionsfull to set any option instead.");
                CommandResult::OK
            }
        }
    }
}

impl Context {
    /// Clears the state of the command being run.
    /// C: cmd.c:reset_cmd_vars()
    fn reset_command_state(&mut self, options: &mut Options, reset_queue: bool) {
        self.action.run_mode = 0;
        self.action.no_pickup = false;
        self.action.force_fight = false;
        self.action.hero_moved = false;
        self.action.multi_turn_move = false;
        self.move_attempt = 0;
        self.multi_turn = 0;
        options.instance_flags.menu_requested = false;
        self.action.travel = false;
        self.action.travel_first_step = false;
        self.loop_state.travel_map = None;
        if reset_queue {
            self.loop_state.canned_queue.clear();
            self.loop_state.repeat_queue.clear();
        }
    }

    /// Puts the command that mouse button `button` runs in the queue.
    /// C: cmd.c:click_to_cmd()
    fn click_to_command(&mut self, options: &mut Options, at: Coord, button: usize) {
        self.loop_state.click_position = at;
        if let Some(command) = options.key_bindings.mouse_buttons[button - 1] {
            self.queue_command(command_info(command).name);
            options.instance_flags.get_direction_click = button as i32;
        }
    }
}

impl Options {
    /// The extended commands that this player has, and whether each completes.
    /// C: cmd.c:extcmds_match()
    pub(crate) fn known_extended_commands(&self) -> Vec<(&'static str, bool)> {
        let commands = EXTCMDLIST.iter().enumerate().filter(|(_, command)| {
            command.flags & (CMD_NOT_AVAILABLE | INTERNALCMD) == 0
                && (self.wizard_mode || command.flags & WIZMODECMD == 0)
        });
        commands
            .map(|(at, command)| (command.name, self.key_bindings.completes(at)))
            .collect()
    }
}

impl Context {
    /// Starts occupation `c_function`, repeated `turns` times if nonzero.
    /// C: cmd.c:set_occupation()
    pub(crate) fn set_occupation(
        &mut self,
        c_function: crate::game_loop::OccupationAction,
        text: &str,
        turns: i32,
    ) {
        self.loop_state.occupation = Some(crate::game_loop::Occupation {
            action: c_function,
            timed: turns != 0,
        });
        self.loop_state.occupation_text = Some(text.to_owned());
        self.loop_state.occupation_time = 0;
    }

    /// The next entry of the queue commands come from: what is being
    /// repeated, or canned commands.
    /// C: cmd.c:cmdq_pop()
    pub(crate) fn pop_queued_command(&mut self) -> Option<QueuedCommand> {
        if self.loop_state.repeating_command {
            self.loop_state.repeat_queue.pop_front()
        } else {
            self.loop_state.canned_queue.pop_front()
        }
    }

    /// Puts the command named `name` in the queue.
    fn queue_command(&mut self, name: &str) {
        let index = EXTCMDLIST.iter().position(|command| command.name == name);
        let command = QueuedCommand::Command(index.expect("callers name commands of the table"));
        self.loop_state.canned_queue.push_back(command);
    }
}

impl Program {
    /// Stops the report of a game that has ended, because of `signal`.
    /// C: end.c:done_intr()
    /// C: end.c:done_hangup()
    fn stop_report(&mut self, signal: Signal) {
        if signal == Signal::HangUp {
            self.state.hung_up = true;
        }
        self.state.output_stopped = true;
    }
}

/// What the next key is read for, which says if ESC can start a meta key.
/// C: enum InputState
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum InputState {
    #[default]
    Other,
    Command,
    Position,
    #[expect(dead_code, reason = "a value of C's enum that nothing sets yet")]
    Direction,
}

/// Each direction's step.
/// C: xdir[], ydir[], zdir[]
pub(crate) const XDIR: [i8; 10] = [-1, -1, 0, 1, 1, 1, 0, -1, 0, 0];
pub(crate) const YDIR: [i8; 10] = [0, -1, -1, -1, 0, 1, 1, 1, 0, 0];
const ZDIR: [i8; 10] = [0, 0, 0, 0, 0, 0, 0, 0, 1, -1];
/// C: DIR_DOWN, DIR_UP
pub(crate) const DIR_DOWN: usize = 8;
pub(crate) const DIR_UP: usize = 9;
/// The eight compass directions.
/// C: N_DIRS
pub(crate) const N_DIRS: usize = 8;

/// Modes of `movement_command()`.
/// C: MV_WALK, MV_RUN, MV_RUSH, MV_ANY
pub(crate) const MV_WALK: usize = 0;
pub(crate) const MV_RUN: usize = 1;
pub(crate) const MV_RUSH: usize = 2;
const MV_ANY: usize = 3;

/// The direction (C `DIR_*`) of step (`x`, `y`), if it is one.
/// C: cmd.c:xytodir()
pub(crate) fn direction_from_delta(x: i32, y: i32) -> Option<usize> {
    (0..N_DIRS)
        .find(|&direction| x == i32::from(XDIR[direction]) && y == i32::from(YDIR[direction]))
}

/// The name of direction `direction`.
/// C: cmd.c:directionname()
pub(crate) fn direction_name(direction: Option<usize>) -> &'static str {
    const DIRNAMES: [&str; 10] = [
        "west",
        "northwest",
        "north",
        "northeast",
        "east",
        "southeast",
        "south",
        "southwest",
        "down",
        "up",
    ];
    direction
        .and_then(|d| DIRNAMES.get(d).copied())
        .unwrap_or("invalid")
}

impl Hero {
    /// Whether key `symbol` moves the hero (in way `mode`, or any way with
    /// `MV_ANY`): sets the hero's `dx`, `dy` and `dz` and returns true
    /// for a move on the level, false for up or down or no move (with
    /// `dz` cleared).
    /// C: cmd.c:movecmd()
    pub(crate) fn movement_command(&mut self, options: &Options, symbol: u8, mode: usize) -> bool {
        let c_function = options
            .key_bindings
            .command_of(symbol)
            .map(|c| command_info(c).function);
        let d = c_function.and_then(|function| {
            (0..MOVE_CMDS.len()).rev().find(|&d| {
                let modes: &[usize] = if mode == MV_ANY {
                    &[MV_WALK, MV_RUN, MV_RUSH]
                } else {
                    &[mode]
                };
                modes
                    .iter()
                    .any(|&m| function == command_function(MOVE_CMDS[d][m]))
            })
        });
        match d {
            Some(d) => {
                self.dx = i32::from(XDIR[d]);
                self.dy = i32::from(YDIR[d]);
                self.dz = i32::from(ZDIR[d]);
                self.dz == 0
            }
            None => {
                self.dz = 0;
                false
            }
        }
    }
}

impl Context {
    /// Queues command `name` to run next.
    /// C: cmd.c:cmdq_add_ec()
    pub(crate) fn queue_extended_command(&mut self, name: &str) {
        let command = EXTCMDLIST
            .iter()
            .position(|e| e.name == name)
            .unwrap_or_else(|| {
                unreachable!("no command {name}: callers name commands of the table")
            });
        self.loop_state
            .canned_queue
            .push_back(QueuedCommand::Command(command));
    }

    /// Queues `key` as the next answer.
    /// C: cmd.c:cmdq_add_key()
    pub(crate) fn queue_key(&mut self, key: u8) {
        self.loop_state
            .canned_queue
            .push_back(QueuedCommand::Key(key));
    }
}

impl Hero {
    /// C: cmd.c:dxdy_moveok()
    pub(crate) fn direction_allows_move(&mut self) -> bool {
        if self.dx != 0
            && self.dy != 0
            && self.current_species == nethack_data::tables::ids::PM_GRID_BUG
        {
            self.dx = 0;
            self.dy = 0;
        }
        self.dx != 0 || self.dy != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's visctrl() in hacklib.c: "M-" for the meta bit, then "^" and a
    /// letter for a control character, "^?" for DEL.
    #[test]
    fn keys_are_shown_with_their_control_and_meta_marks() {
        for (key, text) in [
            (b'a', "a"),
            (b' ', " "),
            (0x00, "^@"),
            (0x01, "^A"),
            (0x1b, "^["),
            (0x1f, "^_"),
            (0x7f, "^?"),
            (0x81, "M-^A"),
            (0xe1, "M-a"),
            (0xff, "M-^?"),
        ] {
            assert_eq!(visible_control(key), text, "{key:#x}");
        }
    }

    /// C's xytodir() in cmd.c over xdir[] and ydir[]: the eight one-step
    /// moves, from west clockwise; anything else is no direction.
    #[test]
    fn one_step_moves_have_a_direction() {
        for ((x, y), direction) in [
            ((-1, 0), Some(0)),
            ((-1, -1), Some(1)),
            ((0, -1), Some(2)),
            ((1, -1), Some(3)),
            ((1, 0), Some(4)),
            ((1, 1), Some(5)),
            ((0, 1), Some(6)),
            ((-1, 1), Some(7)),
            ((0, 0), None),
            ((2, 0), None),
            ((-1, 2), None),
        ] {
            assert_eq!(direction_from_delta(x, y), direction, "({x},{y})");
        }
    }

    /// C's directionname() in cmd.c: the ten names, "invalid" past them.
    #[test]
    fn directions_have_names_and_others_are_invalid() {
        for (direction, name) in [
            (Some(0), "west"),
            (Some(3), "northeast"),
            (Some(7), "southwest"),
            (Some(8), "down"),
            (Some(9), "up"),
            (Some(10), "invalid"),
            (None, "invalid"),
        ] {
            assert_eq!(direction_name(direction), name, "{direction:?}");
        }
    }

    /// C's dxdy_moveok() in cmd.c: a grid bug's diagonal move is no move.
    #[test]
    fn a_grid_bug_cannot_move_diagonally() {
        use nethack_data::tables::ids::{PM_GRID_BUG, PM_NEWT};
        for (species, (dx, dy), allowed, after) in [
            (PM_GRID_BUG, (1, 1), false, (0, 0)),
            (PM_GRID_BUG, (-1, 1), false, (0, 0)),
            (PM_GRID_BUG, (1, 0), true, (1, 0)),
            (PM_NEWT, (1, 1), true, (1, 1)),
            (PM_NEWT, (0, 0), false, (0, 0)),
        ] {
            let mut hero = Hero {
                current_species: species,
                dx,
                dy,
                ..Hero::default()
            };
            assert_eq!(hero.direction_allows_move(), allowed, "({dx},{dy})");
            assert_eq!((hero.dx, hero.dy), after);
        }
    }

    /// C's movecmd() in cmd.c, with the default keys of reset_commands(): a
    /// letter walks, its capital runs and its control key rushes; down and up
    /// set only dz and are not moves on the level.
    #[test]
    fn movement_keys_set_the_direction_by_mode() {
        let mut options = Options::default();
        options.reset_commands(&crate::option_defaults::flags(), true);
        for (key, mode, moves, (dx, dy, dz)) in [
            (b'h', MV_WALK, true, (-1, 0, 0)),
            (b'n', MV_WALK, true, (1, 1, 0)),
            (b'H', MV_RUN, true, (-1, 0, 0)),
            (0x08, MV_RUSH, true, (-1, 0, 0)),
            (b'J', MV_ANY, true, (0, 1, 0)),
            (b'>', MV_ANY, false, (0, 0, 1)),
            (b'<', MV_WALK, false, (0, 0, -1)),
            // Not a move in this mode, or at all: dx and dy stay.
            (b'H', MV_WALK, false, (5, 5, 0)),
            (b'x', MV_ANY, false, (5, 5, 0)),
        ] {
            let mut hero = Hero {
                dx: 5,
                dy: 5,
                dz: 5,
                ..Hero::default()
            };
            assert_eq!(
                hero.movement_command(&options, key, mode),
                moves,
                "{key:#x}"
            );
            assert_eq!((hero.dx, hero.dy, hero.dz), (dx, dy, dz), "{key:#x}");
        }
    }
}
