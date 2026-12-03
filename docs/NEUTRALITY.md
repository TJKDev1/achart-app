# Broker programs and neutrality

Status: **decided** (2026-12-03).

AChart can earn money through exchange broker programs. When a user turns this on for an
exchange, orders they place there carry our broker ID, and the exchange pays us a share of the
fee it already charges. Because we earn more when users trade more, these rules keep broker
income from changing what the app shows or does. A change that breaks one is a bug.

1. **No favourites.** Exchange lists are alphabetical or in the user's own order. No exchange is
   featured, and first-run setup doesn't choose one for the user.
2. **Every exchange gets the same features.** An exchange that pays us gets nothing extra, in the
   app or in the plugin API.
3. **No push to trade.** No notifications, streaks, badges or prompts meant to make people trade
   more. The app can warn and ask for confirmation.
4. **The user pays the same.** We only join programs that pay out of the exchange's own fee. A
   program that raises the user's fee or changes how their orders are routed is refused.
5. **Exchanges get no user data** beyond what an order needs.
6. **No deals that dictate the app's design.** An agreement that asks for exclusivity, a better
   place in the app, or another exchange's removal is refused.
7. **Off until the user turns it on.** The broker ID is off for every exchange by default. When
   the user connects an exchange that runs a program, the app says so and offers to turn it on,
   once. Settings list every program, its broker ID and a switch for each exchange.
8. **The marketplace follows the same rules** once it exists: nobody can pay for a place in
   search results or rankings.

The app is open source, so anyone can read the code that adds the broker ID and check that it
follows rule 7.
