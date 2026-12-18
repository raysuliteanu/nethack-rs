//! NetHack on a text terminal.

fn main() {
    nethack_rs::program_start::run(std::env::args().collect());
}
