//! What kind of unit each one is, from its role and its ability's text:
//!
//! - **Tanks** (tank roles) keep themselves alive by **healing** or
//!   **shielding** (damage reduction and durability count as shielding).
//! - **Carries** (every other role) deal **consistent** damage (attacks,
//!   attack speed, damage over a buff's duration), **burst** (one big hit),
//!   or **damage over time** (burns, bleeds, per-second damage), and hit a
//!   **single target** or an **area** (several enemies).
//!
//! It is a reading of the ability text by keywords, so it can be wrong for
//! unusual abilities; the reasons are kept so the window can show why.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Tank,
    Carry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sustain {
    Healing,
    Shielding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Damage {
    Consistent,
    Burst,
    DamageOverTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Targets {
    Single,
    Area,
}

/// A unit's category, from its role and ability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub kind: Kind,
    /// Tanks: how they stay alive.
    #[serde(default)]
    pub sustain: Option<Sustain>,
    /// Carries: how their damage comes.
    #[serde(default)]
    pub damage: Option<Damage>,
    #[serde(default)]
    pub targets: Option<Targets>,
    /// AD, AP or both, from the role.
    #[serde(default)]
    pub damage_type: String,
    /// The words that decided it.
    #[serde(default)]
    pub why: Vec<String>,
    /// Changed by the player.
    #[serde(default)]
    pub edited: bool,
}

/// The player's change to a unit's category: each field set replaces the
/// automatic one. Changing a tank into a carry (or back) clears what only
/// applies to the other.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnitEdit {
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub sustain: Option<Sustain>,
    #[serde(default)]
    pub damage: Option<Damage>,
    #[serde(default)]
    pub targets: Option<Targets>,
    #[serde(default)]
    pub damage_type: Option<String>,
    /// Tier ("S" to "D") instead of the measured one.
    #[serde(default)]
    pub tier: Option<String>,
    /// Utility tags instead of the ones read from the ability.
    #[serde(default)]
    pub utility: Option<Vec<String>>,
}

impl Profile {
    /// This profile with the player's changes.
    pub fn edited(&self, e: &UnitEdit) -> Profile {
        let mut p = self.clone();
        if let Some(k) = e.kind {
            if k != p.kind {
                p.kind = k;
                p.sustain = None;
                p.damage = None;
                p.targets = None;
            }
        }
        match p.kind {
            Kind::Tank => {
                p.sustain = e.sustain.or(p.sustain).or(Some(Sustain::Shielding));
                p.damage = None;
                p.targets = None;
            }
            Kind::Carry => {
                p.sustain = None;
                p.damage = e.damage.or(p.damage).or(Some(Damage::Consistent));
                p.targets = e.targets.or(p.targets).or(Some(Targets::Single));
            }
        }
        if let Some(t) = &e.damage_type {
            p.damage_type = t.clone();
        }
        p.why = vec!["set by you".into()];
        p.edited = true;
        p
    }
}

/// Every unit's category: read from its role and ability, then the player's
/// changes (by unit API name) on top.
pub fn apply_edits(data: &mut crate::model::Dataset, edits: &std::collections::BTreeMap<String, UnitEdit>) {
    for u in data.units.values_mut() {
        if u.role.is_empty() {
            continue;
        }
        let auto = classify(&u.role, u.ability.as_ref().map_or("", |a| a.text.as_str()));
        u.profile = Some(match edits.get(&u.api) {
            Some(e) => auto.edited(e),
            None => auto,
        });
    }
}

fn has_any<'a>(text: &str, words: &[&'a str]) -> Option<&'a str> {
    words.iter().copied().find(|w| text.contains(w))
}

/// A readable role from tftflow's role id, e.g. "DA_Role_AttackMarksman" ->
/// "Attack Marksman", "DA_Role_MagicTank_Manaless" -> "Magic Tank (manaless)".
pub fn role_name(role: &str) -> String {
    let r = role.trim_start_matches("DA_Role_").trim_start_matches("TFT_Role_");
    let (main, extra) = r.split_once('_').unwrap_or((r, ""));
    let mut out = String::new();
    for (i, c) in main.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push(' ');
        }
        out.push(c);
    }
    if !extra.is_empty() {
        out.push_str(&format!(" ({})", extra.to_lowercase()));
    }
    out
}

/// Classify a unit from its role (tftflow's role id or its readable name)
/// and its ability's plain text.
pub fn classify(role: &str, ability: &str) -> Profile {
    let role_l = role.to_lowercase();
    let t = ability.to_lowercase();
    let mut why = Vec::new();
    let damage_type = if role_l.contains("hybrid") {
        "AD + AP"
    } else if role_l.contains("attack") {
        "AD"
    } else if role_l.contains("magic") {
        "AP"
    } else {
        ""
    }
    .to_string();

    if role_l.contains("tank") {
        // A real shield or a heal decides; damage reduction and durability
        // only when neither is there.
        let shield = t.find("shield");
        let heal = t.find("heal").or_else(|| t.find("restore")).or_else(|| t.find("regenerat")).or_else(|| t.find("omnivamp")).or_else(|| t.find("lifesteal"));
        let reduction = t.find("damage reduction").or_else(|| t.find("durability")).or_else(|| t.find("armor and magic resist"));
        let shield = shield.or(if heal.is_none() { reduction } else { None });
        let sustain = match (shield, heal) {
            (Some(s), Some(h)) => {
                why.push(if s <= h { "shield" } else { "heal" }.into());
                Some(if s <= h { Sustain::Shielding } else { Sustain::Healing })
            }
            (Some(_), None) => {
                why.push("shield / damage reduction".into());
                Some(Sustain::Shielding)
            }
            (None, Some(_)) => {
                why.push("heal".into());
                Some(Sustain::Healing)
            }
            // Nothing said: tanks without a heal stand on resistances, which
            // is a shield in effect.
            (None, None) => Some(Sustain::Shielding),
        };
        return Profile { kind: Kind::Tank, sustain, damage: None, targets: None, damage_type, why, edited: false };
    }

    // Damage over time, burst, or consistent (attack-based).
    let dot = has_any(&t, &["over 1 second", "over 2 second", "over 3 second", "over 4 second", "over 5 second", "over the next", "per second", "each second", "every second", "burn", "bleed", "poison", "wound"]);
    let attacky = has_any(&t, &["attack speed", "next 2 attacks", "next 3 attacks", "next 4 attacks", "next 5 attacks", "attacks deal", "attacks also", "attacks fire", "attacks now", "on-hit", "for the next", "for 3 seconds", "for 4 seconds", "for 5 seconds", "for 6 seconds", "for 8 seconds", "every 3rd attack", "every third attack"]);
    let damage = if let Some(w) = dot {
        why.push(w.into());
        Damage::DamageOverTime
    } else if role_l.contains("assassin") {
        why.push("assassin".into());
        Damage::Burst
    } else if let Some(w) = attacky {
        why.push(w.into());
        Damage::Consistent
    } else if role_l.contains("marksman") || role_l.contains("fighter") {
        why.push("attack-based role".into());
        Damage::Consistent
    } else {
        why.push("one cast".into());
        Damage::Burst
    };

    let area = has_any(
        &t,
        &[
            "adjacent", "nearby", "all enemies", "enemies within", "within 1 hex", "within 2 hex", "within 3 hex", "in a line", "cone", "area", "around her", "around him",
            "around them", "around itself", "surrounding", "ricochet", "bounce", "chain", "splash", "every enemy", "each enemy", "up to 2 enemies", "up to 3 enemies",
            "up to 4 enemies", "up to 5 enemies", "enemies hit", "nearest enemies", "multiple enemies", "shockwave", "explode", "explosion", "spin",
        ],
    );
    let targets = match area {
        Some(w) => {
            why.push(w.into());
            Targets::Area
        }
        None => Targets::Single,
    };
    Profile { kind: Kind::Carry, sustain: None, damage: Some(damage), targets: Some(targets), damage_type, why, edited: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_override_and_reset() {
        use crate::model::{Ability, Dataset, Unit};
        let mut data = Dataset::default();
        data.units.insert(
            "Zac".into(),
            Unit { api: "Zac".into(), name: "Zac".into(), cost: 4, role: "Magic Tank".into(), ability: Some(Ability { text: "Heal 600 Health.".into(), ..Default::default() }), ..Default::default() },
        );
        data.units.insert(
            "Lux".into(),
            Unit { api: "Lux".into(), name: "Lux".into(), cost: 2, role: "Magic Caster".into(), ability: Some(Ability { text: "Deal 300 damage to the target.".into(), ..Default::default() }), ..Default::default() },
        );
        let mut edits = std::collections::BTreeMap::new();
        apply_edits(&mut data, &edits);
        assert_eq!(data.units["Zac"].profile.as_ref().unwrap().sustain, Some(Sustain::Healing));
        // Zac as a shielding tank; Lux as an area damage-over-time carry.
        edits.insert("Zac".to_string(), UnitEdit { sustain: Some(Sustain::Shielding), ..Default::default() });
        edits.insert("Lux".to_string(), UnitEdit { damage: Some(Damage::DamageOverTime), targets: Some(Targets::Area), ..Default::default() });
        apply_edits(&mut data, &edits);
        let zac = data.units["Zac"].profile.clone().unwrap();
        assert_eq!((zac.sustain, zac.edited), (Some(Sustain::Shielding), true));
        let lux = data.units["Lux"].profile.clone().unwrap();
        assert_eq!((lux.damage, lux.targets), (Some(Damage::DamageOverTime), Some(Targets::Area)));
        // A tank turned carry gets a carry's fields.
        edits.insert("Zac".to_string(), UnitEdit { kind: Some(Kind::Carry), ..Default::default() });
        apply_edits(&mut data, &edits);
        let zac = data.units["Zac"].profile.clone().unwrap();
        assert_eq!((zac.kind, zac.sustain, zac.damage), (Kind::Carry, None, Some(Damage::Consistent)));
        // Removing the edit brings the reading back.
        edits.clear();
        apply_edits(&mut data, &edits);
        let zac = data.units["Zac"].profile.clone().unwrap();
        assert_eq!((zac.kind, zac.sustain, zac.edited), (Kind::Tank, Some(Sustain::Healing), false));
    }

    #[test]
    fn roles_read_well() {
        assert_eq!(role_name("DA_Role_AttackMarksman"), "Attack Marksman");
        assert_eq!(role_name("DA_Role_MagicTank_Manaless"), "Magic Tank (manaless)");
        assert_eq!(role_name("DA_Role_HybridSpecialist_Ammo"), "Hybrid Specialist (ammo)");
    }

    #[test]
    fn tanks_heal_or_shield() {
        let p = classify("DA_Role_MagicTank", "Gain a 600 Shield for 4 seconds and taunt nearby enemies.");
        assert_eq!((p.kind, p.sustain), (Kind::Tank, Some(Sustain::Shielding)));
        assert_eq!(classify("DA_Role_AttackTank", "Heal 400 Health and deal damage to adjacent enemies.").sustain, Some(Sustain::Healing));
        assert_eq!(classify("DA_Role_MagicTank", "Gain 40% Durability for 3 seconds.").sustain, Some(Sustain::Shielding));
        // Durability with a heal is a healing tank (Zac).
        assert_eq!(classify("DA_Role_MagicTank", "Charge up, gaining 15% Durability and healing for 631 (APHP).").sustain, Some(Sustain::Healing));
        assert_eq!(classify("DA_Role_MagicTank", "Slam the ground.").sustain, Some(Sustain::Shielding), "resistances");
        // The first one mentioned wins when both are there.
        assert_eq!(classify("DA_Role_MagicTank", "Heal 300 Health, then gain a 200 Shield.").sustain, Some(Sustain::Healing));
        assert!(classify("DA_Role_MagicTank", "x").damage.is_none());
    }

    #[test]
    fn carries_by_damage_and_targets() {
        let vayne = classify("DA_Role_AttackMarksman", "Passive: On cast or when hit, tumble. Active: Gain demonic power, enhancing the next 3 attacks to deal 175 physical damage + 1.5% of the target's max Health as true damage.");
        assert_eq!((vayne.kind, vayne.damage, vayne.targets, vayne.damage_type.as_str()), (Kind::Carry, Some(Damage::Consistent), Some(Targets::Single), "AD"));
        let mage = classify("DA_Role_MagicCaster", "Hurl a fireball at the current target, dealing 600 magic damage.");
        assert_eq!((mage.damage, mage.targets), (Some(Damage::Burst), Some(Targets::Single)));
        let aoe = classify("DA_Role_MagicCaster", "Deal 300 magic damage to the target and 150 to enemies within 2 hexes.");
        assert_eq!((aoe.damage, aoe.targets), (Some(Damage::Burst), Some(Targets::Area)));
        let dot = classify("DA_Role_MagicCaster", "Set the target ablaze, dealing 500 magic damage over 4 seconds.");
        assert_eq!(dot.damage, Some(Damage::DamageOverTime));
        assert_eq!(classify("DA_Role_AttackAssassin", "Leap to the lowest Health enemy and strike.").damage, Some(Damage::Burst));
        assert_eq!(classify("DA_Role_AttackFighter", "Spin, dealing damage.").damage, Some(Damage::Consistent));
        assert_eq!(classify("DA_Role_HybridSpecialist_Ammo", "").damage_type, "AD + AP");
        assert!(!mage.why.is_empty());
        // Moving around the arena is not hitting an area (Zeri).
        assert_eq!(classify("DA_Role_AttackCaster", "Quickly dash around the arena, aiming 6 lasers at the current target.").targets, Some(Targets::Single));
    }
}

// ---------------------------------------------------------------- power and utility

/// What a unit's ability does that helps beyond its own damage or survival
/// (read from the ability only; trait effects are left out).
pub const UTILITY: [(&str, &str); 15] = [
    ("stun", "Stun"),
    ("sunder", "Sunder"),
    ("shred", "Shred"),
    ("burn", "Burn"),
    ("wound", "Wound"),
    ("heal_allies", "Heals allies"),
    ("shield_allies", "Shields allies"),
    ("buff_allies", "Buffs allies"),
    ("knock_up", "Knock up"),
    ("taunt", "Taunt"),
    ("slow", "Slow / chill"),
    ("weaken", "Weaken"),
    ("execute", "Execute"),
    ("true_damage", "True damage"),
    ("mana_reave", "Mana reave"),
];

/// The ability's own lines: trait upgrades and trait mechanics (lines naming
/// a trait's keyword, like "Captivated enemies grant bonuses…") are dropped.
fn own_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter(|l| !l.contains("Upgrade:") && !l.starts_with("Captivated") && !l.contains("grant bonuses to") && !l.starts_with("Quest:") && !l.starts_with('('))
        .map(String::from)
        .collect()
}

/// Utility tags (keys of `UTILITY`) from an ability's text.
pub fn utility(ability: &str) -> Vec<String> {
    let lines = own_lines(ability);
    let t = lines.join(" ").to_lowercase();
    let sentences: Vec<&str> = t.split(['.', '|']).collect();
    let in_sentence = |a: &[&str], b: &[&str]| sentences.iter().any(|s| a.iter().any(|x| s.contains(x)) && b.iter().any(|x| s.contains(x)));
    let mut out = Vec::new();
    let mut tag = |k: &str, yes: bool| {
        if yes && !out.iter().any(|o| o == k) {
            out.push(k.to_string());
        }
    };
    tag("stun", t.contains("stun"));
    tag("sunder", t.contains("sunder"));
    tag("shred", t.contains("shred"));
    tag("burn", t.contains("burn"));
    tag("wound", t.contains("wound"));
    tag("heal_allies", in_sentence(&["heal", "restore"], &["ally", "allies"]));
    tag("shield_allies", in_sentence(&["shield"], &["ally", "allies"]));
    tag("buff_allies", in_sentence(&["grant an ally", "grant allies", "allies gain", "an ally's", "allies' "], &[""]) && !in_sentence(&["shield"], &["ally"]));
    tag("knock_up", t.contains("knock up") || t.contains("knocks up") || t.contains("knocking up") || t.contains("airborne"));
    tag("taunt", t.contains("taunt"));
    tag("slow", t.contains("slow") || t.contains("chill"));
    tag("weaken", t.contains("weaken"));
    tag("execute", t.contains("execute"));
    tag("true_damage", t.contains("true damage"));
    tag("mana_reave", t.contains("mana reave") || (t.contains("reduce") && t.contains("max mana")));
    out
}

/// What one cast does at 2 stars.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CastValue {
    /// Damage dealt.
    pub damage: f64,
    /// Shields, heals and health gained.
    pub tank: f64,
}

/// The 2-star value of a list such as "175/265/2400" (or a single number).
fn two_star(token: &str) -> Option<f64> {
    let parts: Vec<f64> = token.split('/').filter_map(|p| p.trim_matches('.').parse().ok()).collect();
    match parts.len() {
        0 => None,
        1 => Some(parts[0]),
        _ => Some(parts[1]),
    }
}

/// The "a/b/c" value lists in a sentence, each with its position.
fn value_lists(s: &str) -> Vec<(usize, usize, [f64; 3])> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.' || b[i - 1] == b'/')) {
            let start = i;
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.' || b[j] == b'/') {
                j += 1;
            }
            let parts: Vec<f64> = s[start..j].split('/').filter_map(|p| p.trim_end_matches('.').parse().ok()).collect();
            if parts.len() >= 3 && !(j < b.len() && b[j] == b'%') {
                out.push((start, j, [parts[0], parts[1], parts[2]]));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn number_before(s: &str, words: &[&str]) -> Option<f64> {
    for w in words {
        if let Some(p) = s.find(w) {
            let head = s[..p].trim_end();
            let n: String = head.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '/' || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
            if let Some(v) = two_star(&n) {
                return Some(v);
            }
        }
    }
    None
}

/// How many times a value in a sentence applies: "3 streams that each
/// deal", "twice", "the next 6 attacks", "each second" for N seconds.
fn multiplier(sentence: &str) -> f64 {
    let s = sentence;
    if s.contains("twice") {
        return 2.0;
    }
    if s.contains("each second") || s.contains("every second") || s.contains("per second") {
        if s.contains(" over ") {
            return 1.0;
        }
        return number_before(s, &[" seconds", " second"]).unwrap_or(3.0).clamp(1.0, 15.0);
    }
    if let Some(each) = s.find("each").or_else(|| s.find("per ")) {
        // The number written right before a plural word, before "each":
        // "30/30/60 feathers that strike …, each dealing".
        // ("3 confetti streams": one word may come between.)
        let words: Vec<&str> = s[..each].split_whitespace().collect();
        let plural = |w: &str| {
            let w = w.trim_end_matches([',', '.']);
            w.len() > 2 && w.ends_with('s') && !["seconds", "hexes", "stacks", "has", "its", "is", "this"].contains(&w)
        };
        for i in (0..words.len()).rev() {
            let Some(n) = two_star(words[i]).filter(|n| *n >= 2.0 && words[i].chars().all(|c| c.is_ascii_digit() || c == '/' || c == '.')) else { continue };
            if words.get(i + 1).is_some_and(|w| plural(w)) || (words.get(i + 2).is_some_and(|w| plural(w)) && words.get(i + 1).is_some_and(|w| !w.ends_with(','))) {
                return n.clamp(1.0, 60.0);
            }
        }
        if let Some(n) = number_before(s, &[" times", " nearby enemies", " nearest enemies", " enemies"]) {
            return n.clamp(1.0, 20.0);
        }
    }
    if let Some(n) = number_before(s, &[" attacks", " times"]) {
        if s.contains("next") || s.contains("times") {
            return n.clamp(1.0, 20.0);
        }
    }
    1.0
}

/// Read what one cast does at 2 stars from an ability's text (its
/// "Passive:" lines and trait parts left out). `attack_speed` turns "for the
/// rest of combat, attacks …" into the attacks of about 15 seconds.
pub fn cast_value(ability: &str, attack_speed: f64) -> CastValue {
    let mut v = CastValue::default();
    for line in own_lines(ability) {
        if line.starts_with("Passive:") {
            continue;
        }
        let sentences: Vec<String> = line.split(". ").map(str::to_lowercase).collect();
        for (si, low) in sentences.iter().enumerate() {
            let lists = value_lists(low);
            // "Each arrow deals …" or "… per sword": the counts may be in the
            // sentence before ("the next 6 attacks … flurries of 3 arrows").
            let noun = low.strip_prefix("each ").and_then(|r| r.split_whitespace().next()).or_else(|| low.split(" per ").nth(1).and_then(|r| r.split_whitespace().next()).filter(|n| !n.starts_with("second") && !n.starts_with("hex")));
            let carried = noun.and_then(|noun| {
                let noun = noun.trim_end_matches(['.', ',']);
                let here = number_before(low, &[&format!(" {noun}s"), &format!(" {noun}es")]);
                let prev = si.checked_sub(1).and_then(|p| sentences.get(p));
                let things = here.or_else(|| prev.and_then(|p| number_before(p, &[&format!(" {noun}s"), &format!(" {noun}es"), &format!(" {noun}")])))?;
                let attacks = prev.filter(|p| p.contains("next")).and_then(|p| number_before(p, &[" attacks"])).unwrap_or(1.0);
                Some((things * attacks).clamp(1.0, 60.0))
            });
            let whole_combat = low.contains("rest of combat") && low.contains("attack");
            for (k, &(start, end, vals)) in lists.iter().enumerate() {
                let next = lists.get(k + 1).map_or(low.len(), |n| n.0);
                let after = &low[end..next.min(end + 60).min(low.len())];
                let before = &low[start.saturating_sub(40)..start];
                let m = if whole_combat { (attack_speed.max(0.5) * 15.0).round() } else { carried.unwrap_or_else(|| multiplier(low)) };
                let val = vals[1];
                // Whichever of damage, shield or heal is named first after the number.
                let first = |w: &str| after.find(w).unwrap_or(usize::MAX);
                let (d, sh, he) = (first("damage"), first("shield"), first("health").min(first("heal")));
                if sh < d && sh < he || (d == usize::MAX && he == usize::MAX && before.contains("shield")) {
                    v.tank += val;
                } else if he < d || (d == usize::MAX && (before.contains("heal") || before.contains("restor"))) {
                    v.tank += val * if low.contains("second") && !low.contains(" over ") { m } else { 1.0 };
                } else if d != usize::MAX || ((before.contains("deal") || before.contains("dealing")) && !after.contains('%')) {
                    v.damage += val * m;
                }
            }
        }
    }
    v
}

/// A unit's strength per 90 mana and its tier among units of its cost and kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Power {
    /// What one cast does at 2 stars.
    pub cast: CastValue,
    /// Damage (carries) or shields and heals (tanks) per 90 mana, at 2 stars.
    pub per90: f64,
    /// "S" to "D" among the 1-, 2- or 3-cost units of its kind; "" for other
    /// costs and for units that cannot be measured (manaless, ammo).
    pub tier: String,
    pub utility: Vec<String>,
    /// Set by the player.
    #[serde(default)]
    pub edited: bool,
    /// How it was measured: "cast" (one cast scaled to 90 mana) or
    /// "attacks" (no mana cast: its attacks and on-attack effects over the
    /// time a typical unit of its cost takes to reach 90 mana).
    #[serde(default)]
    pub basis: String,
    /// For "attacks": that time, in seconds.
    #[serde(default)]
    pub window: f64,
}

/// Mana a unit gains per attack.
pub const MANA_PER_ATTACK: f64 = 10.0;
/// Enemies assumed to be attacking a tank, to count the hits it blocks.
const ATTACKERS_ON_TANK: f64 = 2.0;

fn first_value(s: &str) -> Option<f64> {
    value_lists(s).first().map(|l| l.2[1])
}

/// What a unit without a mana cast does over `window` seconds at 2 stars:
/// its attacks (attack speed x attack damage) and its on-attack and
/// per-second effects (passives included), and for tanks the healing and
/// the damage it prevents. `ref_as` is the attack speed of the typical
/// enemy hitting it.
pub fn attack_value(ability: &str, ad: f64, attack_speed: f64, window: f64, ref_as: f64) -> CastValue {
    let attacks = attack_speed.max(0.1) * window;
    let mut v = CastValue { damage: ad * attacks, tank: 0.0 };
    for line in own_lines(ability) {
        for sentence in line.split(". ") {
            let low = sentence.to_lowercase();
            let Some(val) = first_value(&low) else { continue };
            let every = number_before(&low, &[" attacks", "rd attack", "th attack", "nd attack"]).filter(|_| low.contains("every"));
            if let Some(n) = every.filter(|n| *n >= 1.0) {
                // "Every 3rd attack … a rock that deals", "Every 3 attacks, fire 3 missiles that deal"
                let procs = attacks / n;
                // "…, fire 3 missiles that deal": a count before a plural word.
                let effect = &low[low.find(',').map_or(0, |c| c + 1)..];
                let words: Vec<&str> = effect.split_whitespace().collect();
                let count = words
                    .windows(2)
                    .find(|w| w[0].chars().all(|c| c.is_ascii_digit()) && w[1].ends_with('s') && !["seconds", "attacks"].contains(&w[1]))
                    .and_then(|w| w[0].parse::<f64>().ok())
                    .unwrap_or(1.0);
                if low.contains("damage") {
                    v.damage += procs * val * count;
                    if low.contains("replaced") {
                        v.damage -= procs * ad;
                    }
                } else if low.contains("heal") || low.contains("shield") {
                    v.tank += procs * val;
                }
            } else if low.contains("on attack") || low.contains("attacks deal") || low.contains("attacks also") {
                if low.contains("heal") {
                    v.tank += attacks * val;
                } else if low.contains("damage") {
                    v.damage += attacks * val;
                }
            } else if low.contains("every second") || low.contains("each second") || low.contains("per second") {
                if low.contains("heal") {
                    v.tank += window * val;
                } else if low.contains("damage") {
                    v.damage += window * val;
                }
            } else if low.contains("reduce all incoming damage") || low.contains("reduce incoming damage") {
                v.tank += val * ATTACKERS_ON_TANK * ref_as * window;
            }
        }
    }
    v
}

fn tier_of(score: f64) -> &'static str {
    match score {
        s if s >= 0.8 => "S",
        s if s >= 0.6 => "A",
        s if s >= 0.4 => "B",
        s if s >= 0.2 => "C",
        _ => "D",
    }
}

/// Costs that get a tier list.
pub const TIER_COSTS: [u8; 3] = [1, 2, 3];

/// Every unit's power: what a cast does per 90 mana at 2 stars and, for 1-,
/// 2- and 3-cost units, a tier among the units of the same cost and kind
/// (tank or carry), with a little for each utility. The player's tier and utility
/// changes (in `edits`) replace the reading.
pub fn rank_units(data: &mut crate::model::Dataset, edits: &std::collections::BTreeMap<String, UnitEdit>) {
    // The attack speed of a typical unit of each cost: units without a mana
    // cast are measured over the time it takes such a unit to reach 90 mana.
    let mut by_cost: std::collections::BTreeMap<u8, Vec<f64>> = std::collections::BTreeMap::new();
    for u in data.units.values().filter(|u| u.cost > 0 && u.stats.attack_speed > 0.0) {
        by_cost.entry(u.cost).or_default().push(u.stats.attack_speed);
    }
    let all: Vec<f64> = by_cost.values().flatten().copied().collect();
    let avg = |v: &[f64]| if v.is_empty() { 0.75 } else { v.iter().sum::<f64>() / v.len() as f64 };
    let mut measured: Vec<(String, u8, Kind, f64, usize)> = Vec::new();
    for u in data.units.values_mut() {
        let text = u.ability.as_ref().map_or("", |a| a.text.as_str());
        let cast = cast_value(text, u.stats.attack_speed);
        let kind = u.profile.as_ref().map_or(Kind::Carry, |p| p.kind);
        let mana = u.stats.mana;
        let special = mana < 10.0 || u.role.contains("(ammo)") || u.role.contains("(time)") || u.role.contains("manaless");
        let raw = if kind == Kind::Tank { cast.tank } else { cast.damage };
        let util = utility(text);
        let (cast, per90, basis, window) = if !special && raw > 0.0 {
            (cast, raw * 90.0 / mana, "cast", 0.0)
        } else {
            let ref_as = avg(by_cost.get(&u.cost).map(Vec::as_slice).unwrap_or(&all));
            let window = 90.0 / MANA_PER_ATTACK / ref_as;
            let v = attack_value(text, u.stats.damage, u.stats.attack_speed, window, ref_as);
            let value = if kind == Kind::Tank { v.tank } else { v.damage };
            (v, value, "attacks", window)
        };
        if per90 > 0.0 && TIER_COSTS.contains(&u.cost) {
            measured.push((u.api.clone(), u.cost, kind, per90, util.len()));
        }
        u.power = Some(Power { cast, per90, tier: String::new(), utility: util, edited: false, basis: basis.into(), window });
    }
    for (api, cost, kind, value, utils) in &measured {
        let peers: Vec<f64> = measured.iter().filter(|m| m.1 == *cost && m.2 == *kind).map(|m| m.3).collect();
        let below = peers.iter().filter(|p| **p < *value).count() as f64;
        let pct = if peers.len() > 1 { below / (peers.len() - 1) as f64 } else { 0.5 };
        let score = pct * 0.85 + (*utils as f64 * 0.06).min(0.24);
        if let Some(p) = data.units.get_mut(api).and_then(|u| u.power.as_mut()) {
            p.tier = tier_of(score).into();
        }
    }
    for (api, e) in edits {
        if let Some(p) = data.units.get_mut(api).and_then(|u| u.power.as_mut()) {
            if let Some(t) = &e.tier {
                p.tier = t.clone();
                p.edited = true;
            }
            if let Some(u) = &e.utility {
                p.utility = u.clone();
                p.edited = true;
            }
        }
    }
}

#[cfg(test)]
mod power_tests {
    use super::*;

    #[test]
    fn utility_comes_from_the_ability_only() {
        let annie = "Gain 325/375/525/700 (AP) Shield for 4 seconds. Unleash a cone of fire, dealing 80/120/180/305 (AP) magic damage to enemies. 1% Burn and Wound them for 4 seconds.";
        assert_eq!(utility(annie), vec!["burn", "wound"]);
        let taric = "Grant 275/350/500/650 (AP) Shield to Taric and a nearby damaged ally for 4 seconds.";
        assert_eq!(utility(taric), vec!["shield_allies"]);
        let nasus = "Create a field. While active, heal 100/130/225/335 (AP) each second and allies within the field heal 20/30/50/75 (AP). Enemies are Captivated.\nCaptivated enemies grant bonuses to Classical champions.";
        assert_eq!(utility(nasus), vec!["heal_allies"]);
        let ksante = "Charge, Stunning them for 1.25 seconds. After charging, Taunt nearby enemies.\nHeartsteel Upgrade: Gain 25 Armor and shred them.";
        assert_eq!(utility(ksante), vec!["stun", "taunt"], "the trait upgrade's shred is not the unit's");
        assert!(utility("Hurl a fireball.").is_empty());
        assert_eq!(utility("Malzahar: 30% Shredding enemies."), vec!["shred"]);
    }

    #[test]
    fn cast_values_at_two_stars() {
        let c = |t: &str| cast_value(t, 0.75);
        assert_eq!(c("After a brief delay, deal 440/660/1000/1700 (AP) magic damage to the current target.").damage, 660.0);
        assert_eq!(c("Convene the K/DA fan club, throwing 3 confetti streams at the target that each deal 70/105/155/275 (AP) magic damage.").damage, 315.0);
        let sett = c("Passive: Gain 30% more max Health from all sources.\nActive: Heal 228/260.5/310.5/361 (APHP). Strike the target twice, dealing 49/88/159/229.5 (HP) physical damage on each hit.");
        assert_eq!((sett.tank, sett.damage), (260.5, 176.0));
        let braum = c("Gain 385/523/731.5 (APHP) Shield for 4 seconds. Then slam the ground, dealing 120/180/300 (AP) magic damage to adjacent enemies and Stunning them for 1.5 seconds.");
        assert_eq!((braum.tank, braum.damage), (523.0, 180.0));
        assert_eq!(c("Become boisterous for 5 seconds, restoring 79/100/135.5/174 (HPAP) Health per second and dealing 117/182.5/284.5/437 (HPAP) bonus magic damage on attack.").tank, 500.0);
        assert_eq!(c("The next 6 attacks have 50% (AP) Attack Speed and are replaced with flurries of 3 arrows. Each arrow deals 35/53/80/135 (AD) physical damage.").damage, 53.0 * 18.0);
        assert_eq!(c("Release a stream of notes, dealing 550/825/1240/2110 (AP) magic damage over 2.5 seconds.").damage, 825.0, "already a total");
        assert_eq!(c("Passive: Every 3rd attack deals 120/180/270 (AD) physical damage.").damage, 0.0);
        // Taric: a shield for him and a damaged ally is not damage.
        let taric = c("Grant 275/350/500/650 (AP) Shield to Taric and a nearby damaged ally for 4 seconds.");
        assert_eq!((taric.tank, taric.damage), (350.0, 0.0));
        // Viego: the swords are counted in the sentence before.
        assert_eq!(c("Summon 11 swords around the target. After a brief delay, impale them, dealing 29/45/70 (ADAP) physical damage per sword.").damage, 45.0 * 11.0);
        // Xayah: a count that is itself a list.
        assert_eq!(c("Summon 30/30/60 feathers that strike the target, each dealing 26/40/166 (ADAP) physical damage and reducing Armor by 1.").damage, 40.0 * 30.0);
        // Yunara: an attack change for the rest of combat, about 15 seconds of attacks.
        assert_eq!(cast_value("For the rest of combat, attacks fire an additional orb that deals 17/26/40/68 (ADAP) physical damage.", 0.7).damage, 26.0 * 11.0);
    }

    #[test]
    fn units_without_a_cast_are_measured_over_attacks() {
        // 9 attacks' time for a typical unit attacking 0.75 times a second: 12 s.
        let w = 90.0 / MANA_PER_ATTACK / 0.75;
        // Gnar: 40 AD at 0.7 AS (8.4 attacks); every 3rd is a 180 rock instead.
        let gnar = attack_value("Passive: Every 3rd attack is replaced with a rock that deals 120/180/270/460 (AD) physical damage and grants Gnar 9% (AP) Attack Speed.", 40.0, 0.7, w, 0.75);
        let attacks = 0.7 * w;
        assert!((gnar.damage - (40.0 * attacks + attacks / 3.0 * (180.0 - 40.0))).abs() < 1e-6, "{}", gnar.damage);
        // Kai'Sa: every 3 attacks, 3 missiles of 59.
        let kaisa = attack_value("Passive: Every 3 attacks, fire 3 missiles that deal 39/59/95 (ADAP) physical damage.\nActive: Gain 15% Attack Speed for the rest of combat.", 30.0, 0.75, w, 0.75);
        assert!((kaisa.damage - (30.0 * 9.0 + 3.0 * 3.0 * 59.0)).abs() < 1e-6, "{}", kaisa.damage);
        // Olaf: heals 27.5 on every attack.
        let olaf = attack_value("Passive: On attack, heal 18.5/27.5/46/64.5 (HPAP).\nOn death, instead heal to full.", 60.0, 0.75, w, 0.75);
        assert!((olaf.tank - 27.5 * 9.0).abs() < 1e-6, "{}", olaf.tank);
        // Kennen: 16 less damage from each hit (2 attackers), and a zap every second.
        let kennen = attack_value("Passive: Reduce all incoming damage by 13/16/21/24 (AP). Every second, zap adjacent enemies, dealing 12/18/30/50 (AP) magic damage.", 45.0, 0.7, w, 0.75);
        assert!((kennen.tank - 16.0 * 2.0 * 0.75 * w).abs() < 1e-6, "{}", kennen.tank);
        assert!((kennen.damage - (45.0 * 0.7 * w + 18.0 * w)).abs() < 1e-6);
    }

    #[test]
    fn tiers_within_cost_and_kind() {
        use crate::model::{Ability, Dataset, Unit, UnitStats};
        let unit = |api: &str, cost: u8, role: &str, mana: f64, text: &str| {
            (api.to_string(), Unit { api: api.into(), name: api.into(), cost, role: role.into(), stats: UnitStats { mana, ..Default::default() }, ability: Some(Ability { text: text.into(), ..Default::default() }), ..Default::default() })
        };
        let mut d = Dataset {
            units: [
                unit("Big", 2, "Magic Caster", 50.0, "Deal 400/800/1200 (AP) magic damage."),
                unit("Mid", 2, "Magic Caster", 50.0, "Deal 300/500/900 (AP) magic damage."),
                unit("Low", 2, "Magic Caster", 90.0, "Deal 100/200/300 (AP) magic damage."),
                unit("Tank", 2, "Magic Tank", 60.0, "Gain 300/400/500 (AP) Shield."),
                unit("Gnar", 1, "Hybrid Specialist (ammo)", 3.0, "Every 3rd attack deals 120/180/270 (AD) damage."),
                unit("Five", 5, "Magic Caster", 50.0, "Deal 900/1500/9999 (AP) magic damage."),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        apply_edits(&mut d, &Default::default());
        rank_units(&mut d, &Default::default());
        let tier = |a: &str| d.units[a].power.as_ref().unwrap().tier.clone();
        assert_eq!((tier("Big"), tier("Mid"), tier("Low")), ("S".to_string(), "B".to_string(), "D".to_string()));
        assert_eq!(d.units["Big"].power.as_ref().unwrap().per90, 800.0 * 90.0 / 50.0);
        assert_eq!(tier("Tank"), "B", "alone among 2-cost tanks: the middle");
        let gnar = d.units["Gnar"].power.clone().unwrap();
        assert_eq!(gnar.basis, "attacks", "no mana cast: measured over attacks");
        assert_eq!(tier("Five"), "", "tier lists are for 1-3 costs");
        assert!(d.units["Five"].power.as_ref().unwrap().per90 > 0.0, "but its value is still measured");
        let mut edits = std::collections::BTreeMap::new();
        edits.insert("Low".to_string(), UnitEdit { tier: Some("A".into()), utility: Some(vec!["stun".into()]), ..Default::default() });
        rank_units(&mut d, &edits);
        let low = d.units["Low"].power.clone().unwrap();
        assert_eq!((low.tier.as_str(), low.utility.clone(), low.edited), ("A", vec!["stun".to_string()], true));
    }
}
