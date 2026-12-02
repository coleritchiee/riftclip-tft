"use strict";
// TFT lines page: comps from tftflow.com ranked against what you say you
// have, with packages (3-4 units that synergise), pivots and feeder boards.
// Everything is entered by hand; nothing is read from the game.
// Uses the helpers in app.js (h, $, invoke, icon, fail, toast, fileUrl,
// loadPref, savePref, promptBox, confirmBox).

const TIERS = ["OP", "S+", "S", "A", "B", "C", "D"];

const lines = {
  data: null,        // tft_data: { set, fetched_at, comps, units, items, augments, traits }
  analysis: null,    // tft_analysis: { packages, feeders, comp_packages, pivots, comp_feeders, hidden_* }
  edits: null,       // tft_get_edits
  loading: false,
  error: null,
  ranked: [],
  inv: Object.assign({ components: [], items: [], units: [], augments: [], conditions: [] }, loadPref("tftInventory", {})),
  view: loadPref("tftView", "lines"), // "lines", "packages" or "feeders"
  detail: null,      // comp id shown in full
  itemQuery: "",
  augmentQuery: "",
  listQuery: "",
  draft: null,       // { kind: "packages"|"feeders", name, units: [], replaces: id|null } while adding or editing
  draftQuery: "",
  tags: { comps: [], units: [], all_comp_units: false, saves: [] }, // tft_get_tags
  history: null,     // tft_history: { games, stats, recordings }
  ex: Object.assign({ include: [], exclude: [], patch: null, min_count: 3, group: { kind: "units" }, sort: "count", desc: true, query: "" }, loadPref("tftExplorer", {})),
  exAnswer: null,    // tft_explore
  exProgress: null,  // last tft-collect event
  exSource: loadPref("tftExSource", { source: "challenger", players: 50, games: 20 }),
  historyBusy: false,
};
if (!Array.isArray(lines.inv.conditions)) lines.inv.conditions = [];
if (!Array.isArray(lines.inv.contested)) lines.inv.contested = [];

async function openLines(refresh) {
  if (lines.loading) return;
  if (lines.data && !refresh) { renderLines(); return; }
  lines.loading = true;
  lines.error = null;
  renderLines();
  try {
    await loadTftData(refresh);
  } catch (e) {
    lines.error = String(e && e.message ? e.message : e);
  }
  lines.loading = false;
  renderLines();
}

async function loadTftData(refresh) {
  lines.data = await invoke("tft_data", { refresh: !!refresh });
  loadMeta().then(() => { if (lines.view === "lines") renderLines(); }).catch(() => {});
  const d = lines.data;
  // Picks from an older set that no longer exist are dropped.
  lines.inv.components = lines.inv.components.filter((a) => d.items[a]);
  lines.inv.items = lines.inv.items.filter((a) => d.items[a]);
  lines.inv.units = lines.inv.units.filter((a) => d.units[a]);
  lines.inv.augments = lines.inv.augments.filter((a) => d.augments[a]);
  [lines.analysis, lines.edits, lines.tags] = await Promise.all([invoke("tft_analysis"), invoke("tft_get_edits"), invoke("tft_get_tags")]);
  lines.tags = Object.assign({ comps: [], units: [], all_comp_units: false, saves: [] }, lines.tags || {});
  await rerank();
}

// Icons arrive in the background on first use; show the local copies then.
if (tauri.event) tauri.event.listen("tft-images", () => {
  if (lines.data) invoke("tft_data", { refresh: false }).then((d) => { lines.data = d; renderLines(); }).catch(() => {});
}).catch(() => {});

async function rerank() {
  savePref("tftInventory", lines.inv);
  if (!lines.data) return;
  const units = lines.inv.units;
  const [ranked, plan, pro] = await Promise.all([
    invoke("tft_rank", { inventory: lines.inv }),
    invoke("tft_hold_plan", { inventory: lines.inv }).catch(() => null),
    units.length >= 2 ? invoke("tft_pro_advice", { units }).catch(() => null) : Promise.resolve(null),
  ]);
  lines.ranked = ranked;
  lines.plan = plan;
  lines.pro = pro;
}

function changeInv(fn) {
  fn(lines.inv);
  rerank().then(renderLines).catch(fail);
}

function removeOne(list, api) {
  const i = list.indexOf(api);
  if (i >= 0) list.splice(i, 1);
}

/** The TFT page's sections, by what you are doing: playing a game,
 * looking things up, going over your own games, following the meta. */
const TFT_GROUPS = [
  { id: "play", label: "Play", icon: "target", hint: "During a game: lines for what you have, and shop tags",
    tabs: [["lines", "Lines", "Lines ranked for what you have, stage 1 holds and what top players did"], ["tags", "Shop tags", "Units to frame in the shop"]] },
  { id: "learn", label: "Learn", icon: "book", hint: "Units, tier lists, traits, packages and feeders",
    tabs: [["units", "Units", "Every unit with its category and utility, editable"], ["tiers", "Tier lists", "Units by strength per 90 mana, at 2 stars"], ["traits", "Traits", "Every trait with its scope and kind"], ["packages", "Packages", "3-4 units that work together, and the comps they go in"], ["feeders", "Feeders", "Early boards that play into real lines"]] },
  { id: "improve", label: "Improve", icon: "trend", hint: "Your games against top players, sessions and LP",
    tabs: [["review", "Review", "Where you lose placements, leveling, sessions and LP"], ["history", "History", "Your games from Riot's API"]] },
  { id: "meta", label: "Meta", icon: "signal", hint: "Top players' openers, leveling and augments, and the ladder",
    tabs: [["ladder", "Comps", "How each comp really does on the ladder, against tftflow's tier"], ["augments", "Augments & units", "Augments, units and 3-stars by how much they move placement"], ["streamers", "Streamers", "Tracked players: openers, leveling, augments, what changed"], ["explorer", "Explorer", "Every board from the ladder, filtered"]] },
];
const groupOf = (view) => TFT_GROUPS.find((g) => g.tabs.some(([v]) => v === view)) || TFT_GROUPS[0];
// The last tab opened in each group.
lines.lastTab = loadPref("tftLastTab", {});
lines.showSpecial = loadPref("tftShowSpecial", false);

function setLinesView(v) {
  lines.view = v;
  lines.detail = null;
  lines.lastTab[groupOf(v).id] = v;
  savePref("tftView", v);
  savePref("tftLastTab", lines.lastTab);
  renderLines();
}

function setLinesGroup(id) {
  const g = TFT_GROUPS.find((x) => x.id === id);
  setLinesView(lines.lastTab[id] && g.tabs.some(([v]) => v === lines.lastTab[id]) ? lines.lastTab[id] : g.tabs[0][0]);
}

/** A small count or marker on a tab. */
function tabBadge(v) {
  const d = lines.data;
  if (!d) return null;
  const n = v === "packages" || v === "feeders" ? lines.analysis && lines.analysis[v].length
    : v === "tags" ? Object.keys(taggedUnits()).length
    : v === "streamers" ? st.view && st.view.players.length
    : null;
  if (v === "review" && rv.tilt) return h("span", { class: "tft-tab-dot warn", title: rv.tilt });
  if (v === "streamers" && (st.sync || st.watch)) return h("span", { class: "tft-tab-dot live", title: "Collecting…" });
  return n ? h("span", { class: "cnt" }, n) : null;
}

/** The page header: title and data source, the four groups, and the
 * current group's tabs. */
function linesHeader() {
  const d = lines.data;
  const group = groupOf(lines.view);
  const updated = d ? new Date(d.fetched_at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
  const actions = [];
  if (group.id === "play" || group.id === "learn") {
    actions.push(h("button", { class: "ghost", disabled: lines.loading, title: "Fetch comps again from tftflow.com", onclick: () => openLines(true) }, icon("refresh"), lines.loading ? "Loading…" : "Refresh comps"));
  }
  if (group.id === "play") {
    const inv = lines.inv;
    const n = inv.components.length + inv.items.length + inv.units.length + inv.augments.length + inv.conditions.length;
    actions.push(h("button", { class: "primary", disabled: !d || !(n + inv.contested.length), title: "Clear what you have for a new game", onclick: () => { changeInv((i) => { i.components = []; i.items = []; i.units = []; i.augments = []; i.conditions = []; i.contested = []; i.crafted = []; }); lines.detail = null; lines.showHold = false; } }, "New game"));
  }
  return h("header", { class: "tft-head" },
    h("div", { class: "tft-head-top" },
      h("div", { class: "tft-title" },
        h("h1", {}, "TFT"),
        d ? h("span", { class: "tft-source" }, h("b", {}, d.set.replace(/^TFTSet/, "Set ")), ` · ${d.comps.length} comps · tftflow, ${updated}`) : null),
      h("div", { class: "tft-actions" }, actions)),
    h("nav", { class: "tft-groups" }, TFT_GROUPS.map((g) => h("button", { class: "tft-group" + (g.id === group.id ? " active" : ""), title: g.hint, onclick: () => setLinesGroup(g.id) },
      icon(g.icon), h("span", { class: "lbl" }, g.label),
      g.tabs.some(([v]) => v === "review") && rv.tilt ? h("span", { class: "tft-tab-dot warn" }) : null,
      g.tabs.some(([v]) => v === "streamers") && (st.sync || st.watch) ? h("span", { class: "tft-tab-dot live" }) : null))),
    h("nav", { class: "tft-tabs" }, group.tabs.map(([v, label, hint]) => h("button", { class: lines.view === v ? "active" : "", title: hint, onclick: () => setLinesView(v) }, label, tabBadge(v))),
      h("span", { class: "tft-tabs-hint dim small" }, (group.tabs.find(([v]) => v === lines.view) || [])[2] || "")));
}

function openComp(id) {
  lines.detail = id;
  lines.view = "lines";
  renderLines();
  const v = $("view-lines");
  if (v) v.scrollTo(0, 0);
}

// ---------------------------------------------------------------- lookups & icons

const comp = (id) => lines.data.comps.find((c) => c.id === id);
const unitOf = (api) => lines.data && lines.data.units[api];
const unitName = (api) => (unitOf(api) ? unitOf(api).name : api);
const itemName = (api) => (lines.data && lines.data.items[api] ? lines.data.items[api].name : api);
const augName = (api) => (lines.data && lines.data.augments[api] ? lines.data.augments[api].name : api);
const traitOf = (api) => lines.data && lines.data.traits[api];
const traitName = (api) => (traitOf(api) ? traitOf(api).name : api.replace(/^DA_|19$/g, ""));
const pkgById = (id) => lines.analysis && lines.analysis.packages.find((p) => p.id === id);
const feederById = (id) => lines.analysis && lines.analysis.feeders.find((f) => f.id === id);
const scoreOf = (id) => lines.ranked.find((s) => s.comp_id === id);

/** Icons are kept in the data folder once downloaded; until then tftflow's. */
const iconSrc = (icon) => (!icon ? "" : /^https?:/.test(icon) ? icon : fileUrl(icon));

function tftImg(icon, title, cls) {
  return h("img", { class: "tft-ico " + (cls || ""), src: iconSrc(icon), alt: title || "", title: title || "", loading: "lazy", draggable: false });
}
function itemIco(api, cls) {
  const it = lines.data && lines.data.items[api];
  return tftImg(it && it.icon, it ? it.name : api, cls);
}
function augIco(api, cls) {
  const a = lines.data && lines.data.augments[api];
  return tftImg(a && a.icon, a ? a.name : api, cls);
}
function traitIco(api, cls) {
  const t = traitOf(api);
  const el = tftImg(t && t.icon, "", "trait " + (cls || ""));
  el.dataset.trait = api;
  return el;
}
function unitIco(api, cls) {
  const u = unitOf(api);
  const el = h("span", { class: "tft-unit cost" + (u ? u.cost : 0) + " " + (cls || "") }, tftImg(u && u.icon, ""), u && u.unlock ? h("span", { class: "lock", title: "Unlockable" }, "🔒") : null);
  el.dataset.unit = api;
  return el;
}
/** A unit with its name under it. */
function unitTile(api, extra) {
  return h("span", { class: "tft-tile" }, unitIco(api), h("span", { class: "nm" }, unitName(api)), extra || null);
}
function compChip(id, note) {
  const c = comp(id);
  if (!c) return null;
  const s = scoreOf(id);
  return h("button", { class: "tft-compchip", onclick: () => openComp(id) },
    tierBadgeText(s ? s.tier : c.tier, "sm"), c.representative ? unitIco(c.representative, "sm") : null, c.name, note ? h("span", { class: "dim" }, note) : null);
}
function tierBadgeText(tier, cls) {
  return h("span", { class: "tft-tier t-" + tier.replace("+", "p").toLowerCase() + " " + (cls || "") }, tier);
}
function tierBadge(s) {
  const raised = s.tier !== s.base_tier;
  return h("span", { class: "tft-tier t-" + s.tier.replace("+", "p").toLowerCase(), title: raised ? `Base ${s.base_tier}, raised by conditions you meet` : "tftflow tier" },
    raised ? `${s.base_tier}→${s.tier}` : s.tier);
}
function traitChips(traits) {
  return h("span", { class: "tft-traits" }, traits.map(([api, n]) => h("span", { class: "tft-trait", title: traitName(api) }, traitIco(api, "sm"), h("b", {}, n), traitName(api))));
}
function link(url, label) {
  return h("button", { class: "ghost", onclick: () => invoke("open_opgg", { url }).catch(fail) }, icon("link"), label);
}
function section(title, ...body) {
  const content = body.flat().filter(Boolean);
  if (!content.length) return null;
  return h("div", { class: "card tft-sec" }, h("h3", {}, title), ...content);
}

// ---------------------------------------------------------------- pickers

/** Every item, augment and custom condition any comp mentions. */
function mentioned() {
  const items = new Set(), augments = new Set(), custom = new Map();
  for (const c of lines.data.comps) {
    c.items.forEach((i) => items.add(i));
    c.core_items.forEach((i) => items.add(i));
    c.good_items.forEach((i) => items.add(i));
    c.augments.forEach((a) => augments.add(a));
    for (const s of c.strong) if (s.kind !== "Custom") (s.kind === "Item" ? items : augments).add(s.api);
    for (const g of c.conditions) for (const e of g.entries) {
      if (e.kind === "Custom") custom.set(e.key, e);
      else (e.kind === "Item" ? items : augments).add(e.key);
    }
    if (c.required && c.required.kind === "Augment") augments.add(c.required.api);
  }
  return { items, augments, custom: [...custom.values()] };
}

/** A section of the "What you have" panel: a heading with a count and a hint. */
function pickSection(title, count, hint, ...body) {
  return h("div", { class: "tft-pick" },
    h("h4", {}, title, count ? h("span", { class: "cnt" }, count) : null, hint ? h("span", { class: "dim hint" }, hint) : null),
    ...body);
}

/** An icon button with a count badge: click adds, right-click removes one. */
/** Whether the components held include an item's recipe. */
function holdsRecipe(inv, item) {
  if (item.recipe.length !== 2) return false;
  const [a, b] = item.recipe;
  const n = (c) => inv.components.filter((x) => x === c).length;
  return a === b ? n(a) >= 2 : n(a) >= 1 && n(b) >= 1;
}

/** A completed item: made from the components held when they're there
 * (they're used up, and come back if it's removed again), else just added. */
function addItem(inv, item) {
  if (holdsRecipe(inv, item)) {
    item.recipe.forEach((c) => removeOne(inv.components, c));
    inv.crafted = [...(inv.crafted || []), [item.api, ...item.recipe]];
    toast(`Made ${item.name} from ${item.recipe.map(itemName).join(" + ")}.`);
  }
  inv.items.push(item.api);
}

function removeItem(inv, api) {
  removeOne(inv.items, api);
  const made = inv.crafted || [];
  const i = made.map((m) => m[0]).lastIndexOf(api);
  if (i >= 0) {
    inv.components.push(...made[i].slice(1));
    made.splice(i, 1);
  }
}

function countSlot(item, list, n) {
  const makes = list === "items" && holdsRecipe(lines.inv, item);
  return h("button", {
    class: "tft-slot" + (n ? " on" : "") + (makes ? " makes" : ""),
    title: `${item.name}${n ? ` (${n})` : ""}${makes ? ` · click to make it from your ${item.recipe.map(itemName).join(" + ")}` : ""}`,
    onclick: () => changeInv((inv) => (list === "items" ? addItem(inv, item) : inv[list].push(item.api))),
    oncontextmenu: (e) => { e.preventDefault(); changeInv((inv) => (list === "items" ? removeItem(inv, item.api) : removeOne(inv[list], item.api))); },
  }, tftImg(item.icon, item.name), n ? h("span", { class: "n" }, n) : null);
}

function countsOf(list) {
  const counts = {};
  for (const a of list) counts[a] = (counts[a] || 0) + 1;
  return counts;
}

/** The standard components, in TFT's usual order (Spatula and Pan last). */
function standardComponents() {
  const special = (i) => /Spatula|FryingPan/.test(i.api);
  return Object.values(lines.data.items).filter((i) => i.api.includes("_Component_")).sort((a, b) => special(a) - special(b) || a.name.localeCompare(b.name));
}

function componentsPicker() {
  const counts = countsOf(lines.inv.components);
  return pickSection("Components", lines.inv.components.length, "click adds · right-click removes",
    h("div", { class: "tft-grid comps" }, standardComponents().map((c) => countSlot(c, "components", counts[c.api]))));
}

/** Completed items made from two standard components, grouped by their first component. */
function craftablePicker() {
  const comps = standardComponents().filter((c) => !/Spatula|FryingPan/.test(c.api));
  const order = new Map(comps.map((c, i) => [c.api, i]));
  const craftable = Object.values(lines.data.items).filter((i) => i.recipe.length === 2 && i.recipe.every((r) => order.has(r)));
  const key = (i) => i.recipe.map((r) => order.get(r)).sort((a, b) => a - b);
  craftable.sort((a, b) => { const [a1, a2] = key(a), [b1, b2] = key(b); return a1 - b1 || a2 - b2; });
  const counts = countsOf(lines.inv.items);
  const held = craftable.filter((i) => counts[i.api]).length;
  const rows = comps.map((c, ci) => craftable.filter((i) => key(i)[0] === ci)).filter((r) => r.length);
  return pickSection("Completed items", held ? lines.inv.items.filter((a) => craftable.some((i) => i.api === a)).length : 0, "click adds · right-click removes",
    h("div", { class: "tft-craft" }, rows.map((row) => h("div", { class: "row" },
      itemIco(row[0].recipe.find((r) => key(row[0])[0] === order.get(r)), "sm comp"),
      h("span", { class: "arrow" }, "›"),
      row.map((i) => countSlot(i, "items", counts[i.api]))))));
}

/** The comps each item raises the tier of (tftflow's conditions). */
function tierRaisers() {
  const by = {};
  for (const c of lines.data.comps) {
    const keys = new Set([...c.conditions.flatMap((g) => g.entries.filter((e) => e.kind === "Item").map((e) => e.key)), ...c.strong.filter((x) => x.kind === "Item").map((x) => x.api)]);
    for (const k of keys) (by[k] = by[k] || []).push(c.name);
  }
  return by;
}

/** Emblems, artifacts and radiants as icon grids, the ones that raise a
 * comp's tier first and marked. */
function specialPicker() {
  const d = lines.data;
  const raises = tierRaisers();
  const counts = countsOf(lines.inv.items);
  const q = (lines.itemQuery || "").trim().toLowerCase();
  const all = Object.values(d.items).filter((i) => !i.api.includes("_Component_") && !/Consumable|CHANGEME/i.test(i.api) && i.name);
  const kind = (i) => /Emblem/i.test(i.api) || /Emblem/.test(i.name) ? "emblem" : /Artifact/i.test(i.api) ? "artifact" : /Radiant/i.test(i.api) || /Radiant/.test(i.name) ? "radiant" : null;
  // Other items comps mention that aren't plain component items.
  const craftable = (i) => i.recipe.length === 2 && i.recipe.every((r) => r.includes("_Component_") && !/Spatula|FryingPan/.test(r));
  const mentionedItems = mentioned().items;
  const kindOf = (i) => kind(i) || (!craftable(i) && mentionedItems.has(i.api) ? "other" : null);
  const groups = [["emblem", "Emblems"], ["artifact", "Artifacts"], ["radiant", "Radiants"], ["other", "Other"]].map(([k, label]) => {
    const list = all.filter((i) => kindOf(i) === k && (!q || i.name.toLowerCase().includes(q)))
      .sort((a, b) => (raises[b.api] || []).length - (raises[a.api] || []).length || a.name.localeCompare(b.name));
    return [label, list];
  }).filter(([, l]) => l.length);
  const held = lines.inv.items.filter((a) => { const i = d.items[a]; return i && kindOf(i); }).length;
  const slot = (i) => {
    const r = raises[i.api] || [];
    const n = counts[i.api];
    const makes = holdsRecipe(lines.inv, i);
    return h("button", {
      class: "tft-slot" + (n ? " on" : "") + (makes ? " makes" : "") + (r.length ? " raises" : ""),
      title: `${i.name}${n ? ` (${n})` : ""}${r.length ? `\nRaises the tier of ${r.join(", ")}` : ""}${makes ? `\nClick to make it from your ${i.recipe.map(itemName).join(" + ")}` : ""}`,
      onclick: () => changeInv((inv) => addItem(inv, i)),
      oncontextmenu: (e) => { e.preventDefault(); changeInv((inv) => removeItem(inv, i.api)); },
    }, tftImg(i.icon, i.name), n ? h("span", { class: "n" }, n) : null, r.length ? h("span", { class: "up-badge" }, `▲${r.length}`) : null);
  };
  const open = lines.showSpecial;
  const toggle = h("button", { class: "ghost small tft-expand", onclick: () => { lines.showSpecial = !open; savePref("tftShowSpecial", lines.showSpecial); renderLines(); } },
    open ? "Hide all" : `Show all ${groups.reduce((n, [, l]) => n + l.length, 0)}`, icon(open ? "chevl" : "chevr"));
  const picked = lines.inv.items.map((a, i) => [a, i]).filter(([a]) => d.items[a] && kindOf(d.items[a]));
  const chips = picked.length ? h("div", { class: "tft-held" }, picked.map(([a, i]) => h("button", { class: "tft-chip", title: "Remove", onclick: () => changeInv((inv) => removeItem(inv, a)) },
    itemIco(a, "sm"), itemName(a), (raises[a] || []).length ? h("span", { class: "up small" }, ` ▲${raises[a].length}`) : null, h("span", { class: "x" }, "×")))) : null;
  if (!open) {
    // Collapsed: a search box with suggestions (tier raisers first), as before.
    const results = h("div", { class: "tft-results" });
    const draw = () => {
      const qq = (lines.itemQuery || "").trim().toLowerCase();
      const found = qq ? groups.flatMap(([, l]) => l).filter((i) => i.name.toLowerCase().includes(qq)).sort((a, b) => (raises[b.api] || []).length - (raises[a.api] || []).length).slice(0, 10) : [];
      results.replaceChildren(...found.map((i) => h("button", { class: "ghost", title: (raises[i.api] || []).length ? `Raises the tier of ${raises[i.api].join(", ")}` : "",
        onclick: () => { lines.itemQuery = ""; changeInv((inv) => addItem(inv, i)); } }, itemIco(i.api, "sm"), i.name, (raises[i.api] || []).length ? h("span", { class: "up small" }, ` ▲${raises[i.api].length}`) : null)));
    };
    const input = h("input", { type: "text", placeholder: "Search emblems, artifacts, radiants…", value: lines.itemQuery || "",
      oninput: (e) => { lines.itemQuery = e.target.value; draw(); },
      onkeydown: (e) => { if (e.key === "Enter") { const b = results.querySelector("button"); if (b) b.click(); } } });
    draw();
    return pickSection("Emblems, artifacts, radiants", held, "search, or show all",
      h("div", { class: "tft-search-row" }, h("div", { class: "tft-search" }, icon("search"), input), toggle), results, chips);
  }
  const filter = h("input", { type: "text", id: "tft-special-q", placeholder: "Filter…", value: lines.itemQuery || "",
    oninput: (e) => { lines.itemQuery = e.target.value; const pos = e.target.selectionStart; renderLines(); const el = $("tft-special-q"); if (el) { el.focus(); el.setSelectionRange(pos, pos); } } });
  return pickSection("Emblems, artifacts, radiants", held, "▲ raises comps' tier · right-click removes",
    h("div", { class: "tft-search-row" }, h("div", { class: "tft-search" }, icon("search"), filter), toggle),
    groups.map(([label, list]) => h("div", { class: "tft-special" },
      h("div", { class: "dim small cap" }, label, h("span", { class: "dim" }, ` ${list.length}`)),
      h("div", { class: "tft-grid special" }, list.map(slot)))));
}

/** A search box with suggestions, and the picks as removable chips. */
function searchPicker(title, list, options, queryKey, iconOf, nameOf, hint) {
  const results = h("div", { class: "tft-results" });
  const draw = () => {
    const q = lines[queryKey].trim().toLowerCase();
    const found = q ? options.filter((o) => nameOf(o).toLowerCase().includes(q)).slice(0, 10) : [];
    results.replaceChildren(...found.map((o) => h("button", {
      class: "ghost", onclick: () => { lines[queryKey] = ""; changeInv((inv) => inv[list].push(o)); },
    }, iconOf(o), nameOf(o))));
  };
  const input = h("input", {
    type: "text", placeholder: "Search…", value: lines[queryKey],
    oninput: (e) => { lines[queryKey] = e.target.value; draw(); },
    onkeydown: (e) => { if (e.key === "Enter") { const b = results.querySelector("button"); if (b) b.click(); } },
  });
  draw();
  const held = lines.inv[list].map((a, i) => [a, i]).filter(([a]) => options.includes(a));
  return pickSection(title, held.length, hint,
    h("div", { class: "tft-search" }, icon("search"), input), results,
    held.length ? h("div", { class: "tft-held" }, held.map(([a, i]) => h("button", {
      class: "tft-chip", title: "Remove", onclick: () => changeInv((inv) => inv[list].splice(i, 1)),
    }, iconOf(a), nameOf(a), h("span", { class: "x" }, "×")))) : null);
}

/** Every unit you can field, unlockable ones included, cheapest first. */
function usedUnits() {
  const units = Object.values(lines.data.units).filter((u) => u.cost >= 1 && u.cost <= 7);
  units.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
  return units;
}

/** Units in rows by cost, filtered by name or trait. */
function unitGrid(selected, toggle, query) {
  const q = (query || "").trim().toLowerCase();
  const units = usedUnits().filter((u) => !q || u.name.toLowerCase().includes(q) || u.traits.some((t) => traitName(t).toLowerCase().includes(q)));
  const costs = [...new Set(units.map((u) => u.cost))];
  if (!units.length) return h("p", { class: "dim small" }, "No unit matches.");
  return h("div", { class: "tft-unitrows" }, costs.map((cost) => h("div", { class: "row" },
    h("span", { class: "cost c" + cost }, cost),
    h("div", { class: "tft-units" }, units.filter((u) => u.cost === cost).map((u) => h("button", {
      class: "tft-u" + (selected.has(u.api) ? " on" : ""),
      onclick: () => toggle(u.api),
    }, unitIco(u.api), h("span", { class: "nm" }, u.name)))))));
}

function unitsPicker() {
  const held = new Set(lines.inv.units);
  const box = h("div", {});
  const draw = () => box.replaceChildren(unitGrid(held, (api) => changeInv((inv) => { if (held.has(api)) removeOne(inv.units, api); else inv.units.push(api); }), lines.unitQuery));
  draw();
  return pickSection("Units", held.size, "click to toggle",
    h("div", { class: "tft-search" }, icon("search"), h("input", { type: "text", placeholder: "Filter by name or trait…", value: lines.unitQuery || "",
      oninput: (e) => { lines.unitQuery = e.target.value; draw(); } })),
    box);
}

function conditionsPicker(custom) {
  if (!custom.length) return null;
  const on = new Set(lines.inv.conditions);
  return pickSection("Other tier conditions", on.size, "tick the ones you meet",
    h("div", { class: "tft-held" }, custom.map((e) => h("button", {
      class: "tft-chip" + (on.has(e.key) ? " on" : ""),
      onclick: () => changeInv((inv) => { if (on.has(e.key)) removeOne(inv.conditions, e.key); else inv.conditions.push(e.key); }),
    }, tftImg(e.icon, e.name, "sm"), e.name))));
}

function havePanel() {
  const d = lines.data;
  const m = mentioned();
  const augments = [...m.augments].filter((a) => d.augments[a]);
  const inv = lines.inv;
  const total = inv.components.length + inv.items.length + inv.units.length + inv.augments.length + inv.conditions.length;
  return h("div", { class: "card tft-have" },
    h("div", { class: "tft-have-head" },
      h("h3", {}, "What you have"),
      total ? h("span", { class: "cnt" }, total) : null,
      h("button", { class: "ghost", disabled: !total, onclick: () => changeInv((i) => { i.components = []; i.items = []; i.units = []; i.augments = []; i.conditions = []; i.crafted = []; }) }, "Clear")),
    h("div", { class: "tft-have-body" },
      componentsPicker(),
      craftablePicker(),
      specialPicker(),
      unitsPicker(),
      searchPicker("Augments", "augments", augments, "augmentQuery", (a) => augIco(a, "sm"), augName),
      conditionsPicker(m.custom)));
}

// ---------------------------------------------------------------- the ranked list

function reasonRow(r) {
  switch (r.type) {
    case "item":
      return h("span", { class: "tft-r" },
        r.from ? [itemIco(r.from[0], "sm"), "+", itemIco(r.from[1], "sm"), "→"] : null,
        itemIco(r.item), h("span", { class: "lab " + r.label.replace(" ", "-") }, r.label));
    case "component":
      return r.toward ? h("span", { class: "tft-r dim" }, itemIco(r.component, "sm"), "toward", itemIco(r.toward, "sm")) : null;
    case "unit":
      return h("span", { class: "tft-r" }, unitIco(r.unit, "sm"), h("span", { class: "lab" }, r.role));
    case "strong":
      return h("span", { class: "tft-r up" }, `${conditionName(r.api)} +${r.modifier} tier`);
    case "missing_required":
      return h("span", { class: "tft-r down" }, `Needs ${augName(r.api)}`);
    case "ladder":
      if (r.kind === "contested") return h("span", { class: "tft-r ladder down", title: r.n ? `On the ladder this comp places ${r.delta.toFixed(2)} worse when another player in the lobby is on it (${r.n} boards)` : "Someone else is on it" }, `Contested${r.delta ? ` +${r.delta.toFixed(2)}` : ""}`);
      return h("span", { class: "tft-r ladder " + (r.delta < 0 ? "up" : "down"), title: `On the ladder, boards of this comp with it place ${Math.abs(r.delta).toFixed(2)} ${r.delta < 0 ? "better" : "worse"} than the comp's average (${r.n} boards)` },
        r.kind === "augment" ? augIco(r.api, "sm") : itemIco(r.api, "sm"), `${fmtDelta(r.delta)} here`);
  }
  return null;
}

function conditionName(key) {
  for (const c of lines.data.comps) for (const g of c.conditions) for (const e of g.entries) if (e.key === key) return e.name;
  return lines.data.items[key] ? itemName(key) : augName(key);
}

/** Conditions of a comp the player does not meet yet, best first. */
function unmetConditions(c, s) {
  const met = new Set(s.reasons.filter((r) => r.type === "strong").map((r) => r.api));
  const out = [];
  for (const g of [...c.conditions].sort((a, b) => b.modifier - a.modifier)) for (const e of g.entries) if (!met.has(e.key)) out.push([g.modifier, e]);
  return out;
}

function lineCard(s) {
  const c = comp(s.comp_id);
  const reasons = s.reasons.map(reasonRow).filter(Boolean);
  const pkgs = (lines.analysis && lines.analysis.comp_packages[c.id]) || [];
  const pivots = (lines.analysis && lines.analysis.pivots[c.id]) || [];
  const raise = s.tier === c.max_tier ? [] : unmetConditions(c, s).slice(0, 4);
  const pro = lines.pro && lines.pro.into.find(([id]) => id === c.id);
  return h("div", { class: "card tft-line" + (s.playable ? "" : " unplayable"), onclick: () => openComp(c.id) },
    h("div", { class: "head" },
      tierBadge(s),
      c.representative ? unitIco(c.representative) : null,
      h("div", { class: "title" },
        h("h3", {}, c.name),
        h("div", { class: "dim" }, [c.econ, c.damage, `up to ${c.max_tier}`, pkgs.length ? `${pkgs.length} packages` : "", pivots.length ? `pivots: ${pivots.slice(0, 2).map((p) => comp(p.comp).name).join(", ")}` : ""].filter(Boolean).join(" · "))),
      ladderChip(c.id),
      h("button", { class: "ghost tft-contest-btn" + (lines.inv.contested.includes(c.id) ? " on" : ""), title: "Someone else in the lobby is on this comp (you scouted it)",
        onclick: (e) => { e.stopPropagation(); changeInv((i) => { i.contested = i.contested.includes(c.id) ? i.contested.filter((x) => x !== c.id) : [...i.contested, c.id]; }); } }, icon("users")),
      pro ? h("span", { class: "tft-probadge", title: "Tracked players went into this from boards like yours" }, `pros ×${pro[1]}${pro[2] ? ` · ${pro[2].toFixed(1)}` : ""}`) : null,
      h("div", { class: "fit", title: `Fit with what you have: items ${s.item_points.toFixed(1)} + units ${s.unit_points.toFixed(1)}` },
        h("span", { class: "num score" }, (s.item_points + s.unit_points).toFixed(1)), h("span", { class: "dim" }, "fit")),
      h("span", { class: "chev" }, icon("chevr"))),
    boardStrip(c),
    reasons.length ? h("div", { class: "tft-reasons" }, reasons) : null,
    raise.length ? h("div", { class: "tft-raise" }, h("span", { class: "dim" }, "Raises tier:"),
      raise.map(([m, e]) => h("span", { class: "tft-r", title: e.name }, tftImg(e.icon, e.name, "sm"), `+${m}`))) : null);
}

/** A line's final board as a row of small icons, the units held ringed. */
function boardStrip(c) {
  const held = new Set(lines.inv.units);
  const units = c.board_slots.length ? [...c.board_slots].sort((a, b) => ((unitOf(a.unit) || {}).cost || 0) - ((unitOf(b.unit) || {}).cost || 0)).map((x) => x.unit) : c.board;
  const carries = new Set(c.carries.map((x) => x.unit));
  return h("div", { class: "tft-strip" }, units.filter((u) => unitOf(u) && unitOf(u).cost).map((u) =>
    h("span", { class: "su" + (held.has(u) ? " held" : "") + (carries.has(u) ? " carry" : "") }, unitIco(u, "sm"))));
}

/** Feeders that use units the player holds. */
function feederHints() {
  if (!lines.analysis || lines.inv.units.length < 2) return null;
  const held = new Set(lines.inv.units);
  const scored = lines.analysis.feeders
    .map((f) => [f, f.units.filter((u) => held.has(u)).length])
    .filter(([, n]) => n >= 2)
    .sort((a, b) => b[1] - a[1] || b[0].width - a[0].width)
    .slice(0, 4);
  if (!scored.length) return null;
  return h("div", { class: "card tft-feeder-hints" },
    h("h3", {}, "Feeders with your units", h("span", { class: "r" }, h("button", { class: "ghost", onclick: () => setLinesView("feeders") }, "All feeders"))),
    scored.slice(0, 3).map(([f, n]) => h("div", { class: "fh" },
      h("span", { class: "tft-strip" }, f.units.map((u) => h("span", { class: "su" + (held.has(u) ? " held" : "") }, unitIco(u, "sm")))),
      h("b", {}, f.name), h("span", { class: "dim small" }, `${n}/${f.units.length} held`),
      h("span", { class: "into" }, h("span", { class: "dim small" }, "→"), f.leads_to.slice(0, 3).map((id) => compChip(id))))));
}

const sr = (x) => (x ? `${x[0]}-${x[1]}` : "–");

/** Stage 1: units to hold for the components entered, and what each next
 * component would change. */
function holdCard() {
  const p = lines.plan;
  if (!p || !p.units.length) return null;
  const inv = lines.inv;
  if (inv.units.length >= 4 && !lines.showHold) {
    return h("div", { class: "tft-hold-mini" }, h("button", { class: "ghost", onclick: () => { lines.showHold = true; renderLines(); } }, "Stage 1: units to hold…"));
  }
  const top = p.units.slice(0, 6);
  const held = new Set(inv.units);
  const pick = lines.holdIf;
  const ifc = pick ? p.if_component.find((c) => c.component === pick) : null;
  const compName = (api) => itemName(api);
  return h("div", { class: "card tft-hold" },
    h("h3", {}, "Stage 1: hold these", h("span", { class: "r dim" }, inv.components.length ? `for ${inv.components.map(compName).join(" + ")}` : "no components yet: from the strongest lines"),
      inv.units.length >= 4 ? h("button", { class: "ghost", onclick: () => { lines.showHold = false; renderLines(); } }, "Hide") : null),
    h("div", { class: "tft-hold-list" }, top.map((u, i) => h("div", { class: "tft-hold-u" + (held.has(u.unit) ? " held" : "") },
      h("span", { class: "rank" }, i + 1), unitIco(u.unit),
      h("div", { class: "meta" }, h("b", {}, unitName(u.unit)), h("span", { class: "dim small" }, u.reasons.slice(0, 2).join(" · ")))))),
    h("div", { class: "tft-hold-if" },
      h("span", { class: "dim small" }, "If the next component is"),
      h("span", { class: "tft-held" }, p.if_component.map((c) => h("button", { class: "ghost comp" + (pick === c.component ? " on" : ""), title: compName(c.component),
        onclick: () => { lines.holdIf = pick === c.component ? null : c.component; renderLines(); } }, itemIco(c.component, "sm"), c.up.length ? h("span", { class: "up small" }, `+${c.up.length}`) : null))),
      ifc ? h("div", { class: "tft-hold-delta" },
        ifc.up.length ? h("span", {}, h("span", { class: "dim small" }, "up: "), ifc.up.map(([u, n]) => h("span", { class: "tft-chip static" }, unitIco(u, "sm"), unitName(u), h("span", { class: "up small" }, n ? ` ↑${n}` : " new")))) : h("span", { class: "dim small" }, "No change to the top six."),
        ifc.out.length ? h("span", {}, h("span", { class: "dim small" }, " out: "), ifc.out.map((u) => h("span", { class: "tft-chip static dim" }, unitIco(u, "sm"), unitName(u)))) : null,
        ifc.top_line && comp(ifc.top_line) ? h("span", {}, h("span", { class: "dim small" }, " · leading line "), compChip(ifc.top_line)) : null) : null));
}

/** What tracked players did from boards like the units entered. */
function proCard() {
  const a = lines.pro;
  if (!a || !a.games) return null;
  const into = a.into.filter(([c]) => c !== null && comp(c)).slice(0, 4);
  return h("div", { class: "card tft-pro" },
    h("h3", {}, "Top players from boards like yours", h("span", { class: "r dim" }, `${a.games} game${a.games === 1 ? "" : "s"} from tracked VODs${a.avg_placement ? ` · average ${a.avg_placement.toFixed(2)}` : ""}`)),
    a.streaks && a.streaks[0] + a.streaks[1] + a.streaks[2] ? h("div", {}, h("span", { class: "dim small" }, "Their early game "), streakMix(a.streaks)) : null,
    into.length ? h("div", {}, h("span", { class: "dim small" }, "Went into "), h("span", { class: "tft-held" }, into.map(([c, n, avgp]) => compChip(c, `×${n}${avgp ? ` · ${avgp.toFixed(1)}` : ""}`)))) : null,
    a.levels.length ? h("div", { class: "tft-pro-levels" }, h("span", { class: "dim small" }, "Levelled "), a.levels.map((l) => h("span", { class: "lv" }, h("b", {}, `${l.level}`), ` at ${sr(l.top4 || l.avg)}`))) : null,
    h("div", { class: "tft-pro-ex" }, a.examples.slice(0, 3).map((g) => h("div", { class: "ex" },
      g.placement ? placeBadge(g.placement) : null,
      h("span", { class: "dim small" }, g.player.split("#")[0]),
      h("span", { class: "tft-units-row" }, g.opener_units.map((u) => unitIco(u, "sm"))),
      h("span", { class: "dim" }, "→"), g.final_comp !== null && comp(g.final_comp) ? compChip(g.final_comp) : null,
      /^https?:/.test(g.source) ? h("button", { class: "ghost", title: "Watch the game on Twitch", onclick: (e) => { e.stopPropagation(); invoke("open_opgg", { url: `${g.source}?t=${Math.floor(g.at / 3600)}h${Math.floor(g.at / 60) % 60}m${Math.floor(g.at % 60)}s` }).catch(fail); } }, icon("play")) : null))));
}

function linesList() {
  const empty = !lines.inv.components.length && !lines.inv.items.length && !lines.inv.units.length && !lines.inv.augments.length && !lines.inv.conditions.length;
  const byTier = new Map();
  for (const s of lines.ranked) {
    const key = s.playable ? s.tier : "Needs a hero augment";
    if (!byTier.has(key)) byTier.set(key, []);
    byTier.get(key).push(s);
  }
  const order = [...TIERS, "Needs a hero augment"].filter((t) => byTier.has(t));
  const q = (lines.lineQuery || "").trim().toLowerCase();
  const matches = (sc) => {
    if (!q) return true;
    const c = comp(sc.comp_id);
    const words = [c.name, c.econ, c.damage, ...c.board.map(unitName), ...c.traits.map(([t]) => traitName(t))];
    return words.some((w) => (w || "").toLowerCase().includes(q));
  };
  for (const [k, v] of byTier) { const f = v.filter(matches); if (f.length) byTier.set(k, f); else byTier.delete(k); }
  const shownOrder = order.filter((t) => byTier.has(t));
  const search = h("input", { type: "text", id: "tft-line-q", placeholder: "Search lines by name, unit, trait or econ (e.g. Fast 9, reroll)…", value: lines.lineQuery || "",
    oninput: (e) => { lines.lineQuery = e.target.value; const pos = e.target.selectionStart; renderLines(); const el = $("tft-line-q"); if (el) { el.focus(); el.setSelectionRange(pos, pos); } } });
  const count = [...byTier.values()].reduce((n, v) => n + v.length, 0);
  return h("div", { class: "tft-lines" },
    h("div", { class: "tft-linebar" }, h("div", { class: "tft-search big" }, icon("search"), search), h("span", { class: "dim" }, `${count} of ${lines.ranked.length} lines`)),
    empty ? metaPulse() : null,
    holdCard(),
    proCard(),
    feederHints(),
    empty ? h("p", { class: "dim" }, "Add the components, items, units, augments and conditions you have. Lines are grouped by tier (raised by the conditions you meet), and ordered within a tier by how well they fit.") : null,
    shownOrder.map((t) => h("div", { class: "tft-tiergroup" },
      h("div", { class: "tft-tierhead" }, t.length <= 2 ? tierBadgeText(t) : h("span", { class: "dim" }, t), h("span", { class: "dim" }, `${byTier.get(t).length} line${byTier.get(t).length === 1 ? "" : "s"}`)),
      byTier.get(t).map(lineCard))));
}

// ---------------------------------------------------------------- one comp in full

/** The style of a trait with `n` units, as tftflow names it: none, bronze,
 * silver, gold, prismatic or unique. */
function traitStyle(api, n) {
  const t = traitOf(api);
  if (!t || !t.breakpoints.length) return "none";
  const reached = t.breakpoints.filter((b) => n >= b).length;
  if (!reached) return "none";
  const style = (t.styles || [])[reached - 1];
  if (["bronze", "silver", "gold", "prismatic", "unique"].includes(style)) return style;
  if (t.breakpoints.length === 1 && t.breakpoints[0] <= 1) return "unique";
  return ["bronze", "silver", "gold", "prismatic"][Math.min(reached - 1, 3)];
}

/** Active traits, strongest first, with every breakpoint and the ones reached. */
function traitList(traits) {
  const order = { prismatic: 0, gold: 1, silver: 2, bronze: 3, unique: 4, none: 5 };
  const list = traits.map(([api, n]) => [api, n, traitStyle(api, n)]).sort((a, b) => order[a[2]] - order[b[2]] || b[1] - a[1]);
  return h("div", { class: "tft-traitlist" }, list.map(([api, n, style]) => {
    const t = traitOf(api);
    const bps = t && !(t.breakpoints.length === 1 && t.breakpoints[0] <= 1) ? t.breakpoints : [];
    return h("div", { class: "tr " + style, title: traitName(api) },
      h("span", { class: "badge" }, traitIco(api, "sm")),
      h("span", { class: "n" }, n),
      h("span", { class: "name" }, traitName(api)),
      bps.length ? h("span", { class: "bps" }, bps.flatMap((b, i) => [i ? h("span", { class: "sep" }, "/") : null, h("span", { class: n >= b ? "on" : "" }, b)])) : null);
  }));
}

/** tftflow's board as in the game: 4 rows of 7 hexes, the front row on top
 * (tftflow's row 0), every other row shifted half a hex. */
function boardView(c) {
  if (!c.board_slots.length) return h("div", { class: "tft-board" }, c.board.map((u) => unitTile(u)));
  const at = new Map(c.board_slots.map((s) => [s.hex, s]));
  const held = new Set(lines.inv.units);
  const carry = new Map(c.carries.map((x) => [x.unit, x.primary]));
  const rows = [0, 1, 2, 3].map((r) => h("div", { class: "hexrow" + (r % 2 ? " odd" : "") }, [0, 1, 2, 3, 4, 5, 6].map((col) => {
    const s = at.get(r * 7 + col);
    if (!s) return h("div", { class: "hexcell" }, h("div", { class: "hex empty" }));
    const u = unitOf(s.unit);
    const cls = "hexcell unit" + (held.has(s.unit) ? " held" : "");
    return h("div", { class: cls, title: u ? `${u.name} · ${u.cost} gold · ${u.traits.map(traitName).join(", ")}` : s.unit },
      h("div", { class: "hex ring cost" + (u ? u.cost : 0) }, h("div", { class: "hex in", style: `background-image:url("${iconSrc(u && u.icon)}")` })),
      carry.has(s.unit) ? h("span", { class: "carrymark" + (carry.get(s.unit) ? " main" : ""), title: carry.get(s.unit) ? "Main carry" : "Carry" }, carry.get(s.unit) ? "★" : "◆") : null,
      s.items.length ? h("div", { class: "hexitems" }, s.items.map((i) => itemIco(i, "xs"))) : null,
      h("div", { class: "hexname" }, unitName(s.unit)));
  })));
  return h("div", { class: "tft-boardwrap" },
    h("div", { class: "tft-hexboard" }, h("div", { class: "front" }, "front row"), rows),
    c.traits.length ? traitList(c.traits) : null);
}

/** How tftflow's build for a carry does on the ladder: the matching
 * three-item builds (any choice in flex slots), pooled. */
function ladderBuildTag(cd, b) {
  if (!cd) return null;
  const combos = b.slots.reduce((acc, slot) => acc.flatMap((a) => slot.map((i) => [...a, i])), [[]]).map((x) => [...x].sort().join("+"));
  const hits = cd.builds.filter((r) => combos.includes(r.key));
  if (!hits.length) return h("span", { class: "tft-ladderchip", title: "This exact build is rare on the ladder (or the boards are too few)" }, "rarely built");
  const n = hits.reduce((a, r) => a + r.est.n, 0);
  const delta = hits.reduce((a, r) => a + r.delta * r.est.n, 0) / n;
  const z = hits.reduce((a, r) => a + r.z * r.est.n, 0) / n;
  return h("span", { class: "tft-ladderbuild", title: `On the ladder: ${n} boards with this build on ${unitName(cd.unit)}, against ${unitName(cd.unit)} with any items in this comp` }, "ladder ", deltaTag({ delta, z, est: { n } }), h("span", { class: "dim small" }, ` ${n}×`));
}

function buildsView(c) {
  const data = mt.compData[c.id];
  const carryData = (u) => data && data.est.n >= 8 ? data.carries.find((k) => k.unit === u) : null;
  return c.carries.map((carry) => {
    const cd = carryData(carry.unit);
    // The ladder's best full build, when it is not one of tftflow's.
    const theirs = new Set(carry.builds.flatMap((b) => b.slots.reduce((acc, slot) => acc.flatMap((a) => slot.map((i) => [...a, i])), [[]]).map((x) => [...x].sort().join("+"))));
    const best = cd && cd.builds.find((r) => r.delta < 0 && r.z <= -1 && !theirs.has(r.key));
    return h("div", { class: "tft-carryfull" },
      h("div", { class: "who" }, unitIco(carry.unit), h("b", {}, unitName(carry.unit)), carry.primary ? h("span", { class: "lab core" }, "main carry") : null),
      h("div", { class: "builds" }, carry.builds.map((b) => h("div", { class: "tft-build" },
        h("span", { class: "lbl dim" }, b.label || "Build"),
        b.slots.map((slot) => h("span", { class: "slot" + (slot.length > 1 ? " flex" : ""), title: slot.length > 1 ? "Any of these" : "" }, slot.map((i) => itemIco(i)))),
        ladderBuildTag(cd, b))),
        best ? h("div", { class: "tft-build ladder-best" },
          h("span", { class: "lbl up" }, "Ladder's best"),
          best.key.split("+").map((i) => h("span", { class: "slot" }, itemIco(i))),
          h("span", { class: "tft-ladderbuild" }, deltaTag(best), h("span", { class: "dim small" }, ` ${best.est.n}×`))) : null));
  });
}

function componentMatrix(c) {
  if (!c.components.length) return null;
  const held = new Set(lines.inv.components);
  // How each item does in this comp on the ladder, where it's clear.
  const ladder = (mt.view && mt.view.report.comp_items && mt.view.report.comp_items[c.id]) || [];
  const fx = (api) => ladder.find((x) => x.key === api && Math.abs(x.z) >= 1);
  return h("div", { class: "tft-matrix" },
    h("div", { class: "dim small cap" }, "Which item each component goes into, higher priority first · gold ring core, green good", ladder.length ? " · number: placement change in this comp on the ladder" : ""),
    h("div", { class: "rows" }, c.components.map((row) => h("div", { class: "row" + (held.has(row.component) ? " held" : "") },
      itemIco(row.component, "sm"), h("span", { class: "dim" }, "→"),
      row.results.map(([api, label]) => {
        const x = fx(api);
        return h("span", { class: "res " + label.toLowerCase(), title: `${itemName(api)}${label === "Ok" ? "" : " (" + label.toLowerCase() + ")"}${x ? ` · on the ladder ${fmtDelta(x.delta)} in this comp (${x.est.n} boards)` : ""}` },
          itemIco(api, "sm"), x ? h("span", { class: "fx " + (x.delta < 0 ? "up" : "down") }, fmtDelta(x.delta).replace("0.", ".")) : null);
      })))));
}

function conditionsView(c, s) {
  const met = new Set(s ? s.reasons.filter((r) => r.type === "strong").map((r) => r.api) : []);
  const tierAfter = (m) => {
    const order = ["D", "C", "B", "A", "S", "S+", "OP"];
    const i = Math.min(order.indexOf(c.tier) + m, Math.max(order.indexOf(c.max_tier), order.indexOf(c.tier)));
    return order[i];
  };
  const groups = c.conditions.map((g) => h("div", { class: "tft-condgroup" },
    h("div", { class: "hd" }, h("b", {}, `+${g.modifier} tier`), " ", tierBadgeText(c.tier, "sm"), "→", tierBadgeText(tierAfter(g.modifier), "sm")),
    h("div", { class: "tft-held" }, g.entries.map((e) => {
      const isMet = met.has(e.key);
      const toggle = e.kind === "Custom"
        ? () => changeInv((inv) => { if (inv.conditions.includes(e.key)) removeOne(inv.conditions, e.key); else inv.conditions.push(e.key); })
        : e.kind === "Item"
          ? () => changeInv((inv) => { if (inv.items.includes(e.key)) removeOne(inv.items, e.key); else inv.items.push(e.key); })
          : () => changeInv((inv) => { if (inv.augments.includes(e.key)) removeOne(inv.augments, e.key); else inv.augments.push(e.key); });
      return h("button", { class: "tft-chip" + (isMet ? " on" : ""), title: isMet ? "You meet this (click to undo)" : "Click if you have this", onclick: toggle },
        tftImg(e.icon, e.name, "sm"), e.name, e.source ? h("span", { class: "dim" }, `on ${e.source}`) : null);
    }))));
  return groups;
}

function openersView(c) {
  return c.openers.map((o) => h("div", { class: "tft-opener" },
    h("b", {}, o.name),
    h("div", { class: "row" }, h("span", { class: "dim lbl" }, "Formula"),
      o.formula.map((slot) => h("span", { class: "slot" + (slot.units.length > 1 ? " flex" : "") },
        slot.units.map((u) => unitIco(u, "sm")),
        slot.trait_api ? h("span", { class: "tft-trait" }, traitIco(slot.trait_api, "sm"), `any ${traitName(slot.trait_api)}`) : null))),
    o.example.length ? h("div", { class: "row" }, h("span", { class: "dim lbl" }, "Example"), o.example.map((u) => unitTile(u))) : null));
}

function packagesOf(c) {
  const a = lines.analysis;
  if (!a) return null;
  const ids = a.comp_packages[c.id] || [];
  return ids.map((id) => pkgById(id)).filter(Boolean).map((p) => packageRow(p, true));
}

function compDetail(id) {
  const c = comp(id);
  if (!c) { lines.detail = null; return linesList(); }
  const s = scoreOf(id);
  const a = lines.analysis;
  const pivots = (a && a.pivots[c.id]) || [];
  const feeders = ((a && a.comp_feeders[c.id]) || []).map(feederById).filter(Boolean);
  const reasons = s ? s.reasons.map(reasonRow).filter(Boolean) : [];
  return h("div", { class: "tft-detail" },
    h("div", { class: "tft-dhead" },
      h("button", { class: "ghost", onclick: () => { lines.detail = null; renderLines(); } }, icon("chevl"), "All lines"),
      s ? tierBadge(s) : tierBadgeText(c.tier),
      c.representative ? unitIco(c.representative) : null,
      h("div", { class: "title" }, h("h2", {}, c.name),
        h("div", { class: "dim" }, [c.econ, c.damage, `base ${c.tier}, up to ${c.max_tier}`].filter(Boolean).join(" · "))),
      h("button", { class: lines.tags.comps.includes(c.id) ? "primary" : "", title: "Highlight this comp's units in the shop", onclick: () => toggleTagComp(c.id) },
        lines.tags.comps.includes(c.id) ? "Tagged in shop ✓" : "Tag in shop"),
      link(c.url, "Open on tftflow")),
    reasons.length ? h("div", { class: "card tft-reasons big" }, h("span", { class: "dim" }, "With what you have:"), reasons) : null,
    section("Final board", boardView(c)),
    ladderCompSection(c),
    h("div", { class: "tft-dgrid" },
      h("div", { class: "col" },
        section("When to play", c.description ? h("p", { class: "desc" }, c.description) : null,
          c.required ? h("p", { class: "down" }, c.required.kind === "Augment" ? `Needs ${augName(c.required.api)}` : "Needs a special condition (see the comp on tftflow)") : null,
          c.variations.length > 1 ? h("div", { class: "small" }, h("span", { class: "dim" }, "Variations: "), c.variations.map(([n, e]) => `${n}${e ? " (" + e + ")" : ""}`).join(" · ")) : null),
        section("Item builds", buildsView(c)),
        section("Item priority",
          c.core_items.length ? h("div", { class: "tft-wants" }, h("span", { class: "lab core" }, "core"), c.core_items.map((i) => itemIco(i))) : null,
          c.good_items.length ? h("div", { class: "tft-wants" }, h("span", { class: "lab good" }, "good"), c.good_items.map((i) => itemIco(i, "sm"))) : null,
          componentMatrix(c)),
        section("Openers", openersView(c))),
      h("div", { class: "col" },
        section("Raise the tier", c.conditions.length ? conditionsView(c, s) : h("p", { class: "dim" }, "No tier conditions listed.")),
        section("Augments",
          c.augment_setup.length ? h("div", { class: "tft-aug-setup" }, h("span", { class: "dim" }, "Setup:"), c.augment_setup.flatMap((t, i) => [i ? "+" : null, h("span", { class: "lab " + (t.toLowerCase() === "econ" ? "core" : "good") }, t)])) : null,
          c.augments.length ? h("div", { class: "tft-held" }, c.augments.map((x) => h("span", { class: "tft-chip static" }, augIco(x, "sm"), augName(x)))) : null),
        section("Packages in this comp", packagesOf(c)),
        section("Pivots", pivots.length ? h("div", { class: "tft-held" }, pivots.map((p) => compChip(p.comp, `${p.packages.length} shared`))) : h("p", { class: "dim" }, "Shares no package with another comp.")),
        section("Feeders into it", feeders.length ? feeders.map((f) => feederRow(f)) : h("p", { class: "dim" }, "No feeder leads here yet.")),
        section("All units", h("div", { class: "tft-board" }, c.units.map((u) => unitTile(u)))),
        section("All items", h("div", { class: "tft-held" }, c.items.map((i) => itemIco(i, "sm")))))));
}

// ---------------------------------------------------------------- packages & feeders

function sourceLabel(src) {
  return { auto: "generated", opener: "tftflow opener", user: "yours" }[src] || src;
}

function packageRow(p, compact) {
  const actions = compact ? null : entryActions("packages", p);
  return h("div", { class: "tft-pkg" },
    h("div", { class: "units" }, p.units.map((u) => unitTile(u))),
    h("div", { class: "info" },
      h("div", {}, h("b", {}, p.name), " ", h("span", { class: "lab" }, `width ${p.width}`), " ", h("span", { class: "dim small" }, sourceLabel(p.source))),
      traitChips(p.traits),
      compact ? null : h("div", { class: "tft-held" }, p.comps.map((id) => compChip(id)))),
    actions);
}

function feederRow(f, held, note) {
  const actions = held === undefined && !note && lines.view === "feeders" ? entryActions("feeders", f) : null;
  return h("div", { class: "tft-pkg feeder" },
    h("div", { class: "units" }, f.units.map((u) => unitTile(u, held && held.has(u) ? h("span", { class: "heldmark" }, "✓") : null))),
    h("div", { class: "info" },
      h("div", {}, h("b", {}, f.name), " ", h("span", { class: "lab" }, `width ${f.width}`), " ", h("span", { class: "dim small" }, note || sourceLabel(f.source))),
      traitChips(f.traits),
      h("div", { class: "tft-held" }, h("span", { class: "dim small" }, "Plays into"), f.leads_to.map((id) => compChip(id)))),
    actions);
}

function entryActions(kind, e) {
  return h("div", { class: "acts" },
    h("button", { class: "ghost", title: "Rename", onclick: () => renameEntry(kind, e) }, "Rename"),
    h("button", { class: "ghost", title: "Change its units (saved as your own)", onclick: () => startDraft(kind, e) }, "Edit"),
    h("button", { class: "ghost danger", title: "Remove", onclick: () => removeEntry(kind, e) }, "Remove"));
}

async function saveEdits() {
  lines.analysis = await invoke("tft_save_edits", { edits: lines.edits });
  renderLines();
}

async function renameEntry(kind, e) {
  const name = await promptBox("Rename", e.name, "Rename");
  if (!name) return;
  const list = lines.edits[kind];
  if (e.source === "user") {
    const mine = list.added.find((x) => entryKey(x.units) === e.id);
    if (mine) mine.name = name;
  } else {
    list.renamed[e.id] = name;
  }
  saveEdits().catch(fail);
}

function entryKey(units) {
  return [...new Set(units)].sort().join("+");
}

async function removeEntry(kind, e) {
  const list = lines.edits[kind];
  if (e.source === "user") list.added = list.added.filter((x) => entryKey(x.units) !== e.id);
  else if (!list.hidden.includes(e.id)) list.hidden.push(e.id);
  saveEdits().catch(fail);
}

function restoreEntry(kind, id) {
  const list = lines.edits[kind];
  list.hidden = list.hidden.filter((x) => x !== id);
  saveEdits().catch(fail);
}

function startDraft(kind, e) {
  lines.draft = { kind, name: e ? e.name : "", units: e ? [...e.units] : [], replaces: e ? e : null };
  renderLines();
  const v = $("view-lines");
  if (v) v.scrollTo(0, 0);
}

function saveDraft() {
  const d = lines.draft;
  const list = lines.edits[d.kind];
  const min = d.kind === "packages" ? 3 : 4;
  if (d.units.length < min) { toast(`Pick at least ${min} units.`, true); return; }
  if (d.replaces) {
    const old = d.replaces;
    if (old.source === "user") list.added = list.added.filter((x) => entryKey(x.units) !== old.id);
    else if (!list.hidden.includes(old.id)) list.hidden.push(old.id);
  }
  list.added.push({ name: d.name.trim(), units: d.units });
  lines.draft = null;
  saveEdits().catch(fail);
}

function draftEditor() {
  const d = lines.draft;
  const sel = new Set(d.units);
  const max = d.kind === "packages" ? 4 : 8;
  return h("div", { class: "card tft-draft" },
    h("h3", {}, d.replaces ? `Edit “${d.replaces.name}”` : d.kind === "packages" ? "New package" : "New feeder",
      h("span", { class: "r dim" }, d.kind === "packages" ? "3 or 4 units" : "4 to 8 units")),
    h("input", { type: "text", placeholder: "Name (empty: named from its traits)", value: d.name, oninput: (e) => { d.name = e.target.value; } }),
    h("div", { class: "tft-board" }, d.units.length ? d.units.map((u) => unitTile(u)) : h("span", { class: "dim" }, "Pick units below.")),
    unitGrid(sel, (api) => {
      if (sel.has(api)) d.units = d.units.filter((u) => u !== api);
      else if (d.units.length < max) d.units.push(api);
      renderLines();
    }),
    h("div", { class: "btns" },
      h("button", { onclick: () => { lines.draft = null; renderLines(); } }, "Cancel"),
      h("button", { class: "primary", onclick: saveDraft }, "Save")));
}

function matchesQuery(e) {
  const q = lines.listQuery.trim().toLowerCase();
  if (!q) return true;
  const words = [e.name, ...e.units.map(unitName), ...e.traits.map(([t]) => traitName(t))];
  const comps = (e.comps || e.leads_to || []).map((id) => (comp(id) || {}).name || "");
  return [...words, ...comps].some((w) => w.toLowerCase().includes(q));
}

function entriesView(kind) {
  const a = lines.analysis;
  if (!a) return h("p", { class: "dim" }, "Loading…");
  const all = kind === "packages" ? a.packages : a.feeders;
  const hidden = kind === "packages" ? a.hidden_packages : a.hidden_feeders;
  const shown = all.filter(matchesQuery);
  const intro = kind === "packages"
    ? "Groups of 3 or 4 units that synergise on their own: every unit is in a trait the group activates, and together they reach at least two trait breakpoints (their width). Found in the comps' boards; comps that share one are easy to pivot between."
    : "Early boards that are strong for tempo and play into real lines: tftflow's openers, and cheap packages grown with the cheap units that add the most trait breakpoints.";
  const search = h("input", { type: "text", placeholder: "Filter by unit, trait or comp…", value: lines.listQuery,
    oninput: (e) => { lines.listQuery = e.target.value; const pos = e.target.selectionStart; renderLines(); const i = $("tft-list-q"); if (i) { i.focus(); i.setSelectionRange(pos, pos); } } });
  search.id = "tft-list-q";
  return h("div", { class: "tft-entries" },
    h("p", { class: "dim" }, intro, " Rename, edit or remove any of them, or add your own: your changes are kept in the data folder (tftflow/packages.json) and survive refreshes."),
    lines.draft && lines.draft.kind === kind ? draftEditor() : null,
    h("div", { class: "tft-entries-bar" }, search,
      h("span", { class: "dim" }, `${shown.length} of ${all.length}`),
      h("button", { class: "primary", onclick: () => startDraft(kind, null) }, kind === "packages" ? "Add package" : "Add feeder")),
    shown.map((e) => (kind === "packages" ? packageRow(e) : feederRow(e))),
    hidden.length ? h("details", { class: "tft-hidden" },
      h("summary", {}, `Removed (${hidden.length})`),
      hidden.map((e) => h("div", { class: "tft-pkg" },
        h("div", { class: "units" }, e.units.map((u) => unitIco(u, "sm"))),
        h("div", { class: "info" }, h("b", {}, e.name)),
        h("div", { class: "acts" }, h("button", { class: "ghost", onclick: () => restoreEntry(kind, e.id) }, "Restore"))))) : null);
}

// ---------------------------------------------------------------- shop tags

/** Units to highlight, like tft::shop::tagged_units: unit -> { comps, single }. */
function taggedUnits() {
  const t = lines.tags, out = {};
  for (const id of t.comps) {
    const c = lines.data && comp(id);
    if (!c) continue;
    const units = [...c.board, ...c.board_slots.map((x) => x.unit), ...(t.all_comp_units ? c.units : [])];
    for (const u of units) {
      if (!unitOf(u) || !unitOf(u).cost) continue; // board objects, not shop units
      const e = (out[u] = out[u] || { comps: [], single: false });
      if (!e.comps.includes(id)) e.comps.push(id);
    }
  }
  for (const u of t.units) (out[u] = out[u] || { comps: [], single: false }).single = true;
  return out;
}

function saveTags() {
  invoke("tft_save_tags", { tags: lines.tags }).catch(fail);
  renderLines();
}

function toggleTagComp(id) {
  const t = lines.tags;
  t.comps = t.comps.includes(id) ? t.comps.filter((x) => x !== id) : [...t.comps, id];
  saveTags();
}

async function saveTagSet() {
  const name = await promptBox("Save these tags", "", "Save");
  if (!name) return;
  const t = lines.tags;
  const save = { name, comps: [...t.comps], units: [...t.units], all_comp_units: t.all_comp_units };
  const i = t.saves.findIndex((s) => s.name === name);
  if (i >= 0) t.saves[i] = save; else t.saves.push(save);
  saveTags();
  toast(`Saved “${name}”`);
}

function loadTagSet(save, add) {
  const t = lines.tags;
  if (add) {
    t.comps = [...new Set([...t.comps, ...save.comps])];
    t.units = [...new Set([...t.units, ...save.units])];
  } else {
    t.comps = [...save.comps];
    t.units = [...save.units];
    t.all_comp_units = !!save.all_comp_units;
  }
  saveTags();
}

function tagsView() {
  const t = lines.tags;
  const tagged = taggedUnits();
  const taggedList = Object.keys(tagged).sort((a, b) => ((unitOf(a) || {}).cost || 0) - ((unitOf(b) || {}).cost || 0) || unitName(a).localeCompare(unitName(b)));
  const byTier = TIERS.map((tier) => [tier, lines.data.comps.filter((c) => (scoreOf(c.id) || c).tier === tier)]).filter(([, cs]) => cs.length);
  const singles = new Set(t.units);
  return h("div", { class: "tft-entries" },
    h("p", { class: "dim" }, "Units to frame in the shop during a game: tag as many comps and single units as you like, and save sets to switch between (kept in tftflow/shop_tags.json). ",
      "Turn the frames on in Settings > Teamfight Tactics: Riftclip then reads the shop's names off the screen while a TFT game runs, never the game itself. Changes here apply within a few seconds, mid-game too."),
    h("div", { class: "card tft-sec" },
      h("h3", {}, `Tagged units (${taggedList.length})`,
        h("span", { class: "r", style: "display:flex;gap:6px" },
          h("button", { class: "ghost", disabled: !taggedList.length, onclick: () => { t.comps = []; t.units = []; saveTags(); } }, "Clear"),
          h("button", { class: "primary", disabled: !taggedList.length, onclick: saveTagSet }, "Save as…"))),
      taggedList.length ? h("div", { class: "tft-board" }, taggedList.map((u) => unitTile(u,
        h("span", { class: "tagnote", title: tagged[u].comps.map((id) => comp(id).name).join(", ") + (tagged[u].single ? (tagged[u].comps.length ? " + added on its own" : "added on its own") : "") },
          tagged[u].comps.length ? `${tagged[u].comps.length}` : "★")))) : h("p", { class: "dim" }, "Nothing tagged yet: pick comps or units below."),
      h("label", { class: "small dim", style: "display:flex;gap:6px;align-items:center" },
        h("input", { type: "checkbox", checked: t.all_comp_units, onchange: (e) => { t.all_comp_units = e.target.checked; saveTags(); } }),
        "Also tag the units comps use on the way (not only their final boards)")),
    t.saves.length ? h("div", { class: "card tft-sec" }, h("h3", {}, "Saved tag sets"),
      t.saves.map((sv) => h("div", { class: "tft-save" },
        h("b", {}, sv.name),
        h("span", { class: "dim small" }, [sv.comps.length ? `${sv.comps.length} comps` : "", sv.units.length ? `${sv.units.length} units` : ""].filter(Boolean).join(" · ")),
        h("span", { class: "tft-held" }, sv.comps.map((id) => comp(id) && h("span", { class: "tft-chip static" }, comp(id).representative ? unitIco(comp(id).representative, "sm") : null, comp(id).name)), sv.units.map((u) => unitIco(u, "sm"))),
        h("span", { class: "acts" },
          h("button", { class: "ghost", onclick: () => loadTagSet(sv, false) }, "Use"),
          h("button", { class: "ghost", onclick: () => loadTagSet(sv, true) }, "Add"),
          h("button", { class: "ghost danger", onclick: () => { t.saves = t.saves.filter((x) => x !== sv); saveTags(); } }, "Delete"))))) : null,
    h("div", { class: "card tft-sec" }, h("h3", {}, "Comps", h("span", { class: "r dim" }, "click to tag or untag")),
      byTier.map(([tier, cs]) => h("div", { class: "tft-tagrow" }, tierBadgeText(tier, "sm"),
        h("div", { class: "tft-held" }, cs.map((c) => h("button", { class: "tft-chip" + (t.comps.includes(c.id) ? " on" : ""), onclick: () => toggleTagComp(c.id) },
          c.representative ? unitIco(c.representative, "sm") : null, c.name)))))),
    h("div", { class: "card tft-sec" }, h("h3", {}, "Single units", h("span", { class: "r dim" }, "click to tag or untag")),
      unitGrid(singles, (api) => { t.units = singles.has(api) ? t.units.filter((u) => u !== api) : [...t.units, api]; saveTags(); })));
}

// ---------------------------------------------------------------- history

if (tauri.event) tauri.event.listen("tft-history", () => { if (lines.history) loadHistory(false); }).catch(() => {});

async function loadHistory(sync) {
  lines.historyBusy = true;
  renderLines();
  try {
    lines.history = await invoke(sync ? "tft_history_sync" : "tft_history");
  } catch (e) {
    fail(e);
    if (!lines.history) lines.history = await invoke("tft_history").catch(() => null);
  }
  lines.historyBusy = false;
  renderLines();
}

function placeBadge(p) {
  return h("span", { class: "tft-place p" + p }, p ? `#${p}` : "–");
}

function pct(x) { return `${Math.round(x * 100)}%`; }

function gameUnit(u) {
  const api = u.api || "";
  return h("span", { class: "gu" },
    h("span", { class: "stars s" + u.stars }, "★".repeat(Math.max(1, Math.min(u.stars, 4)))),
    api ? unitIco(api) : h("span", { class: "tft-unit cost0", title: u.id }, h("span", { class: "unk" }, u.id.replace(/^TFT\d*_|^DA_/, "").slice(0, 3))),
    u.items.length ? h("span", { class: "gi" }, u.items.map((i) => itemIco(i, "xs"))) : null);
}

function ago(unix) {
  const d = Math.max(0, Date.now() / 1000 - unix);
  if (d < 3600) return `${Math.round(d / 60)} min ago`;
  if (d < 86400) return `${Math.round(d / 3600)} h ago`;
  return new Date(unix * 1000).toLocaleDateString([], { month: "short", day: "numeric" });
}

/** Look up another player's recent games by Riot ID (not kept). */
function lookupBox() {
  const id = h("input", { type: "text", placeholder: "Look up a player: Name#TAG", value: lines.lookupId || "", oninput: (e) => { lines.lookupId = e.target.value; },
    onkeydown: (e) => { if (e.key === "Enter") go(); } });
  const go = async () => {
    if (!lines.lookupId || !lines.lookupId.includes("#")) { toast("A Riot ID looks like Name#TAG.", true); return; }
    lines.historyBusy = true; renderLines();
    try {
      lines.lookup = { who: lines.lookupId, view: await invoke("tft_lookup", { riotId: lines.lookupId, platform: "" }) };
    } catch (e) { fail(e); }
    lines.historyBusy = false; renderLines();
  };
  return h("div", { class: "tft-entries-bar" }, h("div", { class: "tft-search", style: "width:360px" }, icon("search"), id),
    h("button", { disabled: lines.historyBusy, onclick: go }, "Look up"),
    lines.lookup ? h("button", { class: "ghost", onclick: () => { lines.lookup = null; renderLines(); } }, `Back to my games (showing ${lines.lookup.who})`) : null);
}

function historyView() {
  const hist = lines.lookup ? lines.lookup.view : lines.history;
  if (!hist) { if (!lines.historyBusy) loadHistory(false); return h("p", { class: "dim" }, "Loading…"); }
  const st = hist.stats, o = st.overall;
  const tile = (label, value, cls) => h("div", { class: "tft-tile-stat" }, h("span", { class: "v num " + (cls || "") }, value), h("span", { class: "dim" }, label));
  const sync = h("button", { class: "primary", disabled: lines.historyBusy, onclick: () => loadHistory(true) }, lines.historyBusy ? "Syncing…" : "Sync from Riot");
  return h("div", { class: "tft-entries" },
    h("p", { class: "dim" }, "Your TFT games from Riot's TFT match API (with your API key, Riot ID and server from Settings > Teamfight Tactics), each matched to the tftflow comp it was closest to. New games are added on their own a minute or two after each game."),
    lookupBox(),
    h("div", { class: "tft-entries-bar" }, h("div", { class: "tft-stats" },
      tile("games", o.games), tile("average place", o.games ? o.avg_placement.toFixed(2) : "–"), tile("top 4", o.games ? pct(o.top4) : "–", o.top4 >= 0.5 ? "up" : ""), tile("wins", o.wins)), sync),
    !hist.games.length ? h("div", { class: "card" }, h("p", { class: "dim" }, "No games yet. Set your Riot API key and Riot ID in Settings, then press Sync from Riot.")) : null,
    st.by_comp.length ? h("div", { class: "card tft-sec" }, h("h3", {}, "By comp"),
      h("table", { class: "tft-table" },
        h("thead", {}, h("tr", {}, h("th", {}, "Comp"), h("th", {}, "Games"), h("th", {}, "Avg place"), h("th", {}, "Top 4"), h("th", {}, "Wins"))),
        h("tbody", {}, st.by_comp.map(([id, sm]) => h("tr", {},
          h("td", {}, id !== null && comp(id) ? compChip(id) : h("span", { class: "dim" }, "Other boards")),
          h("td", { class: "num" }, sm.games), h("td", { class: "num" }, sm.avg_placement.toFixed(2)),
          h("td", { class: "num " + (sm.top4 >= 0.5 ? "up" : "down") }, pct(sm.top4)), h("td", { class: "num" }, sm.wins)))))) : null,
    hist.games.length ? h("div", { class: "card tft-sec" }, h("h3", {}, "Games"),
      hist.games.slice(0, 60).map((g) => {
        const cid = st.comp_of[g.id];
        const rec = hist.recordings[g.id];
        return h("div", { class: "tft-game" },
          placeBadge(g.placement),
          h("div", { class: "meta" },
            h("b", {}, cid !== undefined && comp(cid) ? comp(cid).name : "Other board"),
            h("span", { class: "dim small" }, [ago(g.started_at), `level ${g.level}`, g.length ? clock(g.length) : "", g.damage ? `${g.damage} dmg` : ""].filter(Boolean).join(" · ")),
            h("span", { class: "augs" }, g.augments.map((a) => (lines.data.augments[a] ? augIco(a, "sm") : h("span", { class: "dim small" }, a.replace(/^TFT\d*_Augment_|^DA_/, "")))))),
          h("div", { class: "units" }, [...g.units].sort((a, b) => b.items.length - a.items.length || b.stars - a.stars).map(gameUnit)),
          rec !== undefined ? h("button", { class: "ghost", onclick: () => { showTab("matches"); selectMatch(rec).catch(fail); } }, icon("play"), "Recording") : null);
      })) : null);
}

// ---------------------------------------------------------------- explorer

if (tauri.event) tauri.event.listen("tft-collect", (e) => {
  lines.exProgress = e.payload;
  if (e.payload.finished) {
    if (e.payload.error) fail(e.payload.error);
    else toast(`Added ${e.payload.new_matches} new match${e.payload.new_matches === 1 ? "" : "es"} to the Explorer.`);
    runExplore();
    mt.compData = {};
    loadMeta().then(() => rerank()).then(renderLines).catch(() => {});
  } else if (lines.view === "explorer" || lines.view === "ladder") renderLines();
}).catch(() => {});

function exQuery() {
  const x = lines.ex;
  return { include: x.include, exclude: x.exclude, patch: x.patch || null, min_count: Number(x.min_count) || 1, group: x.group };
}

async function runExplore() {
  savePref("tftExplorer", { include: lines.ex.include, exclude: lines.ex.exclude, patch: lines.ex.patch, min_count: lines.ex.min_count, group: lines.ex.group, sort: lines.ex.sort, desc: lines.ex.desc });
  try {
    lines.exAnswer = await invoke("tft_explore", { query: exQuery() });
  } catch (e) { fail(e); }
  if (lines.view === "explorer") renderLines();
}

function condKey(c) { return JSON.stringify(c); }

/** A condition's name and icon. */
function condLabel(c) {
  switch (c.kind) {
    case "unit": return [unitIco(c.api, "sm"), (c.stars ? "★".repeat(c.stars) + " " : "") + unitName(c.api), c.item ? [" with ", itemIco(c.item, "sm")] : null];
    case "item": return [itemIco(c.api, "sm"), itemName(c.api)];
    case "trait": return [traitIco(c.api, "sm"), `${c.units ? c.units + " " : ""}${traitName(c.api)}`];
    case "augment": return [augIco(c.api, "sm"), augName(c.api)];
    case "level": return [`Level ${c.min}+`];
  }
  return [JSON.stringify(c)];
}

function addCond(c, exclude) {
  const x = lines.ex, k = condKey(c);
  x.include = x.include.filter((y) => condKey(y) !== k);
  x.exclude = x.exclude.filter((y) => condKey(y) !== k);
  (exclude ? x.exclude : x.include).push(c);
  runExplore();
}

function removeCond(c) {
  const k = condKey(c);
  lines.ex.include = lines.ex.include.filter((y) => condKey(y) !== k);
  lines.ex.exclude = lines.ex.exclude.filter((y) => condKey(y) !== k);
  if (lines.ex.group.kind === "items_on" && !lines.ex.include.some((y) => y.kind === "unit" && y.api === lines.ex.group.unit)) lines.ex.group = { kind: "units" };
  runExplore();
}

/** The condition a result row stands for. */
function rowCond(key) {
  const g = lines.ex.group;
  const [api, n] = key.split("@");
  switch (g.kind) {
    case "units": return { kind: "unit", api, stars: 0, item: null };
    case "unit_stars": return { kind: "unit", api, stars: Number(n) || 0, item: null };
    case "items": return { kind: "item", api };
    case "traits": return { kind: "trait", api, units: Number(n) || 0 };
    case "augments": return { kind: "augment", api };
    case "items_on": return { kind: "unit", api: g.unit, stars: 0, item: api };
  }
  return null;
}

function rowLabel(key) {
  const g = lines.ex.group;
  const [api, n] = key.split("@");
  switch (g.kind) {
    case "units": return [unitIco(api, "sm"), unitName(api)];
    case "unit_stars": return [unitIco(api, "sm"), h("span", { class: "stars s" + n }, "★".repeat(Number(n) || 1)), unitName(api)];
    case "items": case "items_on": return [itemIco(api, "sm"), itemName(api)];
    case "traits": return [traitIco(api, "sm"), `${n} ${traitName(api)}`];
    case "augments": return [augIco(api, "sm"), augName(api)];
  }
  return [key];
}

/** One search over units, items, traits and augments to add a filter. */
function filterSearch() {
  const results = h("div", { class: "tft-results ex" });
  const d = lines.data;
  const options = [
    ...usedUnits().map((u) => ({ kind: "unit", api: u.api, name: u.name, label: "unit", c: { kind: "unit", api: u.api, stars: 0, item: null } })),
    ...Object.values(d.items).filter((i) => !i.api.includes("_Component_")).map((i) => ({ name: i.name, label: "item", c: { kind: "item", api: i.api } })),
    ...Object.values(d.traits).filter((t) => !(t.breakpoints.length === 1 && t.breakpoints[0] <= 1)).map((t) => ({ name: t.name, label: "trait", c: { kind: "trait", api: t.api, units: 0 } })),
    ...Object.values(d.augments).map((a) => ({ name: a.name, label: "augment", c: { kind: "augment", api: a.api } })),
  ];
  const draw = () => {
    const q = lines.ex.query.trim().toLowerCase();
    const found = q ? options.filter((o) => o.name.toLowerCase().includes(q)).slice(0, 12) : [];
    results.replaceChildren(...found.map((o) => h("div", { class: "opt" },
      h("button", { class: "ghost", onclick: () => { lines.ex.query = ""; addCond(o.c, false); } }, condLabel(o.c), h("span", { class: "dim small" }, o.label)),
      h("button", { class: "ghost danger small", title: "Exclude boards with it", onclick: () => { lines.ex.query = ""; addCond(o.c, true); } }, "exclude"))));
  };
  const input = h("input", { type: "text", placeholder: "Add a filter: unit, item, trait or augment…", value: lines.ex.query,
    oninput: (e) => { lines.ex.query = e.target.value; draw(); },
    onkeydown: (e) => { if (e.key === "Enter") { const b = results.querySelector("button"); if (b) b.click(); } } });
  draw();
  return h("div", { class: "tft-exsearch" }, h("div", { class: "tft-search big" }, icon("search"), input), results);
}

function condChip(c, excluded) {
  const units = c.kind === "trait" ? (traitOf(c.api) || { breakpoints: [] }).breakpoints : [];
  return h("span", { class: "tft-cond" + (excluded ? " ex" : "") },
    h("button", { class: "ghost", title: excluded ? "Excluded: click to include instead" : "Included: click to exclude instead", onclick: () => addCond(c, !excluded) }, excluded ? "NOT" : "HAS"),
    h("span", { class: "lbl" }, condLabel(c)),
    c.kind === "unit" ? h("select", { title: "Stars", onchange: (e) => { const n = { ...c, stars: Number(e.target.value) }; removeCond(c); addCond(n, excluded); } },
      [0, 1, 2, 3].map((n) => h("option", { value: n, selected: (c.stars || 0) === n }, n ? "★".repeat(n) + "+" : "any ★"))) : null,
    c.kind === "trait" && units.length ? h("select", { title: "Units in the trait", onchange: (e) => { const n = { ...c, units: Number(e.target.value) }; removeCond(c); addCond(n, excluded); } },
      [0, ...units].map((n) => h("option", { value: n, selected: (c.units || 0) === n }, n ? `${n}+` : "active"))) : null,
    h("button", { class: "ghost x", title: "Remove", onclick: () => removeCond(c) }, "×"));
}

function collectCard(a) {
  const src = lines.exSource;
  const p = lines.exProgress;
  const busy = a && a.collecting || (p && !p.finished);
  const save = () => savePref("tftExSource", src);
  return h("div", { class: "card tft-sec tft-collect" },
    h("h3", {}, "Boards", h("span", { class: "r dim" }, a ? `${a.pool} boards in ${lines.ex.patch ? "patch " + lines.ex.patch : "all patches"} · ${a.matches} matches` : "")),
    h("div", { class: "row" },
      h("span", { class: "dim" }, "Collect from"),
      h("select", { disabled: busy, onchange: (e) => { src.source = e.target.value; save(); renderLines(); } },
        [["challenger", "Challenger ladder"], ["grandmaster", "Grandmaster ladder"], ["master", "Master ladder"], ["mine", "My games"]].map(([v, l]) => h("option", { value: v, selected: src.source === v }, l))),
      src.source !== "mine" ? [h("span", { class: "dim" }, "top"), h("input", { type: "number", min: 1, max: 300, value: src.players, disabled: busy, onchange: (e) => { src.players = Number(e.target.value); save(); } }), h("span", { class: "dim" }, "players,")] : null,
      h("input", { type: "number", min: 1, max: 100, value: src.games, disabled: busy, onchange: (e) => { src.games = Number(e.target.value); save(); } }), h("span", { class: "dim" }, "recent matches each"),
      busy ? h("button", { onclick: () => invoke("tft_collect_stop").catch(fail) }, "Stop")
        : h("button", { class: "primary", onclick: () => { lines.exProgress = { stage: "Starting", done: 0, total: 0, finished: false }; renderLines(); invoke("tft_collect", src).catch((e) => { lines.exProgress = null; fail(e); renderLines(); }); } }, "Collect"),
      h("button", { class: "ghost danger", disabled: busy || !a || !a.matches, onclick: async () => { if (await confirmBox("Empty the Explorer?", "Every collected board is removed.", "Empty")) invoke("tft_pool_clear").then(runExplore).catch(fail); } }, "Empty")),
    busy && p ? h("div", { class: "tft-progress" }, h("div", { class: "bar", style: `width:${p.total ? Math.round((p.done / p.total) * 100) : 5}%` }),
      h("span", { class: "dim small" }, `${p.stage}${p.total ? ` ${p.done}/${p.total}` : "…"}${p.new_matches ? ` · ${p.new_matches} new` : ""}`)) : null,
    h("p", { class: "dim small" }, "Every player of each match is kept. Downloads go at the pace your API key allows (a development key: about 100 requests every 2 minutes), so a big ladder takes a while; matches already collected are skipped."));
}

function explorerView() {
  const a = lines.exAnswer;
  if (!a) { runExplore(); return h("p", { class: "dim" }, "Loading…"); }
  const x = lines.ex;
  const unitsIncluded = x.include.filter((c) => c.kind === "unit");
  const groups = [["units", "Units"], ["unit_stars", "Unit stars"], ["items", "Items"], ["traits", "Traits"], ["augments", "Augments"]];
  const sortKey = { name: (r) => r.key, count: (r) => r.count, frequency: (r) => r.frequency, avg: (r) => r.avg, delta: (r) => r.delta, top4: (r) => r.top4, win: (r) => r.win }[x.sort] || ((r) => r.count);
  const rows = [...a.rows].sort((p, q) => { const va = sortKey(p), vb = sortKey(q); const c = typeof va === "string" ? va.localeCompare(vb) : va - vb; return x.desc ? -c : c; });
  const th = (key, label) => h("th", { class: "sortable" + (x.sort === key ? " on" : ""), onclick: () => { if (x.sort === key) x.desc = !x.desc; else { x.sort = key; x.desc = key !== "avg" && key !== "delta" && key !== "name"; } savePref("tftExplorer", { ...x }); renderLines(); } },
    label, x.sort === key ? (x.desc ? " ↓" : " ↑") : "");
  const tile = (label, value, cls) => h("div", { class: "tft-tile-stat" }, h("span", { class: "v num " + (cls || "") }, value), h("span", { class: "dim" }, label));
  const b = a.baseline;
  return h("div", { class: "tft-entries" },
    h("p", { class: "dim" }, "Filter the collected boards by what they have (or do not), then break them down. ",
      h("b", {}, "Delta"), " is each row's average place minus the filtered boards' average: negative means boards with it placed better. Click a row to filter by it, right-click to exclude it."),
    collectCard(a),
    h("div", { class: "card tft-sec" },
      filterSearch(),
      x.include.length || x.exclude.length ? h("div", { class: "tft-conds" }, x.include.map((c) => condChip(c, false)), x.exclude.map((c) => condChip(c, true)),
        h("button", { class: "ghost", onclick: () => { x.include = []; x.exclude = []; x.group = { kind: "units" }; runExplore(); } }, "Clear filters")) : null,
      h("div", { class: "tft-exopts" },
        h("label", {}, "Patch ", h("select", { onchange: (e) => { x.patch = e.target.value || null; runExplore(); } },
          h("option", { value: "" }, "All"), a.patches.map((p) => h("option", { value: p, selected: x.patch === p }, p)))),
        h("label", {}, "Level ", h("select", { onchange: (e) => { x.include = x.include.filter((c) => c.kind !== "level"); if (e.target.value) x.include.push({ kind: "level", min: Number(e.target.value) }); runExplore(); } },
          h("option", { value: "" }, "Any"), [6, 7, 8, 9, 10].map((n) => h("option", { value: n, selected: x.include.some((c) => c.kind === "level" && c.min === n) }, `${n}+`)))),
        h("label", {}, "Minimum boards ", h("input", { type: "number", min: 1, value: x.min_count, onchange: (e) => { x.min_count = Number(e.target.value) || 1; runExplore(); } })))),
    h("div", { class: "tft-stats" }, tile("boards", b.count), tile("average place", b.count ? b.avg.toFixed(2) : "–"), tile("top 4", b.count ? pct(b.top4) : "–"), tile("win", b.count ? pct(b.win) : "–")),
    h("div", { class: "card tft-sec" },
      h("div", { class: "seg" }, groups.map(([k, l]) => h("button", { class: x.group.kind === k ? "active" : "", onclick: () => { x.group = { kind: k }; runExplore(); } }, l)),
        unitsIncluded.map((c) => h("button", { class: x.group.kind === "items_on" && x.group.unit === c.api ? "active" : "", onclick: () => { x.group = { kind: "items_on", unit: c.api }; runExplore(); } }, `Items on ${unitName(c.api)}`))),
      !a.pool ? h("p", { class: "dim" }, "No boards yet: collect some above (needs your Riot API key in Settings).")
        : !rows.length ? h("p", { class: "dim" }, "Nothing matches. Remove a filter or lower the minimum boards.")
          : h("table", { class: "tft-table ex" },
            h("thead", {}, h("tr", {}, th("name", "Name"), th("count", "Boards"), th("frequency", "Frequency"), th("avg", "Avg place"), th("delta", "Delta"), th("top4", "Top 4"), th("win", "Win"))),
            h("tbody", {}, rows.slice(0, 300).map((r) => h("tr", { onclick: () => { const c = rowCond(r.key); if (c) addCond(c, false); }, oncontextmenu: (e) => { e.preventDefault(); const c = rowCond(r.key); if (c) addCond(c, true); } },
              h("td", {}, h("span", { class: "nm" }, rowLabel(r.key))),
              h("td", { class: "num" }, r.count),
              h("td", {}, h("span", { class: "freq" }, h("span", { class: "bar", style: `width:${Math.round(r.frequency * 100)}%` }), h("span", { class: "num" }, pct(r.frequency)))),
              h("td", { class: "num" }, r.avg.toFixed(2)),
              h("td", { class: "num " + (r.delta < -0.05 ? "up" : r.delta > 0.05 ? "down" : "dim") }, (r.delta > 0 ? "+" : "") + r.delta.toFixed(2)),
              h("td", { class: "num" }, pct(r.top4)),
              h("td", { class: "num" }, pct(r.win))))))));
}

// ---------------------------------------------------------------- unit cards

const PROFILE_NAMES = {
  tank: "Tank", carry: "Carry", healing: "Healing", shielding: "Shielding",
  consistent: "Consistent DPS", burst: "Burst", damage_over_time: "Damage over time", single: "Single target", area: "AoE",
};

function profileChips(p) {
  if (!p) return null;
  const parts = p.kind === "tank" ? [p.kind, p.sustain] : [p.kind, p.damage, p.targets];
  return h("span", { class: "tft-profile" }, parts.filter(Boolean).map((k) => h("span", { class: "pc " + k }, PROFILE_NAMES[k] || k)),
    p.damage_type ? h("span", { class: "pc dmg" }, p.damage_type) : null);
}

/** Everything about a unit, shown on hover. */
function unitCard(api) {
  const u = unitOf(api);
  if (!u) return null;
  const st = u.stats || {};
  const comps = lines.data.comps.filter((c) => c.board.includes(api) || c.board_slots.some((x) => x.unit === api) || c.units.includes(api));
  const carryIn = lines.data.comps.filter((c) => c.carries.some((x) => x.unit === api));
  const bis = carryIn.map((c) => c.carries.find((x) => x.unit === api).builds[0]).find(Boolean);
  const pkgs = lines.analysis ? lines.analysis.packages.filter((p) => p.units.includes(api)).length : 0;
  const stat = (label, v) => h("span", { class: "st" }, h("span", { class: "dim" }, label), h("b", { class: "num" }, v));
  const fmt = (n, d) => (n ? Number(n).toFixed(d || 0) : "–");
  const un = u.unlock;
  return h("div", { class: "tft-card" },
    h("div", { class: "top" },
      h("span", { class: "big tft-unit cost" + u.cost }, tftImg(u.icon, u.name)),
      h("div", {},
        h("div", { class: "nm" }, u.name, h("span", { class: "cost c" + u.cost }, u.cost), un ? h("span", { class: "lockt" }, "🔒 unlockable") : null),
        h("div", { class: "dim small" }, u.role || ""),
        profileChips(u.profile))),
    u.power ? h("div", { class: "pw" },
      u.power.tier ? h("span", { class: "tft-tier t-" + u.power.tier.toLowerCase() + " sm" }, u.power.tier) : null,
      u.power.per90 ? h("span", { class: "small" }, h("b", { class: "num" }, Math.round(u.power.per90)),
        h("span", { class: "dim" }, u.power.basis === "attacks"
          ? ` ${u.profile && u.profile.kind === "tank" ? "healing / damage prevented" : "damage"} over ${u.power.window.toFixed(1)} s of attacks (no mana cast: the time a typical ${u.cost}-cost takes to reach 90 mana, 2★)`
          : ` ${u.profile && u.profile.kind === "tank" ? "shield/heal" : "damage"} per 90 mana (2★)`)) : h("span", { class: "dim small" }, "not measured"),
      u.power.utility.map((k) => h("span", { class: "util" }, UTIL_NAMES[k] || k))) : null,
    u.traits.length ? h("div", { class: "tft-traits" }, u.traits.map((t) => h("span", { class: "tft-trait" }, traitIco(t, "sm"), traitName(t)))) : null,
    unitLadderLine(api),
    h("div", { class: "stats" },
      stat("HP", fmt(st.hp)), stat("Mana", st.mana ? `${fmt(st.initial_mana)}/${fmt(st.mana)}` : "–"), stat("AD", fmt(st.damage)), stat("AS", fmt(st.attack_speed, 2)),
      stat("Range", fmt(st.range)), stat("Armor", fmt(st.armor)), stat("MR", fmt(st.magic_resist)), stat("Crit", st.crit_chance ? `${Math.round(st.crit_chance * 100)}%` : "–")),
    u.ability ? h("div", { class: "ability" }, h("div", { class: "an" }, tftImg(u.ability.icon, "", "sm"), h("b", {}, u.ability.name)), h("div", { class: "at" }, u.ability.text)) : null,
    un ? h("div", { class: "unlock" },
      h("b", {}, "🔒 Unlock", un.level ? ` (level ${un.level}+)` : ""),
      un.text.map((t) => h("div", {}, t)),
      un.units.length || un.items.length || un.traits.length ? h("div", { class: "tft-held" },
        // tftflow counts star levels from 0 ("1" is a 2-star unit).
        un.units.map(([a, s]) => h("span", { class: "tft-chip static" }, unitIco(a, "sm"), unitName(a), s ? ` ${"★".repeat(Math.min(s + 1, 4))}` : "")),
        un.items.map((a) => h("span", { class: "tft-chip static" }, itemIco(a, "sm"), itemName(a))),
        un.traits.map((a) => h("span", { class: "tft-chip static" }, traitIco(a, "sm"), traitName(a)))) : null) : null,
    h("div", { class: "uses" },
      h("div", {}, h("span", { class: "dim" }, "In "), h("b", {}, comps.length), h("span", { class: "dim" }, ` comp${comps.length === 1 ? "" : "s"}`),
        carryIn.length ? [h("span", { class: "dim" }, " · carry in "), h("b", {}, carryIn.length)] : null,
        pkgs ? [h("span", { class: "dim" }, " · in "), h("b", {}, pkgs), h("span", { class: "dim" }, ` package${pkgs === 1 ? "" : "s"}`)] : null),
      comps.length ? h("div", { class: "dim small" }, comps.slice(0, 4).map((c) => c.name).join(" · ") + (comps.length > 4 ? " …" : "")) : null,
      bis ? h("div", { class: "bis" }, h("span", { class: "dim small" }, "Best items"), bis.slots.map((sl) => h("span", { class: "slot" + (sl.length > 1 ? " flex" : "") }, sl.map((i) => itemIco(i, "sm"))))) : null),
    u.profile && u.profile.why && u.profile.why.length ? h("div", { class: "why dim small" }, `Category read from its role and ability (“${u.profile.why.join("”, “")}”).`) : null);
}

/** On a unit's card: how boards with it do on the ladder, and when 3-starred. */
function unitLadderLine(api) {
  const r = mt.view && mt.view.report;
  if (!r || !r.boards) return null;
  const f = r.units.find((x) => x.key === api);
  const t3 = r.three_stars.find((x) => x.key === api);
  if (!f && !t3) return null;
  return h("div", { class: "ladder small" }, h("span", { class: "dim" }, "Ladder "),
    f ? [h("span", {}, `on ${Math.round(f.freq * 100)}% of boards `), deltaTag(f)] : null,
    t3 ? [h("span", { class: "dim" }, " · 3★ "), deltaTag(t3), h("span", { class: "dim" }, ` (${t3.est.n})`)] : null);
}

const UTIL_NAMES = { stun: "Stun", sunder: "Sunder", shred: "Shred", burn: "Burn", wound: "Wound", heal_allies: "Heals allies", shield_allies: "Shields allies", buff_allies: "Buffs allies",
  knock_up: "Knock up", taunt: "Taunt", slow: "Slow / chill", weaken: "Weaken", execute: "Execute", true_damage: "True damage", mana_reave: "Mana reave" };
const SCOPE_NAMES = { teamwide: "Teamwide", selfish: "Selfish", other: "Other" };
const VALUE_NAMES = { flat: "Flat", percent: "%" };

function traitTags(t) {
  const g = t && t.tags;
  if (!g) return null;
  return h("span", { class: "tft-profile" }, h("span", { class: "pc scope-" + g.scope }, SCOPE_NAMES[g.scope]), g.value ? h("span", { class: "pc value-" + g.value }, VALUE_NAMES[g.value]) : null,
    g.edited ? h("span", { class: "pc" }, "set by you") : null);
}

/** Everything about a trait, shown on hover: like tftflow's tooltip, with its tags. */
function traitCard(api) {
  const t = traitOf(api);
  if (!t) return null;
  const units = Object.values(lines.data.units).filter((u) => u.traits.includes(api) && u.cost > 0).sort((a, b) => a.cost - b.cost);
  const unique = t.breakpoints.length === 1 && t.breakpoints[0] <= 1;
  return h("div", { class: "tft-card trait" },
    h("div", { class: "top" },
      h("span", { class: "badge big" }, tftImg(t.icon, t.name)),
      h("div", {}, h("div", { class: "nm" }, t.name), h("div", { class: "dim small" }, unique ? "Unique trait" : `Breakpoints ${t.breakpoints.join(" / ")}`), traitTags(t))),
    t.desc ? h("div", { class: "at" }, t.desc) : null,
    t.effects.length ? h("div", { class: "effects" }, t.effects.map(([n, e], i) => h("div", { class: "eff " + ((t.styles || [])[i] || "") }, h("span", { class: "bp" }, n), h("span", {}, e)))) : null,
    units.length ? h("div", { class: "tft-board" }, units.map((u) => unitIco(u.api, "sm"))) : null);
}

/** Show a unit's card when the mouse is over any unit icon. */
(() => {
  let card = null, current = null;
  const hide = () => { if (card) card.remove(); card = null; current = null; };
  document.addEventListener("mouseover", (e) => {
    const el = e.target.closest && e.target.closest("[data-unit], [data-trait]");
    if (!el || !lines.data || !document.getElementById("lines") || !document.getElementById("lines").contains(el)) { if (!el) hide(); return; }
    if (current === el) return;
    hide();
    current = el;
    card = el.dataset.unit ? unitCard(el.dataset.unit) : traitCard(el.dataset.trait);
    if (!card) return;
    document.body.append(card);
    const r = el.getBoundingClientRect(), c = card.getBoundingClientRect();
    let x = r.right + 10, y = r.top - 10;
    if (x + c.width > window.innerWidth - 8) x = r.left - c.width - 10;
    if (x < 8) x = 8;
    if (y + c.height > window.innerHeight - 8) y = window.innerHeight - c.height - 8;
    card.style.left = `${Math.max(8, x)}px`;
    card.style.top = `${Math.max(8, y)}px`;
  });
  document.addEventListener("scroll", hide, true);
})();

// ---------------------------------------------------------------- units

async function saveUnitEdit(api, edit) {
  const e = lines.edits;
  e.units = e.units || {};
  if (edit) e.units[api] = edit; else delete e.units[api];
  try {
    lines.analysis = await invoke("tft_save_edits", { edits: e });
    lines.data = await invoke("tft_data", { refresh: false });
  } catch (err) { fail(err); }
  renderLines();
}

function unitsView() {
  if (lines.view === "tiers") return h("div", { class: "tft-entries" }, tierListsView());
  if (lines.view === "traits") return h("div", { class: "tft-entries" }, traitsTableView());
  return h("div", { class: "tft-entries" }, unitsTableView());
}

/** Utility tags as chips (× removes) and a list to add one. */
function utilityEditor(u, edit) {
  const cur = (u.power && u.power.utility) || [];
  const set = (list) => edit(u, { utility: list });
  return h("span", { class: "utils" },
    cur.map((k) => h("button", { class: "util", title: "Remove", onclick: () => set(cur.filter((x) => x !== k)) }, UTIL_NAMES[k] || k, " ×")),
    h("select", { class: "add", onchange: (e) => { if (e.target.value) set([...cur, e.target.value]); } },
      h("option", { value: "" }, "+"), Object.entries(UTIL_NAMES).filter(([k]) => !cur.includes(k)).map(([k, l]) => h("option", { value: k }, l))));
}

/** 1-, 2- and 3-cost units, carries and tanks, by tier. */
function tierListsView() {
  const units = usedUnits().filter((u) => u.cost >= 1 && u.cost <= 3 && u.power && u.profile);
  const col = (cost) => h("div", { class: "card tft-sec tierlist" },
    h("h3", {}, h("span", { class: "cost c" + cost }, cost), `${cost}-cost`),
    ["carry", "tank"].map((kind) => {
      const mine = units.filter((u) => u.cost === cost && u.profile.kind === kind);
      const rows = ["S", "A", "B", "C", "D"].map((t) => [t, mine.filter((u) => u.power.tier === t).sort((a, b) => b.power.per90 - a.power.per90)]);
      const none = mine.filter((u) => !u.power.tier);
      return h("div", { class: "kindblock" }, h("div", { class: "kind" }, kind === "carry" ? "Carries" : "Tanks"),
        rows.map(([t, us]) => h("div", { class: "trow" }, h("span", { class: "tft-tier t-" + t.toLowerCase() }, t),
          h("div", { class: "us" }, us.map((u) => h("span", { class: "tu" }, unitIco(u.api), h("span", { class: "nm" }, u.name), h("span", { class: "v num" }, Math.round(u.power.per90)),
            u.power.basis === "attacks" ? h("span", { class: "basis", title: `No mana cast: its attacks and on-attack effects over ${u.power.window.toFixed(1)} s, the time a typical ${u.cost}-cost takes to reach 90 mana` }, "attacks") : null,
            u.power.utility.length ? h("span", { class: "uu" }, u.power.utility.map((k) => UTIL_NAMES[k] || k).join(", ")) : null))))),
        none.length ? h("div", { class: "trow none" }, h("span", { class: "dim small" }, "Not measured"), h("div", { class: "us" }, none.map((u) => unitIco(u.api, "sm")))) : null);
    }));
  return h("div", {},
    h("p", { class: "dim" }, "What one cast does at 2 stars for 90 mana (damage for carries, shields and heals for tanks), against the other units of the same cost and kind, with a little for utility. Units without a mana cast (ammo, manaless, passive damage) are marked attacks: their attack damage, attack speed and on-attack effects over the time a typical unit of their cost takes to reach 90 mana. Change a tier in the Units list."),
    h("div", { class: "tierlists" }, [1, 2, 3].map(col)));
}

/** Every trait with its tags, changeable. */
function traitsTableView() {
  const traits = Object.values(lines.data.traits).filter((t) => !(t.breakpoints.length === 1 && t.breakpoints[0] <= 1)).sort((a, b) => a.name.localeCompare(b.name));
  const save = async (api, change) => {
    const e = lines.edits;
    e.traits = e.traits || {};
    if (change) e.traits[api] = { ...(e.traits[api] || {}), ...change }; else delete e.traits[api];
    try { lines.analysis = await invoke("tft_save_edits", { edits: e }); lines.data = await invoke("tft_data", { refresh: false }); } catch (err) { fail(err); }
    renderLines();
  };
  const sel = (value, options, onchange) => h("select", { onchange: (e) => onchange(e.target.value) }, options.map(([v, l]) => h("option", { value: v, selected: v === value }, l)));
  return h("div", {},
    h("p", { class: "dim" }, "Teamwide traits buff the whole team (units without the trait too), Selfish ones only their own units, Other ones are not unit buffs (economy, summons…). Flat buffs (e.g. 22 Armor) are worth most early; % buffs on the units you care about grow late. Read from each trait's text; change any of them."),
    h("div", { class: "card tft-sec" }, h("table", { class: "tft-table units" },
      h("thead", {}, h("tr", {}, h("th", {}, "Trait"), h("th", {}, "Breakpoints"), h("th", {}, "Scope"), h("th", {}, "Value"), h("th", {}, "What it does"), h("th", {}, ""))),
      h("tbody", {}, traits.map((t) => {
        const g = t.tags || {};
        return h("tr", { class: g.edited ? "edited" : "" },
          h("td", {}, h("span", { class: "nm" }, traitIco(t.api, "sm"), h("b", {}, t.name))),
          h("td", { class: "num" }, t.breakpoints.join(" / ")),
          h("td", {}, sel(g.scope, [["teamwide", "Teamwide"], ["selfish", "Selfish"], ["other", "Other"]], (v) => save(t.api, { scope: v }))),
          h("td", {}, sel(g.value || "", [["", "–"], ["flat", "Flat"], ["percent", "%"]], (v) => save(t.api, { value: v || null }))),
          h("td", { class: "dim small desc" }, (t.desc || "").split("\n")[0].slice(0, 140)),
          h("td", {}, g.edited ? h("button", { class: "ghost", onclick: () => save(t.api, null) }, "Reset") : null));
      })))));
}

function unitsTableView() {
  const q = (lines.unitsQuery || "").trim().toLowerCase();
  const f = lines.unitsFilter || "all";
  const all = usedUnits().filter((u) => u.profile);
  const matches = (u) => {
    const p = u.profile;
    if (f !== "all" && ![p.kind, p.sustain, p.damage, p.targets].includes(f) && !(f === "edited" && p.edited) && !(f === "unlockable" && u.unlock)) return false;
    return !q || u.name.toLowerCase().includes(q) || u.role.toLowerCase().includes(q) || u.traits.some((t) => traitName(t).toLowerCase().includes(q));
  };
  const shown = all.filter(matches);
  const count = (k) => all.filter((u) => [u.profile.kind, u.profile.sustain, u.profile.damage, u.profile.targets].includes(k)).length;
  const filters = [["all", "All", all.length], ["tank", "Tanks", count("tank")], ["healing", "Healing", count("healing")], ["shielding", "Shielding", count("shielding")],
    ["carry", "Carries", count("carry")], ["consistent", "Consistent", count("consistent")], ["burst", "Burst", count("burst")], ["damage_over_time", "DoT", count("damage_over_time")],
    ["single", "Single target", count("single")], ["area", "AoE", count("area")], ["unlockable", "Unlockable", all.filter((u) => u.unlock).length], ["edited", "Changed by you", all.filter((u) => u.profile.edited).length]];
  const edit = (u, change) => {
    const cur = (lines.edits.units || {})[u.api] || {};
    saveUnitEdit(u.api, { ...cur, ...change });
  };
  const sel = (value, options, onchange) => h("select", { onchange: (e) => onchange(e.target.value) }, options.map(([v, l]) => h("option", { value: v, selected: v === value }, l)));
  const search = h("input", { type: "text", id: "tft-units-q", placeholder: "Filter by name, role or trait…", value: lines.unitsQuery || "",
    oninput: (e) => { lines.unitsQuery = e.target.value; const pos = e.target.selectionStart; renderLines(); const el = $("tft-units-q"); if (el) { el.focus(); el.setSelectionRange(pos, pos); } } });
  return h("div", { class: "tft-entries" },
    h("p", { class: "dim" }, "Every unit's category, read from its role and ability: tanks heal or shield; carries deal consistent, burst or damage-over-time damage to a single target or an area. Per 90 mana is what one cast does at 2 stars (damage for carries, shields and heals for tanks) for 90 mana; the tier compares 1-, 2- and 3-cost units with the others of their cost and kind, with a little for utility. Utility comes from the ability only, not traits. Change any of it: your changes show everywhere, are kept in tftflow/packages.json and survive refreshes; Reset brings back the reading."),
    h("div", { class: "tft-entries-bar" }, h("div", { class: "tft-search", style: "width:340px" }, icon("search"), search), h("span", { class: "dim" }, `${shown.length} of ${all.length}`)),
    h("div", { class: "tft-held" }, filters.map(([k, l, n]) => h("button", { class: "tft-chip" + (f === k ? " on" : ""), onclick: () => { lines.unitsFilter = k; renderLines(); } }, l, h("span", { class: "dim" }, ` ${n}`)))),
    h("div", { class: "card tft-sec" }, h("table", { class: "tft-table units" },
      h("thead", {}, h("tr", {}, h("th", {}, "Unit"), h("th", {}, "Role"), h("th", {}, "Kind"), h("th", {}, "Sustain / damage"), h("th", {}, "Targets"), h("th", {}, "Damage type"), h("th", {}, "Tier"), h("th", {}, "Per 90 mana"), h("th", {}, "Utility"), h("th", {}, ""))),
      h("tbody", {}, shown.map((u) => {
        const p = u.profile;
        return h("tr", { class: p.edited ? "edited" : "" },
          h("td", {}, h("span", { class: "nm" }, unitIco(u.api, "sm"), h("b", {}, u.name), h("span", { class: "cost c" + u.cost }, u.cost))),
          h("td", { class: "dim" }, u.role),
          h("td", {}, sel(p.kind, [["tank", "Tank"], ["carry", "Carry"]], (v) => edit(u, { kind: v }))),
          h("td", {}, p.kind === "tank"
            ? sel(p.sustain, [["healing", "Healing"], ["shielding", "Shielding"]], (v) => edit(u, { kind: "tank", sustain: v }))
            : sel(p.damage, [["consistent", "Consistent DPS"], ["burst", "Burst"], ["damage_over_time", "Damage over time"]], (v) => edit(u, { kind: "carry", damage: v }))),
          h("td", {}, p.kind === "carry" ? sel(p.targets, [["single", "Single target"], ["area", "AoE"]], (v) => edit(u, { kind: "carry", targets: v })) : h("span", { class: "dim" }, "–")),
          h("td", {}, sel(p.damage_type || "", [["", "–"], ["AD", "AD"], ["AP", "AP"], ["AD + AP", "AD + AP"]], (v) => edit(u, { damage_type: v }))),
          h("td", {}, sel((u.power && u.power.tier) || "", [["", "–"], ["S", "S"], ["A", "A"], ["B", "B"], ["C", "C"], ["D", "D"]], (v) => edit(u, { tier: v }))),
          h("td", { class: "num" }, u.power && u.power.per90 ? Math.round(u.power.per90) : "–"),
          h("td", {}, utilityEditor(u, edit)),
          h("td", { class: "small" }, p.edited || (u.power && u.power.edited)
            ? h("button", { class: "ghost", onclick: () => saveUnitEdit(u.api, null) }, "Reset")
            : h("span", { class: "dim", title: (p.why || []).join(", ") }, p.why && p.why.length ? `“${p.why[0]}”` : "")));
      })))));
}

// ---------------------------------------------------------------- streamers

const st = { view: null, busy: false, progress: null, twitch: null, form: loadPref("tftVodForm", { path: "", player: "", started: "", every: 6 }), add: { riot_id: "", platform: "", twitch: "" }, open: {} };

if (tauri.event) tauri.event.listen("tft-vod", (e) => {
  st.progress = e.payload;
  if (e.payload.finished) {
    if (e.payload.error) fail(e.payload.error);
    else toast(`Read ${e.payload.games} game${e.payload.games === 1 ? "" : "s"} from the video.`);
    loadStreamers();
  } else if (lines.view === "streamers") renderLines();
}).catch(() => {});

if (tauri.event) tauri.event.listen("tft-streamers-sync", (e) => {
  const p = e.payload;
  st.sync = p.finished ? null : p;
  if (p.error) st.syncErrors = { ...(st.syncErrors || {}), [p.player]: p.error };
  else if (p.player && st.syncErrors) delete st.syncErrors[p.player];
  if (p.finished) { toast(`Fetched ${p.added} new game${p.added === 1 ? "" : "s"} from tracked players.`); loadStreamers(); }
  else if (lines.view === "streamers") renderLines();
}).catch(() => {});

if (tauri.event) tauri.event.listen("tft-watch", (e) => {
  const p = e.payload;
  if (p.error) st.syncErrors = { ...(st.syncErrors || {}), [p.player || "Watching"]: p.error };
  if (p.finished) {
    st.watch = null;
    if (p.error) fail(p.error); else toast(`Read ${p.openers} opener${p.openers === 1 ? "" : "s"} from VODs.`);
    loadStreamers();
  } else { st.watch = p; if (lines.view === "streamers") renderLines(); if (p.frame === 0) loadStreamers(); }
}).catch(() => {});

async function watchVods(riotId) {
  try { await invoke("tft_streamers_watch", { riotId: riotId || null }); st.watch = { game: 0, games: 0, player: riotId || "", frame: 0, frames: 0 }; renderLines(); } catch (e) { fail(e); }
}

async function syncAll() {
  try { await invoke("tft_streamers_sync_all"); st.sync = { done: 0, total: (st.view && st.view.players.length) || 0, player: "" }; renderLines(); } catch (e) { fail(e); }
}

async function addTop() {
  try { const n = await invoke("tft_streamers_add_top"); toast(n ? `Tracking ${n} more streamer${n === 1 ? "" : "s"}. Fetching their games…` : "They're all tracked already."); await loadStreamers(); if (n) syncAll(); } catch (e) { fail(e); }
}

async function setAutosync(on) {
  try { const s = { ...state.settings, tft_streamers_autosync: on }; await invoke("save_settings", { settings: s }); state.settings = s; } catch (e) { fail(e); }
  renderLines();
}

async function loadStreamers() {
  try {
    if (!state.settings) state.settings = await invoke("get_settings");
    st.view = await invoke("tft_streamers", { patch: st.patch || null });
  } catch (e) { fail(e); }
  if (lines.view === "streamers") renderLines();
}

async function setTracked(list) {
  try { await invoke("tft_streamers_set_tracked", { tracked: list }); } catch (e) { fail(e); }
  loadStreamers();
}

async function syncPlayer(id) {
  st.busy = id; renderLines();
  try { const n = await invoke("tft_streamer_sync", { riotId: id }); toast(`${id}: ${n} new game${n === 1 ? "" : "s"}.`); } catch (e) { fail(e); }
  st.busy = false; loadStreamers();
}

async function twitchVods(id) {
  st.busy = id; renderLines();
  try { st.twitch = { player: id, vods: await invoke("tft_twitch_vods", { riotId: id }) }; } catch (e) { fail(e); }
  st.busy = false; renderLines();
}

function traitList2(traits) {
  return h("span", { class: "tft-traits" }, traits.slice(0, 4).map(([t, n]) => h("span", { class: "tft-trait" }, traitIco(t, "sm"), h("b", {}, n), traitName(t))));
}

function hms(sec) {
  const s = Math.max(0, Math.round(sec));
  return `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

function localInput(unix) {
  if (!unix) return "";
  const d = new Date(unix * 1000);
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

function streamersView() {
  const v = st.view;
  if (!v) { loadStreamers(); return h("p", { class: "dim" }, "Loading…"); }
  const tracked = v.players.map((p) => p.tracked);
  const f = st.form;
  const saveForm = () => savePref("tftVodForm", f);
  const busy = v.analyzing || (st.progress && !st.progress.finished);
  const me = state.settings && state.settings.riot_id;
  const players = [...new Set([...(me ? [me] : []), ...tracked.map((t) => t.riot_id)])];

  const syncing = v.syncing || !!st.sync;
  const auto = !state.settings || state.settings.tft_streamers_autosync !== false;
  const errs = st.syncErrors || {};
  const playersCard = h("div", { class: "card tft-sec" },
    h("h3", {}, "Tracked players", h("span", { class: "r dim" }, "their games from Riot's API (your key); every board also goes into the Explorer")),
    h("div", { class: "tft-entries-bar tft-sync-bar" },
      h("button", { class: "primary", disabled: syncing, onclick: syncAll }, syncing ? (st.sync && st.sync.total ? `Fetching ${st.sync.done}/${st.sync.total}…` : "Fetching…") : "Sync all"),
      st.watch || v.analyzing ? h("button", { onclick: () => invoke("tft_vod_stop").catch(fail) }, "Stop watching")
        : h("button", { class: "primary", disabled: syncing, title: "Read the openers of tracked streamers' recent games from their Twitch VODs", onclick: () => watchVods(null) }, "Watch VODs for openers"),
      h("button", { class: "ghost", onclick: addTop }, "Add top streamers"),
      h("label", { class: "check" }, h("input", { type: "checkbox", checked: auto, onchange: (e) => setAutosync(e.target.checked) }), "Keep collecting: new games and their openers, every 3 h while Riftclip runs"),
      h("span", { class: "dim small" }, v.synced_at ? `Last fetched ${ago(v.synced_at)}` : "Not fetched yet"),
      state.settings && !state.settings.tft_stream_tool ? h("span", { class: "warn small" }, "To watch VODs, set yt-dlp in Settings (no key needed: games and placements are read from the screen). A Riot API key adds exact placements and augments.") : null),
    st.watch ? h("div", { class: "tft-progress" }, h("div", { class: "bar", style: `width:${st.watch.games ? Math.round(((st.watch.game + (st.watch.frames ? st.watch.frame / st.watch.frames : 0)) / st.watch.games) * 100) : 3}%` }),
      h("span", { class: "dim small" }, st.watch.games ? `Game ${st.watch.game + 1} of ${st.watch.games}${st.watch.player ? ` · ${st.watch.player}` : ""} · frame ${st.watch.frame}/${st.watch.frames} · ${st.watch.openers || 0} openers so far` : "Finding games in VODs…")) : null,
    errs.Watching ? h("p", { class: "warn small" }, errs.Watching) : null,
    v.players.length ? h("table", { class: "tft-table" },
      h("thead", {}, h("tr", {}, h("th", {}, "Player"), h("th", {}, "Twitch"), h("th", {}, "Games"), h("th", {}, "Avg place"), h("th", {}, "Top 4"), h("th", {}, "Plays most"), h("th", {}, ""))),
      h("tbody", {}, v.players.map((p) => h("tr", {},
        h("td", {}, h("b", {}, p.tracked.riot_id), p.tracked.platform ? h("span", { class: "dim small" }, ` ${p.tracked.platform}`) : null,
          !p.tracked.riot_id.includes("#") && !errs[p.tracked.riot_id] ? h("div", { class: "dim small" }, "tag found on first sync") : null,
          errs[p.tracked.riot_id] ? h("div", { class: "warn small" }, errs[p.tracked.riot_id]) : null),
        h("td", { class: "dim" }, p.tracked.twitch || "–"),
        h("td", { class: "num" }, p.games),
        h("td", { class: "num" }, p.stats.overall.games ? p.stats.overall.avg_placement.toFixed(2) : "–"),
        h("td", { class: "num" }, p.stats.overall.games ? pct(p.stats.overall.top4) : "–"),
        h("td", {}, h("span", { class: "tft-held" }, p.stats.by_comp.filter(([c]) => c !== null && comp(c)).slice(0, 3).map(([c, sm]) => compChip(c, `×${sm.games}`)))),
        h("td", { class: "acts" },
          h("button", { class: "ghost", disabled: !!st.busy, onclick: () => syncPlayer(p.tracked.riot_id) }, st.busy === p.tracked.riot_id ? "…" : "Sync"),
          p.tracked.twitch ? h("button", { class: "ghost", disabled: !!st.busy || !!st.watch, title: "Read this player's openers from their VODs", onclick: () => watchVods(p.tracked.riot_id) }, "Watch") : null,
          p.tracked.twitch ? h("button", { class: "ghost", disabled: !!st.busy, onclick: () => twitchVods(p.tracked.riot_id) }, "VODs") : null,
          h("button", { class: "ghost danger", onclick: () => setTracked(tracked.filter((t) => t.riot_id !== p.tracked.riot_id)) }, "Remove")))))) : h("p", { class: "dim" }, "No players yet: add top streamers, or players by Riot ID."),
    h("div", { class: "tft-entries-bar" },
      h("input", { type: "text", placeholder: "Riot ID (Name#TAG) or just the name", value: st.add.riot_id, oninput: (e) => { st.add.riot_id = e.target.value; } }),
      h("select", { onchange: (e) => { st.add.platform = e.target.value; } }, h("option", { value: "" }, "My server"), ["NA1", "EUW1", "EUN1", "KR", "JP1", "BR1", "LA1", "LA2", "OC1", "TR1", "RU", "ME1", "PH2", "SG2", "TH2", "TW2", "VN2"].map((x) => h("option", { value: x, selected: st.add.platform === x }, x))),
      h("input", { type: "text", placeholder: "Twitch channel (optional)", value: st.add.twitch, oninput: (e) => { st.add.twitch = e.target.value; } }),
      h("button", { class: "primary", onclick: () => {
        if (!st.add.riot_id.trim()) { toast("Enter a Riot ID or a player name.", true); return; }
        const t = { riot_id: st.add.riot_id.trim(), platform: st.add.platform, twitch: st.add.twitch.trim() };
        st.add = { riot_id: "", platform: "", twitch: "" };
        setTracked([...tracked.filter((x) => x.riot_id !== t.riot_id), t]);
      } }, "Add player")));

  const twitchCard = st.twitch ? h("div", { class: "card tft-sec" },
    h("h3", {}, `${st.twitch.player} on Twitch`, h("span", { class: "r" }, h("button", { class: "ghost", onclick: () => { st.twitch = null; renderLines(); } }, "Close"))),
    h("p", { class: "dim small" }, "Twitch's API lists the VODs; it does not hand out the video. Open a VOD at a game, and to read its openers, save the video yourself and analyse the file below (Use for analysis fills in who and when it starts)."),
    st.twitch.vods.length ? st.twitch.vods.map((vod) => h("div", { class: "tft-vod" },
      h("div", { class: "meta" }, h("b", {}, vod.title || vod.id), h("span", { class: "dim small" }, `${new Date(vod.started_at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" })} · ${hms(vod.duration)} · ${vod.games.length} tracked game${vod.games.length === 1 ? "" : "s"}`)),
      h("span", { class: "tft-held" }, vod.games.map(([, at], i) => h("button", { class: "ghost", onclick: () => invoke("open_opgg", { url: `${vod.url}?t=${Math.floor(at / 3600)}h${Math.floor(at / 60) % 60}m${Math.floor(at % 60)}s` }).catch(fail) }, icon("play"), `Game ${i + 1} at ${hms(at)}`))),
      h("button", { class: "ghost", onclick: () => { f.player = st.twitch.player; f.started = localInput(vod.started_at); saveForm(); renderLines(); } }, "Use for analysis"))) : h("p", { class: "dim" }, "No past broadcasts.")) : null;

  // ---- the overview: every tracked player together (default), or one
  const ovs = v.overviews || {};
  const scope = ovs[st.scope] ? st.scope : "";
  const ov = ovs[scope] || { players: [], summary: { games: 0 }, by_comp: [], openers: [], levels: [], level_games: 0, augments: [], augments_by_slot: [[], [], []] };
  const sr = (x) => (x ? `${x[0]}-${x[1]}` : "–");
  const short = (id) => id.split("#")[0];
  const patchSel = h("select", { class: "tft-patch", onchange: (e) => { st.patch = e.target.value; loadStreamers(); } },
    h("option", { value: "", selected: !st.patch }, "All patches"),
    (v.patches || []).map((p, i) => h("option", { value: p, selected: st.patch === p }, i === 0 ? `${p} (newest)` : p)));
  const scopeBar = h("div", { class: "tft-scope-bar" }, h("div", { class: "seg tft-scope" },
    h("button", { class: scope === "" ? "active" : "", onclick: () => { st.scope = ""; renderLines(); } }, `All tracked (${tracked.length})`),
    tracked.map((t) => h("button", { class: scope === t.riot_id ? "active" : "", onclick: () => { st.scope = t.riot_id; renderLines(); } }, short(t.riot_id)))),
    h("span", { class: "dim" }, "Patch"), patchSel);
  const sm = ov.summary;
  const vodGames = (scope ? v.vods.filter((r) => r.player === scope) : v.vods).reduce((n, r) => n + r.games.length, 0);
  const stat = (label, value) => h("div", { class: "tft-stat" }, h("span", { class: "dim small" }, label), h("b", {}, value));
  const summaryCard = h("div", { class: "card tft-sec" },
    h("h3", {}, scope ? `${scope}` : "All tracked players", h("span", { class: "r dim" }, scope ? "one player" : ov.players.map(short).join(", "))),
    h("div", { class: "tft-stats" },
      stat("Games", sm.games || 0),
      stat("Avg place", sm.games ? sm.avg_placement.toFixed(2) : "–"),
      stat("Top 4", sm.games ? pct(sm.top4) : "–"),
      stat("Wins", sm.games ? sm.wins : "–"),
      stat("VOD games read", vodGames),
      stat("Openers seen", ov.openers.length)),
    ov.by_comp.filter(([c]) => c !== null && comp(c)).length ? h("div", {}, h("span", { class: "dim small" }, "Plays most "),
      h("span", { class: "tft-held" }, ov.by_comp.filter(([c]) => c !== null && comp(c)).slice(0, 8).map(([c, s2]) => compChip(c, `×${s2.games} · ${s2.avg_placement.toFixed(1)}`)))) : null);

  const levelsCard = h("div", { class: "card tft-sec" },
    h("h3", {}, "Leveling cadence", h("span", { class: "r dim" }, `round each level is reached, read from ${ov.level_games} VOD game${ov.level_games === 1 ? "" : "s"}`)),
    ov.levels.length ? h("table", { class: "tft-table" },
      h("thead", {}, h("tr", {}, h("th", {}, "Level"), h("th", {}, "Average"), h("th", {}, "In top-4 games"), h("th", {}, "In bottom-4 games"), h("th", {}, "Earliest – latest"), h("th", {}, "Games"))),
      h("tbody", {}, ov.levels.map((l) => h("tr", {},
        h("td", {}, h("b", {}, `Level ${l.level}`)),
        h("td", { class: "num" }, h("b", {}, sr(l.avg))),
        h("td", { class: "num up" }, sr(l.top4)),
        h("td", { class: "num down" }, sr(l.bottom4)),
        h("td", { class: "num dim" }, `${sr(l.earliest)} – ${sr(l.latest)}`),
        h("td", { class: "num" }, l.games))))) : h("p", { class: "dim" }, "Watch VODs to see when players level (the level above the shop is read with the stage)."));

  const slotNames = ["First (2-1)", "Second (3-2)", "Third (4-2)"];
  const augmentsCard = h("div", { class: "card tft-sec" },
    h("h3", {}, "Augments", h("span", { class: "r dim" }, "from Riot's match data, in the order they were picked")),
    ov.augments.length ? h("div", { class: "tft-aug-cols" }, ov.augments_by_slot.map((list, i) => h("div", {},
      h("div", { class: "dim small" }, slotNames[i]),
      list.map(([a, n, avgp]) => h("div", { class: "tft-aug-row" }, augIco(a, "sm"), h("span", { class: "nm" }, augName(a)), h("span", { class: "dim small" }, `×${n}`), h("span", { class: "num" }, avgp.toFixed(2))))))) : h("p", { class: "dim" }, "Sync players to see the augments they pick."),
    ov.augments.length ? h("details", {}, h("summary", { class: "dim small" }, `All ${ov.augments.length} augments`),
      h("table", { class: "tft-table" },
        h("thead", {}, h("tr", {}, h("th", {}, "Augment"), h("th", {}, "Picks"), h("th", {}, "Avg place"), h("th", {}, "Top 4"), h("th", {}, "1st / 2nd / 3rd pick"))),
        h("tbody", {}, ov.augments.map((a) => h("tr", {},
          h("td", {}, augIco(a.api, "sm"), " ", augName(a.api)),
          h("td", { class: "num" }, a.picks), h("td", { class: "num" }, a.avg_placement.toFixed(2)), h("td", { class: "num" }, pct(a.top4)),
          h("td", { class: "num dim" }, a.by_slot.join(" / "))))))) : null);

  const tr = v.trends;
  const delta = (r) => r.share - r.share_before;
  const trendList = (rows, label, render) => {
    const up = rows.filter((r) => delta(r) > 0.001).slice(0, 5);
    const down = rows.filter((r) => delta(r) < -0.001).slice(-5).reverse();
    const row = (r) => h("div", { class: "tft-trend" }, render(r),
      h("span", { class: "num " + (delta(r) > 0 ? "up" : "down") }, `${delta(r) > 0 ? "+" : ""}${(delta(r) * 100).toFixed(0)}%`),
      h("span", { class: "dim small num" }, r.avg !== null && r.avg !== undefined ? r.avg.toFixed(1) : "–", r.avg_before !== null && r.avg_before !== undefined ? ` (was ${r.avg_before.toFixed(1)})` : ""));
    return h("div", {}, h("div", { class: "dim small" }, label),
      up.length ? up.map(row) : h("div", { class: "dim small" }, "Nothing rising."),
      down.length ? [h("div", { class: "dim small tft-trend-sep" }, "Falling"), ...down.map(row)] : null);
  };
  const trendsCard = tr && !scope ? h("div", { class: "card tft-sec" },
    h("h3", {}, `What changed: ${tr.now} against ${tr.before}`, h("span", { class: "r dim" }, `${tr.games} games against ${tr.games_before} · share of games, then average placement`)),
    h("div", { class: "tft-aug-cols" },
      trendList(tr.comps.filter((r) => comp(Number(r.key))), "Comps rising", (r) => compChip(Number(r.key))),
      trendList(tr.openers, "Openers rising", (r) => h("b", { class: "nm" }, r.key)),
      trendList(tr.augments, "Augments rising", (r) => h("span", { class: "nm" }, augIco(r.key, "sm"), " ", augName(r.key))))) : null;

  const sortBy = st.openerSort || "strong";
  // Strongest: average placement, pulled toward 4.5 when there are few games.
  // Pulled toward 4.5 by six games' worth, so one lucky game can't top it.
  // Games without a placement still count: pros chose the opener, so it sits at
  // neutral until placements say more.
  const score = (o) => o.avg_placement === null || o.avg_placement === undefined ? 4.5 : (o.avg_placement * o.games + 4.5 * 6) / (o.games + 6);
  const openers = [...ov.openers].sort(sortBy === "strong" ? (a, b) => score(a) - score(b) : (a, b) => b.games - a.games);
  const openersCard = h("div", { class: "card tft-sec" },
    h("h3", {}, "Openers and what they became", h("span", { class: "r dim" }, `${vodGames} games read`)),
    h("div", { class: "seg small-seg" }, [["strong", "Strongest"], ["played", "Most played"]].map(([k, l]) => h("button", { class: sortBy === k ? "active" : "", onclick: () => { st.openerSort = k; renderLines(); } }, l))),
    openers.length ? h("table", { class: "tft-table" },
      h("thead", {}, h("tr", {}, h("th", {}, "Opener (stage 2)"), h("th", {}, "Games"), scope ? null : h("th", {}, "Players"), h("th", {}, "Avg place"), h("th", {}, "Played into"))),
      h("tbody", {}, openers.map((o) => h("tr", {},
        h("td", {}, h("b", {}, o.opener), streakMix(o.streaks), o.units && o.units.length ? h("div", { class: "tft-units-row" }, o.units.map((u) => unitIco(u, "sm"))) : null, h("div", {}, traitList2(o.traits))),
        h("td", { class: "num" }, o.games),
        scope ? null : h("td", { class: "dim small" }, o.players.map(short).join(", ") || "–"),
        h("td", { class: "num" }, o.avg_placement !== null && o.avg_placement !== undefined ? o.avg_placement.toFixed(2) : "–"),
        h("td", {}, h("span", { class: "tft-held" }, o.into.map(([c, n, avgp]) => c !== null && comp(c) ? compChip(c, `×${n}${avgp ? ` · ${avgp.toFixed(1)}` : ""}`) : h("span", { class: "tft-chip static dim" }, `other ×${n}`)))))))) : h("p", { class: "dim" }, "Press Watch VODs for openers (or read a video below) to see openers here."));

  const analyzeCard = h("div", { class: "card tft-sec" },
    h("h3", {}, "Read a video", h("span", { class: "r dim" }, "a VOD you saved, or one of your recordings")),
    h("p", { class: "dim small" }, "Riftclip samples the video every few seconds and reads the stage and the trait panel (Windows' text recognition), splits it into games and works out each opener and what it became. If the game fills the picture the default layout fits; otherwise adjust it in Settings > Teamfight Tactics."),
    v.recordings.length ? h("div", { class: "tft-entries-bar" }, h("span", { class: "dim" }, "My recordings"),
      h("select", { onchange: (e) => { const r = v.recordings.find((x) => String(x.match_id) === e.target.value); if (r) { f.path = r.path; f.player = me || ""; f.started = localInput(r.started_at); saveForm(); renderLines(); } } },
        h("option", { value: "" }, "Choose…"), v.recordings.slice(0, 40).map((r) => h("option", { value: r.match_id }, new Date(r.started_at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }))))) : null,
    h("div", { class: "tft-vodform" },
      h("label", {}, "Video file", h("input", { type: "text", placeholder: "C:\\Videos\\vod.mp4", value: f.path, oninput: (e) => { f.path = e.target.value; saveForm(); } })),
      h("label", {}, "Whose games", h("select", { onchange: (e) => { f.player = e.target.value; saveForm(); } }, h("option", { value: "" }, "Unknown"), players.map((p) => h("option", { value: p, selected: f.player === p }, p === me ? `${p} (me)` : p)))),
      h("label", {}, "Video starts at", h("input", { type: "datetime-local", value: f.started, oninput: (e) => { f.started = e.target.value; saveForm(); } })),
      h("label", {}, "Every (s)", h("input", { type: "number", min: 2, max: 60, value: f.every, oninput: (e) => { f.every = Number(e.target.value) || 6; saveForm(); } })),
      busy ? h("button", { onclick: () => invoke("tft_vod_stop").catch(fail) }, "Stop")
        : h("button", { class: "primary", disabled: !f.path, onclick: () => {
          st.progress = { done: 0, total: 0, finished: false }; renderLines();
          const started = f.started ? Math.floor(new Date(f.started).getTime() / 1000) : null;
          invoke("tft_vod_analyze", { path: f.path, player: f.player, startedAt: started, every: f.every }).catch((e) => { st.progress = null; fail(e); renderLines(); });
        } }, "Read video")),
    busy && st.progress ? h("div", { class: "tft-progress" }, h("div", { class: "bar", style: `width:${st.progress.total ? Math.round((st.progress.done / st.progress.total) * 100) : 3}%` }),
      h("span", { class: "dim small" }, st.progress.total ? `${hms(st.progress.done)} of ${hms(st.progress.total)}` : "Starting…")) : null);

  const vodsCard = v.vods.length ? h("div", { class: "card tft-sec" }, h("h3", {}, "Videos read"),
    v.vods.map((r) => {
      const open = st.open[r.source];
      return h("div", { class: "tft-vodrec" },
        h("div", { class: "hd", onclick: () => { st.open[r.source] = !open; renderLines(); } },
          h("b", {}, r.source.split(/[\\/]/).pop()), h("span", { class: "dim small" }, `${r.player || "unknown player"} · ${r.games.length} game${r.games.length === 1 ? "" : "s"}`),
          h("span", { class: "r" }, h("button", { class: "ghost danger", onclick: (e) => { e.stopPropagation(); invoke("tft_vod_delete", { source: r.source }).then(loadStreamers).catch(fail); } }, "Delete"), icon(open ? "chevl" : "chevr"))),
        open ? r.games.map((g, i) => h("div", { class: "tft-vodgame" },
          g.placement ? placeBadge(g.placement) : h("span", { class: "tft-place" }, "?"),
          h("div", { class: "meta" }, h("b", {}, `Game ${i + 1} · ${hms(g.start)}`), h("span", { class: "dim small" }, g.opener ? `Opener: ${g.opener}` : "Opener: not one of tftflow's"), streakTag(g)),
          h("div", { class: "path" },
            h("span", { class: "step" }, h("span", { class: "dim small" }, "Stage 2"), g.opener_units && g.opener_units.length ? h("span", { class: "tft-units-row", title: g.opener_units_exact ? "fits every trait count" : "closest fit to the trait counts" }, g.opener_units.map((u) => unitIco(u, "sm"))) : null, traitList2(g.opener_traits)),
            (() => { const s3 = g.stages.filter(([s]) => s[0] === 3).pop(); return s3 ? [h("span", { class: "arrow" }, "→"), h("span", { class: "step" }, h("span", { class: "dim small" }, `Stage ${s3[0][0]}-${s3[0][1]}`), traitList2(s3[1]))] : null; })(),
            h("span", { class: "arrow" }, "→"),
            h("span", { class: "step" }, h("span", { class: "dim small" }, "Final"), g.final_comp !== null && comp(g.final_comp) ? compChip(g.final_comp) : traitList2(g.final_traits))),
          g.levels && g.levels.length ? h("div", { class: "dim small tft-levels" }, "Levels: ", g.levels.filter(([l]) => l >= 4).map(([l, s3]) => `${l} at ${s3[0]}-${s3[1]}`).join(" · "), g.from_level ? " (some stages from the level)" : "") : null)) : null);
    })) : null;

  return h("div", { class: "tft-entries" },
    h("p", { class: "dim" }, "Collect what top players do: their games from Riot's API, and from their stream VODs (or your own recordings), the openers they play and what they turn them into."),
    scopeBar, summaryCard, trendsCard, openersCard, levelsCard, augmentsCard, playersCard, twitchCard, analyzeCard, vodsCard);
}

// ---------------------------------------------------------------- review

const rv = { view: null, patch: loadPref("tftReviewPatch", ""), open: {}, reading: false };

if (tauri.event) {
  tauri.event.listen("tft-tilt", (e) => { rv.tilt = e.payload; toast(e.payload, true); }).catch(() => {});
  tauri.event.listen("tft-review", () => { rv.reading = false; if (lines.view === "review") loadReview(); }).catch(() => {});
  tauri.event.listen("tft-history", () => { if (lines.view === "review") loadReview(); }).catch(() => {});
}

async function loadReview() {
  try { rv.view = await invoke("tft_review", { patch: rv.patch || null }); } catch (e) { fail(e); }
  if (lines.view === "review") renderLines();
}

function lateText(late) {
  if (Math.abs(late) < 0.5) return h("span", { class: "dim" }, "on time");
  return h("span", { class: late > 0 ? "down" : "up" }, `${Math.abs(late).toFixed(0)} round${Math.abs(late) >= 1.5 ? "s" : ""} ${late > 0 ? "late" : "early"}`);
}

function lpText(s) {
  return s ? `${s.tier.charAt(0)}${s.tier.slice(1).toLowerCase()} ${s.division} ${s.lp} LP` : "–";
}

function reviewView() {
  const v = rv.view;
  if (!v) { loadReview(); return h("p", { class: "dim" }, "Loading…"); }
  const r = v.review;
  const patchBar = h("div", { class: "tft-entries-bar" },
    h("span", { class: "dim" }, "Patch"),
    h("select", { onchange: (e) => { rv.patch = e.target.value; savePref("tftReviewPatch", rv.patch); loadReview(); } },
      h("option", { value: "", selected: !rv.patch }, `Newest${v.patches[0] ? ` (${v.patches[0]})` : ""}`),
      v.patches.map((p) => h("option", { value: p, selected: rv.patch === p }, p)),
      h("option", { value: "all", selected: rv.patch === "all" }, "All patches")),
    v.unread ? h("button", { class: "ghost", disabled: rv.reading, onclick: () => { rv.reading = true; invoke("tft_review_read").catch(fail); renderLines(); } }, rv.reading ? "Reading recordings…" : `Read ${v.unread} unread recording${v.unread === 1 ? "" : "s"}`) : h("span", { class: "dim small" }, "Your recordings are read automatically after each game."));

  const tilt = v.tilt ? h("div", { class: "card tft-tilt" }, icon("pause"), h("b", {}, v.tilt)) : null;

  const insights = h("div", { class: "card tft-sec" },
    h("h3", {}, "Where you lose placements", h("span", { class: "r dim" }, "your games against tracked players' on the same patch")),
    r.insights.length ? h("ul", { class: "tft-insights" }, r.insights.map((i) => h("li", { class: i.kind }, h("span", { class: "kind" }, i.kind), i.text)))
      : h("p", { class: "dim" }, "Not enough games yet: play a few with recordings on, and track some streamers."));

  // Leveling: mine against tracked players'.
  const lv = [...new Set([...r.my_levels.map((l) => l.level), ...r.pro_levels.map((l) => l.level)])].sort((a, b) => a - b);
  const levels = h("div", { class: "card tft-sec" },
    h("h3", {}, "Leveling: you against top players"),
    lv.length ? h("table", { class: "tft-table" },
      h("thead", {}, h("tr", {}, h("th", {}, "Level"), h("th", {}, "You"), h("th", {}, "Top players (top-4 games)"), h("th", {}, "Top players (all)"), h("th", {}, ""))),
      h("tbody", {}, lv.map((n) => {
        const m = r.my_levels.find((l) => l.level === n), p = r.pro_levels.find((l) => l.level === n);
        const late = m && p ? m.avg_index - p.avg_index : null;
        return h("tr", {}, h("td", {}, h("b", {}, `Level ${n}`)), h("td", { class: "num" }, m ? sr(m.avg) : "–"), h("td", { class: "num up" }, p ? sr(p.top4 || p.avg) : "–"), h("td", { class: "num dim" }, p ? sr(p.avg) : "–"), h("td", {}, late === null ? null : lateText(late)));
      }))) : h("p", { class: "dim" }, "Leveling comes from your recordings and tracked players' VODs."));

  // Sessions and LP.
  const sessions = h("div", { class: "card tft-sec" },
    h("h3", {}, "Sessions", h("span", { class: "r dim" }, v.lp.length ? `now ${lpText(v.lp[v.lp.length - 1])}` : "LP is read from Riot's API after each game")),
    v.lp.length >= 2 ? lpChart(v.lp) : null,
    v.sessions.length ? h("table", { class: "tft-table" },
      h("thead", {}, h("tr", {}, h("th", {}, "When"), h("th", {}, "Games"), h("th", {}, "Placements"), h("th", {}, "Avg"), h("th", {}, "Top 4"), h("th", {}, "LP"))),
      h("tbody", {}, v.sessions.slice(0, 12).map((s) => h("tr", {},
        h("td", {}, new Date(s.start * 1000).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" })),
        h("td", { class: "num" }, s.games.length),
        h("td", {}, h("span", { class: "tft-places" }, s.games.map(([, p]) => placeBadge(p)))),
        h("td", { class: "num" }, s.avg_placement.toFixed(2)),
        h("td", { class: "num" }, `${s.top4}/${s.games.length}`),
        h("td", { class: "num " + (s.lp_change > 0 ? "up" : s.lp_change < 0 ? "down" : "") }, s.lp_change === null || s.lp_change === undefined ? "–" : `${s.lp_change > 0 ? "+" : ""}${s.lp_change}`))))) : h("p", { class: "dim" }, "No games yet."));

  // Each game.
  const games = h("div", { class: "card tft-sec" },
    h("h3", {}, "Games", h("span", { class: "r dim" }, `${r.games.length} on ${v.patch || "all patches"}`)),
    r.games.length ? r.games.slice(0, 30).map((gr) => {
      const g = gr.game;
      const open = rv.open[g.id];
      const late = gr.levels.filter((l) => l.late >= 1).length;
      return h("div", { class: "tft-review-game" },
        h("div", { class: "hd", onclick: () => { rv.open[g.id] = !open; renderLines(); } },
          placeBadge(g.placement),
          h("div", { class: "meta" }, h("b", {}, gr.comp !== null && gr.comp !== undefined && comp(gr.comp) ? comp(gr.comp).name : "Other board"), h("span", { class: "dim small" }, `${new Date(g.started_at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" })} · level ${g.level}`)),
          h("span", { class: "tft-held" }, g.augments.map((a) => augIco(a, "sm"))),
          gr.vod ? (late ? h("span", { class: "down small" }, `${late} level${late === 1 ? "" : "s"} late`) : h("span", { class: "dim small" }, "levels on time")) : h("span", { class: "dim small" }, "not read"),
          v.recordings[g.id] ? h("button", { class: "ghost", title: "Open the recording", onclick: (e) => { e.stopPropagation(); showTab("matches"); selectMatch(v.recordings[g.id]).catch(fail); } }, icon("play")) : null,
          icon(open ? "chevl" : "chevr")),
        open ? h("div", { class: "body" },
          gr.vod ? h("div", { class: "row" }, h("span", { class: "lbl dim small" }, "Opener"),
            h("span", { class: "tft-units-row" }, gr.vod.opener_units.map((u) => unitIco(u, "sm"))), traitList2(gr.vod.opener_traits),
            gr.opener_pros && gr.opener_pros[0] ? h("span", { class: "dim small" }, ` · top players from it: ${gr.opener_pros[0]} games, avg ${gr.opener_pros[1] ? gr.opener_pros[1].toFixed(1) : "–"}`, gr.opener_pros[2] && comp(gr.opener_pros[2]) ? `, mostly into ${comp(gr.opener_pros[2]).name}` : "") : null) : null,
          gr.levels.length ? h("div", { class: "row" }, h("span", { class: "lbl dim small" }, "Levels"),
            gr.levels.map((l) => h("span", { class: "lv" }, h("b", {}, l.level), ` ${sr(l.mine)} `, h("span", { class: "dim small" }, `(top ${sr(l.pros)})`), " ", lateText(l.late)))) : null,
          h("div", { class: "row" }, h("span", { class: "lbl dim small" }, "Augments"),
            gr.augments.map(([a, picks, avgp]) => h("span", { class: "tft-chip static" }, augIco(a, "sm"), augName(a), h("span", { class: "dim small" }, picks ? ` top players ×${picks} · ${avgp.toFixed(1)}` : " not taken by top players")))),
          gr.comp_pros ? h("div", { class: "row" }, h("span", { class: "lbl dim small" }, "Comp"), h("span", { class: "dim small" }, `top players: ${gr.comp_pros[0]} games, average ${gr.comp_pros[1].toFixed(2)}`)) : null) : null);
    }) : h("p", { class: "dim" }, "Set your Riot API key and Riot ID in Settings; games come from Riot's API after each one."));

  return h("div", { class: "tft-entries" }, patchBar, tilt, insights, sessions, levels, games);
}

/** LP over time as a small line (snapshots after each game). */
function lpChart(snaps) {
  const W = 900, H = 120, P = 8;
  const vals = snaps.map((s) => lpValue(s));
  const min = Math.min(...vals), max = Math.max(...vals);
  const span = Math.max(50, max - min);
  const t0 = snaps[0].at, t1 = snaps[snaps.length - 1].at || t0 + 1;
  const pts = snaps.map((s, i) => [P + ((s.at - t0) / Math.max(1, t1 - t0)) * (W - 2 * P), H - P - ((vals[i] - min) / span) * (H - 2 * P)]);
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
  svg.setAttribute("class", "tft-lpchart");
  const path = document.createElementNS(ns, "polyline");
  path.setAttribute("points", pts.map((p) => p.join(",")).join(" "));
  svg.appendChild(path);
  for (const [x, y] of pts) { const c = document.createElementNS(ns, "circle"); c.setAttribute("cx", x); c.setAttribute("cy", y); c.setAttribute("r", 3); svg.appendChild(c); }
  return h("div", { class: "tft-lpwrap" }, svg, h("div", { class: "dim small" }, `${lpText(snaps[0])} → ${lpText(snaps[snaps.length - 1])}`));
}

function lpValue(s) {
  const tiers = ["IRON", "BRONZE", "SILVER", "GOLD", "PLATINUM", "EMERALD", "DIAMOND"];
  const i = tiers.indexOf(s.tier);
  if (i < 0) return 2800 + s.lp;
  return i * 400 + ({ IV: 0, III: 1, II: 2, I: 3 }[s.division] || 0) * 100 + s.lp;
}

// ---------------------------------------------------------------- the ladder

const mt = { view: null, patch: "", compData: {}, loading: false, augQuery: "", augSort: "best" };

async function loadMeta() {
  mt.loading = true;
  try { mt.view = await invoke("tft_meta", { patch: mt.patch || null }); } catch (e) { /* no pool yet */ }
  mt.loading = false;
  if (lines.view === "ladder" || lines.view === "augments") renderLines();
}

const metaOf = (id) => mt.view && mt.view.report.comps.find((c) => c.comp === id);
const fmtDelta = (d) => `${d > 0 ? "+" : d < 0 ? "−" : ""}${Math.abs(d).toFixed(2)}`;

/** A shrunk average with its ~90% interval on a 1-8 scale. */
function estBar(e, base) {
  const x = (v) => `${((v - 1) / 7) * 100}%`;
  return h("span", { class: "tft-est", title: `${e.avg.toFixed(2)} over ${e.n} boards; adjusted for sample size ${e.shrunk.toFixed(2)} (90%: ${e.lo.toFixed(2)}–${e.hi.toFixed(2)})` },
    h("b", { class: "num" }, e.shrunk.toFixed(2)),
    h("span", { class: "bar" },
      base ? h("span", { class: "base", style: `left:${x(base)}` }) : null,
      h("span", { class: "ci", style: `left:${x(e.lo)};width:calc(${x(e.hi)} - ${x(e.lo)})` }),
      h("span", { class: "pt", style: `left:${x(e.shrunk)}` })));
}

/** A change in average placement, faded when it could be luck. */
function deltaTag(r) {
  const sure = Math.abs(r.z) >= 1.6 ? "sure" : Math.abs(r.z) >= 1 ? "likely" : "luck";
  return h("span", { class: `tft-delta ${r.delta < 0 ? "up" : "down"} ${sure}`, title: { sure: "Unlikely to be luck", likely: "Probably real", luck: "Could be luck" }[sure] + ` (${r.est.n} boards)` }, fmtDelta(r.delta));
}

function confDot(conf) {
  return h("span", { class: "tft-conf " + conf, title: { low: "Few boards: leaning on tftflow", ok: "Enough boards to trust roughly", high: "Many boards" }[conf] });
}

/** Before a game (nothing entered): this patch on the ladder at a glance. */
function metaPulse() {
  const r = mt.view && mt.view.report;
  if (!r || r.boards < 200) return null;
  const sure = r.comps.filter((m) => comp(m.comp) && m.confidence !== "low");
  const top = sure.slice(0, 5);
  const rates = sure.map((m) => m.play_rate).sort((a, b) => a - b);
  const median = rates.length ? rates[Math.floor(rates.length / 2)] : 0;
  const gems = sure.filter((m) => m.est.hi < r.baseline && m.play_rate <= median).slice(0, 3);
  const augs = r.augments.filter((x) => (x.adj ?? x.delta) < 0 && Math.abs(x.adj_z ?? x.z) >= 1.6).slice(0, 5);
  return h("div", { class: "card tft-pulse" },
    h("h3", {}, `This patch on the ladder`, h("span", { class: "r dim" }, `${r.patch || "all patches"} · ${r.boards.toLocaleString()} boards`, h("button", { class: "ghost", onclick: () => setLinesView("ladder") }, "All comps"))),
    h("div", { class: "cols" },
      h("div", {}, h("div", { class: "dim small" }, "Best comps"), h("div", { class: "tft-held" }, top.map((m) => compChip(m.comp, m.est.shrunk.toFixed(2))))),
      gems.length ? h("div", {}, h("div", { class: "dim small" }, "Strong and uncontested"), h("div", { class: "tft-held" }, gems.map((m) => compChip(m.comp, `${(m.play_rate * 100).toFixed(1)}%`)))) : null,
      augs.length ? h("div", {}, h("div", { class: "dim small" }, "Augments that help most"), h("div", { class: "tft-held" }, augs.map((x) => h("span", { class: "tft-chip static" }, augIco(x.key, "sm"), augName(x.key), " ", deltaTag({ ...x, delta: x.adj ?? x.delta, z: x.adj_z ?? x.z }))))) : null));
}

/** How a comp does when another player in the lobby plays it too. */
function contestTag(m) {
  if (!m.alone || !m.contested) return h("span", { class: "dim small" }, m.contest_rate ? `${Math.round(m.contest_rate * 100)}% shared` : "–");
  const d = m.contested.shrunk - m.alone.shrunk;
  const se = 2.291 * Math.sqrt(1 / (m.alone.n + 20) + 1 / (m.contested.n + 20));
  return h("span", { class: "tft-contest", title: `Alone ${m.alone.shrunk.toFixed(2)} (${m.alone.n} boards); with another player on it ${m.contested.shrunk.toFixed(2)} (${m.contested.n}). Shared in ${Math.round(m.contest_rate * 100)}% of its games.` },
    deltaTag({ delta: d, z: d / se, est: { n: m.contested.n } }), h("span", { class: "dim small" }, ` ${Math.round(m.contest_rate * 100)}%`));
}

/** How often an opener was played on a win streak, a loss streak or mixed
 * (stage 2 to 3-2, read from the streak badge). */
function streakMix(st) {
  if (!st || !(st[0] + st[1] + st[2])) return null;
  const n = st[0] + st[1] + st[2];
  return h("span", { class: "tft-streaks", title: `Early game in ${n} game${n === 1 ? "" : "s"} with the streak read: win streak (5+) ${st[0]}, loss streak (5+) ${st[1]}, mixed ${st[2]}` },
    st[0] ? h("span", { class: "w" }, `🔥${st[0]}`) : null, st[1] ? h("span", { class: "l" }, `❄${st[1]}`) : null, st[2] ? h("span", { class: "m" }, `±${st[2]}`) : null);
}

function streakTag(g) {
  if (!g.streak) return null;
  const t = { win: `🔥 win streak ${g.max_win}`, loss: `❄ loss streak ${g.max_loss}`, mixed: "± mixed" }[g.streak];
  return h("span", { class: "tft-streaktag " + g.streak, title: `Longest win streak ${g.max_win}, loss streak ${g.max_loss} (stage 2 to 3-2)` }, t);
}

/** On a line card: how the comp does on the ladder. */
function ladderChip(id) {
  const m = metaOf(id);
  if (!m || m.est.n < 8) return null;
  const arrow = m.gap > 0 ? "↑" : m.gap < 0 ? "↓" : "";
  return h("span", { class: "tft-ladderchip" + (m.gap > 0 ? " up" : m.gap < 0 ? " down" : ""),
    title: `On the ladder: ${m.est.shrunk.toFixed(2)} average over ${m.est.n} boards (${(m.play_rate * 100).toFixed(1)}% of boards). Ladder tier ${m.data_tier}, tftflow ${m.flow_tier}${m.blended !== m.flow_tier && mt.view.rank_by_ladder ? `; ranked as ${m.blended}` : ""}.${m.alone && m.contested ? ` Alone ${m.alone.shrunk.toFixed(2)}, with another player on it ${m.contested.shrunk.toFixed(2)}.` : ""}` },
    confDot(m.confidence), `${m.est.shrunk.toFixed(2)} · ${(m.play_rate * 100).toFixed(1)}%`, arrow ? h("b", {}, ` ${arrow}${m.data_tier}`) : null);
}

async function setRankByLadder(on) {
  try {
    const s = await invoke("get_settings");
    s.tft_rank_by_ladder = on;
    await invoke("save_settings", { settings: s });
    state.settings = s;
    if (mt.view) mt.view.rank_by_ladder = on;
    await rerank();
  } catch (e) { fail(e); }
  renderLines();
}

function ladderBar() {
  const v = mt.view;
  const r = v.report;
  const p = lines.exProgress;
  const collecting = v.collecting || (p && !p.finished);
  return h("div", { class: "tft-entries-bar tft-ladderbar" },
    h("span", { class: "dim" }, "Patch"),
    h("select", { onchange: (e) => { mt.patch = e.target.value; mt.compData = {}; loadMeta(); } },
      h("option", { value: "", selected: !mt.patch }, `Newest${v.patches[0] ? ` (${v.patches[0]})` : ""}`),
      v.patches.map((x) => h("option", { value: x, selected: mt.patch === x }, x)),
      h("option", { value: "all", selected: mt.patch === "all" }, "All patches")),
    r.source === "tactics.tools"
      ? h("span", { class: "dim small", title: "Read from tactics.tools' public stat pages (no Riot key needed). Units, items, 3-stars and traits cover every board; comps only the most played groups, so comp tiers lean on tftflow's. Collect your own boards with a Riot key for full comp and augment data." },
        "from ", h("b", {}, "tactics.tools"), ` · ${r.boards.toLocaleString()} boards · comps: most played only (${Math.round(r.matched * 100)}% of boards)`)
      : h("span", { class: "dim small" }, `${r.boards.toLocaleString()} boards · ${Math.round(r.matched * 100)}% matched to a comp · baseline ${r.baseline.toFixed(2)}`),
    h("label", { class: "check", title: "Rank lines (and stage 1 holds) by tftflow's tiers moved toward these results, where there are enough boards" },
      h("input", { type: "checkbox", checked: v.rank_by_ladder, onchange: (e) => setRankByLadder(e.target.checked) }), "Rank lines with ladder results"),
    h("span", { class: "r" },
      v.updated ? h("span", { class: "small " + (Date.now() / 1000 - v.updated > 86400 ? "warn" : "dim"), title: Date.now() / 1000 - v.updated > 86400 ? "Over a day old: the meta may have moved. Collect now, or keep Riftclip running to collect every few hours." : "" }, `updated ${ago(v.updated)} · `) : null,
      h("button", { class: "ghost", disabled: mt.tacticsBusy, title: "Read tactics.tools' public stat pages again (no key needed)", onclick: async () => {
        mt.tacticsBusy = true; renderLines();
        try { const n = await invoke("tft_tactics_refresh"); toast(`Read ${n.toLocaleString()} boards of stats from tactics.tools.`); mt.compData = {}; await loadMeta(); await rerank(); } catch (e) { fail(e); }
        mt.tacticsBusy = false; renderLines();
      } }, mt.tacticsBusy ? "Reading…" : "tactics.tools"),
      collecting ? h("span", { class: "dim small" }, p && p.total ? `${p.stage} ${p.done}/${p.total}…` : "Collecting…")
        : h("button", { class: "ghost", title: "Download the newest matches of the top 50 Challenger players (needs your Riot API key)", onclick: () => invoke("tft_collect", { source: "challenger", players: 50, games: 10 }).then(() => { lines.exProgress = { stage: "Starting", done: 0, total: 0, finished: false }; renderLines(); }).catch(fail) }, icon("refresh"), "Collect now")));
}

/** Meta › Comps: every comp's ladder results against tftflow's tier. */
function ladderView() {
  const v = mt.view;
  if (!v) { if (!mt.loading) loadMeta(); return h("p", { class: "dim" }, "Loading…"); }
  const r = v.report;
  if (!r.boards) return h("div", { class: "tft-entries" }, ladderBar(), h("div", { class: "card" }, h("p", {}, "No ladder boards yet."), h("p", { class: "dim" }, "Press Collect now (with your Riot API key set) to download top players' recent matches. Riftclip keeps collecting every few hours while it runs.")));
  const sure = (m) => m.confidence !== "low";
  const over = r.comps.filter((m) => sure(m) && m.gap <= -2).sort((a, b) => a.gap - b.gap);
  const under = r.comps.filter((m) => sure(m) && m.gap >= 2).sort((a, b) => b.gap - a.gap);
  const callout = (title, list, cls, note) => h("div", { class: "card tft-callout " + cls },
    h("h3", {}, title), h("p", { class: "dim small" }, note),
    list.length ? list.slice(0, 5).map((m) => h("div", { class: "row" }, compChip(m.comp), h("span", { class: "dim small" }, `tftflow ${m.flow_tier} → ladder ${m.data_tier}`), h("span", { class: "num" }, m.est.shrunk.toFixed(2)), h("span", { class: "dim small" }, `${m.est.n} boards`))) : h("p", { class: "dim small" }, "None with enough boards."));
  const rows = r.comps.filter((m) => comp(m.comp));
  // Play rates: what counts as little or much played this patch.
  const rates = rows.map((m) => m.play_rate).sort((a, b) => a - b);
  const median = rates.length ? rates[Math.floor(rates.length / 2)] : 0;
  const gems = rows.filter((m) => sure(m) && m.est.hi < r.baseline && m.play_rate <= median).sort((a, b) => a.est.shrunk - b.est.shrunk);
  const traps = rows.filter((m) => sure(m) && m.est.lo > r.baseline && m.play_rate > median).sort((a, b) => b.play_rate - a.play_rate);
  const table = h("div", { class: "card tft-sec" },
    h("h3", {}, "Comps on the ladder", h("span", { class: "r dim" }, "sorted by average placement, adjusted for sample size; bars show the 90% range")),
    h("table", { class: "tft-table tft-ladder" },
      h("thead", {}, h("tr", {}, h("th", {}, "Ladder"), h("th", {}, "tftflow"), h("th", {}, "Comp"), h("th", {}, "Avg place"), h("th", {}, "Top 4"), h("th", {}, "Win"), h("th", {}, "Played"), h("th", { title: "How much worse it does when another player in the lobby plays it too, and how often that happens" }, "Contested"), h("th", {}, `Since ${r.previous || "last patch"}`), h("th", {}, "Plan as"))),
      h("tbody", {}, rows.map((m) => h("tr", { class: m.est.n < 8 ? "thin" : "", onclick: () => { lines.view = "lines"; openComp(m.comp); } },
        h("td", {}, m.est.n >= 8 ? tierBadgeText(m.data_tier) : h("span", { class: "dim small" }, "–")),
        h("td", {}, tierBadgeText(m.flow_tier)),
        h("td", {}, compChip(m.comp), confDot(m.confidence)),
        h("td", {}, m.est.n ? estBar(m.est, r.baseline) : h("span", { class: "dim small" }, "no boards")),
        h("td", { class: "num" }, m.est.n ? pct(m.est.top4) : "–"),
        h("td", { class: "num" }, m.est.n ? pct(m.est.win) : "–"),
        h("td", { class: "num" }, `${(m.play_rate * 100).toFixed(1)}%`),
        h("td", {}, contestTag(m)),
        h("td", { class: "num" }, m.trend ? h("span", { class: m.trend[0] < 0 ? "up" : "down" }, `${fmtDelta(m.trend[0])} · ${m.trend[1] >= 0 ? "+" : "−"}${Math.abs(m.trend[1] * 100).toFixed(1)}%`) : h("span", { class: "dim" }, "–")),
        h("td", {}, m.blended !== m.flow_tier ? tierBadgeText(m.blended) : h("span", { class: "dim small" }, "same")))))));
  return h("div", { class: "tft-entries" }, ladderBar(),
    h("div", { class: "tft-callouts" },
      callout("Better than tftflow says", under, "up", "Ladder results two or more tiers above tftflow's."),
      callout("Worse than tftflow says", over, "down", "Ladder results two or more tiers below tftflow's."),
      callout("Strong and uncontested", gems, "up", "Surely above average, and played less than most comps: easier to hit in a lobby."),
      callout("Popular but losing", traps, "down", "Played more than most, and surely below average: often contested and over-forced.")),
    table);
}

/** Meta › Augments & units. */
function ladderExtrasView() {
  const v = mt.view;
  if (!v) { if (!mt.loading) loadMeta(); return h("p", { class: "dim" }, "Loading…"); }
  const r = v.report;
  const q = mt.augQuery.trim().toLowerCase();
  const sortRows = (list) => {
    const l = list.filter((x) => !q || augName(x.key).toLowerCase().includes(q) || unitName(x.key).toLowerCase().includes(q));
    return mt.augSort === "best" ? l : mt.augSort === "worst" ? [...l].reverse() : [...l].sort((a, b) => b.freq - a.freq);
  };
  // Augments: the effect inside the comps they were played in, when known.
  const eff = (x) => (x.adj !== null && x.adj !== undefined ? { ...x, delta: x.adj, z: x.adj_z } : x);
  const table = (title, list, ico, name, note) => h("div", { class: "card tft-sec" },
    h("h3", {}, title, h("span", { class: "r dim" }, note)),
    list.length ? h("table", { class: "tft-table" },
      h("thead", {}, h("tr", {}, h("th", {}, ""), h("th", {}, "Effect"), list.some((x) => x.adj !== null && x.adj !== undefined) ? h("th", { title: "Against all boards, not adjusted for the comps it goes with" }, "Raw") : null, h("th", {}, "Avg place"), h("th", {}, "Top 4"), h("th", {}, "Picked"))),
      h("tbody", {}, sortRows(list).slice(0, 40).map((x) => h("tr", {},
        h("td", {}, h("span", { class: "tft-nm" }, ico(x.key), name(x.key))),
        h("td", {}, deltaTag(eff(x))),
        x.adj !== null && x.adj !== undefined ? h("td", { class: "dim small num" }, fmtDelta(x.delta)) : null,
        h("td", {}, estBar(x.est, r.baseline)),
        h("td", { class: "num" }, pct(x.est.top4)),
        h("td", { class: "num" }, `${(x.freq * 100).toFixed(1)}%`)))) ) : h("p", { class: "dim" }, "Not enough boards yet."));
  return h("div", { class: "tft-entries" }, ladderBar(),
    h("div", { class: "tft-entries-bar" },
      h("div", { class: "seg small-seg" }, [["best", "Best"], ["worst", "Worst"], ["common", "Most picked"]].map(([k, l]) => h("button", { class: mt.augSort === k ? "active" : "", onclick: () => { mt.augSort = k; renderLines(); } }, l))),
      h("input", { type: "text", id: "tft-aug-q", placeholder: "Filter by name…", value: mt.augQuery, oninput: (e) => { mt.augQuery = e.target.value; const pos = e.target.selectionStart; renderLines(); const el = $("tft-aug-q"); if (el) { el.focus(); el.setSelectionRange(pos, pos); } } }),
      h("span", { class: "dim small" }, "Effect: how much it moves average placement (negative is better), adjusted for sample size. Faded: could be luck.")),
    r.augments.length ? table("Augments", r.augments, (k) => augIco(k, "sm"), augName, "effect inside the comps it was played in, so an augment isn't credited for strong comps it goes with")
      : h("div", { class: "card tft-sec" }, h("h3", {}, "Augments"), h("p", { class: "dim" }, "tactics.tools' public pages don't include augment stats. Set a Riot API key and Collect now (or let Riftclip collect every few hours) for augments measured inside each comp.")),
    r.items && r.items.length ? table("Items", r.items, (k) => itemIco(k, "sm"), itemName, "on any unit, against all boards") : null,
    r.traits && r.traits.length ? table("Traits", r.traits, (k) => traitIco(k.split(":")[0], "sm"), (k) => { const [t, n] = k.split(":"); const bp = traitOf(t) && traitOf(t).breakpoints[Number(n) - 1]; return bp ? `${bp} ${traitName(t)}` : `${traitName(t)} (level ${n})`; }, "by level reached, against all boards") : null,
    h("div", { class: "tft-dgrid" },
      h("div", { class: "col" }, table("3-stars", r.three_stars, (k) => unitIco(k, "sm"), unitName, "against the unit at any star level")),
      h("div", { class: "col" }, table("Units", r.units, (k) => unitIco(k, "sm"), unitName, "fielded, against all boards"))));
}

/** In a comp's page: what wins inside it on the ladder. */
function ladderCompSection(c) {
  const id = c.id;
  if (!(id in mt.compData)) {
    mt.compData[id] = null;
    invoke("tft_comp_data", { comp: id, patch: mt.patch || null }).then((d) => { mt.compData[id] = d; if (lines.detail === id) renderLines(); }).catch(() => {});
    return null;
  }
  const d = mt.compData[id];
  if (!d || d.est.n < 8) return section("On the ladder", h("p", { class: "dim" }, d ? `Only ${d.est.n} ladder boards of this comp so far: not enough to say what wins in it.` : "Loading…"));
  const m = metaOf(id);
  const itemRow = (x) => h("div", { class: "tft-lrow" }, h("span", { class: "tft-nm" }, itemIco(x.key, "sm"), itemName(x.key)), deltaTag(x), h("span", { class: "dim small num" }, `${Math.round(x.freq * 100)}%`));
  const best = (list, n) => list.filter((x) => x.delta < -0.02).slice(0, n);
  const worst = (list, n) => list.filter((x) => x.delta > 0.02).slice(-n).reverse();
  const carries = d.carries.filter((k) => k.items.length).map((k) => h("div", { class: "tft-lcarry" },
    h("div", { class: "hd" }, unitIco(k.unit), h("b", {}, unitName(k.unit)), h("span", { class: "dim small" }, `${k.boards} boards with items`)),
    k.builds.length ? h("div", { class: "builds" }, k.builds.slice(0, 3).map((b) => h("div", { class: "tft-lrow" }, h("span", { class: "tft-nm" }, b.key.split("+").map((i) => itemIco(i, "sm"))), deltaTag(b), h("span", { class: "dim small num" }, `${b.est.n}×`)))) : null,
    h("div", { class: "items" }, best(k.items, 5).map(itemRow), worst(k.items, 2).length ? [h("div", { class: "dim small sep" }, "worse on it"), ...worst(k.items, 2).map(itemRow)] : null)));
  const listCard = (title, list, ico, name, note) => list.length ? h("div", { class: "tft-lcol" }, h("div", { class: "dim small" }, title, note ? ` · ${note}` : ""),
    list.map((x) => h("div", { class: "tft-lrow" }, h("span", { class: "tft-nm" }, ico(x.key), name(x.key)), deltaTag(x), h("span", { class: "dim small num" }, `${Math.round(x.freq * 100)}%`)))) : null;
  const lvl = d.levels.filter((x) => Number(x.key) >= 7);
  const contest = m && m.alone && m.contested ? h("div", { class: "tft-contest-line" },
    h("span", { class: "dim" }, "Alone "), h("b", { class: "num" }, m.alone.shrunk.toFixed(2)),
    h("span", { class: "dim" }, " · with another player on it "), h("b", { class: "num" }, m.contested.shrunk.toFixed(2)), " ", contestTag(m),
    h("span", { class: "dim small" }, m.contested.shrunk - m.alone.shrunk > 0.4 ? " — if someone else in the lobby is on it, pivot early." : " — holds up when shared.")) : null;
  return h("div", { class: "card tft-sec tft-ladder-comp" },
    contest,
    h("h3", {}, "On the ladder", h("span", { class: "r dim" }, `${d.est.n} boards${mt.view && mt.view.report.patch ? ` on ${mt.view.report.patch}` : ""} · average ${d.est.shrunk.toFixed(2)}${m ? ` · ladder tier ${m.data_tier} (tftflow ${m.flow_tier})` : ""} · each figure against this comp's own average`)),
    carries.length ? h("div", { class: "tft-lcarries" }, carries) : null,
    h("div", { class: "tft-lcols" },
      listCard("Best augments", best(d.augments, 5), (k) => augIco(k, "sm"), augName),
      listCard("Augments that do worse", worst(d.augments, 3), (k) => augIco(k, "sm"), augName),
      lvl.length ? listCard("Final level", lvl, () => null, (k) => `Level ${k}`) : null,
      listCard("3-stars", d.three_stars.slice(0, 4), (k) => unitIco(k, "sm"), unitName, "against the comp"),
      listCard("Flex units", [...d.flex].sort((a, b) => b.freq - a.freq).slice(0, 5), (k) => unitIco(k, "sm"), unitName, "most played")));
}

// ---------------------------------------------------------------- page

function renderLines() {
  const box = $("lines");
  if (!box) return;
  const d = lines.data;
  const head = linesHeader();
  if (!d) {
    box.replaceChildren(head, h("div", { class: "card" },
      lines.error ? h("p", { class: "down" }, lines.error) : h("p", {}, lines.loading ? "Loading comps from tftflow.com…" : ""),
      h("p", { class: "dim" }, "Comps, tiers, builds and item priorities come from tftflow.com and are refreshed once a day.")));
    return;
  }
  const credit = h("p", { class: "dim small" }, "Comp data from ",
    h("a", { href: "#", onclick: (e) => { e.preventDefault(); invoke("open_opgg", { url: "https://tftflow.com/" }).catch(fail); } }, "tftflow.com"), ".");
  // Keep a focused search box focused while the page redraws.
  const focused = document.activeElement && box.contains(document.activeElement) && document.activeElement.tagName === "INPUT" && !["tft-list-q", "tft-line-q", "tft-units-q"].includes(document.activeElement.id)
    ? [...box.querySelectorAll("input")].indexOf(document.activeElement) : -1;
  let main;
  if (lines.view === "packages" || lines.view === "feeders") main = h("div", { class: "tft-full" }, entriesView(lines.view), credit);
  else if (lines.view === "tags") main = h("div", { class: "tft-full" }, tagsView(), credit);
  else if (lines.view === "history") main = h("div", { class: "tft-full wide" }, historyView());
  else if (lines.view === "explorer") main = h("div", { class: "tft-full wide" }, explorerView());
  else if (lines.view === "units" || lines.view === "tiers" || lines.view === "traits") main = h("div", { class: "tft-full wide" }, unitsView());
  else if (lines.view === "streamers") main = h("div", { class: "tft-full wide" }, streamersView());
  else if (lines.view === "review") main = h("div", { class: "tft-full wide" }, reviewView());
  else if (lines.view === "ladder") main = h("div", { class: "tft-full wide" }, ladderView());
  else if (lines.view === "augments") main = h("div", { class: "tft-full wide" }, ladderExtrasView());
  else if (lines.detail !== null) main = h("div", { class: "tft-full wide" }, compDetail(lines.detail), credit);
  else main = h("div", { class: "tft-layout" }, havePanel(), h("div", {}, linesList(), credit));
  box.replaceChildren(head, main);
  if (focused >= 0) { const inp = box.querySelectorAll("input")[focused]; if (inp) inp.focus(); }
}
