# tft-engine

A research project: a low-depth decision engine for Teamfight Tactics' opening (carousel through 2-1): stage 1 buys and sells, item slams, leveling, the board to field, and whether to win-streak, lose-streak or stay flexible in stage 2, chosen by expected placement rather than raw board strength.

It is separate from the Riftclip app. It reuses the `tft` crate (`crates/tft`) for set data, unit power, line ranking and ladder stats, and the VOD reader's data for fitting.

See [PLAN.md](PLAN.md) for the full plan: research agenda, architecture, the two learned parts, how HP is valued (and why a permanent sack must never come out ahead), build phases and risks.

Status: phase 1 (rules simulator) in progress.

- `sim/` (crate `tft-sim`):
  - `lib.rs`: the rules. Set 19 shop odds, pool and XP (confirmed); shops drawn from the shared pool (locked units excluded); buying, combining to 2★/3★, selling; income, interest, streak gold, XP and levels, player damage. Seeded random numbers, so runs reproduce.
  - `rollout.rs`: the coarse forecast from 2-1 into stage 4 for the win-streak, lose-streak and flexible plans, with knockouts placed by the lobby's elimination curve. Board strength, win chances, gold-to-strength and the end value are placeholder curves until fitted on VOD data. Includes the PLAN §4.1 test: a permanent sack must lose to every real plan in at least 95% of starts (it passes).
- Run the tests: `cargo test -p tft-sim`.
- Next: stage 1 shops and buying policy, a board-strength score from the `tft` crate's unit power, and the 2-1 move search.
