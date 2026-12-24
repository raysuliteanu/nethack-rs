use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use nethack_rs::game::Game;
use nethack_rs::interface::window::{HeadlessWindowPort, WindowEvent};
use nethack_rs::persistence::save_layout::SaveDescription;
use nethack_verification::oracle_startup::{self, OracleOptions};
use nethack_verification::rng_trace;

/// Plays a keystroke script as far as the port can run a game, and writes
/// the window trace (`trace.jsonl`), the RNG trace (`rng.txt`) and the state
/// lines (`state.jsonl`) in the C shim oracle's formats, for
/// `just replay-compare`. Like the shim oracle, it ends the process when
/// the game asks for a key the script does not have. If the game panics
/// (at code not ported yet), it writes the window and RNG traces so far, so
/// that they can still be compared.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: replay [--seed N] [--role R] [--race R] [--gender G] [--align A] \
         [--supplies S] [--playground DIR] SCRIPT OUTPUT_DIR";
    let mut args = std::env::args().skip(1).peekable();
    // The same seed and role options as the C oracle's.
    let options = OracleOptions::from_args(&mut args)?;
    let script = std::fs::read(args.next().ok_or(USAGE)?)?;
    let output = PathBuf::from(args.next().ok_or(USAGE)?);

    let mut port = HeadlessWindowPort::new();
    port.push_input(&script);
    port.scripted_prompts = options.prompts;
    let consumed = port.consumed();
    let events = port.event_log();
    let partial = (events.clone(), output.clone());
    // The trace starts when the RNG is seeded: the choice of a section of
    // the options file is random.
    let mut game = options.game_with_window(Box::new(port), Some(rng_trace::recorder()));

    // Like the shim's next_input(): a state line each time a key is asked
    // for, and when the script is used up, the traces and the end of the
    // run (ADR 0011).
    let states = Rc::new(RefCell::new(String::new()));
    // What the save or bones file written last holds.
    let saved = Rc::new(RefCell::new(SaveDescription::default()));
    let latest = saved.clone();
    game.interface.saved_file_hook = Some(Box::new(move |description| {
        *latest.borrow_mut() = description;
    }));
    // The hero may die first; then, like C, the run ends with the game.
    let ended = (
        events.clone(),
        output.clone(),
        states.clone(),
        saved.clone(),
    );
    game.interface.end_hook = Some(Box::new(move |game: &mut Game| {
        let (events, output, states, saved) = ended;
        let trace = window_trace(&events.borrow());
        finish(game, &output, &trace, &states.borrow(), &saved.borrow());
    }));
    let next_input = Rc::new(move |game: &mut Game| {
        // The key asked for is the next one not yet used.
        states
            .borrow_mut()
            .push_str(&state_line(game, consumed.get()));
        if consumed.get() < script.len() {
            return;
        }
        let log = events.borrow();
        let mut trace = window_trace(&log);
        writeln!(trace, "{{\"seq\":{},\"event\":\"script_end\"}}", log.len())
            .expect("writing to a String");
        finish(game, &output, &trace, &states.borrow(), &saved.borrow());
    });
    let mut supplies = options.supplies.clone();
    game.interface.input_hook = Some(Box::new(move |game: &mut Game| {
        next_input(game);
        // The supplies come when the move loop first asks for a key, not
        // inside a prompt. A key asked for while they are given goes through
        // `next_input` too, as this hook is out of the game meanwhile.
        if !game.interface.prompt_waits && game.program.state.in_move_loop && !supplies.is_empty() {
            let next_input = next_input.clone();
            game.interface.input_hook = Some(Box::new(move |game: &mut Game| next_input(game)));
            oracle_startup::give_supplies(game, &std::mem::take(&mut supplies));
        }
    }));

    let run = std::panic::AssertUnwindSafe(|| -> Result<(), Box<dyn std::error::Error>> {
        options.start(&mut game)?;
        // The input hook ends the run.
        loop {
            game.move_loop_core();
        }
    });
    match std::panic::catch_unwind(run) {
        Ok(result) => result,
        Err(panic) => {
            let (events, output) = partial;
            std::fs::write(output.join("trace.jsonl"), window_trace(&events.borrow()))?;
            std::fs::write(output.join("rng.txt"), rng_trace::take_text(&mut game.rng))?;
            std::panic::resume_unwind(panic)
        }
    }
}

/// Writes the traces in directory `output` and ends the process.
fn finish(game: &mut Game, output: &Path, trace: &str, states: &str, saved: &SaveDescription) -> ! {
    let result = std::fs::write(output.join("trace.jsonl"), trace)
        .and_then(|()| std::fs::write(output.join("rng.txt"), rng_trace::take_text(&mut game.rng)))
        .and_then(|()| std::fs::write(output.join("state.jsonl"), states))
        .and_then(|()| {
            // Which bytes of the save file, if any, to compare, and their names.
            let meaning: Vec<u8> = saved.meaning.iter().map(|&m| m as u8).collect();
            std::fs::write(output.join("saved-meaning"), meaning)?;
            let parts = saved.parts.iter();
            let parts: String = parts.map(|(at, name)| format!("{at} {name}\n")).collect();
            std::fs::write(output.join("saved-parts"), parts)
        });
    if let Err(error) = result {
        eprintln!("replay: writing the traces: {error}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

/// The window events in the shim oracle's format, one per line.
fn window_trace(log: &[WindowEvent]) -> String {
    let mut trace = String::new();
    for (index, event) in log.iter().enumerate() {
        writeln!(trace, "{}", shim_event(index, event)).expect("writing to a String");
    }
    trace
}

/// The shim oracle's state line (`dump_state()` in `oracle/shim_oracle.c`)
/// when input number `input` is asked for.
fn state_line(game: &Game, input: usize) -> String {
    let h = &game.hero;
    format!(
        "{{\"input\":{input},\"moves\":{},\"ux\":{},\"uy\":{},\"uz\":[{},{}],\"uhp\":{},\"uhpmax\":{}}}\n",
        game.clock.moves,
        h.position.x,
        h.position.y,
        h.level.dungeon,
        h.level.level,
        h.hit_points,
        h.max_hit_points
    )
}

/// One event in the shim oracle's JSON-lines format (`window_callback()` in
/// `oracle/shim_oracle.c`).
fn shim_event(index: usize, event: &WindowEvent) -> String {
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
        WindowEvent::Destroy { id } => {
            format!("\"shim_destroy_nhwindow\",\"id\":{}", id.as_raw())
        }
        WindowEvent::Clear { id } => format!("\"shim_clear_nhwindow\",\"id\":{}", id.as_raw()),
        WindowEvent::Curs { id, x, y } => {
            format!("\"shim_curs\",\"id\":{},\"x\":{x},\"y\":{y}", id.as_raw())
        }
        WindowEvent::StatusInit => "\"shim_status_init\"".to_owned(),
        WindowEvent::StartMenu { id, behavior } => format!(
            "\"shim_start_menu\",\"id\":{},\"behavior\":{behavior}",
            id.as_raw()
        ),
        WindowEvent::AddMenu {
            id,
            glyph,
            accelerator,
            group,
            attribute,
            color,
            item_flags,
            text,
        } => format!(
            "\"shim_add_menu\",\"id\":{},\"glyph\":{glyph},\"ch\":{},\"gch\":{},\"attr\":{attribute},\"clr\":{color},\"flags\":{item_flags},\"text\":{}",
            id.as_raw(),
            accelerator,
            group,
            json_string(text)
        ),
        WindowEvent::EndMenu { id, prompt } => format!(
            "\"shim_end_menu\",\"id\":{},\"prompt\":{}",
            id.as_raw(),
            prompt.as_deref().map_or("null".to_owned(), json_string)
        ),
        WindowEvent::SelectMenu { id, how, picked } => {
            let mut line = format!("\"shim_select_menu\",\"id\":{},\"how\":{how}", id.as_raw());
            if let Some(picked) = picked {
                write!(line, ",\"picked\":{picked}").expect("writing to a String");
            }
            line
        }
        WindowEvent::NhPoskey { value } => format!("\"shim_nh_poskey\",\"value\":{value}"),
        // The shim records only that it was called.
        WindowEvent::Ctrl { .. } => "\"shim_ctrl_nhwindow\"".to_owned(),
        WindowEvent::Cliparound { x, y } => format!("\"shim_cliparound\",\"x\":{x},\"y\":{y}"),
        WindowEvent::PutMsgHistory { text, restoring } => format!(
            "\"shim_putmsghistory\",\"text\":{},\"restoring\":{}",
            text.as_deref().map_or("null".to_owned(), json_string),
            u8::from(*restoring)
        ),
        WindowEvent::MarkSynch => "\"shim_mark_synch\"".to_owned(),
        WindowEvent::WaitSynch => "\"shim_wait_synch\"".to_owned(),
        WindowEvent::MessageMenu => "\"shim_message_menu\"".to_owned(),
        WindowEvent::YnFunction {
            query,
            choices,
            answer,
        } => format!(
            "\"shim_yn_function\",\"query\":{},\"choices\":{},\"answer\":{}",
            json_string(query),
            json_string(choices),
            *answer as std::ffi::c_char // As C prints it: signed on some lanes.
        ),
        WindowEvent::Getlin { prompt: None } => "\"shim_getlin\"".to_owned(),
        WindowEvent::Getlin {
            prompt: Some((query, answer)),
        } => format!(
            "\"shim_getlin\",\"query\":{},\"answer\":{}",
            json_string(query),
            json_string(answer)
        ),
        WindowEvent::GetExtCmd => "\"shim_get_ext_cmd\"".to_owned(),
        WindowEvent::DelayOutput => "\"shim_delay_output\"".to_owned(),
        WindowEvent::NumberPad => "\"shim_number_pad\"".to_owned(),
        WindowEvent::UpdateInventory => "\"shim_update_inventory\"".to_owned(),
        WindowEvent::Bell => "\"shim_nhbell\"".to_owned(),
        WindowEvent::PreviousMessage => "\"shim_doprev_message\"".to_owned(),
        WindowEvent::ShowFile { name } => {
            format!("\"shim_display_file\",\"file\":{}", json_string(name))
        }
        WindowEvent::InitNhWindows => "\"shim_init_nhwindows\"".to_owned(),
        WindowEvent::ExitNhWindows => "\"shim_exit_nhwindows\"".to_owned(),
        WindowEvent::PlayerSelection => "\"shim_player_selection\"".to_owned(),
        WindowEvent::GetNhEvent => "\"shim_get_nh_event\"".to_owned(),
        WindowEvent::RawPrint { text, bold } => {
            let name = if *bold {
                "shim_raw_print_bold"
            } else {
                "shim_raw_print"
            };
            format!("\"{name}\",\"text\":{}", json_string(text))
        }
        WindowEvent::GetMsgHistory { .. } => "\"shim_getmsghistory\"".to_owned(),
        WindowEvent::StatusUpdate {
            field,
            value,
            changed,
            percent,
            color,
        } => {
            let mut line = format!(
                "\"shim_status_update\",\"field\":{field},\"changed\":{changed},\"percent\":{percent},\"color\":{color}"
            );
            if let Some(value) = value {
                write!(line, ",\"value\":{}", json_string(value)).expect("writing to a String");
            }
            line
        }
        WindowEvent::PrintGlyph {
            id,
            x,
            y,
            glyph,
            tty_char,
        } => format!(
            "\"shim_print_glyph\",\"id\":{},\"x\":{x},\"y\":{y},\"glyph\":{glyph},\"ttychar\":{tty_char}",
            id.as_raw()
        ),
        WindowEvent::PutString {
            id,
            attribute,
            text,
        } => format!(
            "\"shim_putstr\",\"id\":{},\"attr\":{},\"text\":{}",
            id.as_raw(),
            attribute.0,
            json_string(text)
        ),
    };
    format!("{{\"seq\":{index},\"event\":{fields}}}")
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
    use nethack_rs::interface::window::{TextAttribute, WindowKind, WindowPort};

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
            TextAttribute::NONE,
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
            r#"{"seq":136,"event":"shim_destroy_nhwindow","id":0}"#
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
