//! NetHack on a text terminal.

fn main() {
    nethack_rs::program::command_line::run(std::env::args().collect(), |map| {
        Box::new(nethack_tty::TerminalWindowPort::new(map))
    });
}
