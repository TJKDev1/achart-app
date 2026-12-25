//! What a broker says of an order that was refused, cut down or ended: our words for the engine's.

use achart_trading::reason as word;

use crate::books::{News, Outcome};

/// What a word of the engine's says about an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Why it was refused, or ended if it had rested.
    Stopped,
    /// Why it is smaller than what was asked for.
    CutDown,
    /// How it ended, which says so by itself.
    Ended,
}

/// The engine's word for a reason, what it says and how we put it.
const WORDS: [(&str, What, &str); 21] = [
    (word::LATE, What::Stopped, "Too late"),
    (word::INVALID, What::Stopped, "Not valid"),
    (word::TOO_SMALL, What::Stopped, "Too small"),
    (word::TOO_LARGE, What::Stopped, "Too large"),
    (word::NO_CASH, What::Stopped, "Too little cash"),
    (word::NOTHING_FREE, What::Stopped, "Nothing free"),
    (word::NO_PRICE, What::Stopped, "No price"),
    (word::TOO_MANY, What::Stopped, "Too many orders"),
    (word::GONE, What::Stopped, "Order gone"),
    (word::ALREADY_FILLED, What::Stopped, "Already filled"),
    (word::NO_ACCOUNT, What::Stopped, "No account"),
    (word::IN_USE, What::Stopped, "Account in use"),
    // The exchange's own words follow.
    (word::EXCHANGE, What::Stopped, ""),
    (word::CUT_TO_CASH, What::CutDown, "Cut to cash"),
    (word::CUT_TO_FREE, What::CutDown, "Cut to holdings"),
    (word::CANCELLED, What::Ended, "Cancelled"),
    (word::REPLACED, What::Ended, "Replaced"),
    (word::EXPIRED, What::Ended, "Expired"),
    (word::FLAT, What::Ended, "Position closed"),
    (word::PARTNER_FILLED, What::Ended, "Other exit filled"),
    (word::RESET, What::Ended, "Reset"),
];

/// What `word` says and how we put it, if we know it.
#[must_use]
pub fn known(word: Option<&str>) -> Option<(What, &'static str)> {
    let found = WORDS.iter().find(|(known, ..)| Some(*known) == word);
    found.map(|&(_, what, why)| (what, why))
}

/// Whether `word` says that an order was made smaller than what was asked for.
#[must_use]
pub fn is_cut(word: &str) -> bool {
    known(Some(word)).is_some_and(|(what, _)| what == What::CutDown)
}

/// Whether `news` is that an order was refused: it never rested, and has a reason that doesn't say
/// how it ended. A stop or a target that the broker made is never refused.
#[must_use]
pub fn is_refusal(news: &News) -> bool {
    let word = news.reason.as_deref();
    let was_told = word.is_some() || news.cut.is_some();
    let has_ended = || known(word).is_some_and(|(what, _)| what == What::Ended);
    news.outcome == Outcome::EndedAtOnce && was_told && !news.by_broker && !has_ended()
}

/// Whether `news` is about a new order that came to nothing, so that the size it never filled is the
/// one it was placed with. Any other end without a row before it lacks what the order had left.
#[must_use]
pub fn is_new_order(news: &News) -> bool {
    let was_over = news.reason.as_deref() == Some(word::EXPIRED);
    let is_new = was_over || news.by_broker;
    is_refusal(news) || is_new && news.outcome == Outcome::EndedAtOnce
}

/// `text` on one line, without characters that draw nothing or turn the text around: it comes from
/// outside.
#[must_use]
pub fn one_line(text: &str) -> String {
    // Most letters are ASCII, and to look them up costs a plugin much more.
    let is_mark = |letter: char| {
        !letter.is_ascii()
            && matches!(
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
    let mut line = String::new();
    let mut is_apart = false;
    for letter in text.chars().filter(|&letter| !is_mark(letter)) {
        if !letter.is_ascii_graphic() && (letter.is_control() || letter.is_whitespace()) {
            is_apart = !line.is_empty();
            continue;
        }
        if is_apart {
            line.push(' ');
        }
        is_apart = false;
        line.push(letter);
    }
    line
}
