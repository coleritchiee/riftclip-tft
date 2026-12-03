# tft-engine

A research project: a low-depth decision engine for Teamfight Tactics' opening (carousel through 2-1): stage 1 buys and sells, item slams, leveling, the board to field, and whether to win-streak, lose-streak or stay flexible in stage 2, chosen by expected placement rather than raw board strength.

It is separate from the Riftclip app. It reuses the `tft` crate (`crates/tft`) for set data, unit power, line ranking and ladder stats, and the VOD reader's data for fitting.

See [PLAN.md](PLAN.md) for the full plan: research agenda, architecture, the two learned parts, how HP is valued (and why a permanent sack must never come out ahead), build phases and risks.

Status: planning. No code yet.
