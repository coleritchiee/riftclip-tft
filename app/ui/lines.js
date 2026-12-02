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
};
if (!Array.isArray(lines.inv.conditions)) lines.inv.conditions = [];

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
  lines.ranked = await invoke("tft_rank", { inventory: lines.inv });
}

function changeInv(fn) {
  fn(lines.inv);
  rerank().then(renderLines).catch(fail);
}

function removeOne(list, api) {
  const i = list.indexOf(api);
  if (i >= 0) list.splice(i, 1);
}

function setLinesView(v) {
  lines.view = v;
  lines.detail = null;
  savePref("tftView", v);
  renderLines();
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
  return tftImg(t && t.icon, t ? t.name : api, "trait " + (cls || ""));
}
function unitIco(api, cls) {
  const u = unitOf(api);
  return h("span", { class: "tft-unit cost" + (u ? u.cost : 0) + " " + (cls || ""), title: u ? `${u.name} (${u.cost})` : api }, tftImg(u && u.icon, u ? u.name : api));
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

function componentsPicker() {
  const comps = Object.values(lines.data.items).filter((i) => i.api.includes("_Component_"));
  const counts = {};
  for (const a of lines.inv.components) counts[a] = (counts[a] || 0) + 1;
  return h("div", { class: "tft-pick" },
    h("h4", {}, "Components", h("span", { class: "dim" }, "click adds · right-click removes")),
    h("div", { class: "tft-grid" }, comps.map((c) => h("button", {
      class: "tft-slot" + (counts[c.api] ? " on" : ""),
      title: c.name,
      onclick: () => changeInv((inv) => inv.components.push(c.api)),
      oncontextmenu: (e) => { e.preventDefault(); changeInv((inv) => removeOne(inv.components, c.api)); },
    }, tftImg(c.icon, c.name), counts[c.api] ? h("span", { class: "n" }, counts[c.api]) : null))));
}

/** A search box with suggestions, and the picks as removable chips. */
function searchPicker(title, list, options, queryKey, iconOf, nameOf) {
  const results = h("div", { class: "tft-results" });
  const draw = () => {
    const q = lines[queryKey].trim().toLowerCase();
    const found = q ? options.filter((o) => nameOf(o).toLowerCase().includes(q)).slice(0, 12) : [];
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
  return h("div", { class: "tft-pick" },
    h("h4", {}, title),
    input, results,
    h("div", { class: "tft-held" }, lines.inv[list].map((a, i) => h("button", {
      class: "tft-chip", title: "Remove", onclick: () => changeInv((inv) => inv[list].splice(i, 1)),
    }, iconOf(a), nameOf(a), h("span", { class: "x" }, "×")))));
}

/** Units used by any comp, cheapest first. */
function usedUnits() {
  const used = new Set(lines.data.comps.flatMap((c) => [...c.units, ...c.board]));
  const units = Object.values(lines.data.units).filter((u) => used.has(u.api) && u.cost >= 1 && u.cost <= 6);
  units.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
  return units;
}

function unitGrid(selected, toggle) {
  return h("div", { class: "tft-units" }, usedUnits().map((u) => h("button", {
    class: "tft-u" + (selected.has(u.api) ? " on" : ""), title: `${u.name} (${u.cost})`,
    onclick: () => toggle(u.api),
  }, unitIco(u.api))));
}

function unitsPicker() {
  const held = new Set(lines.inv.units);
  return h("div", { class: "tft-pick" },
    h("h4", {}, "Units", h("span", { class: "dim" }, "click to toggle")),
    unitGrid(held, (api) => changeInv((inv) => { if (held.has(api)) removeOne(inv.units, api); else inv.units.push(api); })));
}

function conditionsPicker(custom) {
  if (!custom.length) return null;
  const on = new Set(lines.inv.conditions);
  return h("div", { class: "tft-pick" },
    h("h4", {}, "Other tier conditions", h("span", { class: "dim" }, "tick the ones you meet")),
    h("div", { class: "tft-held" }, custom.map((e) => h("button", {
      class: "tft-chip" + (on.has(e.key) ? " on" : ""),
      onclick: () => changeInv((inv) => { if (on.has(e.key)) removeOne(inv.conditions, e.key); else inv.conditions.push(e.key); }),
    }, tftImg(e.icon, e.name, "sm"), e.name))));
}

function havePanel() {
  const d = lines.data;
  const m = mentioned();
  const items = Object.values(d.items).filter((i) => !i.api.includes("_Component_") && (i.recipe.length === 2 || m.items.has(i.api))).map((i) => i.api);
  const augments = [...m.augments].filter((a) => d.augments[a]);
  return h("div", { class: "card tft-have" },
    h("h3", {}, "What you have"),
    componentsPicker(),
    searchPicker("Completed items, artifacts, emblems", "items", items, "itemQuery", (a) => itemIco(a, "sm"), itemName),
    unitsPicker(),
    searchPicker("Augments", "augments", augments, "augmentQuery", (a) => augIco(a, "sm"), augName),
    conditionsPicker(m.custom));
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
  return h("div", { class: "card tft-line" + (s.playable ? "" : " unplayable"), onclick: () => openComp(c.id) },
    h("div", { class: "head" },
      tierBadge(s),
      c.representative ? unitIco(c.representative) : null,
      h("div", { class: "title" },
        h("h3", {}, c.name),
        h("div", { class: "dim" }, [c.econ, c.damage, `up to ${c.max_tier}`, pkgs.length ? `${pkgs.length} packages` : "", pivots.length ? `pivots: ${pivots.slice(0, 2).map((p) => comp(p.comp).name).join(", ")}` : ""].filter(Boolean).join(" · "))),
      h("span", { class: "num score", title: `Fit: items ${s.item_points.toFixed(1)} + units ${s.unit_points.toFixed(1)}` }, (s.item_points + s.unit_points).toFixed(1)),
      h("span", { class: "chev" }, icon("chevr"))),
    reasons.length ? h("div", { class: "tft-reasons" }, reasons) : null,
    raise.length ? h("div", { class: "tft-raise" }, h("span", { class: "dim" }, "Raises tier:"),
      raise.map(([m, e]) => h("span", { class: "tft-r", title: e.name }, tftImg(e.icon, e.name, "sm"), `+${m}`))) : null);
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
    scored.map(([f, n]) => feederRow(f, held, `${n}/${f.units.length} held`)));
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
  return h("div", { class: "tft-lines" },
    feederHints(),
    empty ? h("p", { class: "dim" }, "Add the components, items, units, augments and conditions you have. Lines are grouped by tier (raised by the conditions you meet), and ordered within a tier by how well they fit.") : null,
    order.map((t) => h("div", { class: "tft-tiergroup" },
      h("div", { class: "tft-tierhead" }, t.length <= 2 ? tierBadgeText(t) : h("span", { class: "dim" }, t), h("span", { class: "dim" }, `${byTier.get(t).length} line${byTier.get(t).length === 1 ? "" : "s"}`)),
      byTier.get(t).map(lineCard))));
}

// ---------------------------------------------------------------- one comp in full

/** tftflow's board: 4 rows of 7 hexes, row 0 at the front (top). */
function boardView(c) {
  if (!c.board_slots.length) return h("div", { class: "tft-board" }, c.board.map((u) => unitTile(u)));
  const at = new Map(c.board_slots.map((s) => [s.hex, s]));
  const rows = [0, 1, 2, 3].map((r) => h("div", { class: "hexrow" + (r % 2 ? " odd" : "") }, [0, 1, 2, 3, 4, 5, 6].map((col) => {
    const s = at.get(r * 7 + col);
    if (!s) return h("div", { class: "hexcell" }, h("div", { class: "hex empty" }));
    const u = unitOf(s.unit);
    return h("div", { class: "hexcell", title: u ? `${u.name} (${u.cost})` : s.unit },
      h("div", { class: "hex cost" + (u ? u.cost : 0) }, h("div", { class: "in", style: `background-image:url("${iconSrc(u && u.icon)}")` })),
      h("div", { class: "hexname" }, unitName(s.unit)),
      s.items.length ? h("div", { class: "hexitems" }, s.items.map((i) => itemIco(i, "xs"))) : null);
  })));
  return h("div", { class: "tft-hexboard" }, rows);
}

function buildsView(c) {
  return c.carries.map((carry) => h("div", { class: "tft-carryfull" },
    h("div", { class: "who" }, unitIco(carry.unit), h("b", {}, unitName(carry.unit)), carry.primary ? h("span", { class: "lab core" }, "main carry") : null),
    h("div", { class: "builds" }, carry.builds.map((b) => h("div", { class: "tft-build" },
      h("span", { class: "lbl dim" }, b.label || "Build"),
      b.slots.map((slot) => h("span", { class: "slot" + (slot.length > 1 ? " flex" : ""), title: slot.length > 1 ? "Any of these" : "" }, slot.map((i) => itemIco(i)))))))));
}

function componentMatrix(c) {
  if (!c.components.length) return null;
  const held = new Set(lines.inv.components);
  return h("div", { class: "tft-matrix" },
    h("div", { class: "dim small cap" }, "Which item each component goes into, higher priority first · gold ring core, green good"),
    h("div", { class: "rows" }, c.components.map((row) => h("div", { class: "row" + (held.has(row.component) ? " held" : "") },
      itemIco(row.component, "sm"), h("span", { class: "dim" }, "→"),
      row.results.map(([api, label]) => h("span", { class: "res " + label.toLowerCase(), title: `${itemName(api)}${label === "Ok" ? "" : " (" + label.toLowerCase() + ")"}` }, itemIco(api, "sm")))))));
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
    h("div", { class: "tft-dgrid" },
      h("div", { class: "col" },
        section("Final board", boardView(c), c.traits.length ? traitChips(c.traits) : null),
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
    h("p", { class: "dim" }, "Units to highlight in the shop during a game: tag as many comps and single units as you like, and save sets to switch between. ",
      h("b", {}, "The in-game shop highlight is not built yet"), " (it needs your go-ahead: see the notes), so for now this is the list it will use, kept in the data folder (tftflow/shop_tags.json)."),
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

// ---------------------------------------------------------------- page

function renderLines() {
  const box = $("lines");
  if (!box) return;
  const d = lines.data;
  const updated = d ? new Date(d.fetched_at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
  const tabs = h("div", { class: "seg" }, [["lines", "Lines"], ["packages", "Packages"], ["feeders", "Feeders"], ["tags", "Shop tags"]].map(([v, label]) =>
    h("button", { class: lines.view === v ? "active" : "", onclick: () => setLinesView(v) }, label,
      d && lines.analysis && (v === "packages" || v === "feeders") ? h("span", { class: "dim" }, ` ${lines.analysis[v].length}`) : null,
      v === "tags" && d ? h("span", { class: "dim" }, ` ${Object.keys(taggedUnits()).length}`) : null)));
  const head = h("div", { class: "page-head" },
    h("h1", {}, "TFT lines"), tabs,
    d ? h("span", { class: "pill" }, `${d.set} · ${d.comps.length} comps · updated ${updated}`) : null,
    h("span", { style: "margin-left:auto;display:flex;gap:6px" },
      h("button", { class: "ghost", disabled: lines.loading, onclick: () => openLines(true) }, lines.loading ? "Loading…" : "Refresh comps"),
      h("button", { disabled: !d, onclick: () => changeInv((inv) => { inv.components = []; inv.items = []; inv.units = []; inv.augments = []; inv.conditions = []; }) }, "New game")));
  if (!d) {
    box.replaceChildren(head, h("div", { class: "card" },
      lines.error ? h("p", { class: "down" }, lines.error) : h("p", {}, lines.loading ? "Loading comps from tftflow.com…" : ""),
      h("p", { class: "dim" }, "Comps, tiers, builds and item priorities come from tftflow.com and are refreshed once a day.")));
    return;
  }
  const credit = h("p", { class: "dim small" }, "Comp data from ",
    h("a", { href: "#", onclick: (e) => { e.preventDefault(); invoke("open_opgg", { url: "https://tftflow.com/" }).catch(fail); } }, "tftflow.com"), ".");
  // Keep a focused search box focused while the page redraws.
  const focused = document.activeElement && box.contains(document.activeElement) && document.activeElement.tagName === "INPUT" && document.activeElement.id !== "tft-list-q"
    ? [...box.querySelectorAll("input")].indexOf(document.activeElement) : -1;
  let main;
  if (lines.view === "packages" || lines.view === "feeders") main = h("div", { class: "tft-full" }, entriesView(lines.view), credit);
  else if (lines.view === "tags") main = h("div", { class: "tft-full" }, tagsView(), credit);
  else if (lines.detail !== null) main = h("div", { class: "tft-full wide" }, compDetail(lines.detail), credit);
  else main = h("div", { class: "tft-layout" }, havePanel(), h("div", {}, linesList(), credit));
  box.replaceChildren(head, main);
  if (focused >= 0) { const inp = box.querySelectorAll("input")[focused]; if (inp) inp.focus(); }
}
