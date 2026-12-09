//! The core's window helpers (`windows.c`): menu lines, and text with
//! encoded glyphs. The window port interface itself is in `window.rs`.

use crate::display::NO_GLYPH;
use crate::game::Game;
use crate::window::{TextAttribute, WindowId};

/// C `PICK_NONE`, `PICK_ONE`.
pub const PICK_NONE: i32 = 0;
pub const PICK_ONE: i32 = 1;

/// C `MENU_BEHAVE_STANDARD`.
pub const MENU_BEHAVE_STANDARD: u64 = 0;
/// C `NO_COLOR`.
pub const NO_COLOR: i32 = 8;
/// C `MENU_ITEMFLAGS_NONE`, `MENU_ITEMFLAGS_SKIPMENUCOLORS`.
pub const MENU_ITEMFLAGS_NONE: u32 = 0;
const MENU_ITEMFLAGS_SKIPMENUCOLORS: u32 = 4;

/// C `hexdd[]` (`decl.c`): each hex digit in both cases.
const HEXDD: &[u8] = b"00112233445566778899aAbBcCdDeEfF";

impl Game {
    /// Text that stands for `glyph` in a message, for [`Game::putmixed`].
    /// C: windows.c:encglyph()
    pub fn encglyph(&self, glyph: i32) -> String {
        format!("\\G{:04X}{:04X}", self.context.rndencode, glyph)
    }

    /// Reads the glyph after "\G" in `s`: how many hex digits it read
    /// (0 if the game's code does not match) and the glyph.
    /// C: windows.c:decode_glyph()
    fn decode_glyph(&self, s: &[u8]) -> (usize, i32) {
        let hex = |c: u8| HEXDD.iter().position(|&d| d == c).map(|p| (p / 2) as i32);
        let mut retval = 0;
        let mut rndchk = 0;
        let mut i = 0;
        while i < s.len() && i < 4 {
            let Some(d) = hex(s[i]) else { break };
            retval += 1;
            rndchk = rndchk * 16 + d;
            i += 1;
        }
        if rndchk != self.context.rndencode {
            return (0, 0);
        }
        let mut glyph = 0;
        let mut j = 0;
        while i < s.len() && j < 4 {
            let Some(d) = hex(s[i]) else { break };
            retval += 1;
            glyph = glyph * 16 + d;
            i += 1;
            j += 1;
        }
        (retval, glyph)
    }

    /// `s` with each encoded glyph replaced by its map symbol (the default
    /// symbol set's).
    /// C: windows.c:decode_mixed()
    pub fn decode_mixed(&self, s: &str) -> String {
        let s = s.as_bytes();
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            if s[i] == b'\\' {
                let save = i;
                i += 1;
                match s.get(i) {
                    Some(b'G') => {
                        let (dcount, ggv) = self.decode_glyph(&s[i + 1..]);
                        if dcount != 0 {
                            i += dcount + 1;
                            let gi = self.map_glyphinfo(0, 0, ggv, 0);
                            out.push(self.symbols.showsyms[gi.gm.symidx as usize]);
                            continue;
                        }
                        // A possible forgery: leave it as it is.
                        i = save;
                    }
                    Some(b'\\') => {}
                    None => i = save,
                    Some(_) => {}
                }
            }
            out.push(s[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Shows text that may hold encoded glyphs in window `win`.
    /// C: windows.c:genl_putmixed()
    pub fn putmixed(&mut self, win: WindowId, attr: TextAttribute, s: &str) {
        let text = self.decode_mixed(s);
        self.window.put_string(win, attr, &text);
    }

    /// Adds a heading line to menu `win`.
    /// C: windows.c:add_menu_heading()
    pub fn add_menu_heading(&mut self, win: WindowId, text: &str) {
        let (mut attr, mut color) = (
            self.iflags.menu_headings.attr,
            self.iflags.menu_headings.color,
        );
        if self.program_state.gameover {
            attr = TextAttribute::NONE.0;
            color = NO_COLOR;
        }
        self.add_menu(
            win,
            NO_GLYPH,
            0,
            0,
            attr,
            color,
            text,
            MENU_ITEMFLAGS_SKIPMENUCOLORS,
        );
    }

    /// Adds a line of text to menu `win`.
    /// C: windows.c:add_menu_str()
    pub fn add_menu_str(&mut self, win: WindowId, text: &str) {
        self.add_menu(
            win,
            NO_GLYPH,
            0,
            0,
            TextAttribute::NONE.0,
            NO_COLOR,
            text,
            MENU_ITEMFLAGS_NONE,
        );
    }

    /// Adds an item to menu `win`. The `menucolors` option's patterns
    /// are not ported, and it is off by default.
    /// C: windows.c:add_menu()
    #[allow(clippy::too_many_arguments)]
    pub fn add_menu(
        &mut self,
        win: WindowId,
        glyph: i32,
        accelerator: u8,
        group: u8,
        attr: i32,
        color: i32,
        text: &str,
        itemflags: u32,
    ) {
        assert!(
            !self.iflags.use_menu_color,
            "the menucolors option is not ported yet"
        );
        let itemflags = itemflags & !MENU_ITEMFLAGS_SKIPMENUCOLORS;
        self.window
            .add_menu(win, glyph, accelerator, group, attr, color, text, itemflags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_mixed_replaces_glyphs_with_the_right_code_only() {
        let mut game = Game::new(1, 1);
        game.reset_glyphmap(crate::display::GlyphmapTrigger::NewGame);
        game.context.rndencode = 0x1234;
        let hero = crate::tables::ids::GLYPH_MON_OFF; // a giant ant
        let enc = game.encglyph(hero);
        assert_eq!(game.decode_mixed(&format!("{enc}  x")), "a  x");
        // A wrong code is left as it is.
        assert_eq!(game.decode_mixed("\\G00000001y"), "\\G00000001y");
        // An escaped backslash becomes one; a trailing one stays.
        assert_eq!(game.decode_mixed("a\\\\b\\"), "a\\b\\");
    }
}
