// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from cmd.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Which key or mouse button runs which command, the keys with a meaning of
//! their own in prompts, and the options that change them.
//! C: cmd.c

use std::fmt::Write as _;

use crate::command::{
    AUTOCOMPLETE, CMD_NOT_AVAILABLE, INTERNALCMD, MOVE_CMDS, MOVEMENTCMD, MV_RUN, MV_RUSH, MV_WALK,
    N_DIRS, command_function, visible_control,
};
use crate::game::Game;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::interface::window_helpers::{MenuChoice, PICK_ANY, PICK_ONE, key_text};
use nethack_data::tables::{Command, EXTCMDLIST};

/// The command takes a parameter from its key binding.
/// C: CMD_PARAM
const TAKES_PARAMETER: u32 = 0x4000;
/// A mouse button can be bound to the command.
/// C: MOUSECMD
const FOR_MOUSE: u32 = 0x0800;

/// What space does with option `rest_on_space`: the same as `.`, but the key
/// lists tell them apart.
/// C: restonspace, a static of update_rest_on_space()
static REST_ON_SPACE: Command = Command {
    key: b' ',
    name: "wait",
    description: Some("rest one move via 'rest_on_space' option"),
    function: wait_function(),
    flags: crate::command::IFBURIED | crate::command::CMD_M_PREFIX,
};

/// The place of [`REST_ON_SPACE`], after all the others.
const REST_ON_SPACE_INDEX: usize = EXTCMDLIST.len();

const fn wait_function() -> u16 {
    let mut at = 0;
    loop {
        // Commands are named in lower case; only "wait" starts like this.
        let command = &EXTCMDLIST[at];
        if let [b'w', b'a', b'i', b't'] = command.name.as_bytes() {
            return command.function;
        }
        at += 1;
    }
}

/// The command at place `index`.
pub(crate) fn command_info(index: usize) -> &'static Command {
    EXTCMDLIST.get(index).unwrap_or(&REST_ON_SPACE)
}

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

/// Keys with a meaning of their own in some prompts.
/// C: enum nh_keyfunc
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpecialKey {
    /// C: NHKF_ESC
    Escape,
    /// C: NHKF_GETDIR_SELF
    DirectionSelf,
    /// C: NHKF_GETDIR_SELF2
    DirectionSelfToo,
    /// C: NHKF_GETDIR_HELP
    DirectionHelp,
    /// C: NHKF_GETDIR_MOUSE
    DirectionMouse,
    /// C: NHKF_COUNT
    Count,
    /// C: NHKF_GETPOS_SELF
    PositionSelf,
    /// C: NHKF_GETPOS_PICK
    Pick,
    /// C: NHKF_GETPOS_PICK_Q
    PickQuickly,
    /// C: NHKF_GETPOS_PICK_O
    PickOnce,
    /// C: NHKF_GETPOS_PICK_V
    PickVerbosely,
    /// C: NHKF_GETPOS_SHOWVALID
    ShowValid,
    /// C: NHKF_GETPOS_AUTODESC
    ToggleDescription,
    /// C: NHKF_GETPOS_MON_NEXT
    NextMonster,
    /// C: NHKF_GETPOS_MON_PREV
    PreviousMonster,
    /// C: NHKF_GETPOS_OBJ_NEXT
    NextObject,
    /// C: NHKF_GETPOS_OBJ_PREV
    PreviousObject,
    /// C: NHKF_GETPOS_DOOR_NEXT
    NextDoor,
    /// C: NHKF_GETPOS_DOOR_PREV
    PreviousDoor,
    /// C: NHKF_GETPOS_UNEX_NEXT
    NextUnexplored,
    /// C: NHKF_GETPOS_UNEX_PREV
    PreviousUnexplored,
    /// C: NHKF_GETPOS_VALID_NEXT
    NextValid,
    /// C: NHKF_GETPOS_VALID_PREV
    PreviousValid,
    /// C: NHKF_GETPOS_INTERESTING_NEXT
    NextInteresting,
    /// C: NHKF_GETPOS_INTERESTING_PREV
    PreviousInteresting,
    /// C: NHKF_GETPOS_HELP
    PositionHelp,
    /// C: NHKF_GETPOS_LIMITVIEW
    ToggleFilter,
    /// C: NHKF_GETPOS_MOVESKIP
    ToggleSkipping,
    /// C: NHKF_GETPOS_MENU
    ToggleMenu,
}

impl SpecialKey {
    /// C: cmd.c:spkey_name()
    pub(crate) fn name(self) -> &'static str {
        SPECIAL_KEYS[self as usize].1.unwrap_or("escape")
    }
}

/// Each special key's default, in the order of [`SpecialKey`], and its name in
/// bindings, which the first does not have.
/// C: spkeys_binds[]
const SPECIAL_KEYS: [(u8, Option<&str>); 29] = [
    (0x1b, None),
    (b'.', Some("getdir.self")),
    (b's', Some("getdir.self2")),
    (b'?', Some("getdir.help")),
    (b'_', Some("getdir.mouse")),
    (b'n', Some("count")),
    (b'@', Some("getpos.self")),
    (b'.', Some("getpos.pick")),
    (b',', Some("getpos.pick.quick")),
    (b';', Some("getpos.pick.once")),
    (b':', Some("getpos.pick.verbose")),
    (b'$', Some("getpos.valid")),
    (b'#', Some("getpos.autodescribe")),
    (b'm', Some("getpos.mon.next")),
    (b'M', Some("getpos.mon.prev")),
    (b'o', Some("getpos.obj.next")),
    (b'O', Some("getpos.obj.prev")),
    (b'd', Some("getpos.door.next")),
    (b'D', Some("getpos.door.prev")),
    (b'x', Some("getpos.unexplored.next")),
    (b'X', Some("getpos.unexplored.prev")),
    (b'z', Some("getpos.valid.next")),
    (b'Z', Some("getpos.valid.prev")),
    (b'a', Some("getpos.all.next")),
    (b'A', Some("getpos.all.prev")),
    (b'?', Some("getpos.help")),
    (b'"', Some("getpos.filter")),
    (b'*', Some("getpos.moveskip")),
    (b'!', Some("getpos.menu")),
];

/// One key's binding.
/// C: struct Cmd_bind
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KeyBinding {
    pub(crate) key: u8,
    /// The command's place, for [`command_info`]; `None` for a key bound to no
    /// command, as space is while `rest_on_space` is off.
    /// C: cmd
    pub(crate) command: Option<usize>,
    /// What is in parentheses after the command's name.
    /// C: param
    pub(crate) parameter: Option<String>,
    /// C: userbind
    by_player: bool,
}

/// Whether the player changed if a command is completed, and if it is.
/// C: ext_func_tab.flags, AUTOCOMP_ADJ and AUTOCOMPLETE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Completion {
    command: usize,
    completes: bool,
    changed: bool,
}

/// The key bindings.
/// C: struct cmd
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KeyBindings {
    /// Newest first.
    /// C: gc.Cmd.cmdbinds
    pub(crate) bindings: Vec<KeyBinding>,
    /// C: spkeys[]
    special_keys: [u8; SPECIAL_KEYS.len()],
    /// The commands of the mouse buttons.
    /// C: mousebtn[]
    pub(crate) mouse_buttons: [Option<usize>; 2],
    /// C: num_pad
    pub(crate) num_pad: bool,
    /// C: swap_yz
    pub(crate) swap_yz: bool,
    /// C: phone_layout
    pub(crate) phone_layout: bool,
    /// C: pcHack_compat
    pub(crate) hack_compatible: bool,
    /// The keys for the ten directions.
    /// C: dirchars
    pub(crate) direction_keys: &'static [u8],
    /// Space's command while `rest_on_space` is off.
    /// C: unrestonspace, a static of update_rest_on_space()
    space_command_without_rest: Option<usize>,
    /// What the movement keys were bound to before.
    /// C: back_dir_key[][], back_dir_cmd[][], statics of reset_commands()
    replaced: Vec<(u8, Option<usize>)>,
    /// The commands whose completion was ever set.
    completions: Vec<Completion>,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            bindings: Vec::new(),
            special_keys: SPECIAL_KEYS.map(|(key, _)| key),
            mouse_buttons: [None; 2],
            num_pad: false,
            swap_yz: false,
            phone_layout: false,
            hack_compatible: false,
            direction_keys: b"",
            space_command_without_rest: None,
            replaced: Vec::new(),
            completions: Vec::new(),
        }
    }
}

/// Any command but the internal ones.
fn find_command(is_it: impl Fn(&Command) -> bool) -> Option<usize> {
    EXTCMDLIST
        .iter()
        .position(|command| is_it(command) && command.flags & INTERNALCMD == 0)
}

impl KeyBindings {
    /// C: cmd.c:cmdbind_get()
    pub(crate) fn get(&self, key: u8) -> Option<usize> {
        if key == 0 {
            return None;
        }
        self.bindings.iter().position(|b| b.key == key)
    }

    /// The place of the command that `key` runs.
    pub(crate) fn command_of(&self, key: u8) -> Option<usize> {
        self.bindings[self.get(key)?].command
    }

    pub(crate) fn special_key(&self, key: SpecialKey) -> u8 {
        self.special_keys[key as usize]
    }

    /// Binds `key` to command `command`, in place if it is bound already.
    /// C: cmd.c:cmdbind_add()
    fn add(&mut self, key: u8, command: Option<usize>, by_player: bool) {
        if key == 0 {
            return;
        }
        let new = KeyBinding {
            key,
            command,
            parameter: None,
            by_player,
        };
        match (command, self.get(key)) {
            (None, Some(_)) => self.remove(key),
            (_, Some(at)) => self.bindings[at] = new,
            (_, None) => self.bindings.insert(0, new),
        }
    }

    /// C: cmd.c:cmdbind_remove()
    fn remove(&mut self, key: u8) {
        if let Some(at) = self.get(key) {
            self.bindings.remove(at);
        }
    }

    /// Swaps what two keys do, if both do something.
    /// C: cmd.c:cmdbind_swapkeys()
    fn swap(&mut self, first: u8, second: u8) {
        if let (Some(a), Some(b)) = (self.get(first), self.get(second)) {
            self.bindings[a].key = second;
            self.bindings[b].key = first;
        }
    }

    /// Binds `key` to the command named `name`.
    fn bind_default(&mut self, key: u8, name: &str) {
        self.add(key, find_command(|command| command.name == name), false);
    }

    /// Binds `key` to the first command with function `function`.
    /// C: cmd.c:bind_key_fn()
    fn bind_function(&mut self, key: u8, function: u16) {
        if let Some(at) = find_command(|command| command.function == function) {
            self.add(key, Some(at), false);
        }
    }

    /// Gives `key` the meaning called `name` in prompts.
    /// C: cmd.c:bind_specialkey()
    pub(crate) fn bind_special_key(&mut self, key: u8, name: &str) -> bool {
        let found = SPECIAL_KEYS
            .iter()
            .position(|&(_, known)| known == Some(name));
        if let Some(at) = found {
            self.special_keys[at] = key;
        }
        found.is_some()
    }

    /// The default bindings.
    /// C: cmd.c:commands_init()
    fn init_commands(&mut self) {
        for (at, command) in EXTCMDLIST.iter().enumerate() {
            if command.key != 0 {
                self.add(command.key, Some(at), false);
            }
        }
        let named = |name| EXTCMDLIST.iter().position(|command| command.name == name);
        self.mouse_buttons = [named("therecmdmenu"), named("clicklook")];
        // For number_pad.
        self.bind_default(ctrl(b'l'), "redraw");
        self.bind_default(b'h', "help");
        self.bind_default(b'j', "jump");
        self.bind_default(b'k', "kick");
        self.bind_default(b'l', "loot");
        self.bind_default(ctrl(b'n'), "annotate");
        self.bind_default(b'N', "name");
        self.bind_default(b'u', "untrap");
        self.bind_default(b'5', "run");
        self.bind_default(meta(b'5'), "rush");
        self.bind_default(b'-', "fight");
        // Alt keys.
        self.bind_default(meta(b'O'), "overview");
        self.bind_default(meta(b'2'), "twoweapon");
        self.bind_default(meta(b'N'), "name");
    }

    /// The key for function `function`: a printable one if there is any,
    /// space only as a last resort, or 0.
    /// C: cmd.c:cmd_from_func()
    pub(crate) fn command_by_function(&self, function: u16) -> u8 {
        let fight = command_function("fight");
        let runs = |bind: &KeyBinding| {
            bind.command
                .is_some_and(|at| command_info(at).function == function)
        };
        let mut result = 0;
        for bind in &self.bindings {
            let key = bind.key;
            // Space comes last; digits (and '-' for fighting) only with
            // number_pad.
            if key == b' ' {
                continue;
            }
            if (key.is_ascii_digit() || (key == b'-' && function == fight)) && !self.num_pad {
                continue;
            }
            if runs(bind) {
                if (b' '..=b'~').contains(&key) {
                    return key;
                }
                result = key;
            }
        }
        if let Some(at) = self.get(b' ')
            && runs(&self.bindings[at])
        {
            return b' ';
        }
        result
    }

    /// Whether command `command` is completed when the player starts typing
    /// its name.
    pub(crate) fn completes(&self, command: usize) -> bool {
        let known = self.completions.iter().find(|c| c.command == command);
        known.map_or(command_info(command).flags & AUTOCOMPLETE != 0, |c| {
            c.completes
        })
    }

    /// C: cmd.c:parseautocomplete()
    fn set_completion(&mut self, command: usize, completes: bool) {
        let before = self.completes(command);
        let at = self.completions.iter().position(|c| c.command == command);
        let at = at.unwrap_or_else(|| {
            self.completions.push(Completion {
                command,
                completes,
                changed: false,
            });
            self.completions.len() - 1
        });
        let completion = &mut self.completions[at];
        // Two changes are none.
        completion.changed ^= before != completes;
        completion.completes = completes;
    }

    /// Whether the player changed if `command` is completed.
    fn completion_changed(&self, command: usize) -> bool {
        let mut known = self.completions.iter();
        known.any(|c| c.command == command && c.changed)
    }

    /// The statements that bind keys as they are now, for those that are not
    /// as they are by default.
    /// C: cmd.c:get_changed_key_binds()
    fn changes(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for bind in &self.bindings {
            let Some(command) = bind.command.map(command_info) else {
                continue;
            };
            if !bind.by_player || command.key == bind.key {
                continue;
            }
            let mut line = format!("BIND={}:{}", key_text(bind.key), command.name);
            if command.flags & TAKES_PARAMETER != 0 {
                let _ = write!(line, "({})", bind.parameter.as_deref().unwrap_or("(null)"));
            }
            lines.push(line);
        }
        for command in &EXTCMDLIST {
            if command.key != 0 && self.get(command.key).is_none() {
                lines.push(format!("BIND={}:nothing", key_text(command.key)));
            }
        }
        lines
    }

    /// How many keys are not bound as they are by default.
    /// C: cmd.c:count_bind_keys()
    pub(crate) fn bound_by_player(&self) -> usize {
        self.changes().len()
    }
}

impl Game {
    /// Sets up the key bindings: at the start (`initial`) the defaults, and
    /// then the movement keys, which depend on the number_pad options.
    /// C: cmd.c:reset_commands()
    pub(crate) fn reset_commands(&mut self, initial: bool) {
        let num_pad = self.options.instance_flags.num_pad;
        let mode = self.options.instance_flags.num_pad_mode;
        let keys = &mut self.options.key_bindings;
        if initial {
            (keys.num_pad, keys.swap_yz) = (false, false);
            (keys.phone_layout, keys.hack_compatible) = (false, false);
            keys.special_keys = SPECIAL_KEYS.map(|(key, _)| key);
            keys.init_commands();
        } else {
            for (key, command) in std::mem::take(&mut keys.replaced) {
                keys.add(key, command, false);
            }
            keys.num_pad = num_pad;
            // For QWERTZ keyboards.
            let swap_yz = mode & 1 != 0 && !num_pad;
            if std::mem::replace(&mut keys.swap_yz, swap_yz) != swap_yz {
                for y in [
                    b'y',
                    b'Y',
                    ctrl(b'y'),
                    meta(b'y'),
                    meta(b'Y'),
                    meta(ctrl(b'y')),
                ] {
                    keys.swap(y, y + 1);
                }
            }
            // As the first PC version had it.
            let hack_compatible = mode & 1 != 0 && num_pad;
            if std::mem::replace(&mut keys.hack_compatible, hack_compatible) != hack_compatible {
                if hack_compatible {
                    keys.bind_default(meta(b'0'), "inventtype");
                } else {
                    keys.remove(meta(b'0'));
                }
            }
            let phone_layout = mode & 2 != 0 && num_pad;
            if std::mem::replace(&mut keys.phone_layout, phone_layout) != phone_layout {
                for digit in b'1'..=b'3' {
                    keys.swap(digit, digit + 6);
                    keys.swap(meta(digit), meta(digit + 6));
                }
            }
        }
        keys.direction_keys = match (keys.num_pad, keys.swap_yz, keys.phone_layout) {
            (false, false, _) => b"hykulnjb><",
            (false, true, _) => b"hzkulnjb><",
            (true, _, false) => b"47896321><",
            (true, _, true) => b"41236987><",
        };
        // Remember what the movement keys replace. With number_pad, C looks at
        // each meta key twice, and forgets its command the second time (UB-095,
        // bug-compatible with C).
        for direction in 0..N_DIRS {
            for mode in [MV_WALK, MV_RUN, MV_RUSH] {
                let key = movement_key(keys.direction_keys[direction], mode, keys.num_pad);
                let command = keys.command_of(key);
                keys.replaced.push((key, command));
                keys.remove(key);
            }
        }
        for (direction, commands) in MOVE_CMDS.iter().enumerate().take(N_DIRS) {
            for mode in [MV_WALK, MV_RUN, MV_RUSH] {
                if mode == MV_RUSH && keys.num_pad {
                    continue;
                }
                let key = movement_key(keys.direction_keys[direction], mode, keys.num_pad);
                keys.bind_function(key, command_function(commands[mode]));
            }
        }
        self.update_rest_on_space();
    }

    /// Binds space to waiting if `rest_on_space` is on, else to what it
    /// was before.
    /// C: cmd.c:update_rest_on_space()
    pub(crate) fn update_rest_on_space(&mut self) {
        let keys = &mut self.options.key_bindings;
        if let Some(at) = keys.get(b' ')
            && keys.bindings[at].command != Some(REST_ON_SPACE_INDEX)
        {
            keys.space_command_without_rest = keys.bindings[at].command;
        }
        let command = if self.flags.rest_on_space {
            Some(REST_ON_SPACE_INDEX)
        } else {
            keys.space_command_without_rest
        };
        keys.add(b' ', command, false);
    }

    /// Binds `key` to the command that `text` names, perhaps with a parameter
    /// in parentheses, or to nothing. False if there is no such command.
    /// C: cmd.c:bind_key()
    pub(crate) fn bind_key(&mut self, key: u8, text: &str, by_player: bool) -> bool {
        if text.eq_ignore_ascii_case("nothing") {
            self.options.key_bindings.remove(key);
            return true;
        }
        let parentheses = text
            .find('(')
            .and_then(|start| Some((start, text.rfind(')').filter(|&end| end > start)?)));
        let (name, parameter) = match parentheses {
            Some((start, end)) => (&text[..start], Some(&text[start + 1..end])),
            None => (text, None),
        };
        let Some(at) = find_command(|command| command.name.eq_ignore_ascii_case(name)) else {
            return false;
        };
        self.options.key_bindings.add(key, Some(at), by_player);
        if command_info(at).flags & TAKES_PARAMETER == 0 {
            if parameter.is_some_and(|parameter| !parameter.is_empty()) {
                self.config_error(&format!("'{name}' does not take a parameter"));
            }
            return true;
        }
        match parameter {
            None => self.config_error(&format!("'{name}' requires a parameter")),
            Some("") => self.config_error("Required parameter cannot be empty"),
            Some(parameter) => {
                let most = parameter.floor_char_boundary(30);
                if let Some(bound) = self.options.key_bindings.get(key) {
                    let parameter = parameter[..most].to_owned();
                    self.options.key_bindings.bindings[bound].parameter = Some(parameter);
                }
            }
        }
        true
    }

    /// Binds mouse button `button` to the command named `name`, or to nothing.
    /// C: cmd.c:bind_mousebtn()
    pub(crate) fn bind_mouse_button(&mut self, button: usize, name: &str) -> bool {
        if name.eq_ignore_ascii_case("nothing") {
            self.options.key_bindings.mouse_buttons[button - 1] = None;
            return true;
        }
        let found = EXTCMDLIST.iter().position(|command| {
            command.name.eq_ignore_ascii_case(name) && command.flags & FOR_MOUSE != 0
        });
        if found.is_some() {
            self.options.key_bindings.mouse_buttons[button - 1] = found;
        }
        found.is_some()
    }

    /// The key bindings that are not as they are by default, as statements of
    /// a configuration file.
    /// C: cmd.c:get_changed_key_binds()
    pub(crate) fn changed_key_bindings(&self) -> String {
        let lines = self.options.key_bindings.changes().into_iter();
        lines.map(|line| line + "\n").collect()
    }

    /// Asks what to bind, until the player has enough.
    /// C: cmd.c:handler_rebind_keys()
    pub(crate) fn edit_key_bindings(&mut self) {
        loop {
            let mut choices = vec![
                MenuChoice::new(0, "bind key to a command"),
                MenuChoice::new(0, "bind command to a key"),
            ];
            if self.options.key_bindings.bound_by_player() != 0 {
                choices.push(MenuChoice::new(0, "view changed key binds"));
            }
            let picks = self.choose_from_menu(&choices, "Do what?", PICK_ONE);
            match picks.as_deref() {
                Some([0, ..]) => self.add_key_binding(true),
                Some([1, ..]) => self.add_key_binding(false),
                Some([_, ..]) => {
                    let window = self.window.create_window(WindowKind::Text);
                    for line in self.options.key_bindings.changes() {
                        self.window.put_string(window, TextAttribute::NONE, &line);
                    }
                    self.window.display_window(window, true);
                    self.destroy_window(window);
                }
                _ => return,
            }
        }
    }

    /// Asks for a key to bind; `None` if the player gives up.
    /// C: cmd.c:pgetchar()
    fn ask_key_to_bind(&mut self) -> Option<u8> {
        self.print_message("Bind which key? ");
        let key = self.read_raw_key();
        (key != 0 && key != 0x1b).then_some(key)
    }

    /// Asks for a key and a command, in that order if `key_first`, and binds
    /// the key to the command.
    /// C: cmd.c:handler_rebind_keys_add()
    fn add_key_binding(&mut self, key_first: bool) {
        let mut key = None;
        if key_first {
            key = self.ask_key_to_bind();
            if key.is_none() {
                return;
            }
        }
        let bound = key.map(|key| {
            let name = key_text(key);
            match self.options.key_bindings.command_of(key) {
                Some(at) => {
                    let command = command_info(at).name;
                    format!("Key '{name}' is currently bound to \"{command}\".")
                }
                None => format!("Key '{name}' is not bound to anything."),
            }
        });
        let unavailable = MOVEMENTCMD | INTERNALCMD | CMD_NOT_AVAILABLE;
        let commands: Vec<usize> = (0..EXTCMDLIST.len())
            .filter(|&at| EXTCMDLIST[at].flags & unavailable == 0)
            .collect();
        let texts: Vec<String> = commands
            .iter()
            .map(|&at| {
                let command = &EXTCMDLIST[at];
                let description = command.description.unwrap_or("(null)");
                format!("{}: {description}", command.name)
            })
            .collect();
        let mut choices = Vec::new();
        if let Some(bound) = &bound {
            choices.push(MenuChoice::text(bound));
            choices.push(MenuChoice::text(""));
        }
        let nothing = choices.len();
        choices.push(MenuChoice::new(0, "nothing: unbind the key"));
        choices.push(MenuChoice::text(""));
        choices.extend(texts.iter().map(|text| MenuChoice::new(0, text)));
        let prompt = match key {
            Some(key) => format!("Bind '{}' to what command?", key_text(key)),
            None => "Bind what command?".to_owned(),
        };
        let picks = self.choose_from_menu(&choices, &prompt, PICK_ONE);
        let Some(line) = picks.and_then(|picks| picks.first().copied()) else {
            return;
        };
        let command = line.checked_sub(nothing + 2).map(|at| commands[at]);
        // C adds the name to a buffer that it did not clear (UB-096); here the
        // buffer is empty.
        let text = match command.map(command_info) {
            None => "nothing".to_owned(),
            Some(command) if command.flags & TAKES_PARAMETER != 0 => {
                let query = format!("Command {} requires a parameter:", command.name);
                let parameter = self.ask_line(&query);
                let parameter = crate::interface::colors::collapsed(&parameter);
                format!("{}({parameter})", command.name)
            }
            Some(command) => command.name.to_owned(),
        };
        let Some(key) = key.or_else(|| self.ask_key_to_bind()) else {
            return;
        };
        let name = key_text(key);
        let before = self.options.key_bindings.get(key);
        let before = before.map(|at| self.options.key_bindings.bindings[at].command);
        if !self.bind_key(key, &text, true) {
            self.print_message("Key binding failed?!");
            return;
        }
        match before {
            // C compares the old binding after changing it in place, so that it
            // is silent unless the key is unbound (UB-096, bug-compatible with
            // C).
            Some(old) if command.is_none() => {
                let old = old.map_or("(null)", |at| command_info(at).name);
                self.print_message(&format!(
                    "Changed key '{name}' from \"{old}\" to \"{text}\"."
                ));
            }
            Some(_) => {}
            None => self.print_message(&format!("Bound key '{name}' to \"{text}\".")),
        }
    }

    /// Reads which commands complete, `name` or `!name`, with commas between,
    /// the last first; `completes` is what a name without "!" means.
    /// C: cmd.c:parseautocomplete()
    pub(crate) fn parse_completions(&mut self, text: &str, completes: bool) {
        let mut text = text;
        if let Some(at) = text.find(',').or_else(|| text.find(':')) {
            self.parse_completions(&text[at + 1..], completes);
            text = &text[..at];
        }
        let space = [' ', '\t'];
        let name = text.trim_matches(space);
        if name.is_empty() {
            return;
        }
        let (name, completes) = match name.strip_prefix('!') {
            Some(name) => (name.trim_matches(space), !completes),
            None => (name, completes),
        };
        match EXTCMDLIST.iter().position(|command| command.name == name) {
            Some(at) => self.options.key_bindings.set_completion(at, completes),
            None => {
                self.raw_print_message(&format!(
                    "Bad autocomplete: invalid extended command '{name}'."
                ));
                self.window.wait_synch();
            }
        }
    }

    /// Asks which commands complete.
    /// C: cmd.c:handler_change_autocompletions()
    pub(crate) fn edit_completions(&mut self) {
        let commands: Vec<usize> = (0..EXTCMDLIST.len())
            .filter(|&at| {
                let command = &EXTCMDLIST[at];
                command.flags & (INTERNALCMD | CMD_NOT_AVAILABLE) == 0 && command.name.len() >= 2
            })
            .collect();
        let texts: Vec<String> = commands
            .iter()
            .map(|&at| {
                let command = &EXTCMDLIST[at];
                let mark = if self.options.key_bindings.completion_changed(at) {
                    '*'
                } else {
                    ' '
                };
                let description = command.description.unwrap_or("(null)");
                format!("{mark} {}: {description}", command.name)
            })
            .collect();
        let choices: Vec<_> = commands
            .iter()
            .zip(&texts)
            .map(|(&at, text)| MenuChoice {
                selected: self.options.key_bindings.completes(at),
                ..MenuChoice::new(0, text)
            })
            .collect();
        let (window, picks) =
            self.open_choice_menu(&choices, "Which commands autocomplete?", PICK_ANY);
        if let Some(picks) = picks {
            for (line, &at) in commands.iter().enumerate() {
                self.options
                    .key_bindings
                    .set_completion(at, picks.contains(&line));
            }
        }
        self.destroy_window(window);
    }

    /// C: cmd.c:count_autocompletions()
    pub(crate) fn changed_completion_count(&self) -> usize {
        let keys = &self.options.key_bindings;
        keys.completions.iter().filter(|c| c.changed).count()
    }

    /// Which commands complete, where the player changed it, as statements of
    /// a configuration file.
    /// C: cmd.c:all_options_autocomplete()
    pub(crate) fn completion_settings(&self) -> String {
        let mut text = String::new();
        for (at, command) in EXTCMDLIST.iter().enumerate() {
            if self.options.key_bindings.completion_changed(at) {
                let not = if self.options.key_bindings.completes(at) {
                    ""
                } else {
                    "!"
                };
                let _ = writeln!(text, "AUTOCOMPLETE={not}{}", command.name);
            }
        }
        text
    }

    /// The key for the command named `command_name`, as shown to the player,
    /// or `#command_name` if no key runs it; empty if there is no such
    /// command.
    /// C: cmd.c:cmd_from_ecname()
    pub fn command_by_name(&self, command_name: &str) -> String {
        let Some(command) = EXTCMDLIST.iter().find(|e| e.name == command_name) else {
            return String::new();
        };
        match self
            .options
            .key_bindings
            .command_by_function(command.function)
        {
            0 => format!("#{command_name}"),
            key => visible_control(key),
        }
    }
}

/// The key that moves in the direction of `key` in way `mode`.
fn movement_key(key: u8, mode: usize, num_pad: bool) -> u8 {
    match mode {
        MV_WALK => key,
        _ if num_pad => meta(key),
        MV_RUN => nethack_data::support::util::upper_char(key),
        _ => ctrl(key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Game {
        let mut game = Game::new(1, 1);
        game.reset_commands(true);
        game
    }

    fn command(game: &Game, key: u8) -> Option<&'static str> {
        game.options
            .key_bindings
            .command_of(key)
            .map(|at| command_info(at).name)
    }

    #[test]
    fn number_pad_moves_and_gives_the_letters_back() {
        let mut game = game();
        assert_eq!(command(&game, b'k'), Some("movenorth"));
        assert_eq!(command(&game, meta(b'2')), Some("twoweapon"));
        game.options.instance_flags.num_pad = true;
        game.reset_commands(false);
        assert_eq!(command(&game, b'k'), Some("kick"));
        assert_eq!(command(&game, b'8'), Some("movenorth"));
        assert_eq!(command(&game, meta(b'8')), Some("runnorth"));
        game.options.instance_flags.num_pad = false;
        game.reset_commands(false);
        assert_eq!(command(&game, b'k'), Some("movenorth"));
        // UB-095: the second look at the key found no command.
        assert_eq!(command(&game, meta(b'2')), None);
    }

    #[test]
    fn space_waits_if_the_player_wants_that() {
        let mut game = game();
        assert_eq!(command(&game, b' '), None);
        game.flags.rest_on_space = true;
        game.update_rest_on_space();
        assert_eq!(command(&game, b' '), Some("wait"));
        game.flags.rest_on_space = false;
        game.update_rest_on_space();
        assert_eq!(command(&game, b' '), None);
    }

    #[test]
    fn changed_bindings_are_statements() {
        let mut game = game();
        assert!(game.bind_key(b'9', "Kick", true));
        assert!(game.bind_key(b'?', "nothing", true));
        assert!(!game.bind_key(b'9', "dance", true));
        assert_eq!(game.changed_key_bindings(), "BIND=9:kick\nBIND=?:nothing\n");
        game.parse_completions("!untrap,zap", true);
        assert_eq!(
            game.completion_settings(),
            "AUTOCOMPLETE=!untrap\nAUTOCOMPLETE=zap\n"
        );
        assert_eq!(game.changed_completion_count(), 2);
    }
}
