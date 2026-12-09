//! Commands and their key bindings: the default bindings, and reading and
//! running the commands that take no game time. Counts, prefixes,
//! movement and the binding options come with the move loop (Phase 7.1).

use crate::game::Game;
use crate::tables::{EXTCMDLIST, ExtCmd};

/// C `INTERNALCMD`: a command no key may be bound to.
const INTERNALCMD: u32 = 0x0040;

/// C `C(c)`: the control key for `c`.
const fn ctrl(c: u8) -> u8 {
    0x1f & c
}

/// C `M(c)`: the meta key for `c`.
const fn meta(c: u8) -> u8 {
    0x80 | c
}

/// One key's binding; the original C type is `struct Cmd_bind`. C also
/// keeps a parameter for commands that take one and whether the player
/// bound it, which only binding options set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CmdBind {
    pub key: u8,
    /// The command's index in `EXTCMDLIST`; `None` for a key bound to no
    /// command, as space is while `rest_on_space` is off.
    pub cmd: Option<usize>,
}

/// The key bindings; the original C type is `struct cmd`. C's other
/// fields (special keys, `number_pad` variants, the extended command
/// key) come with the options and commands that use them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Cmd {
    /// C `cmdbinds`, newest first.
    pub binds: Vec<CmdBind>,
    /// C `num_pad`.
    pub num_pad: bool,
    /// C `dirchars`: the keys for the ten directions.
    pub dirchars: &'static [u8],
    /// C `update_rest_on_space()`'s `unrestonspace`: space's command
    /// while `rest_on_space` is off.
    unrestonspace: Option<usize>,
}

/// The commands for moving in each direction (C `dirchars` order), by
/// walking, running and rushing; up and down have only one.
/// C `cmd.c:move_funcs[][]`
const MOVE_CMDS: [[&str; 3]; 10] = [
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
pub(crate) fn func_of(name: &str) -> u16 {
    EXTCMDLIST
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no command {name}"))
        .func
}

impl Cmd {
    /// C: cmd.c:cmdbind_get()
    pub(crate) fn get(&self, key: u8) -> Option<usize> {
        if key == 0 {
            return None;
        }
        self.binds.iter().position(|b| b.key == key)
    }

    /// Binds `key` to command `extcmd`, in place if it is bound already.
    /// C: cmd.c:cmdbind_add()
    fn add(&mut self, key: u8, extcmd: Option<usize>) {
        if key == 0 {
            return;
        }
        let bind = self.get(key);
        match (extcmd, bind) {
            (None, Some(_)) => self.remove(key),
            (_, Some(i)) => self.binds[i].cmd = extcmd,
            (_, None) => self.binds.insert(0, CmdBind { key, cmd: extcmd }),
        }
    }

    /// C: cmd.c:cmdbind_remove()
    fn remove(&mut self, key: u8) {
        if let Some(i) = self.binds.iter().position(|b| b.key == key) {
            self.binds.remove(i);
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

    /// Binds `key` to the first command with function `func`.
    /// C: cmd.c:bind_key_fn()
    fn bind_key_fn(&mut self, key: u8, func: u16) -> bool {
        let found = EXTCMDLIST
            .iter()
            .position(|e| e.func == func && e.flags & INTERNALCMD == 0);
        if let Some(i) = found {
            self.add(key, Some(i));
        }
        found.is_some()
    }

    /// The default bindings. C also binds the mouse buttons, which are
    /// kept apart from the keys.
    /// C: cmd.c:commands_init()
    fn commands_init(&mut self) {
        for (i, extcmd) in EXTCMDLIST.iter().enumerate() {
            if extcmd.key != 0 {
                self.add(extcmd.key, Some(i));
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

    /// The key for function `func`: a printable one if there is any,
    /// space only as a last resort, or 0.
    /// C: cmd.c:cmd_from_func()
    pub(crate) fn cmd_from_func(&self, func: u16) -> u8 {
        let fight = func_of("fight");
        let mut ret = 0;
        for bind in &self.binds {
            let i = bind.key;
            // Space comes last; digits (and '-' for fighting) only with
            // number_pad.
            if i == b' ' {
                continue;
            }
            if (i.is_ascii_digit() || (i == b'-' && func == fight)) && !self.num_pad {
                continue;
            }
            if bind.cmd.is_some_and(|c| EXTCMDLIST[c].func == func) {
                if (b' '..=b'~').contains(&i) {
                    return i;
                }
                ret = i;
            }
        }
        if let Some(b) = self.get(b' ')
            && self.binds[b]
                .cmd
                .is_some_and(|c| EXTCMDLIST[c].func == func)
        {
            return b' ';
        }
        ret
    }
}

/// How key `c` is shown: `^X` for a control key, `M-x` for a meta key.
/// C: hacklib.c:visctrl()
pub fn visctrl(c: u8) -> String {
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
    pub fn reset_commands_initial(&mut self) {
        let cmd = &mut self.cmd;
        cmd.num_pad = false;
        cmd.commands_init();
        // C `sdir`: without number_pad or swap_yz.
        cmd.dirchars = b"hykulnjb><";
        // Movement keys replace whatever the defaults bound them to.
        for dir in 0..MOVE_CMDS.len() {
            for mode in 0..3 {
                let mut di = cmd.dirchars[dir];
                if mode == 1 {
                    di = crate::hacklib::highc(di);
                } else if mode == 2 {
                    di = ctrl(di);
                }
                cmd.remove(di);
            }
        }
        for (i, funcs) in MOVE_CMDS.iter().enumerate() {
            let d = cmd.dirchars[i];
            cmd.bind_key_fn(d, func_of(funcs[0]));
            cmd.bind_key_fn(crate::hacklib::highc(d), func_of(funcs[1]));
            cmd.bind_key_fn(ctrl(d), func_of(funcs[2]));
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
        let cmd = &mut self.cmd;
        if let Some(b) = cmd.get(b' ') {
            cmd.unrestonspace = cmd.binds[b].cmd;
        }
        let space = cmd.unrestonspace;
        cmd.add(b' ', space);
    }

    /// The key for the command named `ecname`, as shown to the player,
    /// or `#ecname` if no key runs it; empty if there is no such
    /// command.
    /// C: cmd.c:cmd_from_ecname()
    pub fn cmd_from_ecname(&self, ecname: &str) -> String {
        let Some(extcmd) = EXTCMDLIST.iter().find(|e: &&ExtCmd| e.name == ecname) else {
            return String::new();
        };
        match self.cmd.cmd_from_func(extcmd.func) {
            0 => format!("#{ecname}"),
            key => visctrl(key),
        }
    }
}

/// C `ECMD_*`: what a command did.
pub const ECMD_OK: i32 = 0x00;
pub const ECMD_TIME: i32 = 0x01;
pub const ECMD_CANCEL: i32 = 0x02;
pub const ECMD_FAIL: i32 = 0x04;

/// C `func_tab.h` command flags.
const WIZMODECMD: u32 = 0x0004;
const PREFIXCMD: u32 = 0x0200;
const MOVEMENTCMD: u32 = 0x0400;

/// C `'\033'`, the default `NHKF_ESC` key.
const ESC: u8 = 0x1b;

impl Game {
    /// Clears the state of the command being run.
    /// C: cmd.c:reset_cmd_vars()
    pub fn reset_cmd_vars(&mut self, _reset_cmdq: bool) {
        self.context.run = 0;
        self.context.nopick = false;
        self.context.forcefight = false;
        self.context.move_ = false;
        self.context.mv = false;
        self.domove_attempting = 0;
        self.multi = 0;
        self.iflags.menu_requested = false;
        self.context.travel = false;
        self.context.travel1 = false;
        // C also frees the travel map, and with `reset_cmdq` empties the
        // command queues; nothing fills either yet (Phase 7.1).
    }

    /// Whether the hero may use command `extcmd` now, saying why not.
    /// C: cmd.c:can_do_extcmd()
    fn can_do_extcmd(&mut self, extcmd: usize) -> bool {
        assert!(
            self.nhcb_counts[crate::lua::nhcore::NHCB_CMD_BEFORE] == 0,
            "the tutorial's command callbacks are not ported yet"
        );
        let ec = &EXTCMDLIST[extcmd];
        if !self.wizard && ec.flags & WIZMODECMD != 0 {
            self.pline(&format!("Unavailable command '{}'.", ec.name));
            return false;
        }
        // C then refuses most commands to a buried hero, which nothing
        // can make the hero yet, and some to the fuzzer.
        true
    }

    /// Reads and runs one command. `key` 0 reads it; C's command queue,
    /// counts, prefixes and movement are Phase 7.1.
    /// C: cmd.c:rhack()
    pub fn rhack(&mut self, key: u8) {
        let firsttime = key == 0;
        self.iflags.menu_requested = false;
        self.context.nopick = false;
        let key = if firsttime { self.parse() } else { key };

        if key == 0 || key == 0xff || key == ESC {
            panic!("an empty or cancelled command (nhbell()) is not ported yet");
        }

        self.context.travel = false;
        self.context.travel1 = false;
        let Some(tlist) = self.cmd.get(key).and_then(|b| self.cmd.binds[b].cmd) else {
            self.pline(&format!("Unknown command '{}'.", visctrl(key)));
            self.context.move_ = false;
            self.multi = 0;
            return;
        };
        let res = if !self.can_do_extcmd(tlist) {
            self.reset_cmd_vars(true);
            ECMD_OK
        } else {
            let flags = EXTCMDLIST[tlist].flags;
            assert!(
                flags & (PREFIXCMD | MOVEMENTCMD) == 0,
                "prefix and movement commands are Phase 7.1"
            );
            // C records the command for do-again (^A) here.
            let res = self.run_extcmd(tlist);
            assert!(
                self.domove_attempting == 0,
                "movement after a prefix is Phase 7.1"
            );
            res
        };
        if res & (ECMD_CANCEL | ECMD_FAIL) != 0 {
            self.reset_cmd_vars(true);
        } else if res & (ECMD_OK | ECMD_TIME) == ECMD_OK {
            self.reset_cmd_vars(self.multi < 0);
        }
        assert!(res & ECMD_TIME == 0, "commands that take time are Phase 7");
    }

    /// Runs command `extcmd`'s function (C `ef_funct`).
    fn run_extcmd(&mut self, extcmd: usize) -> i32 {
        match EXTCMDLIST[extcmd].name {
            "look" => self.dolook(),
            "glance" => self.doquickwhatis(),
            "inventory" => self.ddoinv(),
            name => panic!("the {name} command is not ported yet"),
        }
    }

    /// Reads a command key, after any count.
    /// C: cmd.c:parse()
    fn parse(&mut self) -> u8 {
        self.iflags.in_parse = true;
        self.command_count = 0;
        self.context.move_ = true;
        self.flush_screen(true);

        assert!(!self.cmd.num_pad, "number_pad is not ported yet");
        let key = self.get_count();
        self.last_command_count = self.command_count;
        if key == ESC {
            let win = self.windows.message;
            self.window.clear_window(win);
            self.command_count = 0;
            self.last_command_count = 0;
        }
        // C keeps the last count for do-again, ^P and #, which are not
        // ported yet.
        self.multi = self.command_count;
        if self.multi != 0 {
            self.multi -= 1;
        }
        self.cmd_key = key;
        let win = self.windows.message;
        self.window.clear_window(win);
        self.iflags.in_parse = false;
        self.cmd_key
    }

    /// Reads a key, and a count typed before it into
    /// `command_count`. Typing digits is Phase 7.1.
    /// C: cmd.c:get_count()
    fn get_count(&mut self) -> u8 {
        let key = self.readchar();
        assert!(
            !key.is_ascii_digit() && key != b'\x08' && key != 0x7f,
            "command counts are Phase 7.1"
        );
        self.command_count = 0;
        key
    }

    /// Reads a key from the window port. C's `altmeta` handling and
    /// mouse clicks are not ported.
    /// C: cmd.c:readchar()
    /// C: cmd.c:readchar_core()
    pub fn readchar(&mut self) -> u8 {
        if let Some(mut hook) = self.input_hook.take() {
            hook(self);
            self.input_hook = Some(hook);
        }
        let sym = self.window.nh_poskey();
        assert!(sym != 0, "mouse clicks are not ported yet");
        sym
    }
}

/// C `xdir[]`, `ydir[]`, `zdir[]` (`decl.c`): each direction's step.
pub const XDIR: [i8; 10] = [-1, -1, 0, 1, 1, 1, 0, -1, 0, 0];
pub const YDIR: [i8; 10] = [0, -1, -1, -1, 0, 1, 1, 1, 0, 0];
pub const ZDIR: [i8; 10] = [0, 0, 0, 0, 0, 0, 0, 0, 1, -1];
/// C `N_DIRS`: the eight compass directions.
pub const N_DIRS: usize = 8;

/// C `MV_WALK`, `MV_RUN`, `MV_RUSH`, `MV_ANY` (`movecmd()` modes).
pub const MV_WALK: usize = 0;
pub const MV_RUN: usize = 1;
pub const MV_RUSH: usize = 2;
pub const MV_ANY: usize = 3;

/// The direction (C `DIR_*`) of step (`x`, `y`), if it is one.
/// C: cmd.c:xytodir()
pub fn xytodir(x: i32, y: i32) -> Option<usize> {
    (0..N_DIRS).find(|&dd| x == i32::from(XDIR[dd]) && y == i32::from(YDIR[dd]))
}

/// The name of direction `dir`.
/// C: cmd.c:directionname()
pub fn directionname(dir: Option<usize>) -> &'static str {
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
    dir.and_then(|d| DIRNAMES.get(d).copied())
        .unwrap_or("invalid")
}

impl Game {
    /// Whether key `sym` moves the hero (in way `mode`, or any way with
    /// `MV_ANY`): sets the hero's `dx`, `dy` and `dz` and returns true
    /// for a move on the level, false for up or down or no move (with
    /// `dz` cleared).
    /// C: cmd.c:movecmd()
    pub fn movecmd(&mut self, sym: u8, mode: usize) -> bool {
        let func = self
            .cmd
            .get(sym)
            .and_then(|b| self.cmd.binds[b].cmd)
            .map(|c| EXTCMDLIST[c].func);
        let d = func.and_then(|fnc| {
            (0..MOVE_CMDS.len()).rev().find(|&d| {
                let modes: &[usize] = if mode == MV_ANY {
                    &[MV_WALK, MV_RUN, MV_RUSH]
                } else {
                    &[mode]
                };
                modes.iter().any(|&m| fnc == func_of(MOVE_CMDS[d][m]))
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
