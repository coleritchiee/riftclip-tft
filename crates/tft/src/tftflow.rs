//! Reading tftflow.com. The site is WordPress; its data comes in two forms:
//!
//! - Scripts its pages load that assign JSON to globals, e.g.
//!   `Object.assign(window.compositionDataGlobal,{...});`: every comp of the
//!   current set (tier, conditions, board, items, augments), and the units,
//!   items (with recipes) and augments. These are read as text: the JSON is
//!   taken out of the script, nothing is run.
//! - Each comp's page (its rendered HTML, which the WordPress REST API returns
//!   as `content.rendered`): the carries' item builds and "When to Play" (core
//!   and good items, and which items each component should go into).

use crate::model::*;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub const SITE: &str = "https://tftflow.com";
/// A page that loads every data script.
pub const BUILDER_URL: &str = "https://tftflow.com/team-builder";

pub const COMPS_GLOBAL: &str = "compositionDataGlobal";
pub const UNITS_GLOBAL: &str = "championDataGlobal";
pub const ITEMS_GLOBAL: &str = "itemTooltipDataGlobal";
pub const AUGMENTS_GLOBAL: &str = "augmentTooltipDataGlobal";
pub const TRAITS_GLOBAL: &str = "traitTooltipDataGlobal";

/// The JSON object a script assigns to `window.<name>`, if it does.
pub fn extract_global(script: &str, name: &str) -> Option<Value> {
    let marker = format!("Object.assign(window.{name},");
    let start = script.find(&marker)? + marker.len();
    serde_json::Deserializer::from_str(&script[start..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// Same-site script URLs a page loads, absolute.
pub fn script_urls(page: &str) -> Vec<String> {
    let doc = Html::parse_document(page);
    let sel = Selector::parse("script[src]").unwrap();
    let mut out: Vec<String> = doc
        .select(&sel)
        .filter_map(|s| s.value().attr("src"))
        .filter_map(|src| {
            if src.starts_with('/') && !src.starts_with("//") {
                Some(format!("{SITE}{src}"))
            } else if src.starts_with(SITE) {
                Some(src.to_string())
            } else {
                None
            }
        })
        .filter(|u| u.split('?').next().is_some_and(|p| p.ends_with(".js")))
        .collect();
    out.dedup();
    out
}

fn abs(url: &str) -> String {
    if url.starts_with('/') {
        format!("{SITE}{url}")
    } else {
        url.to_string()
    }
}

// ---------------------------------------------------------------- bundles

#[derive(Deserialize)]
struct RawCondition {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(rename = "tierModifier", default)]
    modifier: Option<Value>,
    #[serde(default)]
    data: Value,
    #[serde(rename = "linkedEntity", default)]
    linked: Value,
}

impl RawCondition {
    fn into_condition(self) -> Condition {
        let modifier = match &self.modifier {
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0) as i32,
            Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
            _ => 0,
        };
        let api = self
            .data
            .get("apiName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        match self.kind.as_str() {
            "Augments" => Condition {
                kind: ConditionKind::Augment,
                api,
                modifier,
            },
            "Items" => Condition {
                kind: ConditionKind::Item,
                api,
                modifier,
            },
            _ => {
                let linked = self
                    .linked
                    .get("apiName")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let id = self
                    .data
                    .get("ID")
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                let what = if linked.is_empty() {
                    format!("custom condition {id}")
                } else {
                    format!("custom condition {id} ({linked})")
                };
                Condition {
                    kind: ConditionKind::Custom,
                    api: what,
                    modifier,
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct RawComp {
    #[serde(rename = "ID")]
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    representative_champion: String,
    #[serde(default)]
    composition_tier: String,
    #[serde(default)]
    max_composition_tier: String,
    #[serde(default)]
    damage_type: String,
    #[serde(default)]
    required_condition: Option<RawCondition>,
    #[serde(default)]
    strong_conditions: Vec<RawCondition>,
    #[serde(default)]
    main_champions: Vec<Value>,
    #[serde(default)]
    composition_champions: Vec<Value>,
    #[serde(default)]
    composition_items: Vec<Value>,
    #[serde(default)]
    composition_augments: Vec<Value>,
    #[serde(default)]
    variation_order: Vec<Value>,
    #[serde(default)]
    composition_trait_breakpoints: Vec<Value>,
}

fn names(list: &[Value], key: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in list {
        if let Some(s) = v.get(key).and_then(Value::as_str) {
            if !s.is_empty() && !out.iter().any(|o| o == s) {
                out.push(s.to_string());
            }
        }
    }
    out
}

/// The comps in the comps script, without what only their pages have.
/// Comps that cannot be read are left out.
pub fn parse_comps(global: &Value) -> Vec<Comp> {
    let Some(map) = global.as_object() else {
        return Vec::new();
    };
    let mut comps: Vec<Comp> = map
        .values()
        .filter_map(|v| serde_json::from_value::<RawComp>(v.clone()).ok())
        .map(|r| {
            let tier = Tier::parse(&r.composition_tier).unwrap_or(Tier::C);
            let max_tier = Tier::parse(&r.max_composition_tier)
                .unwrap_or(tier)
                .max(tier);
            let econ = r
                .variation_order
                .first()
                .and_then(|v| v.get("econ_strategy"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let variations = r
                .variation_order
                .iter()
                .map(|v| (str_field(v, "variation_name"), str_field(v, "econ_strategy")))
                .filter(|(n, _)| !n.is_empty())
                .collect();
            let traits = r
                .composition_trait_breakpoints
                .iter()
                .map(|t| (str_field(t, "trait_api_name"), str_field(t, "active_breakpoint").parse().unwrap_or(0)))
                .filter(|(t, n)| !t.is_empty() && *n > 0)
                .collect();
            Comp {
                id: r.id,
                name: r.name,
                url: abs(&r.url),
                tier,
                max_tier,
                damage: r.damage_type,
                econ,
                representative: r.representative_champion,
                required: r.required_condition.map(RawCondition::into_condition),
                strong: r
                    .strong_conditions
                    .into_iter()
                    .map(RawCondition::into_condition)
                    .collect(),
                board: names(&r.main_champions, "champion"),
                units: names(&r.composition_champions, "champion_apiname"),
                items: names(&r.composition_items, "item_api_name"),
                augments: names(&r.composition_augments, "augment_api_name"),
                description: String::new(),
                carries: Vec::new(),
                core_items: Vec::new(),
                good_items: Vec::new(),
                components: Vec::new(),
                board_slots: Vec::new(),
                augment_setup: Vec::new(),
                openers: Vec::new(),
                conditions: Vec::new(),
                variations,
                traits,
            }
        })
        .collect();
    comps.sort_by(|a, b| b.tier.cmp(&a.tier).then_with(|| a.name.cmp(&b.name)));
    comps
}

fn str_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Plain text from tftflow's tooltip HTML: line breaks kept, stat icons
/// written as short names ("AD", "AP", "HP", ...), everything else dropped.
pub fn plain_text(html: &str) -> String {
    let doc = Html::parse_fragment(html);
    let mut out = String::new();
    for node in doc.root_element().descendants() {
        match node.value() {
            scraper::Node::Text(t) => out.push_str(t),
            scraper::Node::Element(e) if e.name() == "br" => out.push('\n'),
            scraper::Node::Element(e) if e.name() == "img" => {
                let alt = e.attr("alt").unwrap_or_default().to_lowercase();
                let key = alt.trim_start_matches("icon_").trim_end_matches(" icon").trim();
                let short = match key {
                    "ad" => "AD",
                    "ap" => "AP",
                    "health" | "hp" => "HP",
                    "armor" => "Armor",
                    "mr" | "magicresist" => "MR",
                    "as" | "attackspeed" => "AS",
                    "mana" | "manaregen" => "Mana",
                    "range" => "Range",
                    "crit" | "critchance" => "Crit",
                    "critdamage" => "Crit Damage",
                    "armormr" => "Armor & MR",
                    "dura" | "durability" => "Durability",
                    "damageamp" => "Damage Amp",
                    "adap" => "AD & AP",
                    "apad" => "AP & AD",
                    "omnivamp" => "Omnivamp",
                    "shield" => "Shield",
                    _ => "",
                };
                // Other icons (traits and the like) are followed by their name.
                out.push_str(short);
            }
            _ => {}
        }
    }
    // Tidy spaces, keeping line breaks.
    out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n").trim().to_string()
}

fn num_field(v: &Value, key: &str) -> f64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

pub fn parse_units(global: &Value) -> BTreeMap<String, Unit> {
    let Some(map) = global.as_object() else {
        return BTreeMap::new();
    };
    map.iter()
        .filter(|(_, v)| v.get("teamBuilder").and_then(Value::as_str) != Some("No"))
        .map(|(api, v)| {
            let traits: Vec<String> = v
                .get("traits")
                .and_then(Value::as_array)
                .map(|t| t.iter().map(|t| str_field(t, "apiName")).filter(|n| !n.is_empty()).collect())
                .unwrap_or_default();
            let icon = [str_field(v, "tileIcon_url"), str_field(v, "squareIcon_url"), str_field(v, "icon_url")].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
            let role = crate::units::role_name(&str_field(v, "character_role_apiName"));
            let ability = v.get("abilities").and_then(Value::as_array).and_then(|a| a.iter().find(|x| str_field(x, "variant") == "default").or_else(|| a.first())).map(|a| Ability {
                name: str_field(a, "name"),
                text: plain_text(&str_field(a, "desc_parsed")),
                icon: abs(&str_field(a, "icon_url")),
            });
            let unlock = v.get("unlock_conditions").filter(|u| u.is_object()).map(|u| {
                let list = |key: &str| u.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
                Unlock {
                    level: str_field(u, "required_level").parse().ok(),
                    text: list("description_parsed").iter().filter_map(Value::as_str).map(plain_text).filter(|t| !t.is_empty()).collect(),
                    units: list("associated_champions").iter().map(|c| (str_field(c, "apiName"), str_field(c, "required_star_level").parse().unwrap_or(0))).filter(|(a, _)| !a.is_empty()).collect(),
                    items: list("associated_items").iter().map(|c| str_field(c, "apiName")).filter(|a| !a.is_empty()).collect(),
                    traits: list("associated_traits").iter().map(|c| str_field(c, "apiName")).filter(|a| !a.is_empty()).collect(),
                }
            });
            let stats = UnitStats {
                hp: num_field(v, "hp"),
                mana: num_field(v, "mana"),
                initial_mana: num_field(v, "initialMana"),
                damage: num_field(v, "damage"),
                attack_speed: num_field(v, "attackSpeed"),
                range: num_field(v, "range"),
                armor: num_field(v, "armor"),
                magic_resist: num_field(v, "magicResist"),
                crit_chance: num_field(v, "critChance"),
            };
            let profile = (!role.is_empty()).then(|| crate::units::classify(&role, ability.as_ref().map_or("", |a| a.text.as_str())));
            let unit = Unit { api: api.clone(), name: str_field(v, "name"), cost: str_field(v, "cost").parse().unwrap_or(0), icon: abs(&icon), traits, role, stats, ability, unlock, profile, power: None };
            (api.clone(), unit)
        })
        .collect()
}

pub fn parse_items(global: &Value) -> BTreeMap<String, Item> {
    let Some(map) = global.as_object() else {
        return BTreeMap::new();
    };
    map.iter()
        .map(|(api, v)| {
            let recipe = v
                .get("recipe")
                .and_then(Value::as_array)
                .map(|r| {
                    r.iter()
                        .map(|c| str_field(c, "apiName"))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            (
                api.clone(),
                Item {
                    api: api.clone(),
                    name: str_field(v, "name"),
                    icon: abs(&str_field(v, "icon_url")),
                    recipe,
                },
            )
        })
        .collect()
}

pub fn parse_augments(global: &Value) -> BTreeMap<String, Augment> {
    let Some(map) = global.as_object() else {
        return BTreeMap::new();
    };
    map.iter()
        .map(|(api, v)| {
            (
                api.clone(),
                Augment {
                    api: api.clone(),
                    name: str_field(v, "name"),
                    icon: abs(&str_field(v, "icon_url")),
                },
            )
        })
        .collect()
}

pub fn parse_traits(global: &Value) -> BTreeMap<String, Trait> {
    let Some(map) = global.as_object() else {
        return BTreeMap::new();
    };
    map.iter()
        .map(|(api, v)| {
            let mut effects: Vec<(u32, String)> = v
                .get("effects")
                .and_then(Value::as_array)
                .map(|e| e.iter().filter_map(|e| Some((str_field(e, "minUnits").parse().ok()?, str_field(e, "prestige").to_lowercase()))).collect())
                .unwrap_or_default();
            effects.sort_by_key(|e| e.0);
            effects.dedup_by_key(|e| e.0);
            let (breakpoints, styles) = effects.into_iter().unzip();
            // The description, and the lines that start with a breakpoint "(N)".
            let text = plain_text(&str_field(v, "desc_parsed"));
            let mut desc = Vec::new();
            let mut effects: Vec<(u32, String)> = Vec::new();
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let n = line.strip_prefix('(').and_then(|r| r.split_once(')')).and_then(|(n, rest)| Some((n.trim().parse::<u32>().ok()?, rest.trim())));
                match n {
                    Some((n, rest)) if !rest.is_empty() && !effects.iter().any(|(m, r)| *m == n && r == rest) => effects.push((n, rest.to_string())),
                    Some(_) => {}
                    None => desc.push(line.to_string()),
                }
            }
            let mut t = Trait { api: api.clone(), name: str_field(v, "name"), icon: abs(&str_field(v, "icon_url")), breakpoints, styles, desc: desc.join("\n"), effects, tags: None };
            t.tags = Some(crate::traits::classify(&t));
            (api.clone(), t)
        })
        .collect()
}

// ---------------------------------------------------------------- comp pages

/// What a comp's page adds to the comps script.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageInfo {
    pub description: String,
    pub carries: Vec<Carry>,
    pub core_items: Vec<String>,
    pub good_items: Vec<String>,
    pub components: Vec<ComponentRow>,
    pub board_slots: Vec<BoardSlot>,
    pub augment_setup: Vec<String>,
    pub openers: Vec<Opener>,
    pub conditions: Vec<ConditionGroup>,
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("valid selector")
}

fn has_class(e: &ElementRef, class: &str) -> bool {
    e.value().classes().any(|c| c == class)
}

fn child_elements<'a>(e: &ElementRef<'a>) -> impl Iterator<Item = ElementRef<'a>> {
    e.children().filter_map(ElementRef::wrap)
}

fn text(e: &ElementRef) -> String {
    e.text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The item API names in an element (images carrying `data-item-apiname`).
fn item_names(e: &ElementRef) -> Vec<String> {
    let img = sel("[data-item-apiname]");
    let mut out: Vec<String> = Vec::new();
    for i in e.select(&img) {
        if let Some(a) = i.value().attr("data-item-apiname") {
            if !out.iter().any(|o| o == a) {
                out.push(a.to_string());
            }
        }
    }
    out
}

/// One build slot: a `.build-item`, whose choices are in `data-api-names`
/// (flex slots) or its image.
fn slot(e: &ElementRef) -> Vec<String> {
    if let Some(list) = e.value().attr("data-api-names") {
        let v: Vec<String> = list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !v.is_empty() {
            return v;
        }
    }
    let mut v = item_names(e);
    if v.is_empty() {
        // Flex slots carry the item only in the image's alt text.
        let img = sel("img[alt]");
        v.extend(
            e.select(&img)
                .filter_map(|i| i.value().attr("alt"))
                .filter(|a| a.starts_with("DA_") || a.starts_with("TFT"))
                .map(String::from),
        );
    }
    v
}

fn parse_build(b: &ElementRef) -> Option<Build> {
    let label = b
        .select(&sel(".build-label"))
        .next()
        .map(|l| {
            l.children()
                .filter_map(|n| n.value().as_text().map(|t| t.trim().to_string()))
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let items = b.select(&sel(".build-items")).next()?;
    let mut slots = Vec::new();
    for c in child_elements(&items) {
        if has_class(&c, "build-item") && !has_class(&c, "flex-alt-item") {
            slots.push(slot(&c));
        } else if has_class(&c, "flex-build-item-container") {
            if let Some(first) = child_elements(&c)
                .find(|x| has_class(x, "build-item") && !has_class(x, "flex-alt-item"))
            {
                let mut s = slot(&first);
                // Alternatives listed separately but missing from the first's list.
                for alt in child_elements(&c).filter(|x| has_class(x, "flex-alt-item")) {
                    for a in item_names(&alt) {
                        if !s.contains(&a) {
                            s.push(a);
                        }
                    }
                }
                slots.push(s);
            }
        }
    }
    slots.retain(|s| !s.is_empty());
    (!slots.is_empty()).then_some(Build { label, slots })
}

/// Read a comp's page (whole page or just its content).
pub fn parse_comp_page(html: &str) -> PageInfo {
    let doc = Html::parse_fragment(html);
    let mut info = PageInfo::default();

    // Carries: listed in order in the champion picker, with their builds in
    // the same order below it.
    let picker = sel(".comp-content-champion-select .builder-champion-item");
    let units: Vec<(String, bool)> = doc
        .select(&picker)
        .filter_map(|e| {
            let api = e
                .select(&sel("[data-champion-apiname]"))
                .next()?
                .value()
                .attr("data-champion-apiname")?
                .to_string();
            let primary = e.select(&sel(".carry-badge--primary")).next().is_some();
            Some((api, primary))
        })
        .collect();
    let infos: Vec<ElementRef> = doc.select(&sel(".comp-champion-info")).collect();
    for (i, (unit, primary)) in units.into_iter().enumerate() {
        let builds = infos
            .get(i)
            .and_then(|block| block.select(&sel(".comp-profile-builds-container")).next())
            .map(|c| {
                c.select(&sel(".comp-item-build"))
                    .filter_map(|b| parse_build(&b))
                    .collect()
            })
            .unwrap_or_default();
        info.carries.push(Carry {
            unit,
            primary,
            builds,
        });
    }

    // When to Play.
    if let Some(wtp) = doc.select(&sel(".when-to-play-body--static")).next() {
        info.description = wtp
            .select(&sel(".wtp-description"))
            .next()
            .map(|d| text(&d))
            .unwrap_or_default();
        for group in wtp.select(&sel(".wtp-core-items-group")) {
            let label = group
                .select(&sel(".wtp-core-items-label"))
                .next()
                .map(|l| text(&l))
                .unwrap_or_default();
            let items = group
                .select(&sel(".wtp-component-items"))
                .next()
                .map(|i| item_names(&i))
                .unwrap_or_default();
            if label.starts_with("Core") {
                info.core_items = items;
            } else if label.starts_with("Good") {
                info.good_items = items;
            }
        }
        for row in wtp.select(&sel(".wtp-component-row")) {
            let Some(component) = row
                .select(&sel(".wtp-component-icon"))
                .next()
                .and_then(|i| i.value().attr("data-item-apiname"))
                .map(String::from)
            else {
                continue;
            };
            let mut results = Vec::new();
            if let Some(list) = row.select(&sel(".wtp-component-items")).next() {
                for c in child_elements(&list) {
                    let api = if c.value().attr("data-item-apiname").is_some() {
                        c.value().attr("data-item-apiname").map(String::from)
                    } else {
                        item_names(&c).into_iter().next()
                    };
                    let Some(api) = api else { continue };
                    let label = c
                        .select(&sel(".flex-label"))
                        .next()
                        .map(|l| text(&l))
                        .unwrap_or_default();
                    let label = match label.as_str() {
                        "Core" => ItemLabel::Core,
                        "Good" => ItemLabel::Good,
                        _ => ItemLabel::Ok,
                    };
                    results.push((api, label));
                }
            }
            info.components.push(ComponentRow { component, results });
        }
    }

    // The final board: hexes with a unit, and its items.
    if let Some(grid) = doc.select(&sel("#team-builder-svg #hexagon-grid")).next() {
        for hex in grid.select(&sel(".hex-container[data-index]")) {
            let Some(index) = hex.value().attr("data-index").and_then(|i| i.parse::<u8>().ok()) else { continue };
            let Some(unit) = hex.select(&sel(".champion-icon[data-champion-apiname]")).next().and_then(|u| u.value().attr("data-champion-apiname")) else {
                continue;
            };
            info.board_slots.push(BoardSlot { hex: index, unit: unit.to_string(), items: item_names(&hex) });
        }
    }

    // Augment setup: the kinds of augment to take.
    if let Some(setup) = doc.select(&sel(".comp-augment-priority")).next() {
        info.augment_setup = setup.select(&sel(".augment-tag-name")).map(|t| text(&t)).filter(|t| !t.is_empty()).collect();
    }

    // Openers: a formula (slots of units or a trait) and an example board.
    if let Some(list) = doc.select(&sel(".custom-openers-container")).next() {
        for o in list.select(&sel(".custom-opener-container")) {
            let name = o.select(&sel(".custom-opener-name")).next().map(|n| text(&n)).unwrap_or_default();
            let formula = o
                .select(&sel(".custom-opener-formula .custom-opener-slot"))
                .map(|slot| OpenerSlot {
                    units: slot.select(&sel("[data-champion-apiname]")).filter_map(|u| u.value().attr("data-champion-apiname")).map(String::from).collect(),
                    trait_api: slot.select(&sel("[data-trait-apiname]")).next().and_then(|t| t.value().attr("data-trait-apiname")).map(String::from),
                })
                .filter(|s| !s.units.is_empty() || s.trait_api.is_some())
                .collect();
            let example = o
                .select(&sel(".custom-opener-example [data-champion-apiname]"))
                .filter_map(|u| u.value().attr("data-champion-apiname"))
                .map(String::from)
                .collect();
            info.openers.push(Opener { name, formula, example });
        }
    }

    // Conditions that raise the tier, grouped by how much.
    if let Some(body) = doc.select(&sel("#strong-conditions-body-static, .strong-conditions-body-static")).next() {
        for group in body.select(&sel(".condition-tier-group")) {
            let title = group.select(&sel(".condition-tier-title")).next().map(|t| text(&t)).unwrap_or_default();
            let modifier = title.trim_start_matches('+').split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(1);
            let mut entries = Vec::new();
            for item in group.select(&sel(".condition-item")) {
                let name = item.select(&sel(".modal-item-name")).next().map(|n| text(&n)).unwrap_or_default();
                let Some(icon) = item.select(&sel(".condition-icon-relative > img")).next() else { continue };
                let v = icon.value();
                let src = abs(v.attr("src").unwrap_or_default());
                let source = item.select(&sel(".condition-source-overlay img[alt]")).next().and_then(|i| i.value().attr("alt")).map(String::from);
                let (kind, key) = if let Some(a) = v.attr("data-augment-apiname") {
                    (ConditionKind::Augment, a.to_string())
                } else if let Some(i) = v.attr("data-item-apiname") {
                    (ConditionKind::Item, i.to_string())
                } else if let Some(id) = v.attr("data-custom-condition-id") {
                    (ConditionKind::Custom, format!("custom:{id}:{}", v.attr("data-linked-entity-apiname").unwrap_or_default()))
                } else {
                    continue;
                };
                entries.push(ConditionEntry { kind, key, name, icon: src, source });
            }
            if !entries.is_empty() {
                info.conditions.push(ConditionGroup { modifier, entries });
            }
        }
    }
    info
}

impl Comp {
    pub fn apply_page(&mut self, page: PageInfo) {
        self.description = page.description;
        self.carries = page.carries;
        self.core_items = page.core_items;
        self.good_items = page.good_items;
        self.components = page.components;
        self.board_slots = page.board_slots;
        self.augment_setup = page.augment_setup;
        self.openers = page.openers;
        if !page.conditions.is_empty() {
            self.conditions = page.conditions;
        }
    }
}

/// The set slug from a comp URL, e.g. "set19" from ".../composition/set19/rock".
pub fn set_slug(comp_url: &str) -> Option<&str> {
    let rest = &comp_url[comp_url.find("/composition/")? + "/composition/".len()..];
    rest.split('/').next().filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = include_str!("../tests/fixtures/comp_page.html");

    #[test]
    fn reads_a_global_out_of_a_script() {
        let js = r#"if(typeof window.x==='undefined'){window.x={};}
Object.assign(window.compositionDataGlobal,{"1":{"ID":1,"name":"A"}});
//# sourceURL=x"#;
        let v = extract_global(js, COMPS_GLOBAL).unwrap();
        assert_eq!(v["1"]["name"], "A");
        assert!(extract_global(js, UNITS_GLOBAL).is_none());
    }

    #[test]
    fn lists_same_site_scripts_only() {
        let page = r#"<script src="https://tftflow.com/wp-content/cache/a.js?ver=1"></script>
<script src="/wp-includes/js/b.js"></script><script src="https://cdn.jsdelivr.net/c.js"></script>
<script src="data:text/javascript;base64,AA=="></script>"#;
        assert_eq!(
            script_urls(page),
            vec![
                "https://tftflow.com/wp-content/cache/a.js?ver=1",
                "https://tftflow.com/wp-includes/js/b.js"
            ]
        );
    }

    #[test]
    fn reads_comps() {
        let v: Value = serde_json::from_str(
            r#"{"7":{"ID":7,"name":"Trickshots","url":"/composition/set19/trickshots","representative_champion":"DA_Vayne19",
            "composition_tier":"B","damage_type":"AD","max_composition_tier":"S+",
            "required_condition":{"type":"Augments","data":{"apiName":"DA_Olaf19_HeroAugment"}},
            "strong_conditions":[{"type":"Items","tierModifier":2,"data":{"apiName":"DA_Artifact_GoldCollector"}},
              {"type":"Custom","tierModifier":1,"data":{"ID":5},"linkedEntity":{"type":"Champion","apiName":"DA_Viego19"}}],
            "main_champions":[{"champion":"DA_Vayne19"},{"champion":"DA_Zac19"}],
            "composition_champions":[{"champion_apiname":"DA_Vayne19"},{"champion_apiname":"DA_Gnar19"}],
            "composition_items":[{"item_api_name":"DA_GuinsoosRageblade"}],
            "composition_augments":[{"augment_api_name":"DA_Slammin"}],
            "variation_order":[{"variation_name":"Main","econ_strategy":"Fast 8"}]},
            "8":{"ID":8,"name":"Broken","composition_tier":"S"},
            "9":"not a comp"}"#,
        )
        .unwrap();
        let comps = parse_comps(&v);
        assert_eq!(comps.len(), 2);
        assert_eq!(comps[0].name, "Broken", "strongest first");
        let c = &comps[1];
        assert_eq!(
            (c.tier, c.max_tier, c.econ.as_str()),
            (Tier::B, Tier::SPlus, "Fast 8")
        );
        assert_eq!(c.url, "https://tftflow.com/composition/set19/trickshots");
        assert_eq!(
            c.required,
            Some(Condition {
                kind: ConditionKind::Augment,
                api: "DA_Olaf19_HeroAugment".into(),
                modifier: 0
            })
        );
        assert_eq!(
            c.strong[0],
            Condition {
                kind: ConditionKind::Item,
                api: "DA_Artifact_GoldCollector".into(),
                modifier: 2
            }
        );
        assert_eq!(c.strong[1].kind, ConditionKind::Custom);
        assert_eq!(c.board, vec!["DA_Vayne19", "DA_Zac19"]);
        assert_eq!(c.units, vec!["DA_Vayne19", "DA_Gnar19"]);
        assert_eq!(set_slug(&c.url), Some("set19"));
    }

    #[test]
    fn reads_units_items_and_augments() {
        let units: Value = serde_json::from_str(
            r#"{"DA_Vayne19":{"name":"Vayne","cost":"4","teamBuilder":"Yes","tileIcon_url":"/v.png","traits":[{"apiName":"DA_DemonVision19","name":"Rock"},{"apiName":"DA_Trickshot19","name":"Trickshot"}]},
                "DA_Dummy":{"name":"Dummy","cost":"0","teamBuilder":"No"}}"#,
        )
        .unwrap();
        let u = parse_units(&units);
        assert_eq!(u.len(), 1);
        assert_eq!(
            (u["DA_Vayne19"].cost, u["DA_Vayne19"].icon.as_str()),
            (4, "https://tftflow.com/v.png")
        );
        assert_eq!(u["DA_Vayne19"].traits, vec!["DA_DemonVision19", "DA_Trickshot19"]);
        let v: Value = serde_json::from_str(
            r#"{"DA_Vayne19":{"name":"Vayne","cost":"4","hp":"750","mana":"60","initialMana":0,"damage":"60","attackSpeed":"0.75","range":"4","armor":"25","magicResist":"25","critChance":"0.25",
              "character_role_apiName":"DA_Role_AttackMarksman",
              "abilities":[{"variant":"default","name":"Darkest Hour","desc_parsed":"<span class=\"bright\">Active:</span> enhance the next 3 attacks to deal <span>175 (<img alt=\"icon_ad Icon\">)</span> damage.<br>Passive: tumble.","icon_url":"/a.png"}],
              "unlock_conditions":{"required_level":"7","description_parsed":["5 unique star levels of <img alt=\"icon_demonvision Icon\"> Rock."],"associated_champions":[{"apiName":"DA_Alune19","required_star_level":"2"}],"associated_items":[],"associated_traits":[{"apiName":"DA_DemonVision19"}]}}}"#,
        )
        .unwrap();
        let vayne = &parse_units(&v)["DA_Vayne19"];
        assert_eq!(vayne.role, "Attack Marksman");
        assert_eq!((vayne.stats.hp, vayne.stats.mana, vayne.stats.attack_speed), (750.0, 60.0, 0.75));
        let ab = vayne.ability.as_ref().unwrap();
        assert_eq!(ab.text, "Active: enhance the next 3 attacks to deal 175 (AD) damage.\nPassive: tumble.");
        let un = vayne.unlock.as_ref().unwrap();
        assert_eq!((un.level, un.text[0].as_str()), (Some(7), "5 unique star levels of Rock."));
        assert_eq!(un.units, vec![("DA_Alune19".to_string(), 2)]);
        let p = vayne.profile.as_ref().unwrap();
        assert_eq!(p.damage, Some(crate::units::Damage::Consistent));
        let items: Value = serde_json::from_str(
            r#"{"DA_Deathblade":{"name":"Deathblade","icon_url":"/d.png","recipe":[{"apiName":"DA_Component_BFSword"},{"apiName":"DA_Component_BFSword"}]},
                "DA_Component_BFSword":{"name":"B.F. Sword","recipe":[]}}"#,
        )
        .unwrap();
        let i = parse_items(&items);
        assert_eq!(
            i["DA_Deathblade"].recipe,
            vec!["DA_Component_BFSword", "DA_Component_BFSword"]
        );
        assert!(i["DA_Component_BFSword"].is_component());
        let a = parse_augments(
            &serde_json::json!({"DA_Slammin":{"name":"Slammin'","icon_url":"/s.png"}}),
        );
        assert_eq!(a["DA_Slammin"].name, "Slammin'");
    }

    #[test]
    fn reads_a_comp_page() {
        let p = parse_comp_page(PAGE);
        assert_eq!(
            p.description,
            "Play from good combat augments and a Bow opener."
        );
        assert_eq!(p.carries.len(), 2);
        let vayne = &p.carries[0];
        assert_eq!((vayne.unit.as_str(), vayne.primary), ("DA_Vayne19", true));
        assert_eq!(vayne.builds.len(), 2);
        assert_eq!(vayne.builds[0].label, "Best-in-Slot");
        assert_eq!(
            vayne.builds[0].slots,
            vec![
                vec!["DA_Artifact_GoldCollector".to_string()],
                vec!["DA_GuinsoosRageblade".into()],
                vec!["DA_InfinityEdge".into(), "DA_KrakensFury".into()]
            ]
        );
        assert_eq!(vayne.builds[1].label, "Alt Build 1");
        assert_eq!(
            (p.carries[1].unit.as_str(), p.carries[1].primary),
            ("DA_Zac19", false)
        );
        assert_eq!(p.carries[1].builds[0].slots.len(), 3);
        assert_eq!(p.core_items, vec!["DA_GuinsoosRageblade"]);
        assert_eq!(
            p.good_items,
            vec![
                "DA_Deathblade",
                "DA_InfinityEdge",
                "DA_KrakensFury",
                "DA_WarmogsArmor"
            ]
        );
        assert_eq!(p.components.len(), 2);
        assert_eq!(p.components[0].component, "DA_Component_BFSword");
        assert_eq!(
            p.components[0].results,
            vec![
                ("DA_Deathblade".to_string(), ItemLabel::Good),
                ("DA_InfinityEdge".into(), ItemLabel::Good),
                ("DA_HextechGunblade".into(), ItemLabel::Ok)
            ]
        );
        assert_eq!(
            p.components[1].results[0],
            ("DA_GuinsoosRageblade".to_string(), ItemLabel::Core)
        );
        // The final board, only from the comp's own board (not the enemy one).
        assert_eq!(
            p.board_slots,
            vec![
                BoardSlot { hex: 0, unit: "DA_Zac19".into(), items: vec!["DA_WarmogsArmor".into()] },
                BoardSlot { hex: 27, unit: "DA_Vayne19".into(), items: vec!["DA_GuinsoosRageblade".into(), "DA_KrakensFury".into()] },
            ]
        );
        assert_eq!(p.augment_setup, vec!["Econ", "Combat"]);
        assert_eq!(p.openers.len(), 1);
        let o = &p.openers[0];
        assert_eq!(o.name, "Pentakill K/DA");
        assert_eq!(o.formula.len(), 3);
        assert_eq!(o.formula[1].units, vec!["DA_Briar19", "DA_Yunara19"]);
        assert_eq!(o.formula[2].trait_api.as_deref(), Some("DA_Pentakill19"));
        assert_eq!(o.example, vec!["DA_Gnar19", "DA_Karthus19"]);
        assert_eq!(p.conditions.len(), 2);
        let g = &p.conditions[0];
        assert_eq!(g.modifier, 1);
        assert_eq!(
            (g.entries[0].kind, g.entries[0].key.as_str(), g.entries[0].source.as_deref()),
            (ConditionKind::Item, "DA_Artifact_GoldCollector", Some("Vayne"))
        );
        assert_eq!(
            (g.entries[1].kind, g.entries[1].key.as_str(), g.entries[1].name.as_str()),
            (ConditionKind::Custom, "custom:5:DA_Malzahar19", "Malzahar 3-Star")
        );
        assert_eq!((p.conditions[1].modifier, p.conditions[1].entries[0].key.as_str()), (2, "DA_Slammin"));
    }
}
