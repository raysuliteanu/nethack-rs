//! Commands and their key bindings. Only the default bindings are made so
//! far, for level scripts that name a command's key (`nh.eckey()`); the
//! dispatch and the binding options come with the move loop.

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
fn func_of(name: &str) -> u16 {
    EXTCMDLIST
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no command {name}"))
        .func
}

impl Cmd {
    /// C: cmd.c:cmdbind_get()
    fn get(&self, key: u8) -> Option<usize> {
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
    fn cmd_from_func(&self, func: u16) -> u8 {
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
