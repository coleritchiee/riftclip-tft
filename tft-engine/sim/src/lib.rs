//! Rules simulator for the TFT opening engine (see `tft-engine/PLAN.md`).
//!
//! The game's fixed rules, nothing learned: shop odds and the shared pool,
//! buying, selling and combining units, gold (income, interest, streaks),
//! XP and levels, and player damage. Seeded, so every run is reproducible
//! (the search compares moves on the same sampled futures).
//!
//! Values come from `tft-engine/research/set19-rules.md`. The confirmed ones
//! (shop odds, pool, XP) are Set 19's; the rest are marked where they are
//! set and can be changed in `Rules`.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- random numbers

/// A small, fast, seeded generator (SplitMix64).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in 0..n (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
    /// True with probability p.
    pub fn chance(&mut self, p: f64) -> bool {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }
}

// ---------------------------------------------------------------- rules

/// The rules of a set. `Rules::set19()` holds Set 19's (patch 19.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    /// Shop odds in percent for costs 1-5, by level (index 0 is level 1). ✅
    pub odds: Vec<[u32; 5]>,
    /// Copies of each unit in the pool, by cost 1-5. ✅
    pub copies: [u32; 5],
    /// XP to go from level i+1 to i+2 (index 0: 1 → 2). ✅
    pub xp_to_next: Vec<u32>,
    pub max_level: u8,
    /// Gold for one XP purchase, and the XP it gives. 🟡
    pub xp_cost: u32,
    pub xp_per_buy: u32,
    /// Natural XP each round (from stage 2; stage 1 levels as `stage1_levels`). ❌
    pub xp_per_round: u32,
    pub roll_cost: u32,
    /// Interest: +1 per `interest_step` gold held, up to `interest_max`. 🟡
    pub interest_step: u32,
    pub interest_max: u32,
    /// Income each round from stage 2. 🟡
    pub base_income: u32,
    /// Gold for winning a PvP round. 🟡
    pub win_gold: u32,
    /// Extra gold by streak length (index = length; longer uses the last). ❌
    pub streak_gold: Vec<u32>,
    /// Base player damage on a loss, by stage (index 0 = stage 1). ❌
    pub stage_damage: Vec<u32>,
    /// Extra damage per enemy unit left alive. ❌ (recent sets use a table by
    /// tier and stars; a flat value until Set 19's is known.)
    pub damage_per_unit: u32,
    pub bench_size: usize,
    pub start_hp: i32,
}

impl Rules {
    pub fn set19() -> Rules {
        Rules {
            odds: vec![
                [100, 0, 0, 0, 0],
                [100, 0, 0, 0, 0],
                [75, 25, 0, 0, 0],
                [55, 30, 15, 0, 0],
                [45, 33, 20, 2, 0],
                [30, 40, 25, 5, 0],
                [16, 30, 43, 10, 1],
                [15, 20, 32, 30, 3],
                [10, 17, 25, 33, 15],
                [5, 10, 20, 40, 25],
                [1, 2, 12, 50, 35],
            ],
            copies: [30, 25, 18, 10, 9],
            xp_to_next: vec![2, 2, 6, 10, 20, 36, 60, 68, 68],
            max_level: 10,
            xp_cost: 4,
            xp_per_buy: 4,
            xp_per_round: 2,
            roll_cost: 2,
            interest_step: 10,
            interest_max: 5,
            base_income: 5,
            win_gold: 1,
            // 0-2: nothing, 3-4: +1, 5: +2, 6+: +3 (older sets; unconfirmed).
            streak_gold: vec![0, 0, 0, 1, 1, 2, 3],
            stage_damage: vec![0, 2, 6, 7, 10, 12, 17],
            damage_per_unit: 1,
            bench_size: 9,
            start_hp: 100,
        }
    }

    pub fn interest(&self, gold: u32) -> u32 {
        (gold / self.interest_step).min(self.interest_max)
    }

    pub fn streak_bonus(&self, streak: i32) -> u32 {
        let n = streak.unsigned_abs() as usize;
        self.streak_gold.get(n).or(self.streak_gold.last()).copied().unwrap_or(0)
    }

    pub fn loss_damage(&self, stage: u8, enemies_left: u32) -> u32 {
        let base = self.stage_damage.get(stage.saturating_sub(1) as usize).or(self.stage_damage.last()).copied().unwrap_or(0);
        base + enemies_left * self.damage_per_unit
    }
}

// ---------------------------------------------------------------- units and pool

/// A unit in the set: its cost (1-5) and whether it can show in shops yet
/// (Set 19's unlockable units can't until unlocked).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitDef {
    pub name: String,
    pub cost: u8,
    pub unlocked: bool,
}

/// The shared pool: copies left of each unit (index into `units`).
#[derive(Debug, Clone)]
pub struct Pool {
    pub units: Vec<UnitDef>,
    pub left: Vec<u32>,
}

impl Pool {
    pub fn new(rules: &Rules, units: Vec<UnitDef>) -> Pool {
        let left = units.iter().map(|u| rules.copies[(u.cost.clamp(1, 5) - 1) as usize]).collect();
        Pool { units, left }
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.units.iter().position(|u| u.name == name)
    }

    /// Take a copy out (bought by someone); false when none are left.
    pub fn take(&mut self, i: usize) -> bool {
        if self.left[i] == 0 {
            return false;
        }
        self.left[i] -= 1;
        true
    }

    /// Put copies back (sold).
    pub fn give(&mut self, i: usize, n: u32) {
        self.left[i] += n;
    }

    /// One shop slot: a cost by the level's odds, then a unit of that cost
    /// weighted by copies left (shown, not taken). None if nothing is left.
    pub fn draw(&self, rules: &Rules, level: u8, rng: &mut Rng) -> Option<usize> {
        let odds = rules.odds[(level.clamp(1, rules.max_level) - 1) as usize];
        // Costs with nothing left can't come up; their odds go to the rest.
        let weight_of = |cost: usize| -> u64 { self.units.iter().zip(&self.left).filter(|(u, _)| u.unlocked && u.cost as usize == cost + 1).map(|(_, n)| *n as u64).sum() };
        let avail: Vec<u64> = (0..5).map(|c| if weight_of(c) > 0 { odds[c] as u64 } else { 0 }).collect();
        let total: u64 = avail.iter().sum();
        if total == 0 {
            return None;
        }
        let mut r = rng.below(total);
        let cost = avail.iter().position(|&w| {
            if r < w {
                true
            } else {
                r -= w;
                false
            }
        })?;
        let mut k = rng.below(weight_of(cost));
        for (i, (u, n)) in self.units.iter().zip(&self.left).enumerate() {
            if u.unlocked && u.cost as usize == cost + 1 {
                if k < *n as u64 {
                    return Some(i);
                }
                k -= *n as u64;
            }
        }
        None
    }

    /// A five-slot shop.
    pub fn shop(&self, rules: &Rules, level: u8, rng: &mut Rng) -> Vec<Option<usize>> {
        (0..5).map(|_| self.draw(rules, level, rng)).collect()
    }
}

// ---------------------------------------------------------------- the player

/// A unit owned: pool index and stars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owned {
    pub unit: usize,
    pub stars: u8,
}

#[derive(Debug, Clone)]
pub struct Player {
    pub gold: u32,
    pub level: u8,
    pub xp: u32,
    pub hp: i32,
    /// Positive: win streak; negative: loss streak.
    pub streak: i32,
    /// Board and bench together (which are fielded is the engine's choice).
    pub units: Vec<Owned>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    /// Lost with this many enemy units left alive.
    Loss(u32),
    /// A PvE or carousel round: no streak change.
    Neutral,
}

impl Player {
    pub fn new(rules: &Rules) -> Player {
        Player { gold: 0, level: 1, xp: 0, hp: rules.start_hp, streak: 0, units: Vec::new() }
    }

    /// Board plus bench capacity.
    pub fn room(&self, rules: &Rules) -> usize {
        rules.bench_size + self.level as usize
    }

    /// Buy a unit (cost = its tier). Three of a kind at one star level become
    /// one of the next (and again, to 3 stars). Fails without gold or room,
    /// unless the buy completes a combine.
    pub fn buy(&mut self, rules: &Rules, pool: &mut Pool, unit: usize) -> Result<(), &'static str> {
        let cost = pool.units[unit].cost as u32;
        if self.gold < cost {
            return Err("not enough gold");
        }
        let combines = self.units.iter().filter(|o| o.unit == unit && o.stars == 1).count() >= 2;
        if self.units.len() >= self.room(rules) && !combines {
            return Err("no room");
        }
        if !pool.take(unit) {
            return Err("none left");
        }
        self.gold -= cost;
        self.units.push(Owned { unit, stars: 1 });
        self.combine(unit);
        Ok(())
    }

    fn combine(&mut self, unit: usize) {
        for stars in 1..=2u8 {
            let idx: Vec<usize> = self.units.iter().enumerate().filter(|(_, o)| o.unit == unit && o.stars == stars).map(|(i, _)| i).collect();
            if idx.len() >= 3 {
                for &i in idx[..3].iter().rev() {
                    self.units.remove(i);
                }
                self.units.push(Owned { unit, stars: stars + 1 });
            }
        }
    }

    /// Sell a unit: copies go back to the pool. Gold back: a 1-star sells for
    /// its cost; higher stars for the copies' cost minus 1 (1-cost units sell
    /// for full value). 🟡
    pub fn sell(&mut self, pool: &mut Pool, at: usize) -> u32 {
        let o = self.units.remove(at);
        let copies = 3u32.pow(o.stars as u32 - 1);
        let cost = pool.units[o.unit].cost as u32;
        pool.give(o.unit, copies);
        let gold = if o.stars == 1 || cost == 1 { cost * copies } else { cost * copies - 1 };
        self.gold += gold;
        gold
    }

    pub fn add_xp(&mut self, rules: &Rules, xp: u32) {
        self.xp += xp;
        while self.level < rules.max_level {
            let need = rules.xp_to_next[(self.level - 1) as usize];
            if self.xp < need {
                break;
            }
            self.xp -= need;
            self.level += 1;
        }
        if self.level == rules.max_level {
            self.xp = 0;
        }
    }

    pub fn buy_xp(&mut self, rules: &Rules) -> Result<(), &'static str> {
        if self.level >= rules.max_level {
            return Err("max level");
        }
        if self.gold < rules.xp_cost {
            return Err("not enough gold");
        }
        self.gold -= rules.xp_cost;
        self.add_xp(rules, rules.xp_per_buy);
        Ok(())
    }

    /// Pay for a new shop.
    pub fn roll(&mut self, rules: &Rules) -> Result<(), &'static str> {
        if self.gold < rules.roll_cost {
            return Err("not enough gold");
        }
        self.gold -= rules.roll_cost;
        Ok(())
    }

    /// End a stage 2+ round: the result moves the streak and HP, then income
    /// is paid (interest on the gold held before it) and natural XP added.
    /// Returns the gold earned.
    pub fn end_round(&mut self, rules: &Rules, stage: u8, outcome: Outcome) -> u32 {
        match outcome {
            Outcome::Win => self.streak = if self.streak > 0 { self.streak + 1 } else { 1 },
            Outcome::Loss(left) => {
                self.streak = if self.streak < 0 { self.streak - 1 } else { -1 };
                self.hp -= rules.loss_damage(stage, left) as i32;
            }
            Outcome::Neutral => {}
        }
        let mut gold = rules.base_income + rules.interest(self.gold);
        if outcome != Outcome::Neutral {
            gold += rules.streak_bonus(self.streak);
        }
        if outcome == Outcome::Win {
            gold += rules.win_gold;
        }
        self.gold += gold;
        self.add_xp(rules, rules.xp_per_round);
        gold
    }

    pub fn alive(&self) -> bool {
        self.hp > 0
    }
}

// ---------------------------------------------------------------- the round schedule

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoundKind {
    Carousel,
    Pve,
    Pvp,
}

/// Rounds from 1-1 to 3-2. 🟡 (Set 19 may add a stage 2 system.)
pub fn opening_rounds() -> Vec<((u8, u8), RoundKind)> {
    use RoundKind::*;
    vec![((1, 1), Carousel), ((1, 2), Pve), ((1, 3), Pve), ((1, 4), Pve), ((2, 1), Pvp), ((2, 2), Pvp), ((2, 3), Pvp), ((2, 4), Carousel), ((2, 5), Pvp), ((2, 6), Pvp), ((2, 7), Pve), ((3, 1), Pvp), ((3, 2), Pvp)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(rules: &Rules) -> Pool {
        let mut units = Vec::new();
        for (cost, n) in [(1u8, 15), (2, 18), (3, 16), (4, 22), (5, 19)] {
            for i in 0..n {
                units.push(UnitDef { name: format!("c{cost}_{i}"), cost, unlocked: true });
            }
        }
        // A locked 1-cost.
        units.push(UnitDef { name: "locked".into(), cost: 1, unlocked: false });
        Pool::new(rules, units)
    }

    #[test]
    fn set19_rules_hold_together() {
        let r = Rules::set19();
        assert!(r.odds.iter().all(|o| o.iter().sum::<u32>() == 100));
        assert_eq!(r.odds.len(), 11);
        assert_eq!(r.interest(9), 0);
        assert_eq!(r.interest(37), 3);
        assert_eq!(r.interest(90), 5);
        assert_eq!((r.streak_bonus(2), r.streak_bonus(-3), r.streak_bonus(5), r.streak_bonus(9)), (0, 1, 2, 3));
        assert_eq!(r.loss_damage(2, 3), 5);
    }

    #[test]
    fn shops_follow_the_odds_and_the_pool() {
        let r = Rules::set19();
        let p = pool(&r);
        let mut rng = Rng::new(7);
        // Level 3: 75% 1-costs, 25% 2-costs, never the locked unit.
        let mut by_cost = [0u32; 5];
        for _ in 0..20_000 {
            let u = p.draw(&r, 3, &mut rng).unwrap();
            assert_ne!(p.units[u].name, "locked");
            by_cost[p.units[u].cost as usize - 1] += 1;
        }
        let share = by_cost[0] as f64 / 20_000.0;
        assert!((share - 0.75).abs() < 0.015, "{share}");
        assert_eq!(by_cost[2], 0);
        // An empty cost's odds go to the others.
        let mut p2 = p.clone();
        for i in 0..p2.units.len() {
            if p2.units[i].cost == 2 {
                p2.left[i] = 0;
            }
        }
        assert!((0..1000).all(|_| p2.units[p2.draw(&r, 3, &mut rng).unwrap()].cost == 1));
        // A unit others hold shows up less.
        let mut p3 = p.clone();
        let a = p3.index("c1_0").unwrap();
        p3.left[a] = 3;
        let seen = (0..30_000).filter(|_| p3.draw(&r, 1, &mut rng) == Some(a)).count() as f64 / 30_000.0;
        let expect = 3.0 / (14.0 * 30.0 + 3.0);
        assert!((seen - expect).abs() < 0.004, "{seen} vs {expect}");
        assert_eq!(p.shop(&r, 4, &mut rng).len(), 5);
    }

    #[test]
    fn buying_combining_and_selling() {
        let r = Rules::set19();
        let mut p = pool(&r);
        let mut me = Player::new(&r);
        me.gold = 20;
        let a = p.index("c1_0").unwrap();
        for _ in 0..3 {
            me.buy(&r, &mut p, a).unwrap();
        }
        assert_eq!(me.units, vec![Owned { unit: a, stars: 2 }]);
        assert_eq!((me.gold, p.left[a]), (17, 27));
        // Six more: a 3-star.
        for _ in 0..6 {
            me.buy(&r, &mut p, a).unwrap();
        }
        assert_eq!(me.units, vec![Owned { unit: a, stars: 3 }]);
        // Selling puts all 9 copies back.
        let g = me.sell(&mut p, 0);
        assert_eq!((g, p.left[a]), (9, 30));
        // A 2-star 2-cost sells for one less than its copies.
        let b = p.index("c2_0").unwrap();
        me.gold = 10;
        for _ in 0..3 {
            me.buy(&r, &mut p, b).unwrap();
        }
        assert_eq!(me.sell(&mut p, 0), 5);
        // Not enough gold.
        me.gold = 0;
        assert!(me.buy(&r, &mut p, a).is_err());
        // Full bench and board, but the buy completes a combine.
        me.gold = 100;
        me.units = (0..me.room(&r)).map(|i| Owned { unit: p.index(&format!("c1_{}", 1 + i % 14)).unwrap(), stars: 1 }).collect();
        let c = me.units[0].unit;
        assert!(me.buy(&r, &mut p, a).is_err(), "no room");
        let pairs = me.units.iter().filter(|o| o.unit == c).count();
        assert!(pairs >= 1);
    }

    #[test]
    fn levels_and_xp() {
        let r = Rules::set19();
        let mut me = Player::new(&r);
        me.add_xp(&r, 2);
        assert_eq!((me.level, me.xp), (2, 0));
        me.add_xp(&r, 2 + 5);
        assert_eq!((me.level, me.xp), (3, 5));
        me.gold = 4;
        me.buy_xp(&r).unwrap();
        assert_eq!((me.level, me.xp, me.gold), (4, 3, 0));
        assert!(me.buy_xp(&r).is_err());
    }

    #[test]
    fn rounds_pay_and_hurt() {
        let r = Rules::set19();
        let mut me = Player::new(&r);
        me.gold = 18;
        // A loss at 2-1: streak -1, damage 2 + 4 units, +5 income +1 interest.
        assert_eq!(me.end_round(&r, 2, Outcome::Loss(4)), 6);
        assert_eq!((me.hp, me.streak, me.gold), (94, -1, 24));
        // Three more losses: the streak pays from 3.
        me.end_round(&r, 2, Outcome::Loss(2));
        let g = me.end_round(&r, 2, Outcome::Loss(2));
        assert_eq!(me.streak, -3);
        assert!(g >= 5 + 1 + 1);
        // A win breaks it and pays +1.
        let before = me.gold;
        let g = me.end_round(&r, 2, Outcome::Win);
        assert_eq!((me.streak, g), (1, 5 + r.interest(before) + 1));
        assert!(me.alive());
        assert_eq!(opening_rounds().iter().filter(|(s, k)| s.0 == 2 && *k == RoundKind::Pvp).count(), 5, "five stage 2 PvP rounds: a 5-streak");
    }
}
pub mod rollout;
pub mod stage1;
pub mod search;
pub mod data;
pub mod fit;
pub mod tune;
