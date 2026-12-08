use std::fmt::Write as _;
use std::path::PathBuf;

use nethack_rs::startup::StartupOptions;
use nethack_rs::window::{HeadlessWindowPort, WindowEvent};

/// Plays a keystroke script as far as the port can run a game, and writes
/// the window trace (`trace.jsonl`), the RNG trace (`rng.txt`) and the state
/// lines (`state.jsonl`) in the C shim oracle's formats, for
/// `just replay-compare`.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str =
        "usage: replay [--seed N] [--role R] [--race R] [--gender G] [--align A] SCRIPT OUTPUT_DIR";
    let mut args = std::env::args().skip(1).peekable();
    // The same seed and role options as the C oracle's.
    let options = StartupOptions::from_args(&mut args)?;
    let script = std::fs::read(args.next().ok_or(USAGE)?)?;
    let output = PathBuf::from(args.next().ok_or(USAGE)?);

    let mut port = HeadlessWindowPort::new();
    port.push_input(&script);
    let events = port.event_log();
    let mut game = options.game();
    game.window = Box::new(port);
    game.rng.start_trace();
    // C's Unix startup before newgame(), as far as it is ported.
    game.init_sound_disp_gamewindows();
    // The oracle's fixed seed is C's strong seed: mklev() reseeds from it.
    game.newgame(
        std::path::Path::new(nethack_rs::REFERENCE_DAT_DIR),
        false,
        Some(options.seed),
    )?;
    game.moveloop_preamble(false);
    game.moveloop_core_to_input();
    // The game now asks for its first command: the shim oracle writes a
    // state line each time it is asked for input, and with no more input
    // ends there. Playing the script's keys is Phase 7.
    let state = state_line(&game, 0);

    let mut trace = String::new();
    for (seq, event) in events.borrow().iter().enumerate() {
        writeln!(trace, "{}", shim_event(seq, event))?;
    }
    std::fs::write(output.join("trace.jsonl"), trace)?;

    std::fs::write(output.join("rng.txt"), game.rng.take_trace_text())?;
    std::fs::write(output.join("state.jsonl"), state)?;
    Ok(())
}

/// The shim oracle's state line (`dump_state()` in `oracle/shim_oracle.c`)
/// when input number `input` is asked for.
fn state_line(game: &nethack_rs::game::Game, input: usize) -> String {
    let h = &game.hero;
    format!(
        "{{\"input\":{input},\"moves\":{},\"ux\":{},\"uy\":{},\"uz\":[{},{}],\"uhp\":{},\"uhpmax\":{}}}\n",
        game.moves, h.position.x, h.position.y, h.level.dungeon, h.level.level, h.uhp, h.uhpmax
    )
}

/// One event in the shim oracle's JSON-lines format (`window_callback()` in
/// `oracle/shim_oracle.c`).
fn shim_event(seq: usize, event: &WindowEvent) -> String {
    let fields = match event {
        WindowEvent::Create { id, kind } => format!(
            "\"shim_create_nhwindow\",\"window_type\":{},\"id\":{}",
            *kind as i32,
            id.as_raw()
        ),
        WindowEvent::Display { id, blocking } => format!(
            "\"shim_display_nhwindow\",\"id\":{},\"blocking\":{}",
            id.as_raw(),
            u8::from(*blocking)
        ),
        // The shim records these without their arguments.
        WindowEvent::Destroy { .. } => "\"shim_destroy_nhwindow\"".to_owned(),
        WindowEvent::Clear { .. } => "\"shim_clear_nhwindow\"".to_owned(),
        WindowEvent::Curs { .. } => "\"shim_curs\"".to_owned(),
        WindowEvent::StatusInit => "\"shim_status_init\"".to_owned(),
        WindowEvent::StartMenu { .. } => "\"shim_start_menu\"".to_owned(),
        WindowEvent::EndMenu { .. } => "\"shim_end_menu\"".to_owned(),
        WindowEvent::Ctrl { .. } => "\"shim_ctrl_nhwindow\"".to_owned(),
        WindowEvent::Cliparound { .. } => "\"shim_cliparound\"".to_owned(),
        WindowEvent::PrintGlyph {
            id,
            x,
            y,
            glyph,
            ttychar,
        } => format!(
            "\"shim_print_glyph\",\"id\":{},\"x\":{x},\"y\":{y},\"glyph\":{glyph},\"ttychar\":{ttychar}",
            id.as_raw()
        ),
        WindowEvent::PutString {
            id,
            attribute,
            text,
        } => format!(
            "\"shim_putstr\",\"id\":{},\"attr\":{},\"text\":{}",
            id.as_raw(),
            *attribute as i32,
            json_string(text)
        ),
    };
    format!("{{\"seq\":{seq},\"event\":{fields}}}")
}

/// A JSON string escaped like the shim's `json_string()`.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' || c == '\u{7f}' => {
                write!(out, "\\u{:04x}", c as u32).expect("writing to a String");
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_rs::window::{TextAttribute, WindowKind, WindowPort};

    #[test]
    fn events_match_shim_trace_lines() {
        // Lines from a shim oracle trace of a new game.
        let mut port = HeadlessWindowPort::new();
        let message = port.create_window(WindowKind::Message);
        port.display_window(message, false);
        port.destroy_window(message);
        for kind in [WindowKind::Status, WindowKind::Map] {
            port.create_window(kind);
        }
        let text = port.create_window(WindowKind::Text);
        port.put_string(
            text,
            TextAttribute::None,
            "It is written in the Book of Quetzalcoatl:",
        );
        let events = port.take_events();

        assert_eq!(
            shim_event(1, &events[0]),
            r#"{"seq":1,"event":"shim_create_nhwindow","window_type":1,"id":0}"#
        );
        assert_eq!(
            shim_event(8, &events[1]),
            r#"{"seq":8,"event":"shim_display_nhwindow","id":0,"blocking":0}"#
        );
        assert_eq!(
            shim_event(136, &events[2]),
            r#"{"seq":136,"event":"shim_destroy_nhwindow"}"#
        );
        assert_eq!(
            shim_event(118, &events[6]),
            r#"{"seq":118,"event":"shim_putstr","id":3,"attr":0,"text":"It is written in the Book of Quetzalcoatl:"}"#
        );
    }

    #[test]
    fn strings_are_escaped_like_the_shim() {
        assert_eq!(
            json_string("a\"b\\c\u{8}\u{c}\n\r\t\u{1}\u{7f}é"),
            r#""a\"b\\c\b\f\n\r\t\u0001\u007fé""#
        );
    }
}
