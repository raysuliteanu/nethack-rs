//! Helpers that know nothing of the game: strings, numbers and geometry, C's
//! sorting order, the calendar and regular expressions.

pub(crate) mod c_qsort;
pub mod calendar;
pub mod coord;
pub(crate) mod regular_expression;
pub mod string_util;
pub mod util;
