"use strict";
// Riftclip library window. Plain JavaScript, no build step.

const tauri = window.__TAURI__;
const invoke = (cmd, args) => tauri.core.invoke(cmd, args);
/** Files rewritten in place (audio sync) get a new address, so the window's
 * media cache cannot mix the old and new file. */
const fileVersions = new Map();
const fileUrl = (path) => {
  if (!path) return "";
  const url = tauri.core.convertFileSrc(path);
  const v = fileVersions.get(path);
  return v ? `${url}${url.includes("?") ? "&" : "?"}v=${v}` : url;
};
const $ = (id) => document.getElementById(id);

// ================================================================ helpers

/** Build an element: h("div", {class: "x", onclick: f}, child, "text", ...) */
function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v === false || v === null || v === undefined) continue;
    if (k === "class") el.className = v;
    else if (k === "style") el.style.cssText = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k in el && k !== "list") el[k] = v;
    else el.setAttribute(k, v);
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c.nodeType ? c : document.createTextNode(String(c)));
  }
  return el;
}

function clock(secs) {
  secs = Math.max(0, Math.floor(secs || 0));
  const hrs = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = String(secs % 60).padStart(2, "0");
  return hrs ? `${hrs}:${String(m).padStart(2, "0")}:${s}` : `${String(m).padStart(2, "0")}:${s}`;
}
const dateText = (unix) => new Date(unix * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
function shortDate(unix) {
  const d = new Date(unix * 1000), today = new Date();
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const yesterday = new Date(today); yesterday.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today " + time;
  if (d.toDateString() === yesterday.toDateString()) return "Yesterday " + time;
  return d.toLocaleDateString([], { month: "short", day: "numeric" });
}
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
/** "+2,412" / "−350" */
const signed = (n) => (n > 0 ? "+" : n < 0 ? "−" : "") + Math.abs(Math.round(n)).toLocaleString("en-US");
/** "+2.4k" / "−350" */
const signedShort = (n) => Math.abs(n) >= 1000 ? (n > 0 ? "+" : "−") + (Math.abs(n) / 1000).toFixed(1) + "k" : signed(n);
const sideClass = (n) => (n > 0 ? "up" : n < 0 ? "down" : "dim");

function toast(message, isError) {
  const el = h("div", { class: "toast" + (isError ? " error" : "") }, String(message));
  $("toasts").append(el);
  setTimeout(() => el.remove(), isError ? 8000 : 3500);
}
const fail = (e) => toast(e && e.message ? e.message : e, true);

function closeModal() {
  $("modal").hidden = true;
  $("modal-box").replaceChildren();
}
function openModal(wide, ...content) {
  const box = $("modal-box");
  box.className = "modal-box" + (wide ? " wide" : "");
  box.replaceChildren(...content);
  $("modal").hidden = false;
}
let modalLocked = false; // a job is running in the modal: clicking outside does not close it
$("modal").addEventListener("mousedown", (e) => { if (e.target === $("modal") && !modalLocked) closeModal(); });

function confirmBox(title, text, actionLabel) {
  return new Promise((resolve) => {
    const done = (v) => { closeModal(); resolve(v); };
    openModal(false,
      h("h3", {}, title), h("div", { class: "sub" }, text),
      h("div", { class: "btns" },
        h("button", { onclick: () => done(false) }, "Cancel"),
        h("button", { class: "danger", onclick: () => done(true) }, actionLabel)));
  });
}

function promptBox(title, initial, actionLabel) {
  return new Promise((resolve) => {
    const input = h("input", { type: "text", value: initial || "", maxLength: 80 });
    const done = (v) => { closeModal(); resolve(v); };
    const ok = () => done(input.value.trim() || null);
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") ok(); if (e.key === "Escape") done(null); });
    openModal(false, h("h3", {}, title), input,
      h("div", { class: "btns" },
        h("button", { onclick: () => done(null) }, "Cancel"),
        h("button", { class: "primary", onclick: ok }, actionLabel)));
    input.focus();
    input.select();
  });
}

/** Move a match's sound earlier or later (recording and clips), and use the
 * same amount for new recordings. */
async function audioSyncDialog(matchId) {
  const sync = await invoke("audio_sync", { matchId });
  const start = sync.current || sync.default || 0;
  const input = h("input", { type: "number", value: Math.round(start), step: 10, min: -1000, max: 1000, style: "width:110px" });
  const apply = async () => {
    const ms = Number(input.value);
    if (!isFinite(ms)) return;
    // Let go of the files so they can be rewritten, then come back to the same moment.
    const at = video ? video.currentTime : 0;
    if (video) { video.dataset.released = "1"; video.pause(); video.removeAttribute("src"); video.load(); }

    const bar = h("div", { class: "progress-fill" });
    const step = h("div", { class: "dim progress-step" }, "Starting …");
    const pct = h("span", { class: "num" }, "0%");
    const title = h("h3", {}, "Moving the sound", h("span", { class: "r" }, pct));
    const footer = h("div", { class: "btns" });
    modalLocked = true;
    openModal(false, title, h("div", { class: "progress" }, bar), step, footer);
    const show = (p) => {
      const v = Math.round(clamp(p.fraction, 0, 1) * 100);
      bar.style.width = v + "%";
      pct.textContent = v + "%";
      step.textContent = p.files > 1 ? `${p.label} (${p.file} of ${p.files})` : p.label;
    };
    const unlisten = tauri.event ? await tauri.event.listen("audio-sync-progress", (e) => show(e.payload)).catch(() => null) : null;
    let ok = true;
    try {
      await invoke("set_audio_sync", { matchId, totalMs: ms });
      show({ fraction: 1, file: 0, files: 0, label: ms === 0 ? "Sound is back as recorded." : `Done: sound ${ms > 0 ? "earlier" : "later"} by ${Math.abs(ms)} ms. New recordings will use the same.` });
      title.firstChild.textContent = "Sound moved";
      bar.classList.add("done");
    } catch (e) {
      ok = false;
      title.firstChild.textContent = "Could not move the sound";
      step.textContent = String(e && e.message ? e.message : e);
      step.classList.add("down");
    }
    if (unlisten) unlisten();
    modalLocked = false;
    // The recording and clips were rewritten: load them fresh.
    const d = state.details;
    for (const p of [d && d.match.recording_path, ...((d && d.clips) || []).map((c) => c.path)]) {
      if (p) fileVersions.set(p, Date.now());
    }
    footer.replaceChildren(h("button", { class: "primary", onclick: closeModal }, "OK"));
    if (ok) setTimeout(() => { if (footer.isConnected) closeModal(); }, 2500);
    await loadDetails(matchId);
    renderMatchView();
    if (video) video.addEventListener("loadedmetadata", () => { video.currentTime = at; }, { once: true });
  };
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") apply(); if (e.key === "Escape") closeModal(); });
  openModal(false,
    h("h3", {}, "Audio sync"),
    h("p", { class: "dim" }, "If the sound comes after the picture, move it earlier: try 40 to 80 ms, apply, and watch a fight. Applies to this match's recording and clips, and to new recordings."),
    h("label", { class: "sync-row" }, "Move sound earlier by", input, "ms"),
    h("div", { class: "btns" },
      h("button", { onclick: closeModal }, "Cancel"),
      h("button", { class: "primary", onclick: apply }, "Apply")));
  input.focus();
  input.select();
}

function showTip(text, x, y) {
  const tip = $("tip");
  tip.textContent = text;
  tip.hidden = false;
  const w = tip.offsetWidth;
  tip.style.left = clamp(x - w / 2, 6, window.innerWidth - w - 6) + "px";
  tip.style.top = y - 34 + "px";
}
const hideTip = () => { $("tip").hidden = true; };

// ================================================================ icons

const ICONS = {
  sword: "M6.2 3l7.6 7.6-2.2 2.2L4 5.2V3zm11.6 0H20v2.2l-7.6 7.6-2.2-2.2zM3.5 16.9l3.6-3.6 3.6 3.6-1.4 1.4-.7-.7-2.2 2.2.7.7L5.7 22l-3.6-3.6 1.4-1.4.7.7 2.2-2.2zm17 0-1.4 1.4-.7-.7-2.2 2.2.7.7-1.4 1.4-3.6-3.6 1.4-1.4.7.7 2.2-2.2-.7-.7 1.4-1.4z",
  skull: "M12 2C7 2 3.5 5.6 3.5 10.3c0 2.7 1.2 4.9 3.3 6.3V20a1 1 0 0 0 1 1h1.7v-2h1.5v2h2v-2h1.5v2h1.7a1 1 0 0 0 1-1v-3.4c2.1-1.4 3.3-3.6 3.3-6.3C20.5 5.6 17 2 12 2zm-3.3 7.3a2 2 0 1 1 0 4 2 2 0 0 1 0-4zm6.6 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM12 14.2l1.3 2.3h-2.6z",
  assist: "M12 3.5l2.4 5 5.4.6-4 3.7 1.1 5.3L12 15.4l-4.9 2.7 1.1-5.3-4-3.7 5.4-.6z",
  dragon: "M12 2c1 3.2 4.6 4.7 4.6 9.1A4.6 4.6 0 0 1 12 15.7a4.6 4.6 0 0 1-4.6-4.6c0-2.1 1.1-3.3 2-4.2.1 1.5.8 2.6 2 3 .3-3.3-.3-5.6.6-7.9zM6 17h12v2H6zm2 3h8v2H8z",
  baron: "M4 7l4 3.5L12 4l4 6.5L20 7l-1.6 11H5.6zm1.6 12.5h12.8V21H5.6z",
  eye: "M12 5C6.5 5 2.7 9.3 2 12c.7 2.7 4.5 7 10 7s9.3-4.3 10-7c-.7-2.7-4.5-7-10-7zm0 11.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9zm0-6.8a2.3 2.3 0 1 0 0 4.6 2.3 2.3 0 0 0 0-4.6z",
  tower: "M7 2h2v2h2V2h2v2h2V2h2v5l-2 2v9l2 2v2H5v-2l2-2V9L5 7V2h2zm3 9v4h4v-4z",
  crystal: "M12 2l6 7-6 13L6 9zm0 4.2L9.2 9 12 15.3 14.8 9z",
  flag: "M5 2h2v20H5zm3 1h10.5l-2.3 4 2.3 4H8z",
  dot: "M12 7a5 5 0 1 1 0 10 5 5 0 0 1 0-10z",
  play: "M8 5v14l11-7z",
  pause: "M7 5h4v14H7zm6 0h4v14h-4z",
  star: "M12 2.5l2.9 6 6.6.7-4.9 4.5 1.4 6.5L12 17l-5.9 3.2 1.4-6.5L2.6 9.2l6.6-.7z",
  film: "M4 4h16v16H4zm2 2v2h2V6zm10 0v2h2V6zM6 10v4h12v-4zm0 6v2h2v-2zm10 0v2h2v-2z",
  grid: "M4 4h7v7H4zm9 0h7v7h-7zM4 13h7v7H4zm9 0h7v7h-7z",
  cog: "M12 8.5a3.5 3.5 0 1 1 0 7 3.5 3.5 0 0 1 0-7zM10.3 2h3.4l.5 2.6 1.6.9 2.5-.9 1.7 2.9-2 1.8v1.8l2 1.8-1.7 2.9-2.5-.9-1.6.9-.5 2.6h-3.4l-.5-2.6-1.6-.9-2.5.9-1.7-2.9 2-1.8v-1.8l-2-1.8 1.7-2.9 2.5.9 1.6-.9z",
  full: "M4 4h6v2H6v4H4zm10 0h6v6h-2V6h-4zM4 14h2v4h4v2H4zm14 0h2v6h-6v-2h4z",
  larger: "M3 5h18v14H3zm2 2v10h14V7z",
  users: "M9 4a4 4 0 1 1 0 8 4 4 0 0 1 0-8zm8 1.5a3 3 0 1 1 0 6 3 3 0 0 1 0-6zM2 20c0-3.3 3.1-6 7-6s7 2.7 7 6zm15.5-6c2.8.2 4.5 2.3 4.5 6h-4.3c0-2.3-.7-4.4-2.2-5.9z",
  link: "M14 3h7v7h-2V6.4l-8.3 8.3-1.4-1.4L17.6 5H14zM5 5h6v2H7v10h10v-4h2v6H5z",
  calendar: "M7 2h2v2h6V2h2v2h3v18H4V4h3zm-1 8v10h12V10zm0-4v2h12V6z",
  chevl: "M15 5l-7 7 7 7-1.4 1.4L5.2 12l8.4-8.4z",
  chevr: "M9 5l7 7-7 7 1.4 1.4 8.4-8.4-8.4-8.4z",
  search: "M10 3a7 7 0 0 1 5.6 11.2l5.1 5.1-1.4 1.4-5.1-5.1A7 7 0 1 1 10 3zm0 2a5 5 0 1 0 0 10 5 5 0 0 0 0-10z",
  target: "M12 2a10 10 0 1 1 0 20 10 10 0 0 1 0-20zm0 2a8 8 0 1 0 0 16 8 8 0 0 0 0-16zm0 3a5 5 0 1 1 0 10 5 5 0 0 1 0-10zm0 2a3 3 0 1 0 0 6 3 3 0 0 0 0-6z",
  book: "M5 3h11a3 3 0 0 1 3 3v15H8a3 3 0 0 1-3-3zm2 2v10.2c.3-.1.6-.2 1-.2h9V6a1 1 0 0 0-1-1zm1 12a1 1 0 0 0 0 2h9v-2z",
  trend: "M3 3h2v16h16v2H3zm16.3 3.3l1.4 1.4-6.7 6.7-3-3-3.3 3.3-1.4-1.4 4.7-4.7 3 3z",
  signal: "M12 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM7.8 7.8l1.4 1.4a4 4 0 0 0 0 5.6l-1.4 1.4a6 6 0 0 1 0-8.4zm8.4 0a6 6 0 0 1 0 8.4l-1.4-1.4a4 4 0 0 0 0-5.6zM5 5l1.4 1.4a8 8 0 0 0 0 11.2L5 19A10 10 0 0 1 5 5zm14 0a10 10 0 0 1 0 14l-1.4-1.4a8 8 0 0 0 0-11.2z",
  refresh: "M12 4a8 8 0 0 1 6.9 4H16v2h6V4h-2v2.6A10 10 0 1 0 22 12h-2a8 8 0 1 1-8-8z",
  layers: "M12 2l10 5-10 5L2 7zm-7.8 8.4L12 14.3l7.8-3.9L22 11.5l-10 5-10-5zm0 4.5L12 18.8l7.8-3.9L22 16l-10 5-10-5z",
  scissors: "M6 3a3 3 0 1 1 0 6 3 3 0 0 1 0-6zm0 12a3 3 0 1 1 0 6 3 3 0 0 1 0-6zm2.2-6.3L20 18v2h-2l-9.3-8.3zM20 4v2l-6.3 5.6-1.4-1.3L18 4z",
};

function icon(name) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "ico");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", ICONS[name] || ICONS.dot);
  svg.append(path);
  return svg;
}

// ================================================================ events

const OBJECTIVES = ["dragon", "baron", "herald", "voidgrubs", "atakhan", "turret", "inhibitor"];
const hiddenTypes = ["game_start", "game_end"];
const CATEGORY_NAMES = { kills: "Kill", deaths: "Death", assists: "Assist", objectives: "Objective", marks: "Marker", others: "Other" };

/** Which filter an event belongs to. */
function category(e) {
  if (e.type === "manual") return "marks";
  const mine = ["killer", "assist", "team"].includes(e.involvement);
  if (OBJECTIVES.includes(e.type)) return mine ? "objectives" : "others";
  if (e.involvement === "killer") return "kills";
  if (e.involvement === "victim") return "deaths";
  if (e.involvement === "assist") return "assists";
  return "others";
}

const FILTERS = [
  ["kills", "Kills"], ["deaths", "Deaths"], ["assists", "Assists"],
  ["objectives", "Objectives"], ["marks", "Marks"], ["others", "Others"],
];

function loadFilters() {
  try {
    const saved = JSON.parse(localStorage.getItem("riftclip.filters") || "null");
    if (Array.isArray(saved)) return new Set(saved);
  } catch (_) { /* storage unavailable */ }
  return new Set(["kills", "deaths", "assists", "objectives", "marks"]);
}
function saveFilters() {
  try { localStorage.setItem("riftclip.filters", JSON.stringify([...state.filters])); } catch (_) { /* fine */ }
}

function visibleEvents(events) {
  return events.filter((e) => !hiddenTypes.includes(e.type) && state.filters.has(category(e)));
}

function eventKind(e) {
  const c = category(e);
  if (c === "others") return OBJECTIVES.includes(e.type) || e.type === "ace" ? "k-enemy" : "k-other";
  return { kills: "k-kill", deaths: "k-death", assists: "k-assist", objectives: "k-obj", marks: "k-mark" }[c];
}

function iconName(e) {
  switch (e.type) {
    case "manual": return "flag";
    case "dragon": return "dragon";
    case "baron": case "atakhan": return "baron";
    case "herald": case "voidgrubs": return "eye";
    case "turret": return "tower";
    case "inhibitor": return "crystal";
  }
  if (e.involvement === "victim") return "skull";
  if (e.involvement === "assist") return "assist";
  if (e.involvement === "killer") return "sword";
  if (e.type === "champion_kill" || e.type === "ace" || e.type === "multikill") return e.involvement === "enemy" ? "skull" : "sword";
  return "dot";
}

function eventBadge(e, extraClass) {
  const big = e.type === "multikill" || e.type === "baron" || e.type === "atakhan";
  return h("span", { class: `badge-ev ${eventKind(e)}${big ? " big" : ""} ${extraClass || ""}` }, icon(iconName(e)));
}

/** The most notable moment inside a clip, to label its card. */
function clipEvent(c, events) {
  const rank = (e) => (e.type === "multikill" ? 6 : e.type === "baron" || e.type === "atakhan" ? 5 : category(e) === "kills" ? 4
    : category(e) === "objectives" ? 3 : category(e) === "deaths" ? 2 : category(e) === "assists" ? 1 : 0);
  return (events || []).filter((e) => !hiddenTypes.includes(e.type) && e.rec_time >= c.start - 0.5 && e.rec_time <= c.end + 0.5)
    .sort((a, b) => rank(b) - rank(a))[0] || null;
}

function rankText(p) {
  if (!p.rank_tier) return "";
  const tier = p.rank_tier[0] + p.rank_tier.slice(1).toLowerCase();
  return tier + (p.rank_division ? " " + p.rank_division : "") + " · " + p.rank_lp + " LP";
}

// ================================================================ champion icons

const champIcons = new Map(); // champion name -> image URL, or null when there is none

/** Make sure icons for these champions are known; re-render when new ones arrive. */
function wantIcons(names) {
  const missing = [...new Set(names.filter((n) => n && !champIcons.has(n)))];
  if (!missing.length) return;
  for (const n of missing) champIcons.set(n, null); // asked for; don't ask again
  invoke("champion_icons", { names: missing }).then((found) => {
    let any = false;
    for (const [name, path] of Object.entries(found || {})) { champIcons.set(name, fileUrl(path)); any = true; }
    if (any) {
      renderMatchList();
      if (state.tab === "champselect") renderChampSelect();
      const pc = $("players-card");
      if (pc) pc.replaceWith(playersCard());
    }
  }).catch(() => {});
}

/** A round champion portrait, falling back to the first letter. */
function champIcon(name, cls) {
  const url = champIcons.get(name);
  const el = h("span", { class: "champ " + (cls || ""), title: name || "" });
  if (url) el.style.backgroundImage = `url("${url}")`;
  else el.textContent = (name || "?").slice(0, 1);
  return el;
}

// ================================================================ rank emblems

const rankIcons = new Map(); // tier ("GOLD") -> image URL, or null when there is none

function wantRanks(tiers) {
  const missing = [...new Set(tiers.filter((t) => t && !rankIcons.has(t)))];
  if (!missing.length) return;
  for (const t of missing) rankIcons.set(t, null);
  invoke("rank_icons", { tiers: missing }).then((found) => {
    let any = false;
    for (const [tier, path] of Object.entries(found || {})) { rankIcons.set(tier, fileUrl(path)); any = true; }
    if (any) {
      if (state.tab === "champselect") renderChampSelect();
      const pc = $("players-card");
      if (pc) pc.replaceWith(playersCard());
    }
  }).catch(() => {});
}

/** The client's ranked emblem for a tier, or nothing until it has loaded. */
function rankEmblem(tier) {
  const url = rankIcons.get(tier);
  if (!url) return null;
  const el = h("span", { class: "emblem", title: tier[0] + tier.slice(1).toLowerCase() });
  el.style.backgroundImage = `url("${url}")`;
  return el;
}

/** "245k" / "1.3M" for mastery points. */
const shortPoints = (n) => n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1000 ? Math.floor(n / 1000) + "k" : String(n);

/** Mastery crest and "M7 · 245k" for a player's champion; a dash when unknown. */
function masteryCell(level, points) {
  if (!level && !points) return h("span", { class: "dim" }, "—");
  const url = level ? rankIcons.get("MASTERY" + Math.min(level, 10)) : null;
  const crest = url ? h("span", { class: "crest", title: `Mastery level ${level}` }) : null;
  if (crest) crest.style.backgroundImage = `url("${url}")`;
  return h("span", { class: "rank-cell", title: `Mastery level ${level}, ${points.toLocaleString()} points` }, crest, h("span", { class: level >= 7 ? "" : "dim" }, `M${level} · ${shortPoints(points)}`));
}

/** Emblem and rank text together. */
function rankCell(tier, text) {
  return h("span", { class: "rank-cell" }, rankEmblem(tier), h("span", { class: "tier", "data-tier": tier }, text));
}

// ================================================================ state

function loadPref(key, fallback) {
  try { const v = localStorage.getItem("riftclip." + key); return v === null ? fallback : JSON.parse(v); } catch (_) { return fallback; }
}
function savePref(key, value) {
  try { localStorage.setItem("riftclip." + key, JSON.stringify(value)); } catch (_) { /* not kept */ }
}

const state = {
  tab: "matches",
  matches: [],
  selectedId: null,
  details: null,       // match_details of the selected match
  stats: null,         // match_stats of the selected match
  links: null,         // op.gg links of the selected match
  highlightsOpen: loadPref("highlightsOpen", false),
  filters: loadFilters(),
  activeClip: null,    // the clip being watched: a highlighted range of the match
  clipFile: false,     // true when that clip plays from its own file (full recording deleted)
  sel: null,           // {start, end} selection for a new clip, in match seconds
  editing: false,      // the clip-making bar is open
  clipFilter: "all",
  clipsOnlyFavorites: false,
  allClips: [],
  settings: null,
  status: { text: "", match_id: null, recording: false, since: null },
  padBefore: 12,
  padAfter: 6,
};
let video = null;      // the match player's <video>
let tl = null;         // timeline element refs
let view = "normal";   // "normal", "large" or "full"

// ================================================================ tabs & status

function showTab(tab) {
  if (view !== "normal") setView("normal");
  state.tab = tab;
  for (const b of $("tabs").children) b.classList.toggle("active", b.dataset.tab === tab);
  const shown = tab === "favorites" ? "clips" : tab;
  for (const t of ["matches", "champselect", "lines", "clips", "settings"]) $("view-" + t).hidden = t !== shown;
  if (tab === "champselect") renderChampSelect();
  if (tab === "lines") openLines();
  // A font picked in Settings but not saved is only a preview.
  if (tab !== "settings" && state.settings) applyHeadingFont(state.settings.heading_font);
  state.clipsOnlyFavorites = tab === "favorites";
  $("clips-title").textContent = tab === "favorites" ? "Favorites" : "All clips";
  if (tab !== "matches" && video) video.pause();
  if (tab === "matches") loadMatches().catch(fail);
  if (tab === "clips" || tab === "favorites") loadClips().catch(fail);
  if (tab === "settings") loadSettings().catch(fail);
}
for (const b of $("tabs").children) {
  b.addEventListener("click", () => showTab(b.dataset.tab));
  const ti = b.querySelector(".ti");
  if (ti) ti.append(icon(ti.dataset.icon));
}
$("logo-mark").append(icon("play"));

function renderCounts() {
  $("count-matches").textContent = state.matches.length || "";
  $("count-clips").textContent = state.allClips.length || "";
  const favs = state.allClips.filter((c) => c.favorite).length;
  $("count-favorites").textContent = favs || "";
}

function renderStatus() {
  const s = state.status;
  const el = $("status");
  el.classList.toggle("recording", !!s.recording);
  el.classList.toggle("ingame", !!s.match_id && !s.recording);
  let text = s.text || "";
  if (text.startsWith("Idle")) text = text.replace(/^Idle/, "Ready for the next game");
  if (s.since) text += "  ·  " + clock(Date.now() / 1000 - s.since);
  $("status-text").textContent = text;
}
async function pollStatus() {
  try {
    const before = state.status;
    state.status = await invoke("get_status");
    renderStatus();
    if (before.match_id !== state.status.match_id || before.text !== state.status.text) {
      if (state.tab === "matches") await loadMatches();
    }
  } catch (_) { /* the app is shutting down */ }
}
setInterval(() => { if (!document.hidden) pollStatus(); }, 2000);
setInterval(renderStatus, 1000);

// ================================================================ match list (sidebar)

async function loadMatches() {
  const [matches, clips] = await Promise.all([invoke("list_matches"), invoke("list_clips")]);
  state.matches = matches;
  state.allClips = clips;
  renderMatchList();
  renderCounts();
  if (state.selectedId === null && state.matches.length) {
    await selectMatch(state.matches[0].id);
  } else if (state.selectedId !== null && !state.matches.some((m) => m.id === state.selectedId)) {
    state.selectedId = null;
    state.details = null;
    renderMatchView();
  } else if (state.selectedId !== null) {
    await refreshDetails();
  } else {
    renderMatchView();
  }
}

/** A match's title: its champion, or what it is when that is unknown. */
const isTft = (m) => m.game_mode === "TFT";
const matchName = (m) => isTft(m) ? "Teamfight Tactics" : m.champion || (m.game_mode === "OUTPLAYED" ? "Outplayed" : "Unknown");

/** Which account a match was played on: the Riot ID's name part (older
 * matches may only have the in-game name), case-insensitive. */
const accountKey = (m) => (m.account || "").split("#")[0].trim().toLowerCase();

/** "Today", "Yesterday", a weekday within the last week, else a date. */
function dayLabel(unix) {
  const d = new Date(unix * 1000), today = new Date();
  const days = Math.round((new Date(today.toDateString()) - new Date(d.toDateString())) / 86400000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days > 1 && days < 7) return d.toLocaleDateString([], { weekday: "long" });
  return d.toLocaleDateString([], { month: "short", day: "numeric", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
}

function matchRow(m, withDate) {
  const live = state.status.match_id === m.id;
  const av = h("span", { class: "av" }, champIcon(m.champion, "big"), live && h("span", { class: "live" }));
  const win = m.result === "win", loss = m.result === "loss";
  // Under day headers the time is enough; grouped otherwise, say the day too.
  const time = withDate
    ? new Date(m.started_at * 1000).toLocaleDateString([], { month: "short", day: "numeric", year: new Date(m.started_at * 1000).getFullYear() === new Date().getFullYear() ? undefined : "2-digit" })
    : new Date(m.started_at * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return h("div", { class: "wl" + (m.id === state.selectedId ? " selected" : ""), onclick: () => { if (state.tab !== "matches") showTab("matches"); selectMatch(m.id).catch(fail); } },
    av,
    h("div", { class: "who" }, h("b", {}, matchName(m)), h("span", {}, live ? "Playing now" : [time, m.queue].filter(Boolean).join(" · "))),
    h("div", { class: "r num" },
      h("div", {}, isTft(m) ? "TFT" : `${m.kills}/${m.deaths}/${m.assists}`),
      h("div", { class: win ? "up" : loss ? "down" : "dim" }, win ? "▲ W" : loss ? "▼ L" : "–")));
}

// ---------------------------------------------------------------- grouping

let groupBy = loadPref("groupBy", "date");
const openGroups = new Set(loadPref("openGroups", []));

/** Totals for a set of matches: games, wins, losses, KDA ratio. */
function totals(matches) {
  const t = matches.reduce((a, m) => ({ k: a.k + m.kills, d: a.d + m.deaths, a: a.a + m.assists, w: a.w + (m.result === "win"), l: a.l + (m.result === "loss") }), { k: 0, d: 0, a: 0, w: 0, l: 0 });
  return { ...t, n: matches.length, kda: (t.k + t.a) / Math.max(1, t.d) };
}

/** Matches in collapsible sections by `keyOf`, biggest first. */
function bySection(matches, keyOf, iconOf, prefix) {
  const groups = new Map();
  for (const m of matches) {
    const k = keyOf(m);
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(m);
  }
  const selected = state.matches.find((m) => m.id === state.selectedId);
  const out = [];
  for (const [k, ms] of [...groups].sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]))) {
    const id = prefix + k;
    // Open when chosen, or when it holds the match on screen (unless closed since).
    const holdsSelected = !!selected && ms.includes(selected);
    const open = openGroups.has(id) || (holdsSelected && state.closedSelected !== id);
    const t = totals(ms);
    const record = t.w || t.l ? ` · ${t.w}W ${t.l}L` : "";
    const detail = `${t.n} game${t.n === 1 ? "" : "s"}${t.w || t.l ? `, ${t.w} won, ${t.l} lost` : ""}; ${t.k}/${t.d}/${t.a} in all (KDA ${t.kda.toFixed(2)})`;
    out.push(h("button", { class: "grp" + (open ? " open" : ""), "aria-expanded": String(!!open), title: detail, onclick: () => {
      if (open) {
        openGroups.delete(id);
        if (holdsSelected) state.closedSelected = id;
      } else {
        openGroups.add(id);
        if (state.closedSelected === id) state.closedSelected = null;
      }
      savePref("openGroups", [...openGroups]);
      renderMatchList();
    } },
      h("span", { class: "chev" }, "›"), iconOf(k), h("span", { class: "nm" }, k),
      h("span", { class: "ct num" }, `${t.n}${record} · ${t.kda.toFixed(1)} KDA`)));
    if (open) {
      const { rows, more } = firstRows(id, ms);
      out.push(...rows.map((m) => matchRow(m, true)));
      if (more > 0) out.push(moreRow(id, more));
    }
  }
  return out;
}

/** The list for the chosen grouping. */
function grouped(matches, listId = "days") {
  if (groupBy === "champion") return bySection(matches, matchName, (k) => champIcon(k === "Outplayed" || k === "Unknown" ? "" : k), "champ:");
  if (groupBy === "mode") return bySection(matches, (m) => m.queue || m.game_mode || "Other", () => null, "mode:");
  return byDay(matches, listId);
}

for (const b of $("group-by").children) {
  b.classList.toggle("active", b.dataset.group === groupBy);
  b.addEventListener("click", () => {
    groupBy = b.dataset.group;
    savePref("groupBy", groupBy);
    for (const x of $("group-by").children) x.classList.toggle("active", x === b);
    state.closedSelected = null;
    renderMatchList();
  });
}

/** Local calendar day of a time, "2026-11-30". */
function dayKey(unix) {
  const d = new Date(unix * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

// ---------------------------------------------------------------- calendar

const cal = { open: loadPref("calendarOpen", true), month: null }; // month: Date at the 1st

function renderCalendar() {
  const box = $("calendar");
  $("cal-toggle").classList.toggle("on", cal.open);
  $("cal-toggle").hidden = groupBy !== "date";
  if (!cal.open || !state.matches.length || groupBy !== "date") { box.replaceChildren(); return; }
  // Games per day, with wins and losses.
  const days = new Map();
  for (const m of state.matches) {
    const k = dayKey(m.started_at);
    const d = days.get(k) || { n: 0, w: 0, l: 0 };
    d.n++; if (m.result === "win") d.w++; else if (m.result === "loss") d.l++;
    days.set(k, d);
  }
  if (!cal.month) {
    const sel = state.matches.find((m) => m.id === state.selectedId) || state.matches[0];
    const d = new Date(sel.started_at * 1000);
    cal.month = new Date(d.getFullYear(), d.getMonth(), 1);
  }
  const y = cal.month.getFullYear(), mo = cal.month.getMonth();
  const step = (n) => { cal.month = new Date(y, mo + n, 1); renderCalendar(); };
  const monthGames = [...days.entries()].filter(([k]) => k.startsWith(`${y}-${String(mo + 1).padStart(2, "0")}`)).reduce((a, [, d]) => a + d.n, 0);
  const lead = (new Date(y, mo, 1).getDay() + 6) % 7; // Monday first
  const count = new Date(y, mo + 1, 0).getDate();
  const today = dayKey(Date.now() / 1000);
  const selDay = (() => { const m = state.matches.find((x) => x.id === state.selectedId); return m ? dayKey(m.started_at) : null; })();
  const cells = [];
  for (let i = 0; i < lead; i++) cells.push(h("span", { class: "cd blank" }));
  for (let d = 1; d <= count; d++) {
    const k = `${y}-${String(mo + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
    const g = days.get(k);
    const cls = ["cd", g ? "has" : "", g && g.w > g.l ? "up" : g && g.l > g.w ? "down" : "", k === today ? "today" : "", k === selDay ? "sel" : ""].filter(Boolean).join(" ");
    cells.push(g
      ? h("button", { class: cls, title: `${g.n} game${g.n === 1 ? "" : "s"}${g.w || g.l ? ` · ${g.w}W ${g.l}L` : ""}`, onclick: () => goToDay(k) }, String(d))
      : h("span", { class: cls }, String(d)));
  }
  box.replaceChildren(h("div", { class: "cal" },
    h("div", { class: "cal-head" },
      h("button", { class: "ghost", title: "Previous month", onclick: () => step(-1) }, icon("chevl")),
      h("span", {}, cal.month.toLocaleDateString([], { month: "long", year: "numeric" }), h("small", { class: "num" }, monthGames ? ` ${monthGames}` : "")),
      h("button", { class: "ghost", title: "Next month", onclick: () => step(1) }, icon("chevr"))),
    h("div", { class: "cal-grid" }, ...["M", "T", "W", "T", "F", "S", "S"].map((d) => h("span", { class: "cw" }, d)), ...cells)));
}

/** Show a day's games: scroll the list to it and open its latest match. */
function goToDay(key) {
  const first = state.matches.find((m) => dayKey(m.started_at) === key);
  if (!first) return;
  if (groupBy !== "date") $("group-by").querySelector('[data-group="date"]').click();
  ensureDrawn("days", state.matches, first.id);
  ensureDrawn("acct:" + accountKey(first), state.matches.filter((m) => accountKey(m) === accountKey(first)), first.id);
  // A collapsed account section hides the day: open it.
  const acct = accountKey(first);
  if (collapsedAccounts.has(acct)) { collapsedAccounts.delete(acct); savePref("collapsedAccounts", [...collapsedAccounts]); }
  if (state.tab !== "matches") showTab("matches");
  selectMatch(first.id).then(() => {
    const head = [...document.querySelectorAll(`#match-list .day[data-day="${key}"]`)].find((el) => el.nextElementSibling);
    if (head) head.scrollIntoView({ block: "start", behavior: "smooth" });
    renderCalendar();
  }).catch(fail);
}

$("cal-toggle").addEventListener("click", () => { cal.open = !cal.open; savePref("calendarOpen", cal.open); renderCalendar(); });
$("cal-toggle").querySelector(".ti").append(icon("calendar"));

/** Matches under day headers, each with that day's wins and losses. */
// ---------------------------------------------------------------- long lists in batches

/** How many rows of each list are drawn (by list id); more are added near the bottom. */
const listLimits = new Map();
const FIRST_ROWS = 150, MORE_ROWS = 300;

/** The first rows of `matches` for list `id`, ending at a day boundary, and
 * whether there are more. */
function firstRows(id, matches) {
  let n = Math.min(matches.length, listLimits.get(id) || FIRST_ROWS);
  // Finish the day, so a day is never split.
  while (n < matches.length && n > 0 && dayKey(matches[n].started_at) === dayKey(matches[n - 1].started_at)) n++;
  return { rows: matches.slice(0, n), more: matches.length - n };
}

/** A row at the end of a cut list: drawing more when it comes into view. */
function moreRow(id, more) {
  const el = h("button", { class: "more-rows", onclick: () => grow() }, `Show older (${more.toLocaleString()} more)`);
  const grow = () => {
    listLimits.set(id, (listLimits.get(id) || FIRST_ROWS) + MORE_ROWS);
    renderMatchList();
  };
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) { io.disconnect(); grow(); }
    }, { root: $("match-list"), rootMargin: "300px" });
    requestAnimationFrame(() => { if (el.isConnected) io.observe(el); });
  }
  return el;
}

/** Make sure match `id` is drawn in list `listId` (whose matches are `matches`). */
function ensureDrawn(listId, matches, matchId) {
  const i = matches.findIndex((m) => m.id === matchId);
  if (i >= (listLimits.get(listId) || FIRST_ROWS)) listLimits.set(listId, i + 50);
}

function byDay(all, listId = "days") {
  const { rows: matches, more } = firstRows(listId, all);
  const out = [];
  let day = null, head = null, w = 0, l = 0;
  const close = () => { if (head) head.lastChild.textContent = w || l ? `${w}W ${l}L` : ""; };
  for (const m of matches) {
    const label = dayLabel(m.started_at);
    if (label !== day) {
      close();
      day = label; w = 0; l = 0;
      head = h("div", { class: "day", "data-day": dayKey(m.started_at) }, h("span", {}, label), h("span", { class: "num" }));
      out.push(head);
    }
    if (m.result === "win") w++; else if (m.result === "loss") l++;
    out.push(matchRow(m));
  }
  close();
  if (more > 0) out.push(moreRow(listId, more));
  return out;
}

const collapsedAccounts = new Set(loadPref("collapsedAccounts", []));

function renderMatchList() {
  renderCalendar();
  const list = $("match-list");
  // The match on screen is always drawn, however far down it is.
  const sel = state.matches.find((m) => m.id === state.selectedId);
  if (sel) {
    ensureDrawn("days", state.matches, sel.id);
    ensureDrawn("acct:" + accountKey(sel), state.matches.filter((m) => accountKey(m) === accountKey(sel)), sel.id);
  }
  wantIcons(state.matches.map((m) => m.champion));
  if (!state.matches.length) {
    list.replaceChildren(h("div", { class: "empty", style: "padding:14px;font-size:12.5px" }, "Matches appear here after you play with Riftclip running."));
    return;
  }
  // Accounts in order of their latest match; matches without player
  // information go with the account of the match before them.
  const groups = new Map();
  for (const m of state.matches) {
    const key = accountKey(m);
    if (!groups.has(key)) groups.set(key, { name: "", matches: [] });
    const g = groups.get(key);
    if (!g.name || (!g.name.includes("#") && (m.account || "").includes("#"))) g.name = m.account || "";
    g.matches.push(m);
  }
  const named = [...groups.keys()].filter(Boolean);
  if (named.length <= 1) {
    list.replaceChildren(...grouped(state.matches));
    return;
  }
  const parts = [];
  for (const [key, g] of groups) {
    const open = !collapsedAccounts.has(key);
    const [name, tag] = (g.name || "Unknown account").split("#");
    const w = g.matches.filter((m) => m.result === "win").length, l = g.matches.filter((m) => m.result === "loss").length;
    parts.push(h("button", { class: "acct" + (open ? " open" : ""), "aria-expanded": String(open), title: g.name, onclick: () => {
      if (open) collapsedAccounts.add(key); else collapsedAccounts.delete(key);
      savePref("collapsedAccounts", [...collapsedAccounts]);
      renderMatchList();
    } }, h("span", { class: "chev" }, "›"), h("span", { class: "nm" }, name, tag ? h("i", {}, "#" + tag) : null),
      h("span", { class: "ct num" }, `${w}W ${l}L`)));
    if (open) parts.push(...grouped(g.matches, "acct:" + key));
  }
  list.replaceChildren(...parts);
}

async function loadDetails(id) {
  const [details, stats, links, par] = await Promise.all([
    invoke("match_details", { id }),
    invoke("match_stats", { matchId: id }).catch(() => null),
    invoke("opgg_links", { matchId: id }).catch(() => null),
    invoke("match_par", { matchId: id }).catch(() => null),
  ]);
  state.details = details;
  state.stats = stats;
  state.links = links;
  state.par = par;
}

async function selectMatch(id) {
  state.selectedId = id;
  state.closedSelected = null;
  state.activeClip = null;
  state.clipFile = false;
  state.sel = null;
  state.editing = false;
  await loadDetails(id);
  renderMatchList();
  renderMatchView();
}

/** Re-read the selected match without rebuilding the player (keeps playback going). */
async function refreshDetails() {
  if (state.selectedId === null) return;
  const before = state.details;
  await loadDetails(state.selectedId);
  if (state.activeClip) {
    state.activeClip = state.details.clips.find((c) => c.id === state.activeClip.id) || null;
    if (!state.activeClip) state.clipFile = false;
  }
  const sameVideo = before && video && before.match.recording_path === state.details.match.recording_path && (state.activeClip || !state.clipFile)
    && state.status.match_id !== state.details.match.id;
  if (sameVideo) {
    renderHeroInfo();
    renderClipBanner();
    renderTimeline();
    renderBelow();
  } else {
    renderMatchView();
  }
}

// ================================================================ time base
//
// Everything on the timeline is in match time (seconds into the full
// recording). Normally the player shows the full recording, so a clip is just
// a highlighted range. When the full recording has been deleted, the timeline
// still covers the whole match, but only the clips can be played: each plays
// from its own file, one after another, and the gaps between them are skipped.

function domain() {
  if (state.clipFile) {
    const lastEnd = Math.max(0, ...state.details.clips.map((c) => c.end));
    return [0, Math.max(state.details.match.duration || 0, lastEnd)];
  }
  const len = video && isFinite(video.duration) && video.duration > 0 ? video.duration : state.details ? state.details.match.duration : 0;
  return [0, len];
}
function duration() { const [a, b] = domain(); return b - a; }

/** Match time at the start of the clip file now loaded (cuts land on a keyframe a little early). */
function clipBase() {
  const c = state.activeClip;
  if (!c) return 0;
  const len = video && isFinite(video.duration) && video.duration > 0 ? video.duration : c.end - c.start;
  return Math.max(0, c.end - len);
}
function now() {
  if (!video) return 0;
  return state.clipFile ? clipBase() + video.currentTime : video.currentTime;
}

/** Clips in time order. */
function clipsInOrder() { return [...state.details.clips].sort((a, b) => a.start - b.start || a.end - b.end); }
/** The clip that shows match time `t`, preferring the one playing now. */
function clipAt(t) {
  const a = state.activeClip;
  if (a && t >= a.start - 0.5 && t <= a.end) return a;
  return clipsInOrder().find((c) => t >= c.start - 0.5 && t <= c.end) || null;
}

/** Can match time `t` be shown? Always with the full recording; only inside a clip without it. */
function playable(t) { return !!video && (!state.clipFile || !!clipAt(t)); }

function seek(t, play, clip) {
  if (!video) return;
  if (state.clipFile) {
    const c = clip || clipAt(t) || clipsInOrder().find((x) => x.start > t);
    if (!c) return;
    const at = Math.max(t, c.start);
    if (state.activeClip && state.activeClip.id === c.id) {
      video.currentTime = clamp(at - clipBase(), 0, Math.max(0, video.duration - 0.05));
      if (play) video.play().catch(() => {});
    } else {
      loadClipFile(c, at, play);
    }
    return;
  }
  const [a, b] = domain();
  video.currentTime = clamp(t - a, 0, Math.max(0, b - a - 0.05));
  if (play) video.play().catch(() => {});
}

/** Jump to a few seconds before a moment (without the full recording, not before its clip starts). */
function seekToEvent(e) {
  if (!playable(e.rec_time)) return;
  clearClipIfFull();
  seek(e.rec_time - 5, true, state.clipFile ? clipAt(e.rec_time) : null);
}

/** Without the full recording: switch the player to clip `c`, at match time `at`. */
function loadClipFile(c, at, play) {
  state.activeClip = c;
  const wasPlaying = !video.paused;
  video.src = fileUrl(c.path);
  video.addEventListener("loadedmetadata", function go() {
    video.removeEventListener("loadedmetadata", go);
    video.currentTime = clamp(at - clipBase(), 0, Math.max(0, video.duration - 0.05));
    if (play || wasPlaying) video.play().catch(() => {});
    updatePlayhead();
  });
  renderClipBanner();
  renderTimeline();
  markActiveCard();
}

/** Without the full recording: when a clip ends, the next one starts. */
function playNextClip() {
  if (!state.clipFile || !state.activeClip) return;
  const cur = state.activeClip;
  const next = clipsInOrder().find((c) => c.id !== cur.id && (c.start > cur.start || (c.start === cur.start && c.end > cur.end)));
  if (next) loadClipFile(next, next.start, true);
}

function markActiveCard() {
  document.querySelectorAll("#below .cc[data-clip]").forEach((el) => el.classList.toggle("on", !!state.activeClip && Number(el.dataset.clip) === state.activeClip.id));
}

// ================================================================ match view

function myPlayer() {
  return state.details ? state.details.players.find((p) => p.is_me) : null;
}

function renderMatchView() {
  const box = $("match-view");
  const d = state.details;
  video = null;
  tl = null;
  if (!d) {
    box.replaceChildren(h("div", { class: "empty" }, state.matches.length ? "Select a match." : "No matches yet. Play a game with Riftclip running and it will show up here."));
    return;
  }
  const m = d.match;
  const live = state.status.match_id === m.id;

  const player = h("div", { class: "player", id: "player" });
  const hero = h("div", { class: "hero", id: "hero" },
    h("div", { class: "hero-bg", style: m.thumbnail_path ? `background-image:url("${fileUrl(m.thumbnail_path)}")` : "" }),
    player,
    h("div", { class: "shade" }),
    h("div", { class: "hero-info", id: "hero-info" }),
    h("div", { class: "hero-acts" },
      !live && (m.recording_path || d.clips.length) && h("button", { onclick: () => audioSyncDialog(m.id).catch(fail) }, "Audio sync"),
      m.recording_path && h("button", { onclick: () => invoke("show_in_folder", { path: m.recording_path }).catch(fail) }, "Show file"),
      m.recording_path && !live && h("button", { class: "danger", onclick: deleteRecording }, "Delete recording"),
      !live && h("button", { class: "danger", onclick: deleteMatch }, "Delete match")),
    h("div", { id: "clip-banner" }));
  const parts = [hero];

  const firstClip = !m.recording_path && !live ? d.clips[0] : null;
  if (live) {
    player.append(h("div", { class: "poster", style: m.thumbnail_path ? `background-image:url("${fileUrl(m.thumbnail_path)}")` : "" }),
      h("div", { class: "notice" }, "This match is being played right now. The recording will be here when it ends."));
  } else if (m.recording_path || firstClip) {
    if (firstClip) { state.activeClip = firstClip; state.clipFile = true; }
    video = h("video", { src: fileUrl(m.recording_path || firstClip.path), preload: "metadata", controls: false });
    if (m.thumbnail_path) video.poster = fileUrl(m.thumbnail_path);
    video.addEventListener("click", togglePlay);
    video.addEventListener("dblclick", () => setView(view === "full" ? "normal" : "full"));
    video.addEventListener("timeupdate", () => { updatePlayhead(); stopAtClipEnd(); });
    video.addEventListener("loadedmetadata", () => { renderTimeline(); updatePlayhead(); });
    video.addEventListener("play", updatePlaying);
    video.addEventListener("ended", playNextClip);
    video.addEventListener("pause", updatePlaying);
    video.addEventListener("error", (e) => {
      // Emptied on purpose (audio sync lets go of the file): not a problem.
      if (e.target.dataset.released || !e.target.getAttribute("src")) return;
      if (!player.querySelector(".notice")) player.append(h("div", { class: "notice" }, "This video could not be loaded. The file may have been moved or deleted."));
    });
    player.append(video);
    if (firstClip) parts.push(h("div", { class: "notice-line" }, "The full recording of this match is no longer kept. Its clips play here in order; the time between them is skipped."));
    parts.push(h("div", { class: "scrub" },
      h("div", { class: "timeline", id: "timeline" }),
      h("div", { class: "transport", id: "transport" }),
      h("div", { class: "clipbar", id: "clipbar", hidden: true })));
  } else {
    player.append(h("div", { class: "poster" }), h("div", { class: "notice" }, "The full recording of this match is no longer kept. Its moments and players are below."));
  }
  parts.push(h("div", { class: "below", id: "below" }));
  box.replaceChildren(...parts);
  box.parentElement.scrollTop = 0;
  renderHeroInfo();
  if (video) {
    renderTransport();
    renderTimeline();
    renderClipBar();
  }
  renderClipBanner();
  renderBelow();
}

function renderHeroInfo() {
  const box = $("hero-info");
  if (!box || !state.details) return;
  const m = state.details.match;
  const me = myPlayer();
  const s = state.stats && state.stats.stats;
  const live = state.status.match_id === m.id;
  const result = m.result === "win" ? "Victory" : m.result === "loss" ? "Defeat" : live ? "Playing now" : "";
  const gold = s && s.gold_final !== null && s.gold_final !== undefined ? s.gold_final : null;
  const stat = (value, label, cls) => h("div", {}, h("span", { class: "v num " + (cls || "") }, value), h("small", {}, label));
  const clipCount = state.details.clips.length;
  box.replaceChildren(
    h("div", { class: "kicker" },
      result && h("span", { class: m.result === "win" ? "up" : m.result === "loss" ? "down" : "" }, result),
      result && (m.queue || m.game_mode) ? " · " : "", m.queue || m.game_mode || ""),
    h("h1", {}, matchName(m)),
    h("div", { class: "meta" }, ...[shortDate(m.started_at), clock(m.duration), `${clipCount} clip${clipCount === 1 ? "" : "s"}`]
      .flatMap((t, i) => (i ? [h("span", {}, "·"), h("span", {}, t)] : [h("span", {}, t)]))),
    h("div", { class: "hstats" },
      me && stat(`${me.kills}/${me.deaths}/${me.assists}`, "KDA"),
      s && s.cs_per_min !== null && s.cs_per_min !== undefined && stat(s.cs_per_min.toFixed(1), "CS / min"),
      gold !== null && stat(signed(gold), "Gold lead", sideClass(gold))),
    video && h("div", { class: "hbtns" },
      h("button", { class: "white", id: "hero-play", onclick: () => { clearClipIfFull(); video.play().catch(() => {}); } }, icon("play"), state.clipFile ? "Play clips" : "Play match"),
      !state.clipFile && h("button", { class: "primary", id: "make-clip", onclick: startEditing }, icon("scissors"), "Make a clip"),
      h("button", { class: "glass", title: "Full screen (F)", onclick: () => setView("full") }, icon("full"))));
}

function clearClipIfFull() {
  if (state.activeClip && !state.clipFile) clearClip();
}

// ================================================================ player size

function setView(next) {
  const wasFull = view === "full";
  view = next;
  document.body.classList.toggle("large", next !== "normal");
  document.body.classList.toggle("full", next === "full");
  if (wasFull !== (next === "full")) invoke("set_fullscreen", { fullscreen: next === "full" }).catch(() => {});
  const large = $("large-btn"), full = $("full-btn");
  if (large) large.lastChild.textContent = next === "large" ? "Smaller" : "Larger";
  if (full) full.lastChild.textContent = next === "full" ? "Exit full screen" : "Full screen";
}

function togglePlay() {
  if (!video) return;
  if (video.paused) video.play().catch(() => {}); else video.pause();
}
function updatePlaying() {
  const playing = video && !video.paused;
  const hero = $("hero");
  if (hero) hero.classList.toggle("playing", !!playing);
  const b = $("play-btn");
  if (b) b.replaceChildren(icon(playing ? "pause" : "play"), playing ? "Pause" : "Play");
}

function renderTransport() {
  const box = $("transport");
  if (!box || !video) return;
  const volume = h("input", { type: "range", min: 0, max: 1, step: 0.05, value: video.volume, title: "Volume" });
  volume.addEventListener("input", () => { video.volume = Number(volume.value); video.muted = false; });
  const speed = h("select", { title: "Playback speed" }, ...[0.25, 0.5, 1, 1.5, 2].map((s) => h("option", { value: s, selected: s === 1 }, s + "x")));
  speed.addEventListener("change", () => { video.playbackRate = Number(speed.value); });

  const counts = {};
  for (const e of state.details.events) if (!hiddenTypes.includes(e.type)) counts[category(e)] = (counts[category(e)] || 0) + 1;
  const chips = h("div", { class: "chips" }, ...FILTERS.map(([id, label]) =>
    h("button", { class: "chip " + (state.filters.has(id) ? "on" : ""), "data-filter": id, onclick: () => {
      if (state.filters.has(id)) state.filters.delete(id); else state.filters.add(id);
      saveFilters(); renderTransport(); renderTimeline(); renderBelow();
    } }, label, h("span", { class: "n" }, String(counts[id] || 0)))));

  box.replaceChildren(
    h("button", { id: "play-btn", onclick: togglePlay }, icon("play"), "Play"),
    h("span", { class: "time num", id: "time-label" }, "00:00 / 00:00"),
    volume, speed,
    h("button", { id: "large-btn", class: "ghost", onclick: () => setView(view === "large" ? "normal" : "large"), title: "Larger player (L)" }, icon("larger"), view === "large" ? "Smaller" : "Larger"),
    h("button", { id: "full-btn", class: "ghost", onclick: () => setView(view === "full" ? "normal" : "full"), title: "Full screen (F, Esc to leave)" }, icon("full"), view === "full" ? "Exit full screen" : "Full screen"),
    h("span", { class: "gap" }),
    chips);
  updatePlaying();
  updatePlayhead();
}

// ================================================================ timeline

function renderTimeline() {
  const box = $("timeline");
  if (!box || !state.details) return;
  const total = duration();
  const track = h("div", { class: "tl-track" + (state.clipFile ? " gaps" : "") });
  const progress = h("div", { class: "tl-progress" });
  const sel = h("div", { class: "tl-sel", hidden: true });
  track.append(progress, sel);

  const [lo, hi] = domain();
  const pct = (t) => (total > 0 ? clamp((t - lo) / total, 0, 1) * 100 : 0) + "%";
  const stars = [];
  for (const c of state.details.clips) {
    if (c.end < lo || c.start > hi) continue;
    const active = state.activeClip && state.activeClip.id === c.id;
    const band = h("div", { class: "tl-clip" + (active ? " active" : "") });
    band.style.left = pct(Math.max(c.start, lo));
    band.style.width = (total > 0 ? clamp((Math.min(c.end, hi) - Math.max(c.start, lo)) / total, 0, 1) * 100 : 0) + "%";
    track.append(band);
    // A star under each clip: favorite it right from the timeline.
    const star = h("button", { class: "tl-star" + (c.favorite ? " on" : ""), "aria-label": (c.favorite ? "Remove from favorites: " : "Add to favorites: ") + (c.title || "Clip"),
      onclick: (ev) => { ev.stopPropagation(); hideTip(); toggleFavorite(c, refreshAfterClipChange); } }, icon("star"));
    star.style.left = pct((Math.max(c.start, lo) + Math.min(c.end, hi)) / 2);
    star.addEventListener("mouseenter", () => {
      const r = star.getBoundingClientRect();
      showTip(`${c.title || "Clip"}  ${clock(c.start)}–${clock(c.end)}  ·  ${c.favorite ? "click to remove from favorites" : "click to add to favorites"}`, r.left + r.width / 2, r.top);
    });
    star.addEventListener("mouseleave", hideTip);
    stars.push(star);
  }

  const markers = visibleEvents(state.details.events).filter((e) => e.rec_time >= lo - 0.5 && e.rec_time <= hi + 0.5).map((e) => {
    const mk = eventBadge(e, "tl-marker" + (playable(e.rec_time) ? "" : " off"));
    mk.style.left = pct(e.rec_time);
    const note = playable(e.rec_time) ? "" : "  (not in a clip)";
    mk.addEventListener("mouseenter", () => { const r = mk.getBoundingClientRect(); showTip(`${clock(e.rec_time)}  ${e.detail}${note}`, r.left + r.width / 2, r.top); });
    mk.addEventListener("mouseleave", hideTip);
    mk.addEventListener("click", (ev) => { ev.stopPropagation(); seekToEvent(e); });
    return mk;
  });

  const playhead = h("div", { class: "tl-playhead" });
  const hStart = h("div", { class: "tl-handle", hidden: true, title: "Drag to move the clip start" });
  const hEnd = h("div", { class: "tl-handle", hidden: true, title: "Drag to move the clip end" });
  box.replaceChildren(track, ...markers, ...stars, playhead, hStart, hEnd);
  tl = { box, track, progress, sel, playhead, hStart, hEnd };

  const timeAt = (clientX) => {
    const r = track.getBoundingClientRect();
    return lo + clamp((clientX - r.left) / r.width, 0, 1) * duration();
  };
  track.addEventListener("pointerdown", (e) => {
    if (state.clipFile) { seek(timeAt(e.clientX), false); return; } // jumps to the clip there, or the next one
    track.setPointerCapture(e.pointerId);
    const move = (ev) => seek(timeAt(ev.clientX), false);
    move(e);
    const up = () => { track.removeEventListener("pointermove", move); track.removeEventListener("pointerup", up); };
    track.addEventListener("pointermove", move);
    track.addEventListener("pointerup", up);
  });
  for (const [handle, edge] of [[hStart, "start"], [hEnd, "end"]]) {
    handle.addEventListener("pointerdown", (e) => {
      e.stopPropagation();
      handle.setPointerCapture(e.pointerId);
      const move = (ev) => {
        if (!state.sel) return;
        const t = timeAt(ev.clientX);
        if (edge === "start") state.sel.start = clamp(t, 0, state.sel.end - 1);
        else state.sel.end = clamp(t, state.sel.start + 1, duration());
        seek(edge === "start" ? state.sel.start : state.sel.end, false);
        renderSelection();
      };
      const up = () => { handle.removeEventListener("pointermove", move); handle.removeEventListener("pointerup", up); };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", up);
    });
  }
  renderSelection();
  updatePlayhead();
}

function updatePlayhead() {
  if (!video) return;
  const [lo, hi] = domain();
  const total = hi - lo;
  const label = $("time-label");
  if (label) label.replaceChildren(h("b", {}, clock(now())), ` / ${clock(total)}`);
  const cursor = $("chart-cursor");
  if (cursor && state.details) {
    const len = state.details.match.duration || total;
    const x = clamp(now() / (len || 1), 0, 1) * 400;
    cursor.setAttribute("x1", x);
    cursor.setAttribute("x2", x);
  }
  if (!tl) return;
  const p = (total > 0 ? clamp((now() - lo) / total, 0, 1) * 100 : 0) + "%";
  tl.playhead.style.left = p;
  tl.progress.style.width = p;
}

// ================================================================ making a clip

function startEditing() {
  if (!video || state.clipFile) return;
  clearClipIfFull();
  state.editing = true;
  if (!state.sel) {
    const t = now();
    state.sel = { start: Math.max(0, t - state.padBefore), end: Math.min(duration() || Infinity, t + state.padAfter) };
  }
  renderClipBar();
  renderSelection();
  const title = $("clip-title");
  if (title) title.focus();
}

function stopEditing() {
  state.editing = false;
  state.sel = null;
  renderClipBar();
  renderSelection();
}

function renderClipBar() {
  const bar = $("clipbar");
  if (!bar) return;
  const open = state.editing || !!state.sel;
  bar.hidden = !open || state.clipFile;
  if (bar.hidden) return;
  const previous = bar.querySelector("#clip-title");
  const titleInput = h("input", { type: "text", id: "clip-title", placeholder: "Clip name", maxLength: 80, value: previous ? previous.value : "" });
  titleInput.addEventListener("keydown", (e) => { e.stopPropagation(); if (e.key === "Enter") saveClip(); if (e.key === "Escape") stopEditing(); });
  bar.replaceChildren(
    h("span", { class: "lbl" }, "New clip"),
    h("button", { onclick: () => setSel("start"), title: "Start the clip at the current time (I)" }, "Set start"),
    h("button", { onclick: () => setSel("end"), title: "End the clip at the current time (O)" }, "Set end"),
    h("span", { class: "sel num", id: "sel-label" }),
    titleInput,
    h("button", { class: "primary", id: "save-clip", onclick: saveClip, disabled: true }, icon("scissors"), "Save clip"),
    h("button", { class: "ghost", id: "clear-sel", onclick: stopEditing }, "Cancel"),
    h("span", { class: "hint" }, "Drag the green handles on the timeline to adjust."));
  renderSelection();
}

function setSel(edge) {
  if (!video || state.clipFile) return;
  const t = now();
  const total = duration();
  if (!state.sel) {
    state.sel = edge === "start" ? { start: t, end: Math.min(total, t + state.padBefore + state.padAfter) } : { start: Math.max(0, t - state.padBefore - state.padAfter), end: t };
  } else if (edge === "start") {
    state.sel.start = t;
    if (state.sel.end < t + 1) state.sel.end = Math.min(total, t + 10);
  } else {
    state.sel.end = t;
    if (state.sel.start > t - 1) state.sel.start = Math.max(0, t - 10);
  }
  const wasOpen = state.editing;
  state.editing = true;
  if (!wasOpen) renderClipBar();
  renderSelection();
}

function renderSelection() {
  const s = state.sel;
  const total = duration();
  const valid = !!s && !state.clipFile && s.end - s.start >= 1;
  const save = $("save-clip");
  if (save) save.disabled = !valid;
  const label = $("sel-label");
  if (label) label.textContent = s ? `${clock(s.start)} – ${clock(s.end)}  (${Math.round(s.end - s.start)} s)` : "";
  if (!tl) return;
  const show = !!s && !state.clipFile && total > 0;
  tl.sel.hidden = tl.hStart.hidden = tl.hEnd.hidden = !show;
  if (show) {
    const a = clamp(s.start / total, 0, 1) * 100, b = clamp(s.end / total, 0, 1) * 100;
    tl.sel.style.left = a + "%";
    tl.sel.style.width = b - a + "%";
    tl.hStart.style.left = a + "%";
    tl.hEnd.style.left = b + "%";
  }
}

function selectAround(e) {
  if (!video || state.clipFile) return;
  clearClipIfFull();
  const total = duration();
  state.sel = { start: Math.max(0, e.rec_time - state.padBefore), end: Math.min(total || Infinity, e.rec_time + state.padAfter) };
  state.editing = true;
  renderClipBar();
  const title = $("clip-title");
  if (title) title.value = e.detail;
  renderSelection();
  seek(state.sel.start, true);
}

async function saveClip() {
  const s = state.sel;
  if (!s || !state.details) return;
  const save = $("save-clip");
  const title = ($("clip-title").value || "").trim() || "Clip";
  save.disabled = true;
  save.lastChild.textContent = "Saving …";
  try {
    await invoke("create_clip", { matchId: state.details.match.id, start: s.start, end: s.end, title });
    toast(`Saved clip "${title}"`);
    state.sel = null;
    state.editing = false;
    $("clip-title").value = "";
    await refreshAfterClipChange();
    renderClipBar();
    renderSelection();
  } catch (e) {
    fail(e);
    save.lastChild.textContent = "Save clip";
    renderSelection();
  }
}

// ================================================================ watching a clip

function playClip(clip) {
  if (!video) return;
  const fromFile = !state.details.match.recording_path;
  state.clipFile = fromFile;
  if (fromFile) {
    loadClipFile(clip, clip.start, true);
  } else {
    state.activeClip = clip;
    seek(clip.start, true);
  }
  renderClipBanner();
  renderTimeline();
  renderBelow();
  $("match-view").parentElement.scrollTo({ top: 0, behavior: "smooth" });
}

function clearClip() {
  if (state.clipFile) return;
  state.activeClip = null;
  renderClipBanner();
  renderTimeline();
  renderBelow();
}

function stopAtClipEnd() {
  const c = state.activeClip;
  if (!c || state.clipFile || video.paused) return;
  const t = now();
  if (t >= c.end) video.pause();
  else if (t < c.start - 2) clearClip();
}

function renderClipBanner() {
  const box = $("clip-banner");
  if (!box) return;
  const c = state.activeClip;
  if (!c) { box.replaceChildren(); return; }
  box.replaceChildren(h("div", { class: "clip-banner clip-pill" },
    starButton(c, refreshAfterClipChange, true),
    h("span", {}, "Clip: ", h("b", {}, c.title || "Clip"), h("span", { class: "dim num" }, `  ${clock(c.start)} – ${clock(c.end)}`)),
    h("button", { onclick: () => playClip(c) }, "Replay clip"),
    !state.clipFile && h("button", { class: "ghost", onclick: clearClip }, "Back to full match")));
}

function starButton(c, after, inline) {
  return h("button", { class: "star" + (inline ? " inline" : "") + (c.favorite ? " on" : ""), title: c.favorite ? "Remove from favorites" : "Add to favorites",
    onclick: (ev) => { ev.stopPropagation(); toggleFavorite(c, after); } }, icon("star"));
}

async function toggleFavorite(c, after) {
  try {
    await invoke("set_favorite", { id: c.id, favorite: !c.favorite });
    c.favorite = !c.favorite;
    if (state.activeClip && state.activeClip.id === c.id) state.activeClip.favorite = c.favorite;
    const shared = state.allClips.find((x) => x.id === c.id);
    if (shared) shared.favorite = c.favorite;
    renderCounts();
    await after();
  } catch (e) { fail(e); }
}

// ================================================================ below the hero

/** Gold lead at a moment, from the samples (linear between them). */
function leadAt(t) {
  const g = state.stats && state.stats.stats.gold;
  if (!g || !g.length || t < g[0].t - 10) return null;
  if (t >= g[g.length - 1].t) return g[g.length - 1].diff;
  if (t <= g[0].t) return g[0].diff;
  for (let i = 1; i < g.length; i++) {
    if (g[i].t >= t) {
      const a = g[i - 1], b = g[i];
      return a.diff + (b.diff - a.diff) * ((t - a.t) / Math.max(0.001, b.t - a.t));
    }
  }
  return null;
}

function renderBelow() {
  const box = $("below");
  if (!box || !state.details) return;
  box.replaceChildren(...[performanceRow(), parCard(), playersCard(), highlights(), moments()].filter(Boolean));
}

function sparkline(values, current, goodWhenHigher) {
  const pts = [...values, current].filter((v) => v !== null && v !== undefined && isFinite(v));
  if (pts.length < 3) return null;
  const lo = Math.min(...pts), hi = Math.max(...pts);
  const span = hi - lo || 1;
  const xy = pts.map((v, i) => [i * 100 / (pts.length - 1), 22 - ((v - lo) / span) * 20]);
  const avg = values.reduce((a, b) => a + b, 0) / values.length;
  const good = goodWhenHigher ? current >= avg : current <= avg;
  const color = good ? "#00d395" : "#ff5b6e";
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 100 24");
  svg.setAttribute("preserveAspectRatio", "none");
  svg.setAttribute("class", "spark");
  const line = document.createElementNS(ns, "polyline");
  line.setAttribute("points", xy.map((p) => p.join(",")).join(" "));
  line.setAttribute("fill", "none");
  line.setAttribute("stroke", color);
  line.setAttribute("stroke-width", "1.6");
  line.setAttribute("vector-effect", "non-scaling-stroke");
  svg.append(line);
  return svg;
}

function kpi(label, valueText, current, history, goodWhenHigher, fmtDelta) {
  const vals = history.filter((v) => v !== null && v !== undefined && isFinite(v));
  let delta = null;
  if (vals.length && current !== null && current !== undefined) {
    const avg = vals.reduce((a, b) => a + b, 0) / vals.length;
    const diff = current - avg;
    const good = goodWhenHigher ? diff >= 0 : diff <= 0;
    delta = h("div", { class: "d num " + (Math.abs(diff) < 1e-9 ? "dim" : good ? "up" : "down") }, (diff >= 0 ? "▲ " : "▼ ") + fmtDelta(Math.abs(diff)) + " vs avg");
  }
  return h("div", { class: "kpi" },
    h("div", { class: "l" }, label),
    h("div", { class: "v num" }, valueText),
    delta || h("div", { class: "d dim" }, vals.length ? "" : "no earlier games yet"),
    current !== null && current !== undefined && sparkline(vals, current, goodWhenHigher));
}

function performanceRow() {
  const st = state.stats;
  if (!st) return null;
  const s = st.stats, hist = st.history || [];
  const pct = (v) => (v === null || v === undefined ? "—" : Math.round(v * 100) + "%");
  const perf = h("div", { class: "card" },
    h("h3", {}, "Performance", h("span", { class: "r" }, hist.length ? `vs your last ${hist.length} game${hist.length === 1 ? "" : "s"}` : "first tracked game")),
    h("div", { class: "kpis" },
      kpi("KDA ratio", s.kda_ratio.toFixed(2), s.kda_ratio, hist.map((x) => x.kda_ratio), true, (d) => d.toFixed(2)),
      kpi("CS / min", s.cs_per_min === null ? "—" : s.cs_per_min.toFixed(1), s.cs_per_min, hist.map((x) => x.cs_per_min), true, (d) => d.toFixed(1)),
      kpi("Kill share", pct(s.kill_share), s.kill_share, hist.map((x) => x.kill_share), true, (d) => Math.round(d * 100) + " pts"),
      kpi("Deaths", String(s.deaths), s.deaths, hist.map((x) => x.deaths), false, (d) => d.toFixed(1))));
  return h("div", { class: "row2" }, perf, goldChart());
}

function goldChart() {
  const s = state.stats.stats;
  const g = s.gold || [];
  const head = h("h3", {}, "Gold lead over the game",
    g.length ? h("span", { class: "r num " + sideClass(s.gold_final) }, `peak ${signedShort(s.gold_peak)} · end ${signedShort(s.gold_final)}`) : null);
  if (g.length < 2) {
    return h("div", { class: "card" }, head, h("div", { class: "chart-empty" },
      "The gold lead is recorded during games with opponents. It will show here for matches played from now on."));
  }
  const W = 400, H = 112;
  const len = state.details.match.duration || g[g.length - 1].t || 1;
  const lo = Math.min(0, ...g.map((p) => p.diff)), hi = Math.max(0, ...g.map((p) => p.diff));
  const pad = (hi - lo) * 0.12 || 500;
  const Y = (v) => H - ((v - (lo - pad)) / ((hi + pad) - (lo - pad))) * H;
  const X = (t) => clamp(t / len, 0, 1) * W;
  const zero = Y(0);
  const line = g.map((p) => `${X(p.t).toFixed(1)},${Y(p.diff).toFixed(1)}`).join(" ");
  const area = `${X(g[0].t).toFixed(1)},${zero.toFixed(1)} ${line} ${X(g[g.length - 1].t).toFixed(1)},${zero.toFixed(1)}`;
  const box = h("div", { class: "chartbox", title: "Click to jump to that moment" });
  box.innerHTML = `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" class="chart">
    <defs><clipPath id="ab"><rect x="0" y="0" width="${W}" height="${zero}"/></clipPath><clipPath id="be"><rect x="0" y="${zero}" width="${W}" height="${H}"/></clipPath>
    <linearGradient id="gp" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#00d395" stop-opacity=".45"/><stop offset="1" stop-color="#00d395" stop-opacity="0"/></linearGradient>
    <linearGradient id="gn" x1="0" y1="1" x2="0" y2="0"><stop offset="0" stop-color="#ff5b6e" stop-opacity=".45"/><stop offset="1" stop-color="#ff5b6e" stop-opacity="0"/></linearGradient></defs>
    ${[1, 2, 3].map((k) => `<line x1="0" x2="${W}" y1="${H * k / 4}" y2="${H * k / 4}" stroke="rgba(255,255,255,.05)" vector-effect="non-scaling-stroke"/>`).join("")}
    <line x1="0" x2="${W}" y1="${zero}" y2="${zero}" stroke="rgba(255,255,255,.25)" stroke-dasharray="3 4" vector-effect="non-scaling-stroke"/>
    <polygon points="${area}" fill="url(#gp)" clip-path="url(#ab)"/><polygon points="${area}" fill="url(#gn)" clip-path="url(#be)"/>
    <polyline points="${line}" fill="none" stroke="#00d395" stroke-width="2" clip-path="url(#ab)" vector-effect="non-scaling-stroke"/>
    <polyline points="${line}" fill="none" stroke="#ff5b6e" stroke-width="2" clip-path="url(#be)" vector-effect="non-scaling-stroke"/>
    <line id="chart-cursor" x1="0" x2="0" y1="0" y2="${H}" stroke="rgba(255,255,255,.55)" vector-effect="non-scaling-stroke"/></svg>`;
  box.addEventListener("click", (e) => {
    if (!video) return;
    const r = box.getBoundingClientRect();
    clearClipIfFull();
    seek(clamp((e.clientX - r.left) / r.width, 0, 1) * len, true);
  });
  box.addEventListener("mousemove", (e) => {
    const r = box.getBoundingClientRect();
    const t = clamp((e.clientX - r.left) / r.width, 0, 1) * len;
    const v = leadAt(t);
    if (v !== null) showTip(`${clock(t)}  lead ${signed(v)}`, e.clientX, r.top + 6);
  });
  box.addEventListener("mouseleave", hideTip);
  const q = (f) => clock(len * f);
  return h("div", { class: "card" }, head, box, h("div", { class: "axis num" }, h("span", {}, "00:00"), h("span", {}, q(1 / 3)), h("span", {}, q(2 / 3)), h("span", {}, clock(len))));
}

function highlights() {
  const clips = state.details.clips;
  const cards = clips.length
    ? h("div", { class: "cards" }, ...clips.map((c) => clipCard(c, {
        events: state.details.events,
        active: state.activeClip && state.activeClip.id === c.id,
        open: () => playClip(c),
        after: refreshAfterClipChange,
        sub: [clock(c.start), state.details.match.champion].filter(Boolean).join(" · "),
      })))
    : h("div", { class: "empty", style: "padding:20px" }, video && !state.clipFile ? "No clips yet. Press Make a clip, or Clip on a moment below." : "No clips for this match.");
  const box = h("div", { class: "fold" + (state.highlightsOpen ? " open" : "") });
  const head = h("button", { class: "sec fold-head", "aria-expanded": String(state.highlightsOpen), onclick: () => {
    state.highlightsOpen = !state.highlightsOpen;
    savePref("highlightsOpen", state.highlightsOpen);
    box.classList.toggle("open", state.highlightsOpen);
    head.setAttribute("aria-expanded", String(state.highlightsOpen));
    cards.hidden = !state.highlightsOpen;
  } }, h("span", { class: "chev" }, "›"), h("h2", {}, "Highlights"), h("small", {}, `${clips.length} clip${clips.length === 1 ? "" : "s"} from this match`));
  cards.hidden = !state.highlightsOpen;
  box.append(head, cards);
  return box;
}

/** A clip card for Highlights, Clips and Favorites. */
function clipCard(c, o) {
  const ev = clipEvent(c, o.events);
  const th = h("div", { class: "th" },
    ev ? h("span", { class: "ty" }, eventBadge(ev)) : null,
    starButton(c, o.after),
    c.auto && h("span", { class: "auto" }, "auto"),
    h("span", { class: "len num" }, Math.round(c.end - c.start) + " s"));
  if (c.thumbnail_path) th.style.backgroundImage = `url("${fileUrl(c.thumbnail_path)}")`;
  const stop = (fn) => (e) => { e.stopPropagation(); fn(); };
  return h("div", { class: "cc" + (o.active ? " on" : ""), "data-clip": c.id, onclick: o.open },
    th,
    h("div", { class: "m" }, h("div", { class: "nm" }, c.title || "Clip"), h("div", { class: "d num" }, o.sub)),
    h("div", { class: "acts" },
      h("button", { title: "Rename", onclick: stop(async () => {
        const name = await promptBox("Rename clip", c.title, "Rename");
        if (name) { try { await invoke("rename_clip", { id: c.id, title: name }); await o.after(); } catch (e) { fail(e); } }
      }) }, "Rename"),
      h("button", { title: "Show the file in File Explorer", onclick: stop(() => invoke("show_in_folder", { path: c.path }).catch(fail)) }, "File"),
      h("button", { class: "danger", title: "Delete this clip", onclick: stop(async () => {
        if (await confirmBox("Delete this clip?", `"${c.title || "Clip"}" and its file will be deleted. This cannot be undone.`, "Delete clip")) {
          try {
            if (state.activeClip && state.activeClip.id === c.id) { state.clipFile = false; state.activeClip = null; }
            await invoke("delete_clip", { id: c.id });
            await o.after();
          } catch (e) { fail(e); }
        }
      }) }, "Delete")));
}

function moments() {
  const d = state.details;
  const canSeek = !!video;
  const reachable = (e) => canSeek && playable(e.rec_time);
  const hasGold = state.stats && state.stats.stats.gold.length > 1;
  const events = visibleEvents(d.events);
  const rows = events.map((e) => {
    const lead = hasGold ? leadAt(e.rec_time) : null;
    const before = hasGold ? leadAt(e.rec_time - 5) : null, after = hasGold ? leadAt(e.rec_time + 15) : null;
    const swing = before !== null && after !== null ? after - before : null;
    return h("div", { class: "tx" + (reachable(e) ? " click" : " dim"), onclick: reachable(e) ? () => { seekToEvent(e); $("match-view").parentElement.scrollTo({ top: 0, behavior: "smooth" }); } : null },
      h("span", { class: "t num" }, clock(e.rec_time)),
      eventBadge(e),
      h("div", { style: "min-width:0" }, h("div", { class: "nm" }, e.detail), h("div", { class: "sub" }, CATEGORY_NAMES[category(e)])),
      h("span", { class: "lead num " + (lead === null ? "dim" : sideClass(lead)) }, lead === null ? "" : "lead " + signed(lead)),
      swing === null || Math.abs(swing) < 50
        ? h("span", { class: "pill" }, CATEGORY_NAMES[category(e)])
        : h("span", { class: "pill num " + sideClass(swing), title: "Change in the gold lead over the next 15 seconds" }, signed(swing) + " g"),
      h("span", { class: "acts" }, canSeek && !state.clipFile && h("button", { class: "ghost", title: "Make a clip of this moment", onclick: (ev) => { ev.stopPropagation(); selectAround(e); } }, "Clip")));
  });
  return h("div", { class: "card" },
    h("div", { class: "ledger-head" }, h("h3", {}, "Moments"), h("span", { class: "r" }, hasGold ? "gold lead at each moment · swing over the next 15 s" : "choose what shows with the filters under the timeline")),
    ...(rows.length ? rows : [h("div", { class: "empty", style: "padding:16px" }, "Nothing to show. Turn on more categories with the filters.")]));
}

// ---------------------------------------------------------------- par

/** A per-minute list at `m` (from minute `first`), straight between minutes. */
function perMinute(list, first, m) {
  if (!list || !list.length) return 0;
  const x = clamp(m, first, first + list.length - 1) - first, i = Math.floor(x), f = x - i;
  return list[i] + ((list[Math.min(i + 1, list.length - 1)]) - list[i]) * f;
}
function parWin(p, m, lead) {
  const worth = perMinute(p.worth, p.first_minute, m) / 1e6;
  return 1 / (1 + Math.exp(-worth * (lead - perMinute(p.par, p.first_minute, m))));
}

/** My lane lead against my champion's par, minute by minute (Summoner Select). */
function parCard() {
  const p = state.par;
  if (!p || p.reason || !p.lane.length) return null;
  const first = p.first_minute, last = first + p.par.length - 1;
  const lane = p.lane.filter(([m]) => m >= first - 0.5 && m <= last + 0.5);
  const W = 400, H = 120;
  const values = [...p.low, ...p.high, ...p.par, ...lane.map(([, d]) => d), 0];
  const lo = Math.min(...values), hi = Math.max(...values), pad = (hi - lo) * 0.08 || 300;
  const Y = (v) => H - ((v - (lo - pad)) / ((hi + pad) - (lo - pad))) * H;
  const X = (m) => ((clamp(m, first, last) - first) / (last - first)) * W;
  const line = (list) => list.map((v, i) => `${X(first + i).toFixed(1)},${Y(v).toFixed(1)}`).join(" ");
  const band = [...p.high.map((v, i) => `${X(first + i).toFixed(1)},${Y(v).toFixed(1)}`), ...p.low.map((v, i) => `${X(first + i).toFixed(1)},${Y(v).toFixed(1)}`).reverse()].join(" ");
  const mine = lane.map(([m, d]) => `${X(m).toFixed(1)},${Y(d).toFixed(1)}`).join(" ");
  const box = h("div", { class: "chartbox par-chart" });
  box.innerHTML = `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" class="chart">
    <polygon points="${band}" fill="rgba(255,255,255,.06)"/>
    <line x1="0" x2="${W}" y1="${Y(0)}" y2="${Y(0)}" stroke="rgba(255,255,255,.18)" stroke-dasharray="2 4" vector-effect="non-scaling-stroke"/>
    <polyline points="${line(p.par)}" fill="none" stroke="rgba(255,255,255,.75)" stroke-width="1.5" stroke-dasharray="6 4" vector-effect="non-scaling-stroke"/>
    <polyline points="${mine}" fill="none" stroke="#00d395" stroke-width="2" vector-effect="non-scaling-stroke"/>
    ${p.points.map((q) => `<line x1="${X(q.minute)}" x2="${X(q.minute)}" y1="${Y(q.lead)}" y2="${Y(q.lead) + 0.01}" stroke="${q.win_pct >= 50 ? "#00d395" : "#ff5b6e"}" stroke-width="8" stroke-linecap="round" vector-effect="non-scaling-stroke"/>`).join("")}</svg>`;
  box.addEventListener("mousemove", (e) => {
    const r = box.getBoundingClientRect();
    const m = first + clamp((e.clientX - r.left) / r.width, 0, 1) * (last - first);
    const near = lane.reduce((a, b) => (Math.abs(b[0] - m) < Math.abs(a[0] - m) ? b : a), lane[0]);
    const lead = near[1], par = perMinute(p.par, first, m);
    showTip(`${clock(m * 60)}  lane ${signed(lead)} · par ${signed(par)} · ${Math.round(parWin(p, m, lead) * 100)}% win chance`, e.clientX, r.top + 6);
  });
  box.addEventListener("mouseleave", hideTip);
  const chips = p.points.map((q) => h("div", { class: "par-pt" },
    h("div", { class: "l" }, `At ${q.minute}:00`),
    h("div", { class: "v num " + (q.lead >= q.par ? "up" : "down") }, `${q.win_pct.toFixed(0)}%`),
    h("div", { class: "d num" }, `lane ${signed(q.lead)} · par ${signed(q.par)}`)));
  return h("div", { class: "card" },
    h("h3", {}, "Lane vs par", h("span", { class: "r" }, `${p.champion} ${p.role}`)),
    chips.length ? h("div", { class: "par-pts" }, ...chips) : null,
    box,
    h("div", { class: "axis num" }, ...[first, (first + last) / 2, last].map((m) => h("span", {}, clock(m * 60)))),
    h("p", { class: "dim par-note" },
      "Par is the lane gold lead at which ", p.champion, " wins half its games (dashed line; the shaded band is where half its games stand). Percentages are the win chance for your lane lead with the rest of the team even. Lane lead here is item gold. Data: ",
      h("a", { href: "#", onclick: (e) => { e.preventDefault(); invoke("open_opgg", { url: p.source }).catch(fail); } }, "Summoner Select"),
      `, patch ${p.patch}, ${p.games.toLocaleString()} games.`));
}

function playersCard() {
  const d = state.details;
  wantIcons(d.players.map((p) => p.champion));
  wantRanks([...d.players.map((p) => p.rank_tier), ...d.players.filter((p) => p.mastery_level > 0).map((p) => "MASTERY" + Math.min(p.mastery_level, 10))]);
  if (!d.players.length) return h("div", { class: "card", id: "players-card" }, h("h3", {}, "Players"), h("div", { class: "empty" }, "No player information for this match."));
  const myTeam = (d.players.find((p) => p.is_me) || d.players[0]).team;
  const links = (state.links && state.links.players) || [];
  d.players.forEach((p, i) => { p.opgg = links[i] || null; });
  const ordered = [...d.players.filter((p) => p.team === myTeam), ...d.players.filter((p) => p.team !== myTeam)];
  const firstEnemy = ordered.findIndex((p) => p.team !== myTeam);
  const rows = ordered.map((p, i) => h("tr", { class: i === firstEnemy && i > 0 ? "sep" : "" },
    h("td", { class: p.is_me ? "me" : "" }, h("span", { class: "champ-cell" }, champIcon(p.champion), p.champion || "?")),
    h("td", {}, p.opgg
      ? h("a", { href: "#", class: "opgg", title: "Open on op.gg", onclick: (e) => { e.preventDefault(); invoke("open_opgg", { url: p.opgg }).catch(fail); } }, p.name)
      : p.name),
    h("td", {}, p.rank_tier ? rankCell(p.rank_tier, rankText(p)) : h("span", { class: "dim" }, "—")),
    h("td", {}, masteryCell(p.mastery_level || 0, p.mastery_points || 0)),
    h("td", { class: "numc" }, `${p.kills}/${p.deaths}/${p.assists}`),
    h("td", { class: "numc" }, String(p.cs))));
  const team = (url, label) => url && h("button", { class: "ghost", onclick: () => invoke("open_opgg", { url }).catch(fail) }, label);
  return h("div", { class: "card", id: "players-card" },
    h("h3", {}, "Players", h("span", { class: "r", style: "display:flex;gap:4px" },
      team(state.links && state.links.allies, "Your team on op.gg"),
      team(state.links && state.links.enemies, "Enemy team on op.gg"))),
    h("table", { class: "players" },
      h("tr", {}, h("th", {}, "Champion"), h("th", {}, "Player"), h("th", {}, "Rank"), h("th", {}, "Mastery"), h("th", { style: "text-align:right" }, "K/D/A"), h("th", { style: "text-align:right" }, "CS")),
      ...rows));
}

async function refreshAfterClipChange() {
  await refreshDetails();
  const [matches, clips] = await Promise.all([invoke("list_matches"), invoke("list_clips")]);
  state.matches = matches;
  state.allClips = clips;
  renderMatchList();
  renderCounts();
}

async function deleteRecording() {
  const m = state.details.match;
  if (!(await confirmBox("Delete the full recording?", "The match, its moments and its clips stay. You will no longer be able to cut new clips from it.", "Delete recording"))) return;
  try {
    if (video) { video.pause(); video.removeAttribute("src"); video.load(); }
    await invoke("delete_recording", { matchId: m.id });
    await selectMatch(m.id);
    state.matches = await invoke("list_matches");
    renderMatchList();
  } catch (e) { fail(e); }
}

async function deleteMatch() {
  const m = state.details.match;
  if (!(await confirmBox("Delete this match?", "Its recording and moments will be deleted. Clips you already have are kept in the Clips tab.", "Delete match"))) return;
  try {
    if (video) { video.pause(); video.removeAttribute("src"); video.load(); }
    await invoke("delete_match", { matchId: m.id });
    state.selectedId = null;
    state.details = null;
    await loadMatches();
  } catch (e) { fail(e); }
}

// ================================================================ keyboard

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !$("modal").hidden) { closeModal(); return; }
  if (e.key === "Escape" && view !== "normal") { setView("normal"); return; }
  if (state.tab !== "matches" || !video || !$("modal").hidden) return;
  if (["INPUT", "SELECT", "TEXTAREA"].includes(document.activeElement.tagName)) return;
  const k = e.key.toLowerCase();
  if (k === " ") { e.preventDefault(); togglePlay(); }
  else if (k === "arrowleft") { e.preventDefault(); video.currentTime = Math.max(0, video.currentTime - (e.shiftKey ? 1 : 5)); }
  else if (k === "arrowright") { e.preventDefault(); video.currentTime = Math.min(video.duration || 0, video.currentTime + (e.shiftKey ? 1 : 5)); }
  else if (k === "f") setView(view === "full" ? "normal" : "full");
  else if (k === "l") setView(view === "large" ? "normal" : "large");
  else if (k === "i") setSel("start");
  else if (k === "o") setSel("end");
});

// ================================================================ clips & favorites tabs

async function loadClips() {
  state.allClips = await invoke("list_clips");
  renderCounts();
  renderClips();
}
for (const b of $("clip-filter").children) {
  b.addEventListener("click", () => {
    state.clipFilter = b.dataset.filter;
    for (const x of $("clip-filter").children) x.classList.toggle("active", x === b);
    renderClips();
  });
}

function renderClips() {
  const grid = $("clip-grid");
  const all = state.allClips;
  const clips = all
    .filter((c) => !state.clipsOnlyFavorites || c.favorite)
    .filter((c) => state.clipFilter === "all" || (state.clipFilter === "auto") === !!c.auto);
  if (!clips.length) {
    const msg = state.clipsOnlyFavorites
      ? "No favorites yet. Star a clip to keep it here."
      : all.length ? "No clips match this filter." : "No clips yet. They appear here after a match, or when you save one from a recording.";
    grid.replaceChildren(h("div", { class: "empty", style: "grid-column:1/-1" }, msg));
    return;
  }
  const champ = Object.fromEntries(state.matches.map((m) => [m.id, m.champion]));
  // Drawn in batches: thousands of cards at once would make the tab sluggish.
  const card = (c) => clipCard(c, {
    events: null,
    open: () => openClipPlayer(c),
    after: async () => { await loadClips(); },
    sub: [champ[c.match_id], shortDate(c.created_at)].filter(Boolean).join(" · "),
  });
  const BATCH = 120;
  let shown = 0;
  const more = h("button", { class: "more-clips", onclick: () => addBatch() });
  const addBatch = () => {
    const next = clips.slice(shown, shown + BATCH);
    shown += next.length;
    more.before(...next.map(card));
    more.hidden = shown >= clips.length;
    more.textContent = `Show more (${(clips.length - shown).toLocaleString()} left)`;
  };
  grid.replaceChildren(more);
  addBatch();
}

async function openInMatch(c) {
  showTab("matches");
  await selectMatch(c.match_id);
  const clip = state.details && state.details.clips.find((x) => x.id === c.id);
  if (clip && video) {
    if (video.readyState >= 1) playClip(clip);
    else video.addEventListener("loadedmetadata", function go() { video.removeEventListener("loadedmetadata", go); playClip(clip); });
  }
}

function openClipPlayer(c) {
  const v = h("video", { src: fileUrl(c.path), controls: true, autoplay: true });
  openModal(true, v,
    h("div", { style: "display:flex;align-items:center;gap:10px;padding:0 4px" },
      starButton(c, async () => { await loadClips(); }, true),
      h("div", { style: "flex:1;min-width:0" }, h("div", { style: "font-weight:650" }, c.title || "Clip"), h("div", { class: "sub" }, dateText(c.created_at))),
      c.match_id !== null && state.matches.some((m) => m.id === c.match_id) && h("button", { title: "Watch it on the match's timeline", onclick: async () => { closeModal(); await openInMatch(c); } }, "Open in match"),
      h("button", { onclick: () => invoke("show_in_folder", { path: c.path }).catch(fail) }, "File"),
      h("button", { onclick: closeModal }, "Close")));
}

// ================================================================ champ select

const POSITION_NAMES = { top: "Top", jungle: "Jungle", middle: "Mid", bottom: "Bot", utility: "Support" };
let champSelect = null;

async function pollChampSelect() {
  try {
    const next = await invoke("get_champ_select");
    const changed = JSON.stringify(next) !== JSON.stringify(champSelect);
    champSelect = next;
    $("cs-live").hidden = !champSelect;
    if (changed && state.tab === "champselect") renderChampSelect();
  } catch (_) { /* shutting down */ }
}
setInterval(() => { if (!document.hidden) pollChampSelect(); }, 1500);

function linkButton(url, label, cls) {
  return url && h("button", { class: cls || "ghost", onclick: () => invoke("open_opgg", { url }).catch(fail) }, icon("link"), label);
}

function seatRow(seat, enemy) {
  const pos = POSITION_NAMES[seat.position] || "";
  const who = seat.hidden
    ? h("span", { class: "dim" }, "Hidden by Riot")
    : seat.opgg
      ? h("a", { href: "#", class: "opgg", onclick: (e) => { e.preventDefault(); invoke("open_opgg", { url: seat.opgg }).catch(fail); } }, seat.name)
      : h("span", { class: "dim" }, seat.name || "—");
  const portrait = champIcon(seat.champion, "cs");
  if (!seat.locked) portrait.classList.add("hover");
  return h("div", { class: "seat" + (seat.is_me ? " me" : "") + (seat.lane_opponent ? " lane" : "") },
    portrait,
    h("div", { class: "who" },
      h("div", { class: "champ-name" }, seat.champion || (enemy ? "Not picked yet" : "Picking …"), !seat.locked && seat.champion ? h("span", { class: "dim" }, " · hovering") : null),
      h("div", { class: "sub" }, [pos, seat.is_me ? "You" : null].filter(Boolean).join(" · "), pos || seat.is_me ? " · " : "", who)),
    h("div", { class: "rank" }, seat.rank ? rankCell(seat.tier, seat.rank) : h("span", { class: "dim" }, seat.hidden ? "" : "Unranked"),
      seat.rank && seat.wins ? h("div", { class: "sub num" }, seat.losses ? `${seat.wins}W ${seat.losses}L` : `${seat.wins} wins`) : null),
    h("div", { class: "links" },
      seat.lane_opponent ? h("span", { class: "pill up" }, "Lane opponent") : null,
      enemy ? linkButton(seat.matchup, "op.gg matchup") : linkButton(seat.build, "Build"),
      linkButton(seat.onetricks, enemy ? "onetricks matchup" : "onetricks")));
}

function renderChampSelect() {
  const box = $("champselect");
  const cs = champSelect;
  if (!cs) {
    box.replaceChildren(
      h("div", { class: "page-head" }, h("h1", {}, "Champ select")),
      h("div", { class: "card cs-empty" },
        h("p", {}, "Not in champ select right now."),
        h("p", { class: "dim" }, "When a champ select starts, this page fills in with both teams' picks, the ranks and op.gg profiles of every player the League client shows, and build and matchup links for your champion against each enemy pick."),
        h("p", { class: "dim" }, "Riftclip can open on this page automatically when champ select starts (Settings > Champ select).")));
    return;
  }
  wantIcons([...cs.allies, ...cs.enemies].map((s) => s.champion));
  wantRanks([...cs.allies, ...cs.enemies].map((s) => s.tier));
  const phase = { PLANNING: "Declaring picks", BAN_PICK: "Bans and picks", FINALIZATION: "Final moments" }[cs.phase] || cs.phase;
  const mine = h("div", { class: "card cs-mine" },
    champIcon(cs.my_champion, "xl"),
    h("div", { class: "who" },
      h("div", { class: "kicker" }, [POSITION_NAMES[cs.my_position], "Your pick"].filter(Boolean).join(" · ")),
      h("h2", {}, cs.my_champion || "Pick a champion")),
    h("div", { class: "links" },
      linkButton(cs.my_build, "Build on op.gg", "primary"),
      linkButton(cs.my_onetricks, "onetricks.gg")));
  const team = (title, seats, enemy, multi) => h("div", { class: "card cs-team" + (enemy ? " enemy" : "") },
    h("h3", {}, title, h("span", { class: "r" }, linkButton(multi, enemy ? "Enemy team on op.gg" : "Your team on op.gg"))),
    ...seats.map((s) => seatRow(s, enemy)));
  const anyHidden = [...cs.allies, ...cs.enemies].some((s) => s.hidden);
  box.replaceChildren(
    h("div", { class: "page-head" }, h("h1", {}, "Champ select"), h("span", { class: "pill up" }, phase)),
    mine,
    h("div", { class: "row2 cs-teams" },
      team("Your team", cs.allies, false, cs.allies_opgg),
      team("Enemy team", cs.enemies, true, cs.enemies_opgg)),
    anyHidden ? h("p", { class: "dim cs-note" }, "Riot hides some players' names in this champ select, so their profiles can't be shown. Enemy picks still appear as they're made, with matchup links.") : null);
}

// ================================================================ settings

/** Heading fonts offered in Settings > Appearance; their faces are in style.css. */
const HEADING_FONTS = [
  ["inter", "Inter (default)"],
  ["barlow", "Barlow Semi Condensed"],
  ["oswald", "Oswald"],
  ["saira", "Saira Semi Condensed"],
  ["rajdhani", "Rajdhani"],
  ["chakra", "Chakra Petch"],
  ["archivo", "Archivo Narrow"],
  ["manrope", "Manrope"],
  ["exo", "Exo 2"],
  ["titillium", "Titillium Web"],
  ["kanit", "Kanit"],
  ["bricolage", "Bricolage Grotesque"],
  ["schibsted", "Schibsted Grotesk"],
  ["redhat", "Red Hat Display"],
  ["plex", "IBM Plex Sans Condensed"],
  ["fraunces", "Fraunces"],
];

function applyHeadingFont(id) {
  const known = HEADING_FONTS.some(([f]) => f === id);
  if (!known || id === "inter") delete document.documentElement.dataset.font;
  else document.documentElement.dataset.font = id;
}

async function loadSettings() {
  const [settings, info] = await Promise.all([invoke("get_settings"), invoke("app_info")]);
  state.settings = settings;
  applyHeadingFont(settings.heading_font);
  state.padBefore = settings.auto_clips.pad_before;
  state.padAfter = settings.auto_clips.pad_after;
  renderSettings(info);
  showUpdate(lastUpdate);
}

function renderSettings(info) {
  const s = state.settings;
  const a = s.auto_clips;
  const check = (id, checked) => h("input", { type: "checkbox", id, checked });
  const num = (id, value, min, max, step) => h("input", { type: "number", id, value, min, max, step: step || 1 });
  const field = (label, hint, control, indent) => h("div", { class: "field" + (indent ? " indent" : "") },
    h("label", { class: "name", htmlFor: control.id }, label, hint && h("span", { class: "hint" }, hint)), control);
  const card = (title, ...fields) => h("div", { class: "card" }, h("h3", {}, title), ...fields);

  const fps = h("select", { id: "s-fps" }, h("option", { value: 60, selected: s.fps === 60 }, "60 fps"), h("option", { value: 30, selected: s.fps === 30 }, "30 fps"));
  $("settings-form").replaceChildren(h("div", { class: "settings-grid" },
    card("Recording",
      field("Start Riftclip when I sign in to Windows", "It waits in the tray, so games are recorded without opening it.", check("s-autostart", s.start_with_windows)),
      field("Record matches automatically", "Starts when the game has loaded and stops when it ends.", check("s-record", s.record_enabled)),
      field("Frame rate", null, fps),
      field("Video quality (Mbps)", "Higher looks better and uses more disk. 20 Mbps is about 9 GB per hour.", num("s-bitrate", s.bitrate_kbps / 1000, 1, 100, 1))),
    card("Appearance",
      field("Heading font", "Used for the champion name, page titles and section headings. Shown right away; Save keeps it.",
        h("select", { id: "s-font", onchange: (e) => applyHeadingFont(e.target.value) },
          ...HEADING_FONTS.map(([v, l]) => h("option", { value: v, selected: (s.heading_font || "inter") === v }, l))))),
    card("Champ select",
      field("Open Riftclip on the champ select page when champ select starts", "Shows both teams, ranks and op.gg profiles the client reveals, and build and matchup links.", check("s-cs-open", s.open_on_champ_select))),
    card("Automatic clips",
      field("Make clips automatically after each match", null, check("s-auto", a.enabled)),
      field("My kills", "Multikills become one clip.", check("s-kills", a.kills), true),
      field("My deaths", null, check("s-deaths", a.deaths), true),
      field("My assists", null, check("s-assists", a.assists), true),
      field("Objectives my team takes", "Dragon, Baron, Herald, turrets, inhibitors.", check("s-objectives", a.objectives), true),
      field("Seconds before the moment", null, num("s-before", a.pad_before, 0, 120)),
      field("Seconds after the moment", null, num("s-after", a.pad_after, 0, 120))),
    card("Instant replay",
      field("Show a replay when I die", "Plays muted over the game, without taking focus. The game must be in Borderless mode.", check("s-replay", s.replay.enabled)),
      field("Replay length (seconds)", "Ends 2 seconds after the death. 3 to 30.", num("s-replay-len", s.replay.length_secs, 3, 30)),
      field("Corner", null, h("select", { id: "s-replay-corner" }, ...[["top-left", "Top left"], ["top-right", "Top right"], ["bottom-left", "Bottom left"], ["bottom-right", "Bottom right"]].map(([v, l]) =>
        h("option", { value: v, selected: s.replay.corner === v }, l)))),
      field("Size", null, h("select", { id: "s-replay-size" }, ...[[22, "Small"], [30, "Medium"], [40, "Large"]].map(([v, l]) =>
        h("option", { value: v, selected: s.replay.size_pct === v }, l)))),
      field("Full screen / corner hotkey", "During a match; with no replay showing it plays the last one again.", h("input", { type: "text", id: "s-replay-full", value: s.hotkeys.replay_fullscreen })),
      field("Close replay hotkey", null, h("input", { type: "text", id: "s-replay-close", value: s.hotkeys.replay_close }))),
    card("In-game overlay",
      field("Rank panel", "Everyone's rank and wins, on the loading screen and while the key below is held.", check("s-ov-ranks", s.overlay.ranks_enabled)),
      field("Hold to show ranks", null, h("input", { type: "text", id: "s-ov-ranks-key", value: s.hotkeys.show_ranks }), true),
      field("Gold difference on the scoreboard", "While you hold Tab: item gold difference between each pair of lane opponents, and the team total.", check("s-ov-gold", s.overlay.gold_enabled)),
      field("Panel size", null, h("select", { id: "s-ov-scale" }, ...[[0.85, "Small"], [1, "Normal"], [1.25, "Large"], [1.5, "Extra large"]].map(([v, l]) =>
        h("option", { value: v, selected: Math.abs(s.overlay.scale - v) < 0.01 }, l)))),
      h("details", { class: "more" }, h("summary", {}, "Gold number positions"),
        field("Across (%)", "Horizontal centre between the two teams.", num("s-sb-x", +(s.overlay.scoreboard.x * 100).toFixed(1), 0, 100, 0.1)),
        field("First row (%)", "Height of the top-lane row, from the top of the screen.", num("s-sb-first", +(s.overlay.scoreboard.first_row * 100).toFixed(1), 0, 100, 0.1)),
        field("Row spacing (%)", null, num("s-sb-step", +(s.overlay.scoreboard.row_step * 100).toFixed(2), 0, 30, 0.01)),
        field("Team total (%)", "Height of the team total.", num("s-sb-total", +(s.overlay.scoreboard.total_y * 100).toFixed(1), 0, 100, 0.1)))),
    card("Import from Outplayed",
      h("p", { class: "dim card-note" }, "Finds every League clip Outplayed saved, on any drive, through Outplayed's own records, and moves them all into one archive folder, one match per game, so you can uninstall Outplayed. Clips imported earlier are moved there too. Other games' clips are left where they are."),
      field("Archive folder", "Where imported clips are kept, e.g. E:\\RiftclipArchive. Leave empty to keep them in Riftclip's data folder.",
        h("input", { type: "text", id: "s-archive", value: s.archive_dir || "", placeholder: (info.data_folder || "") + "\\clips", style: "width:260px" })),
      field("Also look in", "Optional: a folder with Outplayed clips its records may not know about (Outplayed's usual folder is always searched).", h("input", { type: "text", id: "s-op-folder", placeholder: "e.g. D:\\Old clips", style: "width:260px" })),
      h("div", { class: "import-row" }, h("button", { type: "button", id: "op-scan", onclick: () => outplayedScan().catch(fail) }, "Look for clips"), h("span", { id: "op-summary", class: "dim" })),
      field("Champions for imported matches", "Fills in the champion, K/D/A and the kills, deaths and assists on each timeline from Outplayed's own records (keep Outplayed installed until this is done). Anything Outplayed has no record of is looked up in your League match history if the client is open.",
        h("button", { type: "button", id: "op-fill", onclick: () => fillChampions().catch(fail) }, "Fill in champions")),
      h("div", { class: "card-note", id: "op-fill-result" })),
    card("Updates",
      field("Version", info.version ? `${info.version}${info.version_date ? " · " + new Date(info.version_date).toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" }) : ""}` : "Unknown (built without git)",
        h("button", { type: "button", id: "upd-check", disabled: !info.can_update, onclick: () => checkUpdates(true).catch(fail) }, "Check for updates")),
      h("div", { class: "card-note", id: "upd-result" }, info.can_update ? "" : "Updating from here needs the Riftclip source folder this was built from.")),
    card("Storage",
      field("Recordings folder", info.data_folder, h("button", { type: "button", id: "s-folder", onclick: () => invoke("open_data_folder").catch(fail) }, "Open folder")),
      field("Keep full recordings of the last … matches", "Older full recordings are deleted; their clips, moments and players stay. 0 keeps every recording.", num("s-keep", s.keep_recent_recordings, 0, 1000)),
      field("Also delete full recordings after (days)", "0 turns this off.", num("s-days", s.retention_days, 0, 3650)),
      field("Also keep at most (GB) of full recordings", "0 means no limit. The oldest go first.", num("s-gb", s.max_recordings_gb, 0, 100000))),
    card("Teamfight Tactics",
      field("Mark a fight", "During a TFT game. Riftclip records TFT without reading anything from the game, so fights are marked by hand.", h("input", { type: "text", id: "s-tft-fight", value: s.hotkeys.tft_fight })),
      field("Mark roll-downs and XP buys", "From your own D and F presses (TFT's default reroll and buy-XP keys), watched without taking them: three or more rerolls in a row mark a roll-down, F more than once in a row marks an XP buy. Clicking the shop's buttons is not seen.", check("s-tft-keys", s.tft_key_marks)),
      field("Frame tagged units in the shop", "Reads the five shop cards' names off the screen while a TFT game runs (Windows' text recognition; nothing is read from the game) and frames the units in Lines > Shop tags. Needs the game in Borderless mode and the overlay.", check("s-shop", s.tft_shop_highlight)),
      field("Outline the shop cards", "To line them up with your screen; turn off when they fit. Without a game: riftclip-overlay.exe --demo-shop.", check("s-shop-outline", s.tft_shop_outline), true),
      h("div", { class: "field indent stack" },
        h("label", { class: "name" }, "Shop position (% of the screen)", h("span", { class: "hint" }, "First card's left edge and top, distance between cards, card width and height. The defaults fit 16:9.")),
        h("span", { class: "shop-nums" }, [["x", "left"], ["y", "top"], ["step", "step"], ["width", "width"], ["height", "height"]].map(([k, l]) =>
          h("label", {}, l, " ", num("s-shop-" + k, ((s.tft_shop || {})[k] * 100).toFixed(2), 0, 100, 0.01))))),
      field("Riot API key", "From developer.riotgames.com, for your TFT match history and the Explorer (as tactics.tools does). A development key expires after 24 hours; a personal API key does not. Kept only in Riftclip's database on this computer.", h("input", { type: "password", id: "s-riot-key", value: s.riot_api_key || "", placeholder: "RGAPI-…", autocomplete: "off" })),
      field("Your Riot ID", null, h("input", { type: "text", id: "s-riot-id", value: s.riot_id || "", placeholder: "Name#TAG" })),
      field("Server", null, h("select", { id: "s-riot-platform" }, ["NA1", "EUW1", "EUN1", "KR", "JP1", "BR1", "LA1", "LA2", "OC1", "TR1", "RU", "ME1", "PH2", "SG2", "TH2", "TW2", "VN2"].map((p) => h("option", { value: p, selected: (s.riot_platform || "NA1") === p }, p)))),
      field("Twitch client id", "From your own application at dev.twitch.tv (Streamers: finding players' VODs with Twitch's official API).", h("input", { type: "text", id: "s-twitch-id", value: s.twitch_client_id || "", autocomplete: "off" })),
      field("Twitch client secret", null, h("input", { type: "password", id: "s-twitch-secret", value: s.twitch_client_secret || "", autocomplete: "off" })),
      field("VOD stream tool", "yt-dlp.exe or streamlink.exe, installed by you. Riftclip asks it for a VOD's video address, then ffmpeg reads single frames from each game's early stages; the broadcast is not downloaded or kept. Mind Twitch's terms for the channels you watch.", h("input", { type: "text", id: "s-stream-tool", value: s.tft_stream_tool || "", placeholder: "C:\\Tools\\yt-dlp.exe" })),
      h("div", { class: "field stack" },
        h("label", { class: "name" }, "Video layout (% of the picture)", h("span", { class: "hint" }, "Where a VOD shows the stage label, the trait panel (keep the whole list, inactive traits too: the units are worked out from it) the level above the shop, the streak badge by the gold, and where the placement shows as a game ends (left, top, width, height). The defaults fit a game that fills the picture; a streamer's layout with a camera or a smaller game needs others.")),
        [["stage", "Stage"], ["traits", "Traits"], ["level", "Level"], ["placement", "Placing"], ["streak", "Streak"], ["gold", "Gold"]].map(([k, l]) => h("span", { class: "shop-nums" }, h("b", { class: "small", style: "width:48px" }, l),
          [0, 1, 2, 3].map((i) => h("label", {}, ["left", "top", "width", "height"][i], " ", num(`s-vod-${k}-${i}`, (((s["tft_vod_" + k] || [])[i] || 0) * 100).toFixed(1), 0, 100, 0.1))))))),
    card("Hotkey and tools",
      field("Mark a moment while playing", "Adds a marker to the timeline. Examples: F9, Ctrl+F8, Alt+M.", h("input", { type: "text", id: "s-mark", value: s.hotkeys.mark })),
      field("ffmpeg location", info.ffmpeg_found ? "ffmpeg was found. Leave empty to find it automatically." : "ffmpeg was NOT found: recordings cannot be finalized or cut. Install it or enter the path to ffmpeg.exe.",
        h("input", { type: "text", id: "s-ffmpeg", value: s.ffmpeg_path || "", placeholder: "automatic" }))),
    h("div", { class: "save-bar" }, h("span", { class: "dim" }, "Recording settings apply from the next match."), h("button", { class: "primary", type: "submit" }, "Save settings"))));
}

$("settings-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const s = structuredClone(state.settings); // keeps fields this screen does not show
  const n = (id) => Number($(id).value);
  s.record_enabled = $("s-record").checked;
  s.start_with_windows = $("s-autostart").checked;
  s.open_on_champ_select = $("s-cs-open").checked;
  s.heading_font = $("s-font").value;
  s.archive_dir = $("s-archive").value.trim().replace(/^"|"$/g, "") || null;
  s.fps = n("s-fps");
  s.bitrate_kbps = Math.round(n("s-bitrate") * 1000);
  s.auto_clips = { ...s.auto_clips, enabled: $("s-auto").checked, kills: $("s-kills").checked, deaths: $("s-deaths").checked, assists: $("s-assists").checked, objectives: $("s-objectives").checked, pad_before: n("s-before"), pad_after: n("s-after") };
  s.keep_recent_recordings = Math.round(n("s-keep"));
  s.retention_days = Math.round(n("s-days"));
  s.max_recordings_gb = Math.round(n("s-gb"));
  s.hotkeys = { ...s.hotkeys, mark: $("s-mark").value.trim() || "F9",
    replay_fullscreen: $("s-replay-full").value.trim() || "F10", replay_close: $("s-replay-close").value.trim() || "F11" };
  s.hotkeys.show_ranks = $("s-ov-ranks-key").value.trim() || "F7";
  s.hotkeys.tft_fight = $("s-tft-fight").value.trim() || "F6";
  s.tft_key_marks = $("s-tft-keys").checked;
  s.riot_api_key = $("s-riot-key").value.trim();
  s.tft_shop_highlight = $("s-shop").checked;
  s.tft_shop_outline = $("s-shop-outline").checked;
  s.twitch_client_id = $("s-twitch-id").value.trim();
  s.twitch_client_secret = $("s-twitch-secret").value.trim();
  s.tft_stream_tool = $("s-stream-tool").value.trim();
  s.tft_vod_stage = [0, 1, 2, 3].map((i) => Number($(`s-vod-stage-${i}`).value) / 100);
  s.tft_vod_traits = [0, 1, 2, 3].map((i) => Number($(`s-vod-traits-${i}`).value) / 100);
  s.tft_vod_level = [0, 1, 2, 3].map((i) => Number($(`s-vod-level-${i}`).value) / 100);
  s.tft_vod_placement = [0, 1, 2, 3].map((i) => Number($(`s-vod-placement-${i}`).value) / 100);
  s.tft_vod_streak = [0, 1, 2, 3].map((i) => Number($(`s-vod-streak-${i}`).value) / 100);
  s.tft_vod_gold = [0, 1, 2, 3].map((i) => Number($(`s-vod-gold-${i}`).value) / 100);
  s.tft_shop = Object.fromEntries(["x", "y", "step", "width", "height"].map((k) => [k, Number($("s-shop-" + k).value) / 100]));
  s.riot_id = $("s-riot-id").value.trim();
  s.riot_platform = $("s-riot-platform").value;
  s.overlay = { ...s.overlay, ranks_enabled: $("s-ov-ranks").checked, gold_enabled: $("s-ov-gold").checked, scale: n("s-ov-scale"),
    scoreboard: { x: n("s-sb-x") / 100, first_row: n("s-sb-first") / 100, row_step: n("s-sb-step") / 100, total_y: n("s-sb-total") / 100 } };
  s.replay = { ...s.replay, enabled: $("s-replay").checked, length_secs: n("s-replay-len"), corner: $("s-replay-corner").value, size_pct: n("s-replay-size") };
  s.ffmpeg_path = $("s-ffmpeg").value.trim() || null;
  try {
    const warning = await invoke("save_settings", { settings: s });
    if (warning) toast(warning, true); else toast("Settings saved");
    await loadSettings();
  } catch (err) { fail(err); }
});

// ================================================================ Outplayed import

async function outplayedScan() {
  const box = $("op-summary");
  box.textContent = "Looking …";
  let sum;
  try {
    sum = await invoke("outplayed_scan", { folder: $("s-op-folder").value || null, archive: $("s-archive").value || null });
    if (state.settings) state.settings.archive_dir = $("s-archive").value.trim() || state.settings.archive_dir;
  } catch (e) { box.textContent = ""; throw e; }
  const n = (x) => x.toLocaleString();
  const total = sum.clips + sum.relocate;
  if (!total) {
    box.textContent = sum.records ? "Nothing left to import: every clip in Outplayed's records is already in the archive." : "No League clips found (and no Outplayed records).";
    return;
  }
  const day = (u) => new Date(u * 1000).toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
  const lines = [];
  if (sum.clips) lines.push(`${n(sum.clips)} clips in ${n(sum.games)} games, ${day(sum.first)} – ${day(sum.last)}, ${sum.gigabytes.toFixed(1)} GB` + (sum.drives.length ? ` on ${sum.drives.join(", ")}` : "") + (sum.records ? ", found through Outplayed's records." : "."));
  if (sum.relocate) lines.push(`${n(sum.relocate)} clips imported earlier (${sum.relocate_gigabytes.toFixed(1)} GB) will move there too.`);
  if (sum.missing) lines.push(`${n(sum.missing)} clips in Outplayed's records were not found anywhere (deleted, or on a drive that is not connected; "Also look in" can point at them).`);
  if (sum.skipped) lines.push(`${n(sum.skipped)} files could not be read and will stay.`);
  box.replaceChildren(...lines.map((l) => h("div", {}, l)),
    h("button", { type: "button", class: "primary", onclick: () => outplayedImport({ clips: total }).catch(fail) }, `Move ${n(total)} clips to ${sum.archive}`));
}

async function fillChampions() {
  const btn = $("op-fill"), out = $("op-fill-result");
  if (btn) btn.disabled = true;
  if (out) out.textContent = "Reading your match history from the League client …";
  try {
    const r = await invoke("fill_champions");
    const n = (x, one, many) => `${x.toLocaleString()} ${x === 1 ? one : many}`;
    const parts = [];
    if (r.from_outplayed) parts.push(`Filled in ${n(r.from_outplayed, "match", "matches")} from Outplayed's records (${n(r.moments, "moment", "moments")} added to timelines).`);
    if (r.filled) parts.push(`Filled in ${n(r.filled, "more match", "more matches")} from your League match history.`);
    if (r.remaining) {
      const since = r.oldest ? ` (it goes back to ${new Date(r.oldest * 1000).toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" })})` : "";
      parts.push(r.client
        ? `${n(r.remaining, "match still has", "matches still have")} no champion: Outplayed has no record of them and they are older than your match history${since} or were played on another account.`
        : `${n(r.remaining, "match still has", "matches still have")} no champion. Outplayed has no record of them; open the League client and press Fill in champions to look them up in your match history.`);
    }
    const text = parts.length ? parts.join(" ") : "Every match already has its champion.";
    if (out) out.textContent = text;
    toast(text);
    await loadMatches().catch(() => {});
  } catch (e) {
    if (out) out.textContent = "";
    throw e;
  } finally {
    if (btn) btn.disabled = false;
  }
}

async function outplayedImport(sum) {
  const bar = h("div", { class: "progress-fill" });
  const step = h("div", { class: "dim progress-step" }, "Starting …");
  const pct = h("span", { class: "num" }, "0%");
  const title = h("h3", {}, "Importing from Outplayed", h("span", { class: "r" }, pct));
  const footer = h("div", { class: "btns" });
  modalLocked = true;
  openModal(false, title, h("div", { class: "progress" }, bar), step, footer);
  const show = (p) => {
    const v = p.total ? Math.round(100 * p.done / p.total) : 100;
    bar.style.width = v + "%";
    pct.textContent = v + "%";
    const stage = p.stage === "Making thumbnails" ? "Making thumbnails (clips are already in the library)" : "Moving clips";
    step.textContent = `${stage}: ${p.done.toLocaleString()} of ${p.total.toLocaleString()}` + (p.game_start ? ` · game of ${new Date(p.game_start * 1000).toLocaleDateString([], { month: "short", day: "numeric", year: "numeric" })}` : "");
  };
  const unlisten = tauri.event ? await tauri.event.listen("import-progress", (e) => show(e.payload)).catch(() => null) : null;
  try {
    const r = await invoke("outplayed_import");
    show({ done: sum.clips, total: sum.clips, game_start: 0 });
    title.firstChild.textContent = "Import finished";
    step.textContent = `Done: ${r.clips.toLocaleString()} clips imported into ${r.matches.toLocaleString()} new matches, and everything is in the archive folder.` +
      (r.failed.length ? ` Some could not be moved and were left where they were (see riftclip.log).` : "");
  } catch (e) {
    title.firstChild.textContent = "Import stopped";
    step.textContent = String(e && e.message ? e.message : e) + " Run it again to continue; finished clips are not moved twice.";
    step.classList.add("down");
  }
  if (unlisten) unlisten();
  modalLocked = false;
  footer.replaceChildren(h("button", { class: "primary", onclick: closeModal }, "OK"));
  $("op-summary").textContent = "";
  await loadMatches().catch(() => {});
  if (state.allClips) await loadClips().catch(() => {});
  // Fill in champions straight away if the League client is open.
  fillChampions().catch(() => { const out = $("op-fill-result"); if (out) out.textContent = "Open the League client and press Fill in champions to add the champion to each imported match."; });
}

// ================================================================ updates

let lastUpdate = null;

function showUpdate(r) {
  lastUpdate = r;
  const pill = $("update-pill");
  const ok = r && r.Ok;
  pill.hidden = !(ok && ok.behind > 0);
  if (ok && ok.behind > 0) pill.textContent = `Update available (${ok.behind})`;
  const box = $("upd-result");
  if (!box) return;
  if (!r) { box.textContent = ""; return; }
  if (r.Err) { box.replaceChildren(h("span", { class: "down" }, r.Err)); return; }
  if (!ok.behind) { box.textContent = `Up to date (checked ${new Date(ok.checked_at * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}).`; return; }
  const shown = ok.changes.slice(0, 10);
  box.replaceChildren(
    h("div", { class: "upd-head" }, `${ok.behind} update${ok.behind === 1 ? "" : "s"} on ${ok.upstream}:`),
    h("ul", { class: "upd-list" }, ...shown.map((c) => h("li", {}, c.subject, h("span", { class: "dim" }, `  ${c.when}`))),
      ok.behind > shown.length ? h("li", { class: "dim" }, `and ${ok.behind - shown.length} more`) : null),
    h("button", { type: "button", class: "primary", onclick: () => installUpdate().catch(fail) }, "Update now"));
}

async function checkUpdates(now) {
  const box = $("upd-result");
  if (now && box) box.textContent = "Checking …";
  try {
    const r = now ? { Ok: await invoke("update_check") } : await invoke("update_status");
    showUpdate(r);
  } catch (e) {
    if (now) showUpdate({ Err: String(e && e.message ? e.message : e) });
  }
}

async function installUpdate() {
  const go = await confirmBox("Install the update?",
    "Riftclip closes, the new version is downloaded and built in a PowerShell window (a few minutes; you can watch it), and Riftclip starts again on its own. Recordings and settings are kept.",
    "Update now");
  if (!go) return;
  await invoke("update_install");
  toast("Updating: a PowerShell window shows the progress.");
}

$("update-pill").addEventListener("click", () => {
  showTab("settings");
  setTimeout(() => { const el = $("upd-result"); if (el) { el.scrollIntoView({ block: "center", behavior: "smooth" }); showUpdate(lastUpdate); } }, 300);
});
// The app checks in the background; pick up its result now and then.
setInterval(() => { if (!document.hidden) checkUpdates(false); }, 10 * 60 * 1000);

// ================================================================ start

window.addEventListener("focus", () => {
  if (state.tab === "matches") loadMatches().catch(fail);
  if (state.tab === "clips" || state.tab === "favorites") loadClips().catch(fail);
});

(async () => {
  try {
    const settings = await invoke("get_settings");
    applyHeadingFont(settings.heading_font);
    state.padBefore = settings.auto_clips.pad_before;
    state.padAfter = settings.auto_clips.pad_after;
  } catch (_) { /* defaults are fine */ }
  await pollStatus();
  await loadMatches().catch(fail);
  await pollChampSelect();
  checkUpdates(false);
  // Opened for champ select, or switched to it while open.
  try {
    const tab = await invoke("take_start_tab");
    if (tab) showTab(tab);
  } catch (_) { /* fine */ }
  if (tauri.event) tauri.event.listen("show-tab", (e) => showTab(e.payload)).catch(() => {});
})();
