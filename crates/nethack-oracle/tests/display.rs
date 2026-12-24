//! The glyph map and the symbols shown match C: after a new game's
//! `reset_glyph_map()`, and on the Rogue level with its symbol set.

use std::path::Path;

use nethack_data::tables::ids::MAX_GLYPH;
use nethack_oracle::Oracle;
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::display::GlyphMapTrigger;
use nethack_rs::display::symbols::{GraphicsSet, SYM_MAX};
use nethack_rs::game::Game;
use nethack_verification::oracle_startup::OracleOptions;

unsafe extern "C" {
    /// `display.c`'s glyph map, which no header declares.
    static glyphmap: [c::glyph_map_entry; MAX_GLYPH as usize];
}

fn assert_same_glyphmap(game: &Game, context: &str) {
    // SAFETY: the oracle owns the C globals.
    unsafe {
        let gs = &*(&raw const g::gs);
        for i in 0..SYM_MAX {
            assert_eq!(
                gs.showsyms[i], game.display.symbols.shown_symbols[i],
                "{context}: showsyms[{i}]"
            );
        }
        let map = &*(&raw const glyphmap);
        for glyph in 0..MAX_GLYPH as usize {
            let (cm, rm) = (&map[glyph], &game.display.glyph_map[glyph]);
            assert_eq!(
                cm.glyphflags, rm.glyph_flags,
                "{context}: glyph {glyph} flags"
            );
            assert_eq!(
                cm.sym.symidx,
                i32::from(rm.symbol_index),
                "{context}: glyph {glyph} symidx"
            );
            assert_eq!(
                cm.sym.color,
                i32::from(rm.color),
                "{context}: glyph {glyph} color"
            );
        }
    }
}

#[test]
fn glyphmap_matches_c() {
    let mut oracle = Oracle::new();
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    for seed in 1..=5 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.new_game_prelude(data_dir, false)
            .expect("Rust newgame");
        let context = format!("seed {seed}");
        // SAFETY: as above.
        unsafe {
            (*(&raw mut g::iflags)).wc_color = game.options.instance_flags.wc_color.into();
            c::init_symbols();
            c::reset_glyphmap(c::glyphmap_change_triggers_gm_levelchange);
            c::reset_glyphmap(c::glyphmap_change_triggers_gm_newgame);
        }
        game.reset_glyph_map(GlyphMapTrigger::LevelChange);
        game.reset_glyph_map(GlyphMapTrigger::NewGame);
        assert_same_glyphmap(&game, &format!("{context}, level 1"));

        // The Rogue level: its symbols, and no color.
        let rogue = game.topology.named_levels["rogue"];
        game.hero.level = rogue;
        // SAFETY: as above.
        unsafe {
            let u = &mut *(&raw mut g::u);
            u.uz.dnum = rogue.dungeon;
            u.uz.dlevel = rogue.level;
            c::assign_graphics(1);
            c::reset_glyphmap(c::glyphmap_change_triggers_gm_levelchange);
        }
        game.assign_graphics(GraphicsSet::Rogue);
        game.reset_glyph_map(GlyphMapTrigger::LevelChange);
        assert_same_glyphmap(&game, &format!("{context}, Rogue level"));

        // And back.
        game.hero.level.level = 1;
        // SAFETY: as above.
        unsafe {
            (*(&raw mut g::u)).uz.dlevel = 1;
            c::assign_graphics(0);
            c::reset_glyphmap(c::glyphmap_change_triggers_gm_levelchange);
        }
        game.assign_graphics(GraphicsSet::Primary);
        game.reset_glyph_map(GlyphMapTrigger::LevelChange);
        assert_same_glyphmap(&game, &format!("{context}, back on level 1"));
    }
}
