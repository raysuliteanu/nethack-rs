//! A new `Game` holds C's built-in option defaults, game context and turn
//! counter, field by field. A failure means `src/state_defaults.rs` is stale
//! or the types changed: run `just gen-tables`.

use nethack_oracle::state::{c_context, c_flags, c_iflags, c_moves, load_option_defaults};
use nethack_rs::game::Game;

#[test]
fn new_game_state_matches_c_defaults() {
    load_option_defaults();
    let game = Game::new(1, 1);
    assert_eq!(c_flags(), game.flags, "flags: C left, Rust right");
    assert_eq!(c_iflags(), game.iflags, "iflags: C left, Rust right");
    assert_eq!(c_context(), game.context, "context: C left, Rust right");
    assert_eq!(c_moves(), game.moves, "moves");
}
