//! Commands and their key bindings: the default bindings, and reading and
//! running commands. The binding options are Phase 11.2.
//!
//! C: cmd.c

use crate::game::Game;
use crate::tables::{Command, EXTCMDLIST};

/// A command no key may be bound to.
/// C: INTERNALCMD
pub(crate) const INTERNALCMD: u32 = 0x0040;

/// The control key for `c`.
/// C macro: global.h:C()
const fn ctrl(c: u8) -> u8 {
    0x1f & c
}

/// The meta key for `c`.
/// C macro: amiconf.h:M()
const fn meta(c: u8) -> u8 {
    0x80 | c
}

/// One key's binding. C also keeps a parameter for commands that take one
/// and whether the player bound it, which only binding options set.
/// C: struct Cmd_bind
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyBinding {
    pub key: u8,
    /// The command's index in `EXTCMDLIST`; `None` for a key bound to no
    /// command, as space is while `rest_on_space` is off.
    /// C: cmd
    pub command: Option<usize>,
}

/// The key bindings. C's other fields (special keys, `number_pad` variants,
/// the extended command key) come with the options and commands that use
/// them.
/// C: struct cmd
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct KeyBindings {
    /// Newest first.
    /// C: gc.Cmd.cmdbinds
    pub bindings: Vec<KeyBinding>,
    /// C: num_pad
    pub num_pad: bool,
    /// The keys for the ten directions.
    /// C: dirchars
    pub direction_keys: &'static [u8],
    /// Space's command while `rest_on_space` is off.
    /// C: unrestonspace, a static of update_rest_on_space()
    space_command_without_rest: Option<usize>,
}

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
        .unwrap_or_else(|| panic!("no command {name}"))
        .function
}

impl KeyBindings {
    /// C: cmd.c:cmdbind_get()
    pub(crate) fn get(&self, key: u8) -> Option<usize> {
        if key == 0 {
            return None;
        }
        self.bindings.iter().position(|b| b.key == key)
    }

    /// Binds `key` to command `extended_command`, in place if it is bound already.
    /// C: cmd.c:cmdbind_add()
    fn add(&mut self, key: u8, extended_command: Option<usize>) {
        if key == 0 {
            return;
        }
        let bind = self.get(key);
        match (extended_command, bind) {
            (None, Some(_)) => self.remove(key),
            (_, Some(i)) => self.bindings[i].command = extended_command,
            (_, None) => self.bindings.insert(
                0,
                KeyBinding {
                    key,
                    command: extended_command,
                },
            ),
        }
    }

    /// C: cmd.c:cmdbind_remove()
    fn remove(&mut self, key: u8) {
        if let Some(i) = self.bindings.iter().position(|b| b.key == key) {
            self.bindings.remove(i);
        }
    }

    /// Binds `key` to the command named `command`. C also takes "nothing"
    /// to unbind a key, and a parameter in parentheses, which only
    /// binding options use.
    /// C: cmd.c:bind_key()
    fn bind_key(&mut self, key: u8, command: &str) -> bool {
        let found = EXTCMDLIST
            .iter()
            .position(|e| e.name.eq_ignore_ascii_case(command) && e.flags & INTERNALCMD == 0);
        if let Some(i) = found {
            self.add(key, Some(i));
        }
        found.is_some()
    }

    /// Binds `key` to the first command with function `c_function`.
    /// C: cmd.c:bind_key_fn()
    fn bind_key_fn(&mut self, key: u8, c_function: u16) -> bool {
        let found = EXTCMDLIST
            .iter()
            .position(|e| e.function == c_function && e.flags & INTERNALCMD == 0);
        if let Some(i) = found {
            self.add(key, Some(i));
        }
        found.is_some()
    }

    /// The default bindings. C also binds the mouse buttons, which are
    /// kept apart from the keys.
    /// C: cmd.c:commands_init()
    fn init_commands(&mut self) {
        for (i, command) in EXTCMDLIST.iter().enumerate() {
            if command.key != 0 {
                self.add(command.key, Some(i));
            }
        }
        // For number_pad.
        self.bind_key(ctrl(b'l'), "redraw");
        self.bind_key(b'h', "help");
        self.bind_key(b'j', "jump");
        self.bind_key(b'k', "kick");
        self.bind_key(b'l', "loot");
        self.bind_key(ctrl(b'n'), "annotate");
        self.bind_key(b'N', "name");
        self.bind_key(b'u', "untrap");
        self.bind_key(b'5', "run");
        self.bind_key(meta(b'5'), "rush");
        self.bind_key(b'-', "fight");
        // Alt keys.
        self.bind_key(meta(b'O'), "overview");
        self.bind_key(meta(b'2'), "twoweapon");
        self.bind_key(meta(b'N'), "name");
    }

    /// The key for function `c_function`: a printable one if there is any,
    /// space only as a last resort, or 0.
    /// C: cmd.c:cmd_from_func()
    pub(crate) fn command_by_function(&self, c_function: u16) -> u8 {
        let fight = command_function("fight");
        let mut result = 0;
        for bind in &self.bindings {
            let i = bind.key;
            // Space comes last; digits (and '-' for fighting) only with
            // number_pad.
            if i == b' ' {
                continue;
            }
            if (i.is_ascii_digit() || (i == b'-' && c_function == fight)) && !self.num_pad {
                continue;
            }
            if bind
                .command
                .is_some_and(|c| EXTCMDLIST[c].function == c_function)
            {
                if (b' '..=b'~').contains(&i) {
                    return i;
                }
                result = i;
            }
        }
        if let Some(b) = self.get(b' ')
            && self.bindings[b]
                .command
                .is_some_and(|c| EXTCMDLIST[c].function == c_function)
        {
            return b' ';
        }
        result
    }
}

/// How key `c` is shown: `^X` for a control key, `M-x` for a meta key.
/// C: hacklib.c:visctrl()
pub fn visible_control(c: u8) -> String {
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

impl Game {
    /// Sets up the key bindings as C does at startup: the defaults, then
    /// the movement keys without number_pad. C also redoes them when the
    /// number_pad options change, which nothing can do yet.
    /// C: cmd.c:reset_commands()
    pub fn reset_initial_commands(&mut self) {
        let command = &mut self.key_bindings;
        command.num_pad = false;
        command.init_commands();
        // C `sdir`: without number_pad or swap_yz.
        command.direction_keys = b"hykulnjb><";
        // Movement keys replace whatever the defaults bound them to.
        for direction in 0..N_DIRS {
            for mode in 0..3 {
                let mut door_index = command.direction_keys[direction];
                if mode == 1 {
                    door_index = crate::util::upper_char(door_index);
                } else if mode == 2 {
                    door_index = ctrl(door_index);
                }
                command.remove(door_index);
            }
        }
        for (i, funcs) in MOVE_CMDS.iter().enumerate().take(N_DIRS) {
            let d = command.direction_keys[i];
            command.bind_key_fn(d, command_function(funcs[0]));
            command.bind_key_fn(crate::util::upper_char(d), command_function(funcs[1]));
            command.bind_key_fn(ctrl(d), command_function(funcs[2]));
        }
        self.update_rest_on_space();
    }

    /// Binds space to waiting if `rest_on_space` is on, else to what it
    /// was before.
    /// C: cmd.c:update_rest_on_space()
    fn update_rest_on_space(&mut self) {
        assert!(
            !self.flags.rest_on_space,
            "the rest_on_space option is not ported yet"
        );
        let command = &mut self.key_bindings;
        if let Some(b) = command.get(b' ') {
            command.space_command_without_rest = command.bindings[b].command;
        }
        let space = command.space_command_without_rest;
        command.add(b' ', space);
    }

    /// The key for the command named `command_name`, as shown to the player,
    /// or `#command_name` if no key runs it; empty if there is no such
    /// command.
    /// C: cmd.c:cmd_from_ecname()
    pub fn command_by_name(&self, command_name: &str) -> String {
        let Some(command) = EXTCMDLIST
            .iter()
            .find(|e: &&Command| e.name == command_name)
        else {
            return String::new();
        };
        match self.key_bindings.command_by_function(command.function) {
            0 => format!("#{command_name}"),
            key => visible_control(key),
        }
    }
}

/// One entry of a command queue.
/// C: struct _cmd_queue
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueuedCommand {
    /// A command, by index in `EXTCMDLIST`.
    Command(usize),
    Key(u8),
    Dir(i8, i8, i8),
    /// The player answers here.
    UserInput,
    Int(i32),
}

/// What a command did.
/// C: ECMD_*
pub const ECMD_OK: i32 = 0x00;
pub const ECMD_TIME: i32 = 0x01;
pub const ECMD_CANCEL: i32 = 0x02;
pub const ECMD_FAIL: i32 = 0x04;

/// Command flags.
/// C: WIZMODECMD, GENERALCMD and the other flags of `func_tab.h`
const IFBURIED: u32 = 0x0001;
pub(crate) const AUTOCOMPLETE: u32 = 0x0002;
pub(crate) const WIZMODECMD: u32 = 0x0004;
pub(crate) const GENERALCMD: u32 = 0x0008;
pub(crate) const CMD_NOT_AVAILABLE: u32 = 0x0010;
pub(crate) const CMD_M_PREFIX: u32 = 0x0080;
const PREFIXCMD: u32 = 0x0200;
pub(crate) const MOVEMENTCMD: u32 = 0x0400;
const CMD_GGF_PREFIX: u32 = 0x0100;
const CMD_INSANE: u32 = 0x1000;

use crate::hero_movement::{DOMOVE_RUSH, DOMOVE_WALK};

/// The text of command `command`'s occupation, for the commands that have
/// one.
/// C: f_text
fn occupation_text(command: usize) -> Option<&'static str> {
    match EXTCMDLIST[command].name {
        "search" => Some("searching"),
        "wait" => Some("waiting"),
        _ => None,
    }
}

/// The occupation function of a command with occupation text.
fn occupation_fn(command: usize) -> crate::game_loop::OccupationAction {
    match EXTCMDLIST[command].name {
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
pub(crate) const ESC: u8 = 0x1b;

impl Game {
    /// Clears the state of the command being run.
    /// C: cmd.c:reset_cmd_vars()
    pub fn reset_command_state(&mut self, reset_queue: bool) {
        self.action_context.run_mode = 0;
        self.action_context.no_pickup = false;
        self.action_context.force_fight = false;
        self.action_context.hero_moved = false;
        self.action_context.multi_turn_move = false;
        self.move_attempt = 0;
        self.multi_turn = 0;
        self.instance_flags.menu_requested = false;
        self.action_context.travel = false;
        self.action_context.travel_first_step = false;
        self.loop_state.travel_map = None;
        if reset_queue {
            self.loop_state.canned_queue.clear();
            self.loop_state.repeat_queue.clear();
        }
    }

    /// Whether the hero may use command `extended_command` now, saying why not.
    /// C: cmd.c:can_do_extcmd()
    fn can_do_extended_command(&mut self, extended_command: usize) -> bool {
        assert!(
            self.core_callback_counts[crate::lua::core_state::NHCB_CMD_BEFORE] == 0,
            "the tutorial's command callbacks are not ported yet"
        );
        let command = &EXTCMDLIST[extended_command];
        if !self.wizard_mode && command.flags & WIZMODECMD != 0 {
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
    pub fn run_command(&mut self, key: u8) {
        let first_time = key == 0;
        let mut key = key;
        let mut prefix_seen: Option<usize> = None;
        let mut was_m_prefix = false;
        self.instance_flags.menu_requested = false;
        self.action_context.no_pickup = false;
        loop {
            // got_prefix_input:
            let mut queued_command = None;
            if let Some(entry) = self.pop_queued_command() {
                match entry {
                    QueuedCommand::Command(command) => queued_command = Some(command),
                    QueuedCommand::Key(k) => key = k,
                    _ => key = 0,
                }
            } else if first_time {
                key = self.parse();
            }
            // Nothing to do but reset.
            if queued_command.is_none() && (key == 0 || key == 0xff || key == ESC) {
                if key == ESC {
                    self.instance_flags.sanity_no_check = self.instance_flags.sanity_check;
                } else {
                    self.window.ring_bell();
                }
                self.reset_command_state(true);
                return;
            }
            // Most movement commands.
            if queued_command.is_none() {
                self.action_context.travel = false;
                self.action_context.travel_first_step = false;
            }
            let bound = queued_command.or_else(|| {
                self.key_bindings
                    .get(key)
                    .and_then(|b| self.key_bindings.bindings[b].command)
            });
            let Some(mut prefix_text) = bound else {
                self.custom_message(
                    crate::message::SUPPRESS_HISTORY,
                    &format!("Unknown command '{}'.", visible_control(key)),
                );
                self.loop_state.canned_queue.clear();
                self.loop_state.repeat_queue.clear();
                self.instance_flags.sanity_no_check = self.instance_flags.sanity_check;
                self.action_context.hero_moved = false;
                self.multi_turn = 0;
                return;
            };
            let mut flags = EXTCMDLIST[prefix_text].flags;
            let result;
            if !self.can_do_extended_command(prefix_text) {
                self.reset_command_state(true);
                result = ECMD_OK;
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
                    .key_bindings
                    .command_by_function(EXTCMDLIST[prefix].function);
                let which = if prefix_index != 0 {
                    visible_control(prefix_index)
                } else if EXTCMDLIST[prefix].function == command_function("reqmenu") {
                    "move-no-pickup or request-menu".to_owned()
                } else {
                    EXTCMDLIST[prefix].name.to_owned()
                };
                if was_m_prefix {
                    self.custom_message(
                        crate::message::SUPPRESS_HISTORY,
                        &format!(
                            "The {} command does not accept '{which}' prefix.",
                            EXTCMDLIST[prefix_text].name
                        ),
                    );
                } else {
                    let ch = EXTCMDLIST[prefix_text].key;
                    let c_function = EXTCMDLIST[prefix_text].function;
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
                result = ECMD_FAIL;
            } else {
                if let Some(text) = occupation_text(prefix_text)
                    && self.loop_state.occupation.is_none()
                    && self.multi_turn != 0
                {
                    self.set_occupation(occupation_fn(prefix_text), text, self.multi_turn);
                }
                let name = EXTCMDLIST[prefix_text].name;
                if !self.loop_state.repeating_command && name != "repeat" && name != "#" {
                    if prefix_seen.is_none() {
                        self.loop_state.repeat_queue.clear();
                    }
                    self.loop_state
                        .repeat_queue
                        .push_back(QueuedCommand::Command(prefix_text));
                } else if name == "#" {
                    self.loop_state.repeat_queue.clear();
                }
                if flags & CMD_INSANE != 0 {
                    self.instance_flags.sanity_no_check = self.instance_flags.sanity_check;
                }
                self.loop_state.extended_command = None;
                let r = self.run_extended_command(prefix_text);
                if let Some(extended) = self.loop_state.extended_command.take() {
                    // '#' says which command it ran, which goes first in
                    // what ^A repeats.
                    prefix_text = extended;
                    flags = EXTCMDLIST[prefix_text].flags;
                    self.loop_state
                        .repeat_queue
                        .push_front(QueuedCommand::Command(prefix_text));
                }
                if flags & PREFIXCMD != 0 {
                    // A prefix: mark it and read another command.
                    if r & ECMD_CANCEL != 0 {
                        // Prefixes cancel when pressed twice.
                        self.reset_command_state(true);
                        return;
                    }
                    prefix_seen = Some(prefix_text);
                    if EXTCMDLIST[prefix_text].function == command_function("reqmenu") {
                        was_m_prefix = true;
                    }
                    continue;
                } else if flags & MOVEMENTCMD == 0 && self.move_attempt != 0 {
                    // Not a movement command after a movement prefix.
                } else if self.move_attempt & (DOMOVE_RUSH | DOMOVE_WALK) != 0
                    && !self.action_context.travel
                    && !self.direction_allows_move()
                {
                    // A grid bug moving diagonally.
                    self.you_cant("get there from here...");
                    self.reset_command_state(true);
                    return;
                } else if self.move_attempt & DOMOVE_WALK != 0 {
                    if self.multi_turn != 0 {
                        self.action_context.multi_turn_move = true;
                    }
                    self.move_hero();
                    self.action_context.force_fight = false;
                    self.instance_flags.menu_requested = false;
                    return;
                } else if self.move_attempt & DOMOVE_RUSH != 0 {
                    if first_time {
                        if self.multi_turn == 0 {
                            self.multi_turn = crate::level::COLNO.max(crate::level::ROWNO) as i32;
                        }
                        self.hero.running_turn = 0;
                    }
                    self.action_context.multi_turn_move = true;
                    self.move_hero();
                    self.instance_flags.menu_requested = false;
                    return;
                }
                result = r;
            }
            // Time used takes precedence over cancelling.
            if result & (ECMD_CANCEL | ECMD_FAIL) != 0 {
                self.reset_command_state(true);
            } else if result & (ECMD_OK | ECMD_TIME) == ECMD_OK {
                self.reset_command_state(self.multi_turn < 0);
            }
            // reset_cmd_vars() clears context.move.
            if result & ECMD_TIME != 0 {
                self.action_context.hero_moved = true;
                if EXTCMDLIST[prefix_text].name != "kick" {
                    // So pets need not avoid the kicked spot.
                    self.loop_state.kicked_location = crate::level::Coord { x: 0, y: 0 };
                }
            }
            return;
        }
    }

    /// C: cmd.c:dxdy_moveok()
    pub(crate) fn direction_allows_move(&mut self) -> bool {
        if self.hero.dx != 0
            && self.hero.dy != 0
            && self.hero.current_species == crate::tables::ids::PM_GRID_BUG
        {
            self.hero.dx = 0;
            self.hero.dy = 0;
        }
        self.hero.dx != 0 || self.hero.dy != 0
    }

    /// Sets the direction of a movement command, and how it moves.
    /// C: cmd.c:set_move_cmd()
    pub(crate) fn set_move_command(&mut self, direction: usize, run: u32) {
        self.hero.dz = i32::from(ZDIR[direction]);
        self.hero.dx = i32::from(XDIR[direction]);
        self.hero.dy = i32::from(YDIR[direction]);
        // The m prefix disables autopickup while moving.
        if self.instance_flags.menu_requested {
            self.action_context.no_pickup = true;
        }
        self.action_context.travel = false;
        self.action_context.travel_first_step = false;
        if self.move_attempt == 0 && self.hero.dz == 0 {
            self.action_context.run_mode = run;
            self.move_attempt |= if run == 0 { DOMOVE_WALK } else { DOMOVE_RUSH };
        }
    }

    /// Starts occupation `c_function`, repeated `turns` times if nonzero.
    /// C: cmd.c:set_occupation()
    pub fn set_occupation(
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

    /// The `_` command: travel to a spot picked with the cursor.
    /// C: cmd.c:dotravel()
    fn travel_command(&mut self) -> i32 {
        let mut destination = self.instance_flags.travel_destination;
        if destination.x == 0 && destination.y == 0 {
            // No cached destination: start from the hero's spot.
            destination = self.hero.position;
        }
        self.instance_flags.location_travel_mode = true;
        if self.instance_flags.menu_requested {
            let Some(picked) = self.pick_interesting_position() else {
                self.instance_flags.location_travel_mode = false;
                return ECMD_OK;
            };
            destination = picked;
        } else {
            self.print_message("Where do you want to travel to?");
            if self.get_position(&mut destination, true, Some("the desired destination")) < 0 {
                // ESC.
                self.instance_flags.location_travel_mode = false;
                return ECMD_CANCEL;
            }
        }
        self.instance_flags.travel_destination = destination;
        self.hero.travel_x = destination.x;
        self.hero.travel_y = destination.y;
        self.travel_target()
    }

    /// Travels to `iflags.travelcc`.
    /// C: cmd.c:dotravel_target()
    pub(crate) fn travel_target(&mut self) -> i32 {
        let destination = self.instance_flags.travel_destination;
        if !crate::teleport::is_on_map(destination.x, destination.y) {
            // <0,0>, set when travel reaches its destination.
            self.print_message("No travel destination set.");
            return ECMD_OK;
        } else if self.hero_at(destination.x, destination.y) {
            self.you("are already here.");
            self.instance_flags.travel_destination = crate::level::Coord { x: 0, y: 0 };
            return ECMD_OK;
        }
        self.instance_flags.location_travel_mode = false;
        self.action_context.travel = true;
        self.action_context.travel_first_step = true;
        self.action_context.run_mode = 8;
        self.action_context.no_pickup = true;
        self.move_attempt |= DOMOVE_RUSH;
        if self.multi_turn == 0 {
            self.multi_turn = crate::level::COLNO.max(crate::level::ROWNO) as i32;
        }
        self.hero.running_turn = 0;
        self.action_context.multi_turn_move = true;
        self.move_hero();
        ECMD_TIME
    }

    /// The `m` prefix: the next command asks with a menu, or a move
    /// picks nothing up.
    /// C: cmd.c:do_reqmenu()
    fn request_menu_prefix(&mut self) -> i32 {
        if self.instance_flags.menu_requested {
            let key = visible_control(
                self.key_bindings
                    .command_by_function(command_function("reqmenu")),
            );
            self.message_no_repeat(&format!("Double {key} prefix, canceled."));
            self.instance_flags.menu_requested = false;
            return ECMD_CANCEL;
        }
        self.instance_flags.menu_requested = true;
        ECMD_OK
    }

    /// The next entry of the queue commands come from: what is being
    /// repeated, or canned commands.
    /// C: cmd.c:cmdq_pop()
    pub fn pop_queued_command(&mut self) -> Option<QueuedCommand> {
        if self.loop_state.repeating_command {
            self.loop_state.repeat_queue.pop_front()
        } else {
            self.loop_state.canned_queue.pop_front()
        }
    }

    /// The `^A` command: repeats the last one.
    /// C: cmd.c:do_repeat()
    fn do_repeat(&mut self) -> i32 {
        if self.loop_state.repeating_command {
            return ECMD_OK;
        }
        if self.loop_state.repeat_queue.is_empty() {
            self.message_no_repeat("There is no command available to repeat.");
            return ECMD_FAIL;
        }
        let copy = self.loop_state.repeat_queue.clone();
        self.loop_state.repeating_command = true;
        self.run_command(0);
        self.loop_state.repeating_command = false;
        self.loop_state.repeat_queue = copy;
        self.instance_flags.menu_requested = false;
        if self.action_context.hero_moved {
            ECMD_TIME
        } else {
            ECMD_OK
        }
    }

    /// The `#` command: runs a command by name.
    /// C: cmd.c:doextcmd()
    fn extended_command(&mut self) -> i32 {
        // Keep asking after the list of commands (#?).
        loop {
            let name = self.ask_window(|window| window.get_extended_command());
            let Some(index) = name.and_then(|n| EXTCMDLIST.iter().position(|e| e.name == n)) else {
                return ECMD_OK;
            };
            if !self.can_do_extended_command(index) {
                return ECMD_OK;
            }
            let flags = EXTCMDLIST[index].flags;
            if self.instance_flags.menu_requested && flags & CMD_M_PREFIX == 0 {
                let key = visible_control(
                    self.key_bindings
                        .command_by_function(command_function("reqmenu")),
                );
                self.print_message(&format!(
                    "'{key}' prefix has no effect for the {} command.",
                    EXTCMDLIST[index].name
                ));
                self.instance_flags.menu_requested = false;
            }
            self.loop_state.extended_command = Some(index);
            let result = self.run_extended_command(index);
            if EXTCMDLIST[index].name != "?" {
                return result;
            }
        }
    }

    /// The rush prefix.
    /// C: cmd.c:do_rush()
    fn do_rush(&mut self) -> i32 {
        if self.move_attempt & DOMOVE_RUSH != 0 {
            self.message_no_repeat("Double rush prefix, canceled.");
            self.action_context.run_mode = 0;
            self.move_attempt = 0;
            return ECMD_CANCEL;
        }
        self.action_context.run_mode = 2;
        self.move_attempt |= DOMOVE_RUSH;
        ECMD_OK
    }

    /// The run prefix.
    /// C: cmd.c:do_run()
    fn do_run(&mut self) -> i32 {
        if self.move_attempt & DOMOVE_RUSH != 0 {
            self.message_no_repeat("Double run prefix, canceled.");
            self.action_context.run_mode = 0;
            self.move_attempt = 0;
            return ECMD_CANCEL;
        }
        self.action_context.run_mode = 3;
        self.move_attempt |= DOMOVE_RUSH;
        ECMD_OK
    }

    /// The fight prefix.
    /// C: cmd.c:do_fight()
    fn do_fight(&mut self) -> i32 {
        if self.action_context.force_fight {
            self.message_no_repeat("Double fight prefix, canceled.");
            self.action_context.force_fight = false;
            self.move_attempt = 0;
            return ECMD_CANCEL;
        }
        self.action_context.force_fight = true;
        self.move_attempt |= DOMOVE_WALK;
        ECMD_OK
    }

    /// Asks for a direction, as `prompt` says: false if there is none.
    /// Sets the hero's `dx`, `dy` and `dz`.
    /// C: cmd.c:getdir()
    /// C: cmd.c:redraw_cmd()
    pub fn get_direction(&mut self, prompt: Option<&str>) -> bool {
        let mut queued = match self.pop_queued_command() {
            Some(QueuedCommand::Dir(dx, dy, dz)) => Some(if dz != 0 {
                self.key_bindings.direction_keys[if dz > 0 { DIR_DOWN } else { DIR_UP }]
            } else {
                // Upstream bug UB-067 (docs/upstream-bugs.md): a spot further
                // away is no direction, and C reads before the start of the
                // direction keys; not reproduced, since it is undefined.
                direction_from_delta(i32::from(dx), i32::from(dy))
                    .map_or(0, |direction| self.key_bindings.direction_keys[direction])
            }),
            Some(QueuedCommand::Key(key)) => Some(key),
            Some(_) => {
                self.loop_state.canned_queue.clear();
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
                    let win = self.windows.message;
                    self.window.clear_window(win);
                    const REDRAW: u8 = 0x12;
                    if symbol == REDRAW {
                        self.redraw_screen_with_flags(crate::display::DOCRT_REFRESH);
                        continue;
                    }
                    if !self.loop_state.repeating_command {
                        self.loop_state
                            .repeat_queue
                            .push_back(QueuedCommand::Key(symbol));
                    }
                    symbol
                }
            };
            match symbol {
                b'.' | b's' => {
                    self.hero.dx = 0;
                    self.hero.dy = 0;
                    self.hero.dz = 0;
                }
                b'_' => return self.direction_by_position(),
                _ => {
                    let moves = self.movement_command(symbol, MV_ANY);
                    if moves && !self.direction_allows_move() {
                        self.you_cant("orient yourself that direction.");
                        return false;
                    }
                    if !moves && self.hero.dz == 0 {
                        if matches!(symbol, 0 | b' ' | b'\r' | b'\n' | 0x1b) {
                            return false;
                        }
                        let help = symbol == b'?';
                        if help || self.instance_flags.cmdassist {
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
                self.confused_direction(false);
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
        let clicks = &mut self.instance_flags.get_direction_click;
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
        let win = self.window.create_window(crate::window::WindowKind::Text);
        let put = |g: &mut Game, text: &str| {
            g.window
                .put_string(win, crate::window::TextAttribute::NONE, text);
        };
        if let Some(msg) = msg {
            put(self, &format!("cmdassist: {msg}"));
            put(self, "");
        }
        if let Some(symbol) = symbol.map(|s| s.to_ascii_uppercase())
            && (b'@'..=b'[').contains(&symbol)
            && let Some(explanation) = self.key_help(symbol - b'@')
        {
            let for_wizards = WIZARD_ONLY.contains(&symbol);
            if !for_wizards || self.wizard_mode {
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
        let straight = self.hero.current_species == crate::tables::ids::PM_GRID_BUG;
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
        put(self, "          .  direct at yourself");
        if msg.is_some() {
            put(self, "");
            put(
                self,
                "(Suppress this message with !cmdassist in config file.)",
            );
        }
        self.window.display_window(win, false);
        self.window.destroy_window(win);
    }

    /// The `^P` command: shows an earlier message again.
    /// C: cmd.c:doprev_message()
    fn previous_message_command(&mut self) -> i32 {
        self.window.show_previous_message();
        ECMD_OK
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
    fn run_extended_command(&mut self, command: usize) -> i32 {
        let name = EXTCMDLIST[command].name;
        // The movement commands: C do_move_west() and the rest.
        for (direction, funcs) in MOVE_CMDS.iter().enumerate().take(N_DIRS) {
            if let Some(mode) = funcs.iter().position(|&f| f == name) {
                // Walking is run mode 0, running 1 and rushing 3.
                self.set_move_command(direction, [0, 1, 3][mode]);
                return ECMD_TIME;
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
            name => panic!("the {name} command is not ported yet"),
        }
    }

    /// Reads a command key, after any count.
    /// C: cmd.c:parse()
    fn parse(&mut self) -> u8 {
        self.instance_flags.in_parse = true;
        self.command_count = 0;
        // Assume the next command takes game time.
        self.action_context.hero_moved = true;
        self.flush_screen(true);
        assert!(!self.key_bindings.num_pad, "number_pad is not ported yet");
        let (key, count) = self.get_count(None, 0, LARGEST_INT, 0);
        self.command_count = count;
        self.last_command_count = self.command_count;
        let repeatish = self
            .key_bindings
            .get(key)
            .and_then(|b| self.key_bindings.bindings[b].command)
            .is_some_and(|c| matches!(EXTCMDLIST[c].name, "repeat" | "prevmsg" | "#"));
        if key == ESC {
            // ESC cancels the count.
            let win = self.windows.message;
            self.window.clear_window(win);
            self.command_count = 0;
            self.last_command_count = 0;
        } else if self.loop_state.repeating_command || (key != 0 && repeatish) {
            self.command_count = self.last_command_count;
        }
        self.multi_turn = self.command_count;
        if self.multi_turn != 0 {
            self.multi_turn -= 1;
        }
        self.command_key = key;
        let win = self.windows.message;
        self.window.clear_window(win);
        self.instance_flags.in_parse = false;
        self.command_key
    }

    /// Reads a count and the key after it, which must be in `allowed_keys`
    /// if given; `first_key` is a first digit already read. The count is at
    /// most `max_count` if that is positive.
    /// C: cmd.c:get_count()
    /// C macro: integer.h:AppendLongDigit()
    pub fn get_count(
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
            } else if key == ESC {
                break key;
            } else if allowed_keys.is_none_or(|a| a.contains(&key)) {
                count = number as i32;
                break key;
            }
            if number > 9 || backspaced || echo_always {
                let win = self.windows.message;
                self.window.clear_window(win);
                let question = if backspaced && number == 0 && !show_zero {
                    "Count: ".to_owned()
                } else {
                    backspaced = false;
                    format!("Count: {number}")
                };
                self.custom_message(crate::message::SUPPRESS_HISTORY, &question);
                self.window.mark_synch();
            }
        };
        if count_flags & GC_SAVEHIST != 0 || (count_flags & GC_CONDHIST != 0 && count != first) {
            let question = format!("Count: {count} {}", crate::window_helpers::key_text(key));
            self.window.put_message_history(Some(&question), false);
        }
        (key, count)
    }

    /// Reads a key from the window port. C's `altmeta` handling and
    /// mouse clicks are not ported.
    /// C: cmd.c:readchar()
    /// C: cmd.c:readchar_core()
    pub fn read_command_char(&mut self) -> u8 {
        if let Some(mut hook) = self.input_hook.take() {
            hook(self);
            self.input_hook = Some(hook);
        }
        if self.program_state.in_move_loop && !self.supplies.is_empty() {
            let supplies = std::mem::take(&mut self.supplies);
            crate::startup::give_supplies(self, &supplies);
        }
        let symbol = self.window.poll_key();
        assert!(symbol != 0, "mouse clicks are not ported yet");
        symbol
    }
}

/// Each direction's step.
/// C: xdir[], ydir[], zdir[]
pub const XDIR: [i8; 10] = [-1, -1, 0, 1, 1, 1, 0, -1, 0, 0];
pub const YDIR: [i8; 10] = [0, -1, -1, -1, 0, 1, 1, 1, 0, 0];
pub const ZDIR: [i8; 10] = [0, 0, 0, 0, 0, 0, 0, 0, 1, -1];
/// C: DIR_DOWN, DIR_UP
pub const DIR_DOWN: usize = 8;
pub const DIR_UP: usize = 9;
/// The eight compass directions.
/// C: N_DIRS
pub const N_DIRS: usize = 8;

/// Modes of `movement_command()`.
/// C: MV_WALK, MV_RUN, MV_RUSH, MV_ANY
pub const MV_WALK: usize = 0;
pub const MV_RUN: usize = 1;
pub const MV_RUSH: usize = 2;
pub const MV_ANY: usize = 3;

/// The direction (C `DIR_*`) of step (`x`, `y`), if it is one.
/// C: cmd.c:xytodir()
pub fn direction_from_delta(x: i32, y: i32) -> Option<usize> {
    (0..N_DIRS)
        .find(|&direction| x == i32::from(XDIR[direction]) && y == i32::from(YDIR[direction]))
}

/// The name of direction `direction`.
/// C: cmd.c:directionname()
pub fn direction_name(direction: Option<usize>) -> &'static str {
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

impl Game {
    /// Whether key `symbol` moves the hero (in way `mode`, or any way with
    /// `MV_ANY`): sets the hero's `dx`, `dy` and `dz` and returns true
    /// for a move on the level, false for up or down or no move (with
    /// `dz` cleared).
    /// C: cmd.c:movecmd()
    pub fn movement_command(&mut self, symbol: u8, mode: usize) -> bool {
        let c_function = self
            .key_bindings
            .get(symbol)
            .and_then(|b| self.key_bindings.bindings[b].command)
            .map(|c| EXTCMDLIST[c].function);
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
                self.hero.dx = i32::from(XDIR[d]);
                self.hero.dy = i32::from(YDIR[d]);
                self.hero.dz = i32::from(ZDIR[d]);
                self.hero.dz == 0
            }
            None => {
                self.hero.dz = 0;
                false
            }
        }
    }
}
