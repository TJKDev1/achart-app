//! What the history says of a fill or an order's end: our words for the engine's.

use crate::books::{News, Outcome};
use crate::table::{Cell, Ink, NONE};

/// What a word of the engine's says about an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// Why it was refused, or ended if it had rested.
    Stopped,
    CutDown,
    /// How it ended, which says so by itself.
    Ended,
}

/// The engine's word for a reason (TJKDev1/achartengine#1116), what it says and how we put it.
const WORDS: [(&str, What, &str); 21] = [
    ("late", What::Stopped, "Too late"),
    ("invalid", What::Stopped, "Not valid"),
    ("too-small", What::Stopped, "Too small"),
    ("too-large", What::Stopped, "Too large"),
    ("no-cash", What::Stopped, "Too little cash"),
    ("nothing-free", What::Stopped, "Nothing free"),
    ("no-price", What::Stopped, "No price"),
    ("too-many", What::Stopped, "Too many orders"),
    ("gone", What::Stopped, "Order gone"),
    ("already-filled", What::Stopped, "Already filled"),
    ("no-account", What::Stopped, "No account"),
    ("in-use", What::Stopped, "Account in use"),
    // The exchange's own words follow.
    ("exchange", What::Stopped, ""),
    ("cut-to-cash", What::CutDown, "Cut to cash"),
    ("cut-to-free", What::CutDown, "Cut to holdings"),
    ("cancelled", What::Ended, "Cancelled"),
    ("replaced", What::Ended, "Replaced"),
    ("expired", What::Ended, "Expired"),
    ("flat", What::Ended, "Position closed"),
    ("partner-filled", What::Ended, "Other exit filled"),
    ("reset", What::Ended, "Reset"),
];

/// What `word` says and how we put it, if we know it.
fn known(word: Option<&str>) -> Option<(What, &'static str)> {
    let found = WORDS.iter().find(|(known, ..)| Some(*known) == word);
    found.map(|&(_, what, why)| (what, why))
}

/// Whether `word` says that an order was made smaller than what was asked for.
pub(crate) fn is_cut(word: &str) -> bool {
    known(Some(word)).is_some_and(|(what, _)| what == What::CutDown)
}

/// Whether `news` is that an order was refused: it never rested, and has a reason that doesn't say
/// how it ended.
pub(crate) fn is_refusal(news: &News) -> bool {
    let word = news.reason.as_deref();
    let ended = known(word).is_some_and(|(what, _)| what == What::Ended);
    let was_told = word.is_some() || news.cut.is_some();
    news.outcome == Outcome::EndedAtOnce && was_told && !ended
}

/// Whether `news` is about a new order that came to nothing, so that the size it never filled is the
/// one it was placed with. Any other end without a row before it lacks what the order had left.
pub(crate) fn is_new_order(news: &News) -> bool {
    let was_over = news.reason.as_deref() == Some("expired");
    is_refusal(news) || was_over && news.outcome == Outcome::EndedAtOnce
}

/// What the history says of `news`: what became of the order, why it was refused or cut down, and the
/// exchange's own words.
pub(crate) fn result(news: &News) -> Cell {
    let known_reason = known(news.reason.as_deref());
    let cut = known(news.cut.as_deref()).map_or("", |(_, why)| why);
    let (text, ink) = match (news.outcome, known_reason) {
        (Outcome::Untold, _) => (NONE, Ink::Muted),
        (Outcome::Filled, _) => ("Filled", Ink::Text),
        (Outcome::PartlyFilled, _) => ("Partly filled", Ink::Text),
        (Outcome::Ended | Outcome::EndedAtOnce, Some((What::Ended, how))) => (how, Ink::Muted),
        (Outcome::EndedAtOnce, _) if is_refusal(news) => ("Refused", Ink::Down),
        (Outcome::Ended | Outcome::EndedAtOnce, _) => ("Ended", Ink::Muted),
    };
    let why = known_reason.map_or("", |(_, why)| why);
    let mut cell = Cell::text(text).inked(ink);
    cell.reason = if why.is_empty() || why == text {
        cut
    } else {
        why
    };
    cell.message = news.message.as_deref().map(one_line).unwrap_or_default();
    cell
}

/// `text` on one line, without characters that draw nothing or turn the text around: it comes from
/// outside.
fn one_line(text: &str) -> String {
    let is_mark = |letter: char| {
        matches!(
            letter,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
    };
    let plain: String = text
        .chars()
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .filter(|&letter| !is_mark(letter))
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}
