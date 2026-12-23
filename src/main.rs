//! NetHack on a text terminal.

fn main() {
    nethack_rs::program::program_start::run(std::env::args().collect());
}
