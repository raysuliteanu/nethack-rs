//! The RNG trace in the C oracle's format: a recorder set on the game's RNG
//! that keeps its core draws and, as the oracle's labelled marks, the
//! game's phases.

use std::fmt::Write as _;
use std::panic::Location;

use nethack_data::rng::{GamePhase, GameRng, RngEvent, RngObserver};

/// One core RNG draw, recorded for comparison with the C oracle's trace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RngDraw {
    pub bound: i32,
    pub result: i32,
    /// The Rust call site; the C trace records the calling function instead.
    pub caller: &'static Location<'static>,
}

/// What the recorder keeps, in order.
enum Entry {
    Draw(RngDraw),
    /// A label where the C oracle's trace has one (`nhrs_rng_trace_mark()`,
    /// oracle patches 0002 and 0003), so traces can be compared a part at a
    /// time.
    Mark(&'static str),
}

#[derive(Default)]
struct Recorder(Vec<Entry>);

impl RngObserver for Recorder {
    fn observe(&mut self, event: RngEvent) {
        self.0.push(match event {
            RngEvent::Draw {
                bound,
                result,
                caller,
            } => Entry::Draw(RngDraw {
                bound,
                result,
                caller,
            }),
            RngEvent::Phase(phase) => Entry::Mark(oracle_label(phase)),
        });
    }
}

/// The label the C oracle places where the game enters or leaves `phase`.
fn oracle_label(phase: GamePhase) -> &'static str {
    match phase {
        GamePhase::NewGameBegins => "begin newgame",
        GamePhase::DungeonLayoutBegins => "begin init_dungeons",
        GamePhase::DungeonLayoutEnds => "end init_dungeons",
        GamePhase::LevelCreationBegins => "begin mklev",
        GamePhase::LevelCreationEnds => "end mklev",
    }
}

/// A recorder to set on a game's RNG; [`take`] and [`take_text`] return what
/// it recorded.
pub fn recorder() -> Box<dyn RngObserver> {
    Box::<Recorder>::default()
}

/// Records every later core draw of `rng`, like the C oracle's `RND()` trace.
/// The display stream is not recorded, as in C.
pub fn start(rng: &mut GameRng) {
    rng.set_observer(recorder());
}

/// Stops recording and returns what was recorded since [`start`]; nothing if
/// no trace was started.
fn take_entries(rng: &mut GameRng) -> Vec<Entry> {
    let Some(observer) = rng.take_observer() else {
        return Vec::new();
    };
    let observer: Box<dyn std::any::Any> = observer;
    observer
        .downcast::<Recorder>()
        .expect("only this module sets an observer on the RNG")
        .0
}

/// Stops recording and returns the draws made since [`start`].
pub fn take(rng: &mut GameRng) -> Vec<RngDraw> {
    take_entries(rng)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Draw(draw) => Some(draw),
            Entry::Mark(_) => None,
        })
        .collect()
}

/// Stops recording and returns the trace in the C oracle's format: one
/// "BOUND RESULT CALLER" line per draw, with "# LABEL" lines where the game
/// entered or left a phase.
pub fn take_text(rng: &mut GameRng) -> String {
    let mut text = String::new();
    for entry in take_entries(rng) {
        match entry {
            Entry::Draw(draw) => write_draw(&mut text, &draw),
            Entry::Mark(label) => writeln!(text, "# {label}").expect("writing to a String"),
        }
    }
    text
}

/// `draws` in the C oracle's format, without labels.
pub fn draws_text(draws: &[RngDraw]) -> String {
    let mut text = String::new();
    for draw in draws {
        write_draw(&mut text, draw);
    }
    text
}

fn write_draw(text: &mut String, draw: &RngDraw) {
    writeln!(
        text,
        "{} {} {}:{}",
        draw.bound,
        draw.result,
        draw.caller.file(),
        draw.caller.line()
    )
    .expect("writing to a String");
}
