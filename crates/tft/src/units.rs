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
