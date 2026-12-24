# 0007: Live trading is part of the app

- Status: accepted
- Date: 2026-12-24
- Issue: #172

## Context

VISION §3 says the app is mostly plugins, and it named a `broker.<exchange>` plugin for each
exchange. The host was to confirm an order and the plugin to send it.

A plugin that sends an order writes the request itself, and the host only signs it. By then the host
can't tell what the request does: the same key and the same signature also place an order of ten
times the size, or one in another market. Engine ADR 0106 goes through this for Kraken, whose
requests have more than one way to say something the user never confirmed.

## Options

1. **A broker plugin for each exchange, and the host reads its requests.** Anyone can write one. The
   host has to understand each request exactly as the exchange does, for good, and a field the
   exchange adds later is a hole.
2. **The host writes the request, and the plugin says when to send it.** The plugin can't change an
   order, but it can hold back a cancel, or report an order that isn't there.
3. **Live trading is the host's own code,** with a module for each exchange.

Options 1 and 2 need code in the app for every exchange too, to read its requests or to write them.
So a plugin alone would never make an exchange tradable.

## Decision

Option 3.

- **Each exchange is one module** compiled into the app, behind the engine's trait for exchanges. It
  knows the exchange's markets, how its orders are written and signed, and what its answers mean.
- **The app lists it with the plugins,** and the user switches it off there. While it is off, the app
  sends nothing to the exchange's private addresses and shows none of its accounts.
- **Everything around it stays a plugin:** the paper broker, the ticket, the positions panel,
  strategies and price sources. They can ask for an order. The host shows it, and sends it once the
  user confirms it or for a strategy the user armed.

## Consequences

No plugin handles a trading key, a signed request or its answer. The worst a hostile ticket can do is
bring up a wrong order for the user to refuse.

It costs three things:

- **An exchange for live trading can only be added in the app's own code.** That takes a pull request
  and a release. Nobody can publish one as a plugin, and a fork that adds one is an app of its own.
- **It is switched off, not removed.** The code stays in the app, unlike an indicator or a price
  source, which can be uninstalled.
- **A mistake in that code is as bad as a hostile plugin was,** since nothing stands between it and
  the exchange. It stays small, never reads a plugin's text, and is tested against canned answers.
  No test calls an exchange, and the user places the first real order.

Someone who wants an exchange the app doesn't have can still write a price source for it and trade
it on paper.
