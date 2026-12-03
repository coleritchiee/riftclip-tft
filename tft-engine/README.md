# tft-engine

A research project: a low-depth decision engine for Teamfight Tactics' opening (carousel through 2-1): stage 1 buys and sells, item slams, leveling, the board to field, and whether to win-streak, lose-streak or stay flexible in stage 2, chosen by expected placement rather than raw board strength.

It is separate from the Riftclip app. It reuses the `tft` crate (`crates/tft`) for set data, unit power, line ranking and ladder stats, and the VOD reader's data for fitting.

See [PLAN.md](PLAN.md) for the full plan: research agenda, architecture, the two learned parts, how HP is valued (and why a permanent sack must never come out ahead), build phases and risks.

Status: phase 1 (rules simulator) in progress.

- `sim/` (crate `tft-sim`):
  - `lib.rs`: the rules. Set 19 shop odds, pool and XP (confirmed); shops drawn from the shared pool (locked units excluded); buying, combining to 2★/3★, selling; income, interest, streak gold, XP and levels, player damage. Seeded random numbers, so runs reproduce.
  - `rollout.rs`: the coarse forecast from 2-1 into stage 4 for the win-streak, lose-streak and flexible plans, with knockouts placed by the lobby's elimination curve. Board strength, win chances, gold-to-strength and the end value are placeholder curves until fitted on VOD data. Includes the PLAN §4.1 test: a permanent sack must lose to every real plan in at least 95% of starts (it passes).
  - `stage1.rs`: stage 1 from the carousel through three shops. A tunable buy rule (unit power + line value + pair bonus, mind the interest target), selling down to an interest step, and a board-strength score.
  - `search.rs`: the 2-1 decision. Every combination of plan × buy XP × slam or hold × sell down to an interest step, scored by expected placement over the same sampled futures, best first with how far behind each alternative is.
- Run the tests: `cargo test -p tft-sim` (16 tests). See PLAN §4.2 for what the placeholder model shows so far.
- Next: feed real unit power and line value from the `tft` crate; add gold, HP and round results to the VOD reader; fit the curves (PLAN phases 3-4).
