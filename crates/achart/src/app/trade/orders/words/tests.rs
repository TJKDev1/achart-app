use achart_desktop::HandOrderError as Error;

use super::*;

fn bitcoin() -> Market {
    Market {
        base: "BTC".into(),
        size_step: Some(1e-8),
        price_step: Some(0.1),
    }
}

fn limit(quantity: f64) -> NewOrder {
    NewOrder {
        limit: Some(67_000.0),
        ..NewOrder::market(quantity)
    }
}

fn stop(quantity: f64) -> NewOrder {
    NewOrder {
        stop: Some(60_000.0),
        ..NewOrder::market(quantity)
    }
}

/// The text of the toast, with `[Cancel]` and `[stays]` behind it.
fn read(what: &What, became: Became) -> String {
    let said = say(what, became, &bitcoin());
    let cancel = if said.has_cancel { " [Cancel]" } else { "" };
    let stays = if said.stays { " [stays]" } else { "" };
    format!("{}{cancel}{stays}", said.text)
}

#[test]
fn a_new_order_says_what_became_of_it() {
    let (buy, rests) = (NewOrder::market(0.05), limit(0.05));
    for (order, became, text) in [
        (buy, Became::Waits, "Paper: buy market waiting [Cancel]"),
        (buy, Became::Sent, "Paper: buy market sent [Cancel]"),
        (buy, Became::Filled(0.05), "Paper: bought 0.0500 BTC"),
        // What the cash paid for.
        (buy, Became::Filled(0.0312), "Paper: bought 0.0312 BTC"),
        (
            NewOrder::market(-0.05),
            Became::Filled(-0.05),
            "Paper: sold 0.0500 BTC",
        ),
        (
            rests,
            Became::Rests(0.05),
            "Paper: buy limit placed [Cancel]",
        ),
        (
            rests,
            Became::Rests(0.04),
            "Paper: buy limit placed · 0.0400 BTC [Cancel]",
        ),
        (
            limit(-0.05),
            Became::Rests(-0.05),
            "Paper: sell limit placed [Cancel]",
        ),
        (
            stop(0.05),
            Became::Rests(0.05),
            "Paper: buy stop placed [Cancel]",
        ),
        // Cancelling this one asks first.
        (stop(-0.05), Became::Rests(-0.05), "Paper: sell stop placed"),
        (
            NewOrder {
                closes: true,
                ..stop(0.05)
            },
            Became::Rests(0.05),
            "Paper: buy stop placed",
        ),
        (
            buy,
            Became::Refused("Too little cash"),
            "Paper refused buy market · Too little cash",
        ),
        (buy, Became::Refused(""), "Paper refused buy market"),
        (rests, Became::Ended("Expired"), "Buy limit ended · Expired"),
        (rests, Became::Unknown, "Buy limit · No answer [stays]"),
        (
            rests,
            Became::NotSent(Error::PanelDisconnected),
            "Buy limit not sent · Account changed",
        ),
        (rests, Became::TakenBack, "Buy limit not sent"),
    ] {
        assert_eq!(read(&What::New(order), became), text);
    }
}

#[test]
fn a_change_says_the_new_price() {
    for (order, became, text) in [
        (limit(0.05), Became::Rests(0.05), "Buy limit 67,000"),
        (stop(-0.05), Became::Rests(-0.05), "Sell stop 60,000"),
        (
            limit(0.05),
            Became::NotSent(Error::TooLate),
            "Buy limit not changed · Too late",
        ),
        (limit(0.05), Became::TakenBack, "Buy limit not changed"),
        (
            stop(-0.05),
            Became::NotSent(Error::ReplacesStop),
            "Stop stays",
        ),
        (
            limit(0.05),
            Became::Filled(0.05),
            "Paper: bought 0.0500 BTC",
        ),
    ] {
        assert_eq!(read(&What::Change(order), became), text);
    }
}

#[test]
fn a_close_says_what_it_sold() {
    for (became, text) in [
        (Became::Filled(-0.05), "Paper: sold 0.0500 BTC"),
        (Became::Waits, "Paper: close waiting"),
        (
            Became::NotSent(Error::NothingHeld),
            "Close not sent · Nothing held",
        ),
        (Became::Unknown, "Close · No answer [stays]"),
    ] {
        assert_eq!(read(&What::Close, became), text);
    }
}

/// "Cancelled" stands only where the broker said so.
#[test]
fn a_cancel_says_how_the_order_ended() {
    let cancel = What::Cancel("buy limit".into());
    for (became, text) in [
        (Became::Waits, "Cancelling buy limit"),
        (Became::Sent, "Cancelling buy limit"),
        (Became::Ended(CANCELLED), "Buy limit cancelled"),
        (Became::Filled(0.05), "Already filled"),
        (Became::Ended(REPLACED), "Already changed"),
        (Became::Ended("Expired"), "Already ended"),
        (Became::Ended(""), "Already ended"),
        (Became::Refused("Too small"), "Already ended"),
        (Became::Unknown, "Buy limit · No answer [stays]"),
        (Became::NotSent(Error::CancelsStop), "Stop stays"),
        (
            Became::NotSent(Error::BrokerGone),
            "Buy limit not cancelled · Account changed",
        ),
        (Became::TakenBack, "Buy limit not sent"),
    ] {
        assert_eq!(read(&cancel, became), text);
    }
}

#[test]
fn a_market_without_a_name_or_steps_shows_the_size_alone() {
    let market = Market::default();
    assert_eq!(market.size(-2.5), "2.5000");
    let order = stop(0.05);
    assert_eq!(bitcoin().describe(&order), "buy stop 0.0500 BTC");
    let at_market = NewOrder::market(-1.0);
    assert_eq!(bitcoin().describe(&at_market), "sell 1.0000 BTC");
    let both = NewOrder {
        limit: Some(1.0),
        ..order
    };
    assert_eq!(bitcoin().describe(&both), "buy stop limit 0.0500 BTC");
}

#[test]
fn every_reason_has_words() {
    for (reason, is_end, word) in [
        ("late", false, "Too late"),
        ("invalid", false, "Not valid"),
        ("too-small", false, "Too small"),
        ("too-large", false, "Too large"),
        ("no-cash", false, "Too little cash"),
        ("nothing-free", false, "Nothing free"),
        ("no-price", false, "No price"),
        ("too-many", false, "Too many orders"),
        ("gone", false, "Order gone"),
        ("already-filled", false, "Already filled"),
        ("no-account", false, "No account"),
        ("in-use", false, "Account in use"),
        ("cancelled", true, "Cancelled"),
        ("replaced", true, "Replaced"),
        ("expired", true, "Expired"),
        ("flat", true, "Position closed"),
        ("partner-filled", true, "Other exit filled"),
        ("reset", true, "Reset"),
        ("something-new", false, ""),
    ] {
        assert_eq!(known(reason), (is_end, word));
    }
    for (error, word) in [
        (Error::NoSuchBroker, "Account changed"),
        (Error::BrokerGone, "Account changed"),
        (Error::BrokerChanged, "Account changed"),
        (Error::PanelDisconnected, "Account changed"),
        (Error::TakesNone, "Broker not ready"),
        (Error::Live, "Broker not ready"),
        (Error::InputTaken, "Broker not ready"),
        (Error::OtherColumns, "Broker not ready"),
        (Error::NotConnected, "Broker not ready"),
        (Error::FeedsOthers, "Broker not ready"),
        (Error::NotReady, "Broker not ready"),
        (Error::NotANumber, "Not valid"),
        (Error::NoSize, "Not valid"),
        (Error::WrongSide, "Not valid"),
        (Error::StopLossOnClosing, "Not valid"),
        (Error::TargetOnClosing, "Not valid"),
        (Error::UnknownOrder, "Order gone"),
        (Error::StrategyOrder, "A strategy's order"),
        (Error::NothingHeld, "Nothing held"),
        (Error::PositionUnsure, "Another order waits"),
        (Error::PositionNotTold, "Position unknown"),
        (Error::TooManyWaiting, "Too many orders"),
        (Error::TooLate, "Too late"),
    ] {
        assert_eq!(why_not_sent(error), word, "{error:?}");
    }
}
