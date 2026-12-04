use std::fmt::Write as _;
use std::path::Path;

use nethack_rs::dungeon::LevelAddress;
use nethack_rs::startup::StartupOptions;

/// Builds every level of the dungeon in one game, as the C oracle's
/// all-levels driver does: level 1 as C `newgame()` makes it, then each
/// other level in dungeon order as `goto_level()` makes a new one, without
/// arriving. Writes the levels in the C oracle's dump format and the RNG
/// trace with a `mklev` window per level, for `just level-sweep`.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: dump_levels [--seed N] [--role R] [--race R] [--gender G] \
                         [--align A] OUTPUT RNG_TRACE";
    let mut args = std::env::args().skip(1).peekable();
    let options = StartupOptions::from_args(&mut args)?;
    let output = args.next().ok_or(USAGE)?;
    let rng_trace = args.next().ok_or(USAGE)?;
    let data_dir = Path::new(nethack_rs::REFERENCE_DAT_DIR);
    // The oracle's fixed seed is C's strong seed: mklev() reseeds from it.
    let seed = Some(options.seed);

    let mut game = options.game();
    game.newgame(data_dir, false)?;
    game.hero.ulevel = 1;
    game.hero.ualign.type_ = 1;
    game.rng.start_trace();
    let mut dump = String::new();
    let mut trace = String::new();
    let take_trace = |game: &mut nethack_rs::game::Game, trace: &mut String| {
        writeln!(trace, "# begin mklev").expect("writing to a String");
        for draw in game.rng.take_trace() {
            writeln!(
                trace,
                "{} {} {}:{}",
                draw.bound,
                draw.result,
                draw.caller.file(),
                draw.caller.line()
            )
            .expect("writing to a String");
        }
        writeln!(trace, "# end mklev").expect("writing to a String");
        game.rng.start_trace();
    };

    let first = LevelAddress {
        dungeon: 0,
        level: 1,
    };
    game.hero.level = first;
    game.mklev(data_dir, seed)?;
    take_trace(&mut game, &mut trace);
    dump.push_str(&game.dump_level(first));
    game.u_on_upstairs();
    // What C's u_init_inventory_attrs() then sets that later levels read,
    // until Phase 5 ports it: the turn (u_init_role() starts it at 1), the
    // alignment record (newhp()) and the energy (newpw(), which the
    // tutorial reads), without its random part.
    game.moves = 1;
    game.hero.ualign.record = i32::from(game.urole.initrecord);
    let (role, race) = (game.urole.enadv, game.urace.enadv);
    assert!(
        role.inrnd == 0 && race.inrnd == 0,
        "random starting energy (u_init) is not ported yet"
    );
    game.hero.uenmax = i32::from(role.infix) + i32::from(race.infix);

    let mut levels = Vec::new();
    for (dungeon, d) in game.topology.dungeons.iter().enumerate() {
        for level in 1..=d.num_levels {
            let address = LevelAddress {
                dungeon: dungeon as i16,
                level,
            };
            // The Planes' placeholder has no level file.
            let dummy = game
                .topology
                .is_special(address)
                .is_some_and(|l| l.definition.name == "dummy");
            if address != first && !dummy {
                levels.push(address);
            }
        }
    }
    for address in levels {
        game.goto_new_level(data_dir, address, seed)?;
        take_trace(&mut game, &mut trace);
        dump.push_str(&game.dump_level(address));
    }
    std::fs::write(output, dump)?;
    std::fs::write(rng_trace, trace)?;
    Ok(())
}
