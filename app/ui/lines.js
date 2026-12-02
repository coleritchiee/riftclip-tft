"use strict";
// TFT lines page: comps from tftflow.com ranked against what you say you have.
// Everything is entered by hand; nothing is read from the game.
// Uses the helpers in app.js (h, $, invoke, icon, fail, loadPref, savePref).

const lines = {
  data: null,        // tft_data: { set, fetched_at, comps, units, items, augments }
  loading: false,
  error: null,
  ranked: [],
  inv: Object.assign({ components: [], items: [], units: [], augments: [] }, loadPref("tftInventory", {})),
  open: new Set(),   // comp ids whose details are shown
  showAll: false,
  itemQuery: "",
  augmentQuery: "",
};

const TFT_SHOWN = 8;

async function openLines(refresh) {
  if (lines.loading) return;
  if (lines.data && !refresh) { renderLines(); return; }
  lines.loading = true;
  lines.error = null;
  renderLines();
  try {
    lines.data = await invoke("tft_data", { refresh: !!refresh });
    // Picks from an older set that no longer exist are dropped.
    const d = lines.data;
    lines.inv.components = lines.inv.components.filter((a) => d.items[a]);
    lines.inv.items = lines.inv.items.filter((a) => d.items[a]);
    lines.inv.units = lines.inv.units.filter((a) => d.units[a]);
    lines.inv.augments = lines.inv.augments.filter((a) => d.augments[a]);
    await rerank();
  } catch (e) {
    lines.error = String(e && e.message ? e.message : e);
  }
  lines.loading = false;
  renderLines();
}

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

// ---------------------------------------------------------------- icons

function tftImg(url, title, cls) {
  return h("img", { class: "tft-ico " + (cls || ""), src: url || "", alt: title || "", title: title || "", loading: "lazy", draggable: false });
}
function itemIco(api, cls) {
  const it = lines.data && lines.data.items[api];
  return tftImg(it && it.icon, it ? it.name : api, cls);
}
function unitIco(api, cls) {
  const u = lines.data && lines.data.units[api];
  return h("span", { class: "tft-unit cost" + (u ? u.cost : 0) + " " + (cls || "") }, tftImg(u && u.icon, u ? u.name : api));
}
function augName(api) {
  const a = lines.data && lines.data.augments[api];
  return a ? a.name : api;
}
function itemName(api) {
  const it = lines.data && lines.data.items[api];
  return it ? it.name : api;
}

// ---------------------------------------------------------------- pickers

/** Every item and augment any comp mentions, for the search lists. */
function mentioned() {
  const items = new Set(), augments = new Set();
  for (const c of lines.data.comps) {
    c.items.forEach((i) => items.add(i));
    c.core_items.forEach((i) => items.add(i));
    c.good_items.forEach((i) => items.add(i));
    c.augments.forEach((a) => augments.add(a));
    for (const s of c.strong) (s.kind === "Item" ? items : augments).add(s.api);
    if (c.required && c.required.kind === "Augment") augments.add(c.required.api);
  }
  return { items, augments };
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

function unitsPicker() {
  const used = new Set(lines.data.comps.flatMap((c) => [...c.units, ...c.board]));
  const units = Object.values(lines.data.units).filter((u) => used.has(u.api) && u.cost >= 1 && u.cost <= 6);
  units.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
  const held = new Set(lines.inv.units);
  return h("div", { class: "tft-pick" },
    h("h4", {}, "Units", h("span", { class: "dim" }, "click to toggle")),
    h("div", { class: "tft-units" }, units.map((u) => h("button", {
      class: "tft-u" + (held.has(u.api) ? " on" : ""), title: `${u.name} (${u.cost})`,
      onclick: () => changeInv((inv) => { if (held.has(u.api)) removeOne(inv.units, u.api); else inv.units.push(u.api); }),
    }, unitIco(u.api)))));
}

// ---------------------------------------------------------------- results

function tierBadge(s) {
  const raised = s.tier !== s.base_tier;
  return h("span", { class: "tft-tier t-" + s.tier.replace("+", "p").toLowerCase(), title: raised ? `Base ${s.base_tier}, raised by what you have` : "tftflow tier" },
    raised ? `${s.base_tier}→${s.tier}` : s.tier);
}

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
      return h("span", { class: "tft-r up" }, r.kind === "Item" ? itemIco(r.api, "sm") : null,
        `${r.kind === "Item" ? itemName(r.api) : augName(r.api)} +${r.modifier} tier`);
    case "missing_required":
      return h("span", { class: "tft-r down" }, `Needs ${augName(r.api)}`);
  }
  return null;
}

function carriesBlock(comp) {
  if (!comp.carries.length) return h("p", { class: "dim" }, "No builds listed for this comp.");
  return h("div", { class: "tft-carries" }, comp.carries.map((c) => {
    const bis = c.builds[0];
    return h("div", { class: "tft-carry" },
      unitIco(c.unit), h("span", { class: "who" }, lines.data.units[c.unit] ? lines.data.units[c.unit].name : c.unit, c.primary ? h("span", { class: "lab core" }, "main") : null),
      bis ? h("span", { class: "tft-build" }, bis.slots.map((slot) => h("span", { class: "slot" + (slot.length > 1 ? " flex" : "") }, slot.map((i) => itemIco(i))))) : null);
  }));
}

function componentPriority(comp) {
  if (!comp.components.length) return null;
  const held = new Set(lines.inv.components);
  return h("div", { class: "tft-matrix" },
    h("div", { class: "dim small cap" }, "Component priority (higher first) · gold ring core, green good"),
    h("div", { class: "rows" }, comp.components.map((row) => {
      // Core and good results, and the first two others.
      let others = 0;
      const shown = row.results.filter(([, label]) => label !== "Ok" || others++ < 2);
      return h("div", { class: "row" + (held.has(row.component) ? " held" : "") },
        itemIco(row.component, "sm"), h("span", { class: "dim" }, "→"),
        shown.map(([api, label]) => h("span", { class: "res " + label.toLowerCase() }, itemIco(api, "sm"))),
        shown.length < row.results.length ? h("span", { class: "dim small" }, `+${row.results.length - shown.length}`) : null);
    })));
}

function lineCard(s, i) {
  const comp = lines.data.comps.find((c) => c.id === s.comp_id);
  const open = lines.open.has(s.comp_id) || (i < 2 && !lines.open.has(-s.comp_id));
  const toggle = () => {
    if (open) { lines.open.delete(s.comp_id); if (i < 2) lines.open.add(-s.comp_id); } else { lines.open.add(s.comp_id); lines.open.delete(-s.comp_id); }
    renderLines();
  };
  const reasons = s.reasons.map(reasonRow).filter(Boolean);
  return h("div", { class: "card tft-line" + (s.playable ? "" : " unplayable") },
    h("div", { class: "head", onclick: toggle },
      tierBadge(s),
      comp.representative ? unitIco(comp.representative) : null,
      h("div", { class: "title" },
        h("h3", {}, comp.name),
        h("div", { class: "dim" }, [comp.econ, comp.damage].filter(Boolean).join(" · "))),
      h("span", { class: "num score", title: `Tier ${s.tier_points} + items ${s.item_points.toFixed(1)} + units ${s.unit_points.toFixed(1)}` }, s.score.toFixed(1)),
      h("span", { class: "chev" }, icon(open ? "chevl" : "chevr"))),
    reasons.length ? h("div", { class: "tft-reasons" }, reasons) : null,
    open ? h("div", { class: "more" },
      comp.description ? h("p", { class: "desc" }, comp.description) : null,
      carriesBlock(comp),
      comp.core_items.length || comp.good_items.length ? h("div", { class: "tft-wants" },
        comp.core_items.length ? h("span", {}, h("span", { class: "lab core" }, "core"), comp.core_items.map((a) => itemIco(a))) : null,
        comp.good_items.length ? h("span", {}, h("span", { class: "lab good" }, "good"), comp.good_items.map((a) => itemIco(a, "sm"))) : null) : null,
      componentPriority(comp),
      h("div", { class: "tft-board" }, h("span", { class: "dim" }, "Final board"), comp.board.map((u) => unitIco(u, "sm"))),
      h("button", { class: "ghost", onclick: () => invoke("open_opgg", { url: comp.url }).catch(fail) }, icon("link"), "Open on tftflow")) : null);
}

function renderLines() {
  const box = $("lines");
  if (!box) return;
  const d = lines.data;
  const updated = d ? new Date(d.fetched_at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
  const head = h("div", { class: "page-head" },
    h("h1", {}, "TFT lines"),
    d ? h("span", { class: "pill" }, `${d.set} · ${d.comps.length} comps · updated ${updated}`) : null,
    h("span", { style: "margin-left:auto;display:flex;gap:6px" },
      h("button", { class: "ghost", disabled: lines.loading, onclick: () => openLines(true) }, lines.loading ? "Loading…" : "Refresh comps"),
      h("button", { disabled: !d, onclick: () => changeInv((inv) => { inv.components = []; inv.items = []; inv.units = []; inv.augments = []; }) }, "New game")));
  if (!d) {
    box.replaceChildren(head, h("div", { class: "card" },
      lines.error ? h("p", { class: "down" }, lines.error) : h("p", {}, lines.loading ? "Loading comps from tftflow.com…" : ""),
      h("p", { class: "dim" }, "Comps, tiers, builds and item priorities come from tftflow.com and are refreshed once a day.")));
    return;
  }
  const m = mentioned();
  const items = Object.values(d.items).filter((i) => !i.api.includes("_Component_") && (i.recipe.length === 2 || m.items.has(i.api))).map((i) => i.api);
  const augments = [...m.augments].filter((a) => d.augments[a]);
  const have = h("div", { class: "card tft-have" },
    h("h3", {}, "What you have"),
    componentsPicker(),
    searchPicker("Completed items, artifacts, emblems", "items", items, "itemQuery", (a) => itemIco(a, "sm"), itemName),
    unitsPicker(),
    searchPicker("Augments", "augments", augments, "augmentQuery", () => null, augName));
  const shown = lines.showAll ? lines.ranked : lines.ranked.slice(0, TFT_SHOWN);
  const empty = !lines.inv.components.length && !lines.inv.items.length && !lines.inv.units.length && !lines.inv.augments.length;
  const list = h("div", { class: "tft-lines" },
    empty ? h("p", { class: "dim" }, "Add the components, items, units and augments you have; lines are ranked by tier until then.") : null,
    shown.map(lineCard),
    lines.ranked.length > TFT_SHOWN ? h("button", { class: "ghost", onclick: () => { lines.showAll = !lines.showAll; renderLines(); } },
      lines.showAll ? "Show fewer" : `Show all ${lines.ranked.length}`) : null,
    h("p", { class: "dim small" }, "Comp data from ",
      h("a", { href: "#", onclick: (e) => { e.preventDefault(); invoke("open_opgg", { url: "https://tftflow.com/" }).catch(fail); } }, "tftflow.com"), "."));
  // Keep the search box focused while typing.
  const focused = document.activeElement && box.contains(document.activeElement) && document.activeElement.tagName === "INPUT"
    ? [...box.querySelectorAll("input")].indexOf(document.activeElement) : -1;
  box.replaceChildren(head, h("div", { class: "tft-layout" }, have, list));
  if (focused >= 0) { const inp = box.querySelectorAll("input")[focused]; if (inp) inp.focus(); }
}
