// Telemetry UI. Talks to the Rust side through Tauri's invoke/listen.
// When opened in a normal browser (no Tauri), it runs on demo data so the UI can be previewed.

const T = window.__TAURI__;
const DEMO = !T;
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

function fmt(b) {
  b = Number(b) || 0;
  if (b >= 1024 ** 4) return (b / 1024 ** 4).toFixed(2) + " TB";
  if (b >= 1024 ** 3) return (b / 1024 ** 3).toFixed(1) + " GB";
  if (b >= 1024 ** 2) return Math.round(b / 1024 ** 2) + " MB";
  return Math.round(b / 1024) + " KB";
}

async function call(cmd, args) {
  let ch = null;
  if (CHANGE_CMDS.has(cmd) && !undoing) { try { ch = describeChange(cmd, args || {}); } catch { ch = null; } }
  const r = DEMO ? await demo(cmd, args) : await T.core.invoke(cmd, args);
  if (ch) { try { logChange(cmd, args || {}, r, ch); } catch { /* history is best effort */ } }
  return r;
}

/* ---------- change history: everything Telemetry changed, with Undo where it can be undone ---------- */
const CHANGE_CMDS = new Set(["startup_set", "privacy_set", "gaming_set", "power_plan_set", "hibernation_set", "nv_cache_set", "clean", "uninstall", "sweep", "process_end", "restore_point_create", "flush_dns"]);
const CHANGE_PAGE = { startup_set: "startup", privacy_set: "privacy", gaming_set: "gaming", power_plan_set: "power", hibernation_set: "power", nv_cache_set: "gaming" };
let undoing = false;
/** Which setting an entry changed, so only the newest change to it can be undone. */
const changeKey = (e) => (e.undo && "id" in e.undo ? `${e.cmd}:${e.undo.id}` : e.cmd);
function undoableIds(l) {
  const seen = new Set(), ok = new Set();
  for (const e of l) {
    if (!e.undo) continue;
    const k = changeKey(e);
    if (seen.has(k)) continue;
    seen.add(k);
    if (!e.undone) ok.add(String(e.id));
  }
  return ok;
}
function changeLog() {
  try { const l = JSON.parse(localStorage.getItem("changeLog") || "[]"); return Array.isArray(l) ? l : []; } catch { return []; }
}
function saveChangeLog(l) { localStorage.setItem("changeLog", JSON.stringify(l.slice(0, 100))); }
/** Plain words for a change, and the arguments that put it back (null when it can't be undone). */
function describeChange(cmd, a) {
  const onOff = (on) => (on ? "on" : "off");
  switch (cmd) {
    case "startup_set": return { text: `${startupItems.find((x) => x.id === a.id)?.name || "A startup app"} ${a.on ? "opens" : "no longer opens"} when you sign in`, undo: { id: a.id, on: !a.on } };
    // Turning a privacy setting back on writes Windows' default, not whatever was there before.
    case "privacy_set": return { text: `Privacy: "${privacy.find((x) => x.id === a.id)?.title || a.id}" turned ${onOff(a.on)}`, undo: { id: a.id, on: !a.on }, undoLabel: a.on ? null : "Back to default" };
    case "gaming_set": return { text: `Gaming: "${gaming.find((x) => x.id === a.id)?.title || a.id}" turned ${onOff(a.on)}`, undo: { id: a.id, on: !a.on } };
    case "power_plan_set": {
      const from = powerPlans.find((p) => p.active), to = powerPlans.find((p) => p.guid === a.guid);
      return { text: `Power plan set to ${to?.name || "another plan"}${from ? ` (was ${from.name})` : ""}`, undo: from ? { guid: from.guid } : null };
    }
    case "hibernation_set": return { text: `Hibernation turned ${onOff(a.on)}`, undo: { on: !a.on } };
    case "nv_cache_set": {
      const was = nvInfo?.limit_mb;
      // Telemetry only sets the sizes the NVIDIA App offers, so an old value set elsewhere can't be put back.
      const back = was != null && NV_SIZES.some((x) => x[0] === was);
      return { text: `NVIDIA shader cache cap set to ${nvLabel(a.mb)}${was != null ? ` (was ${nvLabel(was)})` : ""}`, undo: back ? { mb: was } : null };
    }
    case "clean": return { text: "Cleaned junk files", undo: null };
    case "uninstall": return { text: `Ran ${programs.find((p) => p.id === a.id)?.name || "a program"}'s uninstaller`, undo: null };
    case "sweep": return { text: `Removed the leftover folder of ${programs.find((p) => p.id === a.id)?.name || "a program"}`, undo: null };
    case "process_end": return { text: `Ended ${a.name}`, undo: null };
    case "restore_point_create": return { text: "Made a restore point", undo: null };
    case "flush_dns": return { text: "Fixed DNS (cleared Windows' address cache)", undo: null };
  }
  return null;
}
function logChange(cmd, a, r, ch) {
  // A switch that didn't take isn't a change.
  if (typeof r === "boolean" && "on" in a && r !== a.on) return;
  if (cmd === "hibernation_set" && r && r.on !== a.on) return;
  if (cmd === "flush_dns" && !r) return;
  let text = ch.text;
  if (cmd === "clean" && r?.freed_items) text = `Cleaned ${fmt(r.freed_items)} of junk files`;
  if (cmd === "sweep" && r?.freed) text += ` (${fmt(r.freed)})`;
  const l = changeLog();
  l.unshift({ id: Date.now() + Math.random(), when: Date.now() / 1000, cmd, text, undo: ch.undo, undoLabel: ch.undoLabel || null, page: CHANGE_PAGE[cmd] || null });
  saveChangeLog(l);
  if (currentPage === "settings") renderChanges();
}
function renderChanges() {
  const l = changeLog(), can = undoableIds(l);
  const action = (e) => e.undone ? '<span class="badge good">Undone</span>'
    : !e.undo ? '<span class="muted small">Can\'t be undone</span>'
    : can.has(String(e.id)) ? `<button class="btn ghost small" data-undo="${e.id}">${esc(e.undoLabel || "Undo")}</button>`
    : '<span class="muted small">Changed again later</span>';
  $("#ch-body").innerHTML = l.length
    ? l.slice(0, 40).map((e) => `<div class="pb-row"><div><div>${esc(e.text)}</div><div class="muted small">${esc(when(e.when))}</div></div>
      <div>${action(e)}</div></div>`).join("")
    : '<div class="muted small">Nothing yet. Every change Telemetry makes shows up here.</div>';
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-undo]");
  if (!b) return;
  const l = changeLog(), entry = l.find((x) => String(x.id) === b.dataset.undo);
  if (!entry?.undo || entry.undone || !undoableIds(l).has(String(entry.id))) return;
  b.disabled = true;
  undoing = true;
  try {
    const r = await call(entry.cmd, entry.undo);
    if (typeof r === "boolean" && "on" in entry.undo && r !== entry.undo.on) throw new Error("Windows didn't take that change.");
    if (entry.cmd === "hibernation_set" && r && typeof r === "object" && "on" in r && r.on !== entry.undo.on) throw new Error("Windows didn't take that change.");
    entry.undone = true;
    saveChangeLog(l);
    if (entry.page) loaded[entry.page] = false; // that page reloads next time
    if (entry.cmd === "power_plan_set") powerPlans = r || powerPlans;
    if (entry.cmd === "nv_cache_set") nvInfo = r || nvInfo;
    toast("Undone");
    renderHealth();
  } catch (err) { toast(String(err)); }
  undoing = false;
  renderChanges();
});

function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.classList.remove("hidden");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => t.classList.add("hidden"), 2600);
}

// yes = null hides the main button (for "just so you know" boxes).
function confirmBox(title, body, yes = "Yes", { no = "Cancel", wide = false } = {}) {
  return new Promise((resolve) => {
    $("#modal-title").textContent = title;
    $("#modal-body").innerHTML = body;
    $("#modal-yes").textContent = yes || "";
    $("#modal-yes").classList.toggle("hidden", !yes);
    $("#modal-no").textContent = no;
    $(".modal-box").classList.toggle("wide", wide);
    $("#modal").classList.remove("hidden");
    const done = (v) => { $("#modal").classList.add("hidden"); resolve(v); };
    $("#modal-yes").onclick = () => done(true);
    $("#modal-no").onclick = () => done(false);
  });
}

/* ---------- settings (saved on this PC) ---------- */
const SETTINGS_DEFAULT = { simple: false, start: "overview", units: "C", autoUpdate: true, hidden: [] };
let settings = (() => {
  try { return { ...SETTINGS_DEFAULT, ...JSON.parse(localStorage.getItem("settings") || "{}") }; } catch { return { ...SETTINGS_DEFAULT }; }
})();
function saveSettings() { localStorage.setItem("settings", JSON.stringify(settings)); }
/** A temperature in the chosen unit, from Celsius. */
// RAM makers often show up as JEDEC codes ("80CE" is Samsung).
const RAM_MAKERS = { "80ce": "Samsung", "ce00": "Samsung", "80ad": "SK Hynix", "ad00": "SK Hynix", "802c": "Micron", "2c00": "Micron", "859b": "Crucial", "04cd": "G.Skill", "029e": "Corsair", "0198": "Kingston", "04f1": "TeamGroup", "8551": "Qimonda" };
function ramMaker(m) {
  const t = String(m || "").trim(), k = t.toLowerCase();
  if (!k || /unknown|undefined|^0+$/.test(k)) return "";
  if (RAM_MAKERS[k]) return RAM_MAKERS[k];
  for (const [w, n] of [["samsung", "Samsung"], ["hynix", "SK Hynix"], ["micron", "Micron"], ["crucial", "Crucial"], ["kingston", "Kingston"], ["corsair", "Corsair"], ["skill", "G.Skill"]]) if (k.includes(w)) return n;
  return t;
}
/** What differs between the RAM sticks: [] when they match (or there's only one). */
function ramMix(ram) {
  if (ram.length < 2) return [];
  const diff = (f) => new Set(ram.map(f).filter(Boolean)).size > 1;
  const out = [];
  if (diff((r) => ramMaker(r.maker))) out.push("brands");
  if (diff((r) => r.size)) out.push("sizes");
  if (diff((r) => r.speed)) out.push("rated speeds");
  if (!out.length && diff((r) => String(r.part || "").trim().toUpperCase())) out.push("models");
  return out;
}
const andList = (a) => (a.length < 2 ? a.join("") : a.slice(0, -1).join(", ") + " and " + a[a.length - 1]);
const deg = (c) => (settings.units === "F" ? Math.round(c * 9 / 5 + 32) + "°F" : Math.round(c) + "°C");

/* ---------- navigation: groups in the sidebar, tabs inside each group ---------- */
const GROUPS = [
  { id: "overview", label: "Overview", pages: [["overview", "Overview"]] },
  { id: "space", label: "Free up space", pages: [["clean", "Clean"], ["space", "Space map"], ["uninstall", "Uninstall"]] },
  { id: "speed", label: "Speed up", pages: [["startup", "Startup apps"], ["procs", "Processes"], ["updates", "App updates"]] },
  { id: "health", label: "Health", pages: [["problems", "Problems"], ["windows", "Windows and security"], ["drives", "Drives"]] },
  { id: "hardware", label: "Hardware", pages: [["specs", "Specs"], ["sensors", "Sensors"]] },
  { id: "internet", label: "Internet", pages: [["speed", "Speed test"]] },
  { id: "tweaks", label: "Tweaks", pages: [["privacy", "Privacy"], ["gaming", "Gaming"], ["power", "Power"]] },
  { id: "settings", label: "Settings", pages: [["settings", "Settings"]] },
];
// Pages hidden by Simple view.
const ADVANCED = new Set(["procs", "sensors", "space", "gaming", "power"]);
// Old page names that links still use.
const ALIASES = { tweaks: "privacy" };
const visiblePages = (g) => g.pages.filter(([p]) => !(settings.simple && ADVANCED.has(p)));
const groupOf = (page) => GROUPS.find((g) => g.pages.some(([p]) => p === page));
const lastInGroup = {};
let currentPage = "overview";
function renderNav() {
  $("#nav").innerHTML = GROUPS.filter((g) => visiblePages(g).length).map((g) =>
    `${g.id === "settings" ? '<div class="nav-gap"></div>' : ""}<button class="nav" data-group="${g.id}"><span class="dot"></span>${esc(g.label)}</button>`).join("");
  markNav();
}
function markNav() {
  const g = groupOf(currentPage);
  $$(".nav[data-group]").forEach((n) => n.classList.toggle("active", n.dataset.group === g?.id));
  const pages = g ? visiblePages(g) : [];
  $("#tabs").classList.toggle("hidden", pages.length < 2);
  $("#tabs").innerHTML = pages.map(([p, l]) => `<button class="tab ${p === currentPage ? "active" : ""}" data-tab="${p}">${esc(l)}</button>`).join("");
  markWorking();
}
// Pages with something running show a pulsing dot on their group and tab.
const working = new Set();
function setWorking(page, on) { on ? working.add(page) : working.delete(page); markWorking(); }
function markWorking() {
  $$(".nav[data-group]").forEach((n) => n.classList.toggle("working", GROUPS.find((g) => g.id === n.dataset.group).pages.some(([p]) => working.has(p))));
  $$("#tabs [data-tab]").forEach((t) => t.classList.toggle("working", working.has(t.dataset.tab)));
}
$("#nav").addEventListener("click", (e) => {
  const n = e.target.closest("[data-group]");
  if (!n) return;
  const g = GROUPS.find((x) => x.id === n.dataset.group);
  const vis = visiblePages(g).map(([p]) => p);
  go(vis.includes(lastInGroup[g.id]) ? lastInGroup[g.id] : vis[0]);
});
$("#tabs").addEventListener("click", (e) => {
  const t = e.target.closest("[data-tab]");
  if (t) go(t.dataset.tab);
});

const loaded = {};
function go(page) {
  page = ALIASES[page] || page;
  if (!groupOf(page)) page = "overview";
  currentPage = page;
  lastInGroup[groupOf(page).id] = page;
  markNav();
  $$(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + page));
  $("main").scrollTop = 0;
  if (page === "drives" && !loaded.drives) { loaded.drives = true; renderDrives(); }
  if (page === "specs" && !loaded.specs) { loaded.specs = true; renderSpecs(); }
  if (page === "space" && !loaded.space) { loaded.space = true; renderSpaceStart(); }
  if (page === "uninstall" && !loaded.uninstall) { loaded.uninstall = true; loadPrograms(); }
  if (page === "startup" && !loaded.startup) { loaded.startup = true; loadStartup(); }
  if (page === "procs") startProcs(); else stopProcs();
  if (page === "sensors") startSensors(); else stopSensors();
  if (page === "windows" && !loaded.windows) { loaded.windows = true; loadWin(); }
  if (page === "problems" && !loaded.problems) { loaded.problems = true; loadProblems(); }
  if (page === "updates" && !loaded.updates) { loaded.updates = true; checkUpdates(); }
  if (page === "speed" && !loaded.speed) { loaded.speed = true; showLastSpeed(); loadConnection(); }
  if (page === "privacy" && !loaded.privacy) { loaded.privacy = true; loadPrivacy(); }
  if (page === "gaming" && !loaded.gaming) { loaded.gaming = true; loadGaming(); loadNvCache(); checkAccount(); }
  if (page === "power" && !loaded.power) { loaded.power = true; loadPower(); loadHib(); loadWake(); }
  if (page === "settings") renderSettings();
  if (page === "space" && spaceView) drawMap();
  if (page === "clean") checkAccount();
}
document.addEventListener("click", (e) => {
  const g = e.target.closest("[data-goto]");
  if (g) go(g.dataset.goto);
});

/* ---------- shared data (loaded once) ---------- */
let specsP, drivesP;
const getSpecs = () => (specsP ??= call("specs"));
const getDrives = () => (drivesP ??= call("drives"));

/* ---------- old downloads (only lists) ---------- */
const KIND_NOTE = { installer: "Installer", archive: "Zip or archive", "disk image": "Disk image", video: "Video", file: "File" };
$("#od-go").onclick = async () => {
  const b = $("#od-go");
  b.disabled = true; b.textContent = "Looking...";
  let r = null;
  try { r = await call("old_downloads"); } catch (e) { toast(String(e)); }
  b.disabled = false; b.textContent = "Look again";
  if (!r) { $("#od-body").innerHTML = '<div class="muted" style="margin-top:10px">Couldn\'t find your Downloads folder.</div>'; return; }
  if (!r.files.length) { $("#od-body").innerHTML = '<div class="muted" style="margin-top:10px">Nothing big and old in Downloads. Tidy.</div>'; return; }
  $("#od-body").innerHTML = `<div class="cta-title" style="margin-top:12px">${fmt(r.total)} in ${r.files.length === 40 ? "40+" : r.files.length} old ${r.files.length === 1 ? "file" : "files"}</div>
    <div class="muted small">In ${esc(r.folder)}. Biggest first.</div>
    <div style="margin-top:8px">${r.files.map((f) => `<div class="pb-row"><div><div>${esc(f.name)}</div><div class="muted small">${KIND_NOTE[f.kind] || "File"} · ${fmt(f.size)} · last changed ${ago(f.modified)}</div></div>
      <button class="btn ghost small" data-reveal="${esc(f.path)}">Open in Explorer</button></div>`).join("")}</div>`;
};

/* ---------- game clips and recordings (only lists) ---------- */
$("#rc-go").onclick = async () => {
  const b = $("#rc-go");
  b.disabled = true; b.textContent = "Looking...";
  let r = null;
  try { r = await call("recordings"); } catch (e) { toast(String(e)); }
  b.disabled = false; b.textContent = "Look again";
  if (!r || !r.count) { $("#rc-body").innerHTML = '<div class="muted" style="margin-top:10px">No clips or recordings found in your Videos folder.</div>'; return; }
  const src = r.sources.map((x) => `<div class="pb-row"><div><div class="pn">${esc(x.name)}</div><div class="muted small">${x.count} ${x.count === 1 ? "video" : "videos"} · ${fmt(x.size)} · oldest from ${esc(ago(x.oldest))}</div></div>
    <button class="btn ghost small" data-reveal="${esc(x.path)}">Open folder</button></div>`).join("");
  const big = r.clips.slice(0, 10).map((f) => `<div class="pb-row"><div><div>${esc(f.name)}</div><div class="muted small">${esc(f.source)} · ${fmt(f.size)} · ${esc(ago(f.modified))}</div></div>
    <button class="btn ghost small" data-reveal="${esc(f.path)}">Open in Explorer</button></div>`).join("");
  $("#rc-body").innerHTML = `<div class="cta-title" style="margin-top:12px">${fmt(r.total)} in ${num(r.count)} ${r.count === 1 ? "video" : "videos"}</div>
    <div class="muted small">To free space, delete clips you don't need in Explorer or in the app that made them. Deleting in Explorer sends them to the Recycle Bin, so empty it after.</div>
    <div style="margin-top:8px">${src}</div>
    <div class="card-title" style="margin-top:16px">Biggest videos</div>${big}`;
};

/* ---------- space trend: one free-space reading per drive per day, kept locally ---------- */
const DAY_MS = 864e5;
function spaceLog() {
  try { const l = JSON.parse(localStorage.getItem("spaceLog") || "{}"); return l && typeof l === "object" ? l : {}; } catch { return {}; }
}
function recordSpace(drives) {
  const log = spaceLog(), today = Math.floor(Date.now() / DAY_MS);
  if (DEMO && !log["C:"]) log["C:"] = Array.from({ length: 30 }, (_, i) => [today - 30 + i, 58 * 1024 ** 3 + (30 - i) * 0.5 * 1024 ** 3]);
  for (const d of drives) {
    const pts = (log[d.letter] || []).filter((p) => p[0] !== today && p[0] > today - 120);
    pts.push([today, d.free]);
    log[d.letter] = pts;
  }
  try { localStorage.setItem("spaceLog", JSON.stringify(log)); } catch { /* storage full: skip */ }
}
/** How fast a drive is filling, from the last 60 days of readings. Null until there's a week of data. */
function spaceTrend(letter, free) {
  const today = Math.floor(Date.now() / DAY_MS);
  const pts = (spaceLog()[letter] || []).filter((p) => p[0] > today - 60);
  if (pts.length < 4 || pts[pts.length - 1][0] - pts[0][0] < 7) return null;
  const n = pts.length, mx = pts.reduce((a, p) => a + p[0], 0) / n, my = pts.reduce((a, p) => a + p[1], 0) / n;
  const den = pts.reduce((a, p) => a + (p[0] - mx) ** 2, 0);
  if (!den) return null;
  const slope = pts.reduce((a, p) => a + (p[0] - mx) * (p[1] - my), 0) / den; // bytes per day
  const week = -slope * 7;
  if (week < 1024 ** 3) return null; // less than 1 GB a week: nothing worth saying
  const days = free / -slope;
  const when = days < 14 ? `about ${Math.max(1, Math.round(days))} days` : days < 90 ? `about ${Math.round(days / 7)} weeks` : days < 730 ? `about ${Math.round(days / 30)} months` : "";
  return { days, text: `Filling up by about ${fmt(week)} a week${when ? `, full in ${when} at this rate` : ""}.` };
}

/* ---------- overview ---------- */
async function renderOverview() {
  const ov = (ovData = await call("overview"));
  recordSpace(ov.drives || []);
  renderHealth();
  $("#ov-drives").innerHTML = (ov.drives || []).map((d) => {
    const used = d.total - d.free;
    const pct = d.total ? (used / d.total) * 100 : 0;
    const cls = pct > 92 ? "bad" : pct > 80 ? "warn" : "";
    const tr = spaceTrend(d.letter, d.free);
    return `<div class="drive-row">
      <div class="top"><span><span class="letter">${esc(d.letter)}</span> <span class="muted">${fmt(used)} used of ${fmt(d.total)}</span></span><span>${fmt(d.free)} free</span></div>
      <div class="meter ${cls}"><div style="width:${pct.toFixed(1)}%"></div></div>
      ${tr ? `<div class="muted small" style="margin-top:6px">${esc(tr.text)}</div>` : ""}</div>`;
  }).join("") || '<div class="muted">No drives found</div>';

  getSpecs().then((s) => {
    if (!s) return;
    const ramTotal = (s.ram || []).reduce((a, r) => a + (r.size || 0), 0) || s.computer?.ram;
    const gpus = (s.gpu || []).map((g) => g.name).join(", ");
    $("#ov-hello").textContent = `${s.computer?.name || "This PC"}, up for ${hours(s.os?.bootedHours)}`;
    $("#ov-pc").innerHTML = kv([
      ["CPU", s.cpu?.name], ["GPU", gpus], ["RAM", fmt(ramTotal)],
      ["Board", [s.board?.maker, s.board?.model].filter(Boolean).join(" ")], ["Windows", s.os?.name],
    ]);
  });

  getDrives().then((ds) => {
    ds = arr(ds);
    $("#ov-health").innerHTML = ds.map((d) => {
      const h = healthOf(d);
      return `<div class="health-chip" data-goto="drives"><span class="pct ${h.cls}">${h.label}</span>
        <div><div>${esc(d.name)}</div><div class="muted small">${esc(kind(d))}${d.temp ? " · " + deg(d.temp) : ""}</div></div></div>`;
    }).join("") || '<div class="muted">Could not read drive health</div>';
  });
}
$("#ov-scan").onclick = () => { go("clean"); startScan(); };

function kv(rows) {
  return rows.filter((r) => r[1]).map(([k, v]) => `<div class="k">${esc(k)}</div><div class="v" title="${esc(v)}">${esc(v)}</div>`).join("");
}
function hours(h) {
  h = Number(h) || 0;
  if (h < 48) return h + " hours";
  return Math.round(h / 24) + " days";
}
const arr = (x) => (Array.isArray(x) ? x : x ? [x] : []);

/* ---------- clean ---------- */
let scanData = null;
function show(id) {
  ["#clean-start", "#clean-scanning", "#clean-results", "#clean-running", "#clean-done"].forEach((s) => $(s).classList.toggle("hidden", s !== id));
}

async function startScan() {
  show("#clean-scanning");
  try {
    scanData = await call("scan");
    renderResults();
    renderHealth();
    show("#clean-results");
  } catch (e) {
    show("#clean-start");
    toast("Scan failed: " + e);
  }
}
$("#clean-scan").onclick = startScan;
$("#clean-rescan").onclick = startScan;
$("#done-again").onclick = startScan;

function renderResults() {
  const { items, groups } = scanData;
  const byGroup = groups.map((g) => ({ ...g, items: items.filter((i) => i.group === g.name).sort((a, b) => b.size - a.size) })).filter((g) => g.items.length);
  byGroup.sort((a, b) => sum(b.items) - sum(a.items));
  $("#clean-groups").innerHTML = byGroup.length ? byGroup.map((g, gi) => `
    <div class="card group" data-g="${gi}">
      <div class="group-head">
        <span class="chev">›</span>
        <input type="checkbox" class="gcheck" checked />
        <div class="group-name">${esc(g.name)}<div class="group-note">${esc(g.note)}</div></div>
        <div class="group-size" data-gsize>${fmt(sum(g.items))}</div>
      </div>
      <div class="group-items">${g.items.map((i) => `
        <label class="item">
          <input type="checkbox" class="icheck" data-id="${esc(i.id)}" data-size="${i.size}" checked />
          <div class="item-label">${esc(i.label)}<div class="item-path" title="${esc(i.path)}">${esc(i.path)}</div></div>
          <div class="item-size">${fmt(i.size)}</div>
        </label>`).join("")}</div>
    </div>`).join("") : '<div class="card empty"><div class="cta-title">Spotless</div><div class="muted">Nothing worth clearing right now.</div></div>';

  $$(".group").forEach((g) => {
    $(".group-head", g).onclick = (e) => { if (!e.target.classList.contains("gcheck")) g.classList.toggle("open"); };
    $(".gcheck", g).onchange = (e) => { $$(".icheck", g).forEach((c) => (c.checked = e.target.checked)); update(); };
    $$(".icheck", g).forEach((c) => (c.onchange = update));
  });

  const ex = [];
  if (scanData.open_apps.length) {
    ex.push(extra("x-apps", "Close open apps first", `${scanData.open_apps.map((a) => a.name).filter((v, i, s) => s.indexOf(v) === i).join(", ")} ${scanData.open_apps.length === 1 ? "is" : "are"} open, so ${scanData.open_apps.length === 1 ? "its" : "their"} caches can't be fully cleared. Save your stuff in them first.`, true));
  }
  if (scanData.recycle_bin > 10 * 1024 * 1024) ex.push(extra("x-bin", `Empty the Recycle Bin (${fmt(scanData.recycle_bin)})`, "Anything in it is gone for good.", false));
  if (scanData.hiberfil > 1024 ** 3) ex.push(extra("x-hib", `Turn off hibernation (${fmt(scanData.hiberfil)})`, "Deletes hiberfil.sys. You lose Hibernate and Fast Startup, which most people never notice.", false));
  ex.push(extra("x-dism", "Clean up old Windows update files", "Uses Windows' own DISM tool. Safe and can free several GB, but takes 5 to 20 minutes.", false));
  $("#clean-extras").innerHTML = ex.join("") + (scanData.windows_old ? '<div class="note">An old Windows install (C:\\Windows.old) is on this PC. Remove it in Settings > System > Storage > Temporary files > Previous Windows installation.</div>' : "");
  $$("#clean-extras input").forEach((c) => (c.onchange = update));
  update();
}
const sum = (list) => list.reduce((a, i) => a + i.size, 0);
function extra(id, title, text, on) {
  return `<label class="extra"><input type="checkbox" id="${id}" ${on ? "checked" : ""} /><div class="extra-text"><div class="extra-title">${esc(title)}</div><div class="muted small">${esc(text)}</div></div></label>`;
}
const checked = (id) => !!$("#" + id)?.checked;

function update() {
  let total = 0;
  $$(".group").forEach((g) => {
    const boxes = $$(".icheck", g);
    const on = boxes.filter((b) => b.checked);
    const gc = $(".gcheck", g);
    gc.checked = on.length === boxes.length;
    gc.indeterminate = on.length > 0 && on.length < boxes.length;
    on.forEach((b) => (total += Number(b.dataset.size)));
  });
  if (checked("x-bin")) total += scanData.recycle_bin;
  if (checked("x-hib")) total += scanData.hiberfil;
  $("#sel-total").textContent = fmt(total) + (checked("x-dism") ? " + Windows cleanup" : "");
  $("#clean-go").disabled = total === 0 && !checked("x-dism");
}

$("#clean-go").onclick = async () => {
  const ids = $$(".icheck").filter((c) => c.checked).map((c) => c.dataset.id);
  const req = { ids, recycle_bin: checked("x-bin"), hibernation: checked("x-hib"), dism: checked("x-dism"), close_apps: checked("x-apps") };
  const lines = [`Clear <b>${$("#sel-total").textContent}</b> from ${ids.length} places?`];
  if (req.close_apps) lines.push("Open apps will be closed first.");
  if (req.recycle_bin) lines.push("The Recycle Bin will be emptied for good.");
  if (req.dism) lines.push("Windows cleanup can take up to 20 minutes.");
  if (!(await confirmBox("Ready to clean", lines.join("<br>"), "Clean"))) return;

  show("#clean-running");
  $("#clean-log").innerHTML = "";
  $("#clean-bar").style.width = "0%";
  let unlisten = null;
  if (!DEMO) {
    unlisten = await T.event.listen("clean-progress", (e) => onProgress(e.payload));
  }
  try {
    const res = await call("clean", { req });
    renderDone(res, req);
    scanData = null; // junk was cleared, so the health score stops counting it
  } catch (e) {
    toast("Cleaning stopped: " + e);
    show("#clean-results");
  } finally {
    if (unlisten) unlisten();
    drivesP = null;
    renderOverview();
  }
};

function onProgress(p) {
  $("#clean-bar").style.width = (p.total ? (p.step / p.total) * 100 : 100) + "%";
  $("#clean-now").textContent = p.done ? "Finishing up" : p.label;
  if (p.freed > 0) {
    $("#clean-log").insertAdjacentHTML("afterbegin", `<div class="log-row"><span>${esc(p.label)}</span><span>+${fmt(p.freed)}</span></div>`);
  }
}

function renderDone(res, req) {
  const gained = Math.max(0, res.free_after - res.free_before);
  $("#done-freed").textContent = "+" + fmt(gained);
  $("#done-detail").textContent = `Free space on C: went from ${fmt(res.free_before)} to ${fmt(res.free_after)}.`;
  $("#done-log").innerHTML = res.log.filter(([, b]) => b > 0).sort((a, b) => b[1] - a[1]).map(([l, b]) => `<div class="log-row"><span>${esc(l)}</span><span>+${fmt(b)}</span></div>`).join("");
  const nv = req.ids.some((i) => /NVIDIA\\DXCache/i.test(i));
  $("#done-tip").innerHTML = nv
    ? 'Tip: stop the NVIDIA shader cache from growing this big again. <button class="btn ghost small" data-goto="tweaks">Set a size cap</button>'
    : "Some space may only show up after a restart.";
  show("#clean-done");
}

/* ---------- drives ---------- */
function kind(d) {
  const bus = (d.bus || "").toUpperCase();
  const media = (d.media || "").toUpperCase();
  if (bus === "NVME") return "NVMe SSD";
  if (media === "SSD") return bus === "USB" ? "USB SSD" : "SATA SSD";
  if (media === "HDD") return bus === "USB" ? "USB hard drive" : "Hard drive";
  return bus === "USB" ? "USB drive" : d.media || "Drive";
}
function healthOf(d) {
  if (typeof d.wear === "number") {
    const pct = Math.max(0, 100 - d.wear);
    return { pct, label: pct + "%", cls: pct >= 80 ? "good" : pct >= 50 ? "warn" : "bad" };
  }
  const h = (d.health || "").toLowerCase();
  if (h === "healthy") return { pct: null, label: "OK", cls: "good" };
  if (h === "warning") return { pct: null, label: "Warn", cls: "warn" };
  if (h === "unhealthy") return { pct: null, label: "Bad", cls: "bad" };
  return { pct: null, label: "?", cls: "" };
}
function tempCls(t, nvme) {
  if (!t) return "";
  const hot = nvme ? 70 : 55, warm = nvme ? 60 : 45;
  return t >= hot ? "bad" : t >= warm ? "warn" : "good";
}
function age(hrs) {
  if (hrs == null) return null;
  if (hrs < 48) return hrs + " hours";
  const days = Math.round(hrs / 24);
  return days < 730 ? days + " days" : (hrs / 8766).toFixed(1) + " years";
}

async function renderDrives() {
  const ds = arr(await getDrives());
  if (!ds.length) {
    $("#drives-list").innerHTML = '<div class="card muted">Could not read drive health. Make sure Telemetry is running as administrator.</div>';
    return;
  }
  $("#drives-list").innerHTML = ds.map((d) => {
    const h = healthOf(d);
    const nvme = (d.bus || "").toUpperCase() === "NVME";
    const ssd = nvme || (d.media || "").toUpperCase() === "SSD";
    const statusCls = (d.health || "").toLowerCase() === "healthy" ? "good" : (d.health || "").toLowerCase() === "warning" ? "warn" : "bad";
    const stats = [
      ["Temperature", d.temp ? `<span class="${tempCls(d.temp, nvme)}">${deg(d.temp)}</span>${d.tempMax ? ` <span class="muted small">max ${deg(d.tempMax)}</span>` : ""}` : "Not reported"],
      ["Powered on", age(d.hours) || "Not reported"],
      ["Read errors", d.readErrors ?? "Not reported"],
      ["Write errors", d.writeErrors ?? "Not reported"],
      ["Capacity", fmt(d.size)],
      ["Drive letters", (d.letters || []).join(" ") || "None"],
      ["Firmware", esc(d.firmware) || "Unknown"],
      ["Connection", esc(d.bus) || "Unknown"],
    ];
    const letters = d.letters || [];
    const trimBtns = ssd ? letters.map((l) => `<button class="btn ghost small" data-trim="${esc(l)}" title="Tells the SSD which blocks are free, which keeps it fast">TRIM ${esc(l)}</button>`).join("") : "";
    const benchBtns = letters.map((l) => `<button class="btn ghost small" data-bench="${esc(l)}" data-dname="${esc(d.name)}">Test speed ${esc(l)}</button>`).join("");
    const trim = letters.length ? `<div class="bench-box" id="bench-${esc(letters[0][0])}">${benchHtml(lastBench(d.name))}</div><div class="row-gap end">${benchBtns}${trimBtns}</div>` : "";
    return `<div class="card">
      <div class="drive-head"><div><div class="drive-name">${esc(d.name)}</div><div class="muted small">${esc(kind(d))}</div></div>
        <span class="badge ${statusCls}">${esc(d.health || "Unknown")}</span></div>
      <div class="health-big"><span class="pct ${h.cls}">${h.label}</span><span class="muted">${h.pct != null ? "life left" : "health status"}</span></div>
      ${h.pct != null ? `<div class="meter ${h.cls === "good" ? "" : h.cls}"><div style="width:${h.pct}%"></div></div>` : ""}
      <div class="stats">${stats.map(([k, v]) => `<div class="stat"><div class="k">${k}</div><div class="v">${v}</div></div>`).join("")}</div>
      ${trim}
    </div>`;
  }).join("");
  $$("[data-trim]").forEach((b) => (b.onclick = async () => {
    b.disabled = true;
    b.textContent = "Trimming...";
    try { await call("trim", { letter: b.dataset.trim }); toast(`TRIM sent to ${b.dataset.trim}`); }
    catch (e) { toast("TRIM failed: " + e); }
    b.disabled = false;
    b.textContent = "TRIM " + b.dataset.trim;
  }));
}

/* ---------- specs ---------- */
let specsText = "";
async function renderSpecs() {
  const s = await getSpecs();
  if (!s) { $("#specs-body").innerHTML = '<div class="card muted">Could not read hardware info.</div>'; return; }
  const ram = arr(s.ram);
  const ramTotal = ram.reduce((a, r) => a + (r.size || 0), 0) || s.computer?.ram;
  const gpus = arr(s.gpu);
  const cards = [];
  const card = (title, main, rows, extraHtml = "") => cards.push(`<div class="card"><div class="card-title">${title}</div><div class="spec-main">${esc(main)}</div><div class="kv">${kv(rows)}</div>${extraHtml}</div>`);
  const screens = await getDisplays();
  card("Processor", s.cpu?.name, [["Cores", s.cpu?.cores], ["Threads", s.cpu?.threads], ["Max clock", s.cpu?.maxMhz ? (s.cpu.maxMhz / 1000).toFixed(2) + " GHz" : ""], ["Socket", s.cpu?.socket]]);
  gpus.forEach((g, i) => card(gpus.length > 1 ? `Graphics ${i + 1}` : "Graphics", g.name, [["Video memory", g.vram ? fmt(g.vram) : ""], ["Driver", g.driver], ["Driver date", g.driverDate ? `${g.driverDate} (${driverAge(g.driverDate)})` : ""], ["Display", g.width && !screens.length ? `${g.width} x ${g.height} @ ${g.hz} Hz` : ""]]));
  const sticks = ram.map((r) => `<div class="stick"><span>${esc(r.slot)}</span><span>${fmt(r.size)} · ${esc(r.configured || r.speed)} MT/s</span><span class="muted">${esc(ramMaker(r.maker) || r.maker)} ${esc(r.part)}</span></div>`).join("");
  const rated = Math.max(...ram.map((r) => r.speed || 0), 0);
  const running = Math.max(...ram.map((r) => r.configured || 0), 0);
  const xmpNote = rated && running && running < rated ? `<div class="note">Your RAM is rated for ${rated} MT/s but running at ${running}. Turning on XMP/EXPO in the BIOS could give you free speed.</div>` : "";
  screens.forEach((d, i) => {
    const slow = lowHz(d);
    const note = slow ? `<div class="note">This screen can run at <b>${d.max_hz} Hz</b> but is set to ${d.hz} Hz. Games and even the mouse feel much smoother at ${d.max_hz}. Pick it under Advanced display, Choose a refresh rate.<div class="ws-actions"><button class="btn primary small" data-openwin="display">Open display settings</button></div></div>` : "";
    card(screens.length > 1 ? `Screen ${i + 1}${d.primary ? " (main)" : ""}` : "Screen", d.name, [["Resolution", `${d.width} x ${d.height}`], ["Refresh rate", `${d.hz} Hz${d.max_hz > d.hz ? ` (can do ${d.max_hz} Hz)` : ""}`]], note);
  });
  const mix = ramMix(ram);
  const mixNote = mix.length ? `<div class="note">Your RAM sticks don't match: different ${andList(mix)}. Mixed sticks often can't run at their full speed together and can cause random crashes or blue screens. For a stable PC, use one matched kit (sticks bought together in one box). If you keep these, leave XMP/EXPO off.</div>` : "";
  card("Memory", fmt(ramTotal), [["Sticks", `${ram.length}${s.ramSlots ? " of " + s.ramSlots + " slots" : ""}`], ["Speed", running ? running + " MT/s" : ""]], `<div class="ram-sticks">${sticks}</div>${mixNote}${mix.length ? "" : xmpNote}`);
  card("Motherboard", [s.board?.maker, s.board?.model].filter(Boolean).join(" "), [["BIOS", s.bios?.version], ["BIOS date", s.bios?.date]]);
  card("Windows", s.os?.name, [["Version", s.os?.version], ["Build", s.os?.build], ["Installed", s.os?.installed], ["Uptime", hours(s.os?.bootedHours)]]);
  card("Computer", s.computer?.name, [["Maker", s.computer?.maker], ["Model", s.computer?.model]]);
  const bat = await getBattery().catch(() => null);
  for (const b of bat?.batteries || []) {
    const [cls, verdict] = b.health >= 80 ? ["good", "Healthy"] : b.health >= 60 ? ["warn", "Worn, but fine"] : ["bad", "Worn out. Consider a new battery."];
    const meter = `<div class="meter ${cls === "good" ? "" : cls}" style="margin-top:12px"><div style="width:${b.health}%"></div></div>
      <div class="muted small" style="margin-top:8px">It holds ${b.health}% of the charge it held when new, so a full charge lasts about ${b.health}% as long. ${cls === "good" ? "" : "Batteries wear with use; that's normal."}</div>`;
    card("Battery", `${b.health}% health, ${verdict.toLowerCase()}`, [["Now", bat.charge != null ? `${bat.charge}%${bat.plugged_in ? ", plugged in" : ""}` : ""], ["Holds", `${(b.full / 1000).toFixed(1)} of ${(b.design / 1000).toFixed(1)} Wh`], ["Charge cycles", b.cycles ?? ""], ["Model", [b.maker, b.name].filter(Boolean).join(" ")]], meter);
  }
  $("#specs-body").innerHTML = cards.join("");

  specsText = [
    `CPU: ${s.cpu?.name} (${s.cpu?.cores} cores / ${s.cpu?.threads} threads)`,
    ...gpus.map((g) => `GPU: ${g.name}${g.vram ? " " + fmt(g.vram) : ""} (driver ${g.driver}${g.driverDate ? ", " + g.driverDate : ""})`),
    ...screens.map((d) => `Screen: ${d.name} ${d.width} x ${d.height} @ ${d.hz} Hz${d.max_hz > d.hz ? ` (can do ${d.max_hz})` : ""}`),
    `RAM: ${fmt(ramTotal)} (${ram.length} sticks @ ${running || rated} MT/s)`,
    `Motherboard: ${[s.board?.maker, s.board?.model].filter(Boolean).join(" ")} (BIOS ${s.bios?.version})`,
    `OS: ${s.os?.name} build ${s.os?.build}`,
    ...(bat?.batteries || []).map((b) => `Battery: ${b.health}% health (${b.cycles ?? "?"} cycles)`),
  ].join("\n");
}
$("#specs-copy").onclick = async () => {
  if (!specsText) await renderSpecs();
  try { await navigator.clipboard.writeText(specsText); toast("Specs copied"); } catch { toast("Could not copy"); }
};

/* ---------- space map ---------- */
let spaceRoot = "";   // like "C:\"
let spaceView = null; // the folder on screen
let spaceSummary = null;
const num = (n) => Number(n || 0).toLocaleString("en-US");

function spaceShow(id) {
  ["#sp-start", "#sp-scanning", "#sp-results"].forEach((s) => $(s).classList.toggle("hidden", s !== id));
  $("#dp-card").classList.toggle("hidden", id !== "#sp-start");
  $("#od-card").classList.toggle("hidden", id !== "#sp-start");
  $("#rc-card").classList.toggle("hidden", id !== "#sp-start");
  $("#sp-new").classList.toggle("hidden", id !== "#sp-results");
}

async function renderSpaceStart() {
  spaceShow("#sp-start");
  const ov = await call("overview");
  $("#sp-drives").innerHTML = (ov.drives || []).map((d) => {
    const used = d.total - d.free;
    const pct = d.total ? (used / d.total) * 100 : 0;
    const cls = pct > 92 ? "bad" : pct > 80 ? "warn" : "";
    return `<button class="drive-btn" data-drive="${esc(d.letter)}">
      <div class="top"><span class="letter">${esc(d.letter)}</span><span class="muted small">${fmt(used)} used of ${fmt(d.total)}</span></div>
      <div class="meter ${cls}"><div style="width:${pct.toFixed(1)}%"></div></div></button>`;
  }).join("") || '<div class="muted">No drives found</div>';
  $$("[data-drive]").forEach((b) => (b.onclick = () => scanSpace(b.dataset.drive)));
}
$("#sp-new").onclick = renderSpaceStart;

function spaceProgress(p) {
  $("#sp-count").textContent = `${num(p.files)} files · ${fmt(p.bytes)}`;
  $("#sp-current").textContent = p.current || "";
}

async function scanSpace(drive) {
  spaceShow("#sp-scanning");
  $("#sp-scan-title").textContent = `Scanning ${drive}`;
  $("#sp-count").textContent = "Starting";
  $("#sp-current").textContent = "";
  $("#sp-stop").disabled = false;
  let unlisten = null;
  if (!DEMO) unlisten = await T.event.listen("space-progress", (e) => spaceProgress(e.payload));
  try {
    spaceSummary = await call("space_scan", { drive });
    spaceRoot = spaceSummary.root;
    $("#sp-partial").classList.toggle("hidden", !spaceSummary.cancelled);
    await openFolder("");
    spaceShow("#sp-results");
  } catch (e) {
    toast("Scan failed: " + e);
    renderSpaceStart();
  } finally {
    if (unlisten) unlisten();
  }
}
$("#sp-stop").onclick = () => {
  $("#sp-stop").disabled = true;
  $("#sp-count").textContent = "Stopping...";
  call("space_cancel");
};

async function openFolder(path) {
  try {
    spaceView = await call("space_folder", { path });
  } catch (e) {
    toast(String(e));
    return;
  }
  const s = spaceSummary;
  const skipped = s.skipped ? ` · skipped ${num(s.skipped)} it could not open` : "";
  $("#sp-summary").textContent = `${fmt(spaceView.size)} in ${num(spaceView.files)} files · whole drive scanned in ${Math.max(1, Math.round(s.seconds))} s${s.fast ? " (fast scan)" : ""}${skipped}`;
  renderCrumbs();
  drawMap();
  renderFolderList();
  $("#sp-big").innerHTML = '<div class="muted small">Finding the biggest files...</div>';
  const big = await call("space_biggest", { path: spaceView.path, count: 30 });
  $("#sp-big").innerHTML = (big || []).map((f) => `
    <div class="frow">
      <div class="fname"><div class="fn" title="${esc(f.path)}">${esc(f.name)}</div><div class="item-path" title="${esc(f.path)}">${esc(f.path)}</div></div>
      <div class="fsize">${fmt(f.size)}</div>
      <button class="btn ghost small" data-reveal="${esc(f.path)}">Open in Explorer</button>
    </div>`).join("") || '<div class="muted small">No files here.</div>';
}

function renderCrumbs() {
  const path = spaceView.path;
  const rest = path.slice(spaceRoot.length).split("\\").filter(Boolean);
  const crumbs = [[spaceRoot.replace(/\\$/, ""), spaceRoot]];
  let acc = spaceRoot;
  for (const part of rest) {
    acc = acc.endsWith("\\") ? acc + part : acc + "\\" + part;
    crumbs.push([part, acc]);
  }
  const up = crumbs.length > 1 ? `<button class="btn ghost small" data-open="${esc(crumbs[crumbs.length - 2][1])}">Up</button>` : "";
  $("#sp-crumbs").innerHTML = up + crumbs.map(([name, p], i) =>
    i === crumbs.length - 1 ? `<span class="crumb now">${esc(name)}</span>` : `<button class="crumb" data-open="${esc(p)}">${esc(name)}</button><span class="sep">›</span>`
  ).join("");
}

function renderFolderList() {
  const total = spaceView.size || 1;
  $("#sp-list").innerHTML = spaceView.items.slice(0, 100).map((it) => {
    const pct = (it.size / total) * 100;
    const name = it.kind === "dir" ? `<button class="linkish" data-open="${esc(it.path)}">${esc(it.name)}</button>` : esc(it.name);
    const icon = it.kind === "dir" ? '<i class="sw dir"></i>' : it.kind === "rest" ? '<i class="sw rest"></i>' : '<i class="sw file"></i>';
    const btn = it.kind === "rest" ? "" : `<button class="btn ghost small" data-reveal="${esc(it.path)}">Open in Explorer</button>`;
    return `<div class="frow">
      ${icon}
      <div class="fname"><div class="fn" title="${esc(it.path)}">${name}</div><div class="fbar"><div style="width:${pct.toFixed(1)}%"></div></div></div>
      <div class="fsize">${fmt(it.size)}<div class="muted small">${pct >= 0.1 ? pct.toFixed(1) + "%" : "<0.1%"}</div></div>
      ${btn}
    </div>`;
  }).join("") || '<div class="muted small">This folder is empty.</div>';
}

// Squarified treemap: lays out items (biggest first) so boxes stay close to square.
function squarify(items, x, y, w, h) {
  const total = items.reduce((a, v) => a + v.size, 0);
  const out = [];
  if (!total || w < 1 || h < 1) return out;
  const scale = (w * h) / total;
  const list = items.filter((v) => v.size > 0).map((v) => ({ v, a: v.size * scale }));
  const rect = { x, y, w, h };
  const worst = (row, side) => {
    const s = row.reduce((a, r) => a + r.a, 0);
    let mx = 0, mn = Infinity;
    for (const r of row) { mx = Math.max(mx, r.a); mn = Math.min(mn, r.a); }
    return Math.max((side * side * mx) / (s * s), (s * s) / (side * side * mn));
  };
  const lay = (row) => {
    const s = row.reduce((a, r) => a + r.a, 0);
    if (rect.w >= rect.h) {
      const cw = s / rect.h;
      let yy = rect.y;
      for (const r of row) { const hh = r.a / cw; out.push({ v: r.v, x: rect.x, y: yy, w: cw, h: hh }); yy += hh; }
      rect.x += cw; rect.w -= cw;
    } else {
      const rh = s / rect.w;
      let xx = rect.x;
      for (const r of row) { const ww = r.a / rh; out.push({ v: r.v, x: xx, y: rect.y, w: ww, h: rh }); xx += ww; }
      rect.y += rh; rect.h -= rh;
    }
  };
  let row = [];
  for (let i = 0; i < list.length;) {
    const side = Math.min(rect.w, rect.h);
    if (!row.length || worst([...row, list[i]], side) <= worst(row, side)) { row.push(list[i]); i++; }
    else { lay(row); row = []; }
  }
  if (row.length) lay(row);
  return out;
}

const HUES = [190, 265, 215, 290, 170, 240, 310, 200];
function tileColor(v, i, inner) {
  if (v.kind === "file") return inner ? "rgba(120,136,170,0.35)" : "rgba(110,124,158,0.55)";
  if (v.kind === "rest") return "rgba(70,78,100,0.6)";
  const hue = HUES[i % HUES.length];
  return inner ? `hsla(${hue}, 70%, 58%, 0.35)` : `hsla(${hue}, 72%, 46%, 0.55)`;
}

function drawMap() {
  const box = $("#sp-map");
  if (!spaceView || !box.offsetWidth) return;
  const W = box.clientWidth, H = box.clientHeight;
  // Keep the map readable: the 80 biggest items, the rest grouped into one box.
  let items = spaceView.items.filter((i) => i.size > 0);
  if (items.length > 80) {
    const rest = items.slice(80);
    items = items.slice(0, 80);
    items.push({ name: `${rest.length} more items`, size: rest.reduce((a, i) => a + i.size, 0), kind: "rest", path: spaceView.path, kids: [] });
  }
  const html = [];
  squarify(items, 0, 0, W, H).forEach((t, i) => {
    const v = t.v;
    const big = t.w > 70 && t.h > 34;
    const label = big ? `<div class="tl">${esc(v.name)}</div><div class="ts">${fmt(v.size)}</div>` : "";
    const open = v.kind === "dir" ? ` data-open="${esc(v.path)}"` : "";
    html.push(`<div class="tile ${v.kind}"${open} title="${esc(v.path === spaceView.path ? v.name : v.path)}\n${fmt(v.size)}" style="left:${t.x}px;top:${t.y}px;width:${t.w}px;height:${t.h}px;background:${tileColor(v, i)}">${label}</div>`);
    // Draw one level deeper inside big folders, like WizTree.
    if (v.kind === "dir" && v.kids?.length && t.w > 90 && t.h > 70) {
      const pad = 4, head = 34;
      squarify(v.kids.filter((k) => k.size > 0), t.x + pad, t.y + head, t.w - pad * 2, t.h - head - pad).forEach((k, j) => {
        const kv = k.v;
        const kopen = kv.kind === "dir" ? ` data-open="${esc(kv.path)}"` : ` data-open="${esc(v.path)}"`;
        const klabel = k.w > 64 && k.h > 20 ? `<div class="tl">${esc(kv.name)}</div>` : "";
        html.push(`<div class="tile inner ${kv.kind}"${kopen} title="${esc(kv.path)}\n${fmt(kv.size)}" style="left:${k.x}px;top:${k.y}px;width:${k.w}px;height:${k.h}px;background:${tileColor(kv, i + j + 1, true)}">${klabel}</div>`);
      });
    }
  });
  box.innerHTML = html.join("");
}
let resizeT;
window.addEventListener("resize", () => { clearTimeout(resizeT); resizeT = setTimeout(drawMap, 120); });

document.addEventListener("click", async (e) => {
  const o = e.target.closest("[data-open]");
  if (o && $("#page-space").contains(o)) { openFolder(o.dataset.open); return; }
  const r = e.target.closest("[data-reveal]");
  if (r) {
    try { await call("reveal", { path: r.dataset.reveal }); }
    catch (err) { toast(String(err)); }
  }
});

/* ---------- uninstall ---------- */
let programs = [];
const sizes = {};      // id -> measured bytes
const removed = {};    // id -> "gone" | "swept" | "listed" (still shows as installed)

async function loadPrograms() {
  $("#un-list").innerHTML = '<div class="muted un-empty">Reading installed programs...</div>';
  programs = (await call("programs")) || [];
  vendorSpecs = await getSpecs().catch(() => null);
  renderPrograms();
  if (DEMO) { demoSizes(); return; }
  const unlisten = await T.event.listen("program-size", (e) => onSize(e.payload));
  call("program_sizes").finally(unlisten);
}
$("#un-refresh").onclick = () => { Object.keys(removed).forEach((k) => delete removed[k]); loadPrograms(); };
$("#un-search").oninput = () => renderPrograms();
$("#un-sort").onchange = () => renderPrograms();

function onSize({ id, size }) {
  sizes[id] = size;
  clearTimeout(onSize._t);
  onSize._t = setTimeout(renderPrograms, 150);
}
const sizeOf = (p) => sizes[p.id] ?? p.estimated ?? 0;

/* Apps made for hardware this PC doesn't have, e.g. ASUS lighting software on an MSI board. */
const BOARD_MAKERS = [["ASUS", /asus/i], ["MSI", /msi|micro-star/i], ["Gigabyte", /gigabyte|aorus/i], ["ASRock", /asrock/i]];
const boardMaker = (s) => BOARD_MAKERS.find(([, re]) => re.test(s || ""))?.[0] || "";
const VENDOR_TOOL = /armoury|aura|ai suite|lighting|rgb|fusion|mystic|dragon center|msi center|polychrome|control center|app center|easytune|gcc|creator center|livedash|siv\b/i;
let vendorSpecs = null;
function vendorLeftovers() {
  const sp = vendorSpecs;
  if (!sp) return [];
  const mine = boardMaker(`${sp.board?.maker} ${sp.computer?.maker}`);
  const gpus = arr(sp.gpu).map((g) => g.name || "").join(" ");
  const hasNv = /nvidia|geforce|rtx|gtx/i.test(gpus), hasAmd = /amd|radeon/i.test(gpus), hasIntel = /intel/i.test(gpus);
  const out = [];
  for (const p of programs) {
    if (removed[p.id]) continue;
    const who = boardMaker(p.publisher) || boardMaker(p.name);
    if (mine && who && who !== mine && VENDOR_TOOL.test(p.name)) {
      out.push([p, `${who} software, but your motherboard is ${mine}. Only keep it if you have other ${who} gear that uses it, like a graphics card, mouse or keyboard.`]);
    } else if (!hasNv && gpus && /nvidia/i.test(p.publisher) && /nvidia|geforce|physx/i.test(p.name)) {
      out.push([p, "NVIDIA software, but this PC has no NVIDIA graphics card. Probably left over from an old card."]);
    } else if (!hasAmd && gpus && /advanced micro devices|amd/i.test(p.publisher) && /amd software|radeon|adrenalin/i.test(p.name)) {
      out.push([p, "AMD graphics software, but this PC has no AMD graphics. Probably left over from an old card."]);
    } else if (!hasIntel && gpus && /intel/i.test(p.publisher) && /arc control|graphics command center|intel.*graphics/i.test(p.name)) {
      out.push([p, "Intel graphics software, but this PC has no Intel graphics."]);
    }
  }
  return out;
}
function renderVendor() {
  const list = vendorLeftovers();
  $("#vd-card").classList.toggle("hidden", !list.length);
  if (!list.length) return;
  $("#vd-body").innerHTML = list.map(([p, why]) => `<div class="pb-row"><div><div class="pn">${esc(p.name)}</div><div class="muted small">${esc(why)}</div></div>
    <div class="row-gap"><span class="muted small">${sizeOf(p) ? fmt(sizeOf(p)) : ""}</span><button class="btn ghost small danger" data-uninstall="${esc(p.id)}">Uninstall</button></div></div>`).join("");
}

function renderPrograms() {
  renderVendor();
  const q = $("#un-search").value.trim().toLowerCase();
  const by = $("#un-sort").value;
  let list = programs.filter((p) => !q || `${p.name} ${p.publisher}`.toLowerCase().includes(q));
  const cmp = {
    name: (a, b) => a.name.localeCompare(b.name),
    size: (a, b) => sizeOf(b) - sizeOf(a),
    date: (a, b) => (b.installed || "").localeCompare(a.installed || ""),
    publisher: (a, b) => (a.publisher || "~").localeCompare(b.publisher || "~") || a.name.localeCompare(b.name),
  }[by];
  list.sort(cmp);
  const total = programs.reduce((a, p) => a + sizeOf(p), 0);
  $("#un-count").textContent = `${programs.length} programs · ${fmt(total)}`;
  $("#un-list").innerHTML = list.map((p) => {
    const measured = sizes[p.id] != null;
    const size = sizeOf(p);
    const sizeText = size ? fmt(size) : "Unknown";
    const sizeTitle = measured ? "Measured on disk" : "Size the program reported. It may be off.";
    const state = removed[p.id];
    let actions;
    if (state === "gone") actions = `<span class="badge good">Uninstalled</span><button class="btn ghost small" data-left="${esc(p.id)}">Check leftovers</button>`;
    else if (state === "swept") actions = '<span class="badge good">Removed</span>';
    else if (state === "listed") actions = `<button class="btn ghost small" data-recheck="${esc(p.id)}">Check again</button>`;
    else actions = `${p.location ? `<button class="btn ghost small" data-reveal="${esc(p.location)}">Open in Explorer</button>` : ""}<button class="btn ghost small danger" data-uninstall="${esc(p.id)}">Uninstall</button>`;
    return `<div class="prog-row ${state ? "done" : ""}">
      <div class="pname"><div class="pn" title="${esc(p.name)}">${esc(p.name)}</div><div class="muted small" title="${esc(p.location)}">${esc([p.publisher, p.version && "v" + p.version, p.scope].filter(Boolean).join(" · "))}</div></div>
      <div class="muted">${esc(p.installed || "")}</div>
      <div class="${measured ? "" : "muted"}" title="${esc(sizeTitle)}">${sizeText}</div>
      <div class="pact">${actions}</div>
    </div>`;
  }).join("") || `<div class="muted un-empty">${programs.length ? "No programs match your search." : "No programs found."}</div>`;
}

document.addEventListener("click", (e) => {
  const u = e.target.closest("[data-uninstall]");
  if (u) return startUninstall(u.dataset.uninstall, u);
  const l = e.target.closest("[data-left]");
  if (l) return showLeftovers(l.dataset.left);
  const c = e.target.closest("[data-recheck]");
  if (c) return recheck(c.dataset.recheck);
});

const progById = (id) => programs.find((p) => p.id === id);

async function startUninstall(id, btn) {
  const p = progById(id);
  if (!p) return;
  const how = p.quiet ? "It runs quietly, so you may not see a window." : "Its window will open. Follow its steps to finish.";
  const ok = await confirmBox(`Uninstall ${p.name}?`, `Telemetry runs ${esc(p.name)}'s own uninstaller. ${how}<br><br>When it's done you can check for a leftover folder. Nothing else gets deleted.`, "Uninstall");
  if (!ok) return;
  btn.disabled = true;
  btn.textContent = "Uninstalling...";
  let res;
  try {
    res = await call("uninstall", { id });
  } catch (e) {
    toast(String(e));
    renderPrograms();
    return;
  }
  afterUninstall(p, res);
}

function afterUninstall(p, res) {
  if (!res.gone) {
    removed[p.id] = "listed";
    renderPrograms();
    confirmBox("Still installed", `The uninstaller closed, but ${esc(p.name)} still shows as installed. If its window is still open, finish it there, then press Check again.`, null, { no: "OK" });
    return;
  }
  removed[p.id] = "gone";
  renderPrograms();
  if (res.has_folder) showLeftovers(p.id);
  else toast(`${p.name} is uninstalled. No leftover folder found.`);
}

async function recheck(id) {
  const p = progById(id);
  const res = await call("uninstall_check", { id });
  if (res.gone) afterUninstall(p, res);
  else toast(`${p.name} still shows as installed.`);
}

async function showLeftovers(id) {
  const p = progById(id);
  let lo;
  try {
    lo = await call("leftovers", { id });
  } catch (e) {
    confirmBox("No leftovers", esc(String(e)), null, { no: "OK" });
    return;
  }
  const more = lo.total > lo.paths.length ? `<div class="muted small">and ${num(lo.total - lo.paths.length)} more inside this folder</div>` : "";
  const list = `<div class="pathlist"><div class="pl-root">${esc(lo.folder)}</div>${lo.paths.map((x) => `<div>${esc(x)}</div>`).join("")}</div>${more}`;
  if (lo.blocked) {
    confirmBox("Leftovers stay", `${esc(p.name)} left <b>${fmt(lo.size)}</b> in its folder, but Telemetry won't delete it. ${esc(lo.blocked)}${list}`, null, { no: "OK", wide: true });
    return;
  }
  const body = `${esc(p.name)} left <b>${fmt(lo.size)}</b> in its install folder. This deletes the folder and everything listed below (${num(lo.total)} items). Nothing outside it is touched.${list}`;
  if (!(await confirmBox("Delete leftovers?", body, "Delete leftovers", { no: "Keep them", wide: true }))) return;
  try {
    const r = await call("sweep", { id });
    removed[id] = "swept";
    renderPrograms();
    toast(r.some_left ? `Freed ${fmt(r.freed)}. Some files were in use and stayed. Restart and try again.` : `Freed ${fmt(r.freed)} of leftovers.`);
  } catch (e) {
    toast(String(e));
  }
}

/* ---------- startup apps ---------- */
let startupItems = [];
/* Plain-English guide to common startup apps: what each is, and what turning it off does.
   Verdicts: "safe" (fine to turn off), "maybe" (turn off if you don't use it), "keep" (best left on).
   Matched against the entry's name, program file and publisher, first match wins. */
const STARTUP_GUIDE = [
  // Windows and security
  [["securityhealth"], "keep", "The Windows Security icon by the clock.", "Your antivirus keeps running, but you lose the icon that warns you when something needs attention."],
  [["mbamtray", "malwarebytes", "avast", "avg", "norton", "mcafee", "bitdefender", "kaspersky", "eset", "avira", "sophos", "webroot"], "keep", "Your antivirus or security app.", "It may stop protecting you, or stop warning you, until you open it. Leave it on."],
  [["onedrive standalone update", "onedrivestandaloneupdater"], "maybe", "Keeps OneDrive up to date.", "Fine if you don't use OneDrive. If you do, it just won't update itself as often."],
  [["onedrive"], "maybe", "OneDrive, Microsoft's cloud storage.", "Your files stop syncing to the cloud until you open OneDrive. Leave it on if you use it for backups."],
  [["microsoftedgeautolaunch", "msedge"], "safe", "Starts Edge in the background so it opens faster.", "Nothing breaks. Edge just takes a second longer the first time you open it."],
  [["microsoftedgeupdate", "edgeupdate"], "keep", "Keeps Microsoft Edge up to date.", "Edge stops getting security fixes on its own. Best left on."],
  [["googleupdate", "googleupdater", "google update"], "keep", "Keeps Google Chrome up to date.", "Chrome stops getting security fixes on its own. Best left on."],
  [["ms-teams", "teams"], "safe", "Microsoft Teams chat.", "You won't get Teams messages or calls until you open it."],
  [["skype"], "safe", "Skype calls and chat.", "You won't get Skype calls or messages until you open it."],
  [["phoneexperiencehost", "phone link", "yourphone"], "safe", "Phone Link, which connects your phone to the PC.", "Phone texts and notifications won't show on the PC until you open Phone Link."],
  [["cortana"], "safe", "Cortana, the old Windows assistant.", "Nothing you'll miss."],
  [["ctfmon"], "keep", "Part of Windows that handles typing and other languages.", "Typing in some apps or switching keyboard languages can stop working."],
  // Drivers and hardware
  [["rtkaudu", "rtkngui", "realtek"], "keep", "Part of your Realtek sound driver.", "Sound usually keeps working, but plugging in headphones may stop switching over and audio settings may vanish."],
  [["nahimic", "wavessvc", "maxxaudio", "dolby", "dts"], "maybe", "Sound effects software for your speakers or headset.", "Sound keeps working, but without the extra effects or virtual surround."],
  [["synaptics", "elan", "syntp", "etdctrl"], "keep", "Your laptop touchpad driver.", "Touchpad gestures like two finger scrolling can stop working."],
  [["nvidia app", "nvcontainer", "nvbackend", "nvidia share", "nvidia geforce", "nvtray"], "maybe", "The NVIDIA App or overlay.", "Your graphics driver keeps working. You lose the overlay, Instant Replay clip recording and driver update alerts until you open it."],
  [["radeonsoftware", "amd software", "cncmd", "amdrsserv"], "maybe", "AMD Software for your graphics card.", "Your graphics driver keeps working. You lose the overlay, clip recording and update alerts until you open it."],
  [["igcctray", "igfx", "intel graphics", "intel(r) graphics"], "safe", "Intel graphics settings icon.", "Graphics keep working. Only the tray shortcut goes away."],
  [["intel driver & support", "dsatray", "intel driver and support"], "safe", "Intel's driver update helper.", "It stops checking for Intel driver updates. Windows Update still brings the important ones."],
  [["lghub", "logitech g hub", "logi options", "logioptionsplus", "lcore"], "maybe", "Logitech software for your mouse, keyboard or headset.", "The device keeps working, but custom buttons, DPI, macros and lighting may reset until you open it."],
  [["razer", "synapse"], "maybe", "Razer Synapse, for your Razer gear.", "The device keeps working, but custom buttons, DPI, macros and lighting may reset until you open it."],
  [["icue", "corsair"], "maybe", "Corsair iCUE, for your Corsair gear and fans.", "Lighting and custom fan curves may reset until you open it. If iCUE controls your cooler pump or fans, leave it on."],
  [["steelseries", "steelseriesgg", "steelseriesengine"], "maybe", "SteelSeries GG, for your SteelSeries gear.", "The device keeps working, but custom settings and lighting may reset until you open it."],
  [["armoury", "armourycrate", "asus"], "maybe", "ASUS Armoury Crate, for your motherboard, laptop or lighting.", "Lighting and some fan or performance settings may reset until you open it."],
  [["msi center", "dragon center", "mystic light"], "maybe", "MSI Center, for your MSI board or laptop.", "Lighting and some fan or performance settings may reset until you open it."],
  [["wallpaper32", "wallpaper64", "wallpaper engine", "lively"], "maybe", "Animated wallpaper.", "Your desktop shows a still picture until you open it."],
  [["elgato", "streamdeck", "stream deck"], "maybe", "Elgato software for the Stream Deck or capture card.", "Stream Deck buttons won't work until you open it."],
  // Gaming
  [["steam"], "safe", "Steam, the game store and launcher.", "Steam opens when you open it. Games only update while Steam is open, so updates may wait until you launch it."],
  [["epicgameslauncher", "epic games"], "safe", "The Epic Games launcher.", "It opens when you start an Epic game. Updates wait until then."],
  [["battle.net", "battlenet"], "safe", "The Battle.net launcher.", "It opens when you open it. Updates wait until then."],
  [["eadesktop", "ea app", "origin"], "safe", "The EA app launcher.", "It opens when you start an EA game. Updates wait until then."],
  [["upc", "ubisoft"], "safe", "Ubisoft Connect launcher.", "It opens when you start a Ubisoft game."],
  [["galaxyclient", "gog galaxy"], "safe", "GOG Galaxy launcher.", "It opens when you open it."],
  [["vgtray", "vanguard"], "keep", "Riot Vanguard, the anti-cheat for Valorant and League.", "If you play those games, leave it on, or the game will ask you to restart before you can play."],
  [["riotclient", "riot client"], "safe", "The Riot Games launcher.", "It opens when you start a Riot game."],
  [["medal"], "safe", "Medal clip recorder.", "It won't record clips until you open it."],
  [["overwolf", "outplayed"], "safe", "Overwolf game overlays and clip apps.", "Overlays and auto clipping won't run until you open it."],
  [["xboxapp", "gamebar", "xbox"], "safe", "The Xbox app.", "Nothing breaks. Game Bar (Win + G) still works."],
  [["parsec"], "maybe", "Parsec remote play.", "You can't connect to this PC from elsewhere until you open it."],
  // Chat, music and everyday apps
  [["discord"], "safe", "Discord chat.", "You won't get messages or calls until you open it."],
  [["spotify"], "safe", "Spotify music.", "Nothing breaks. It opens when you open it."],
  [["whatsapp", "telegram", "signal", "messenger", "slack"], "safe", "A chat app.", "You won't get messages until you open it."],
  [["zoom"], "safe", "Zoom meetings.", "Meeting links still open Zoom when you click them."],
  [["dropbox", "googledrivefs", "google drive", "icloud", "box drive", "megasync"], "maybe", "Cloud storage sync.", "Your files stop syncing until you open it. Leave it on if you use it for backups."],
  [["creative cloud", "adobe desktop service", "ccxprocess", "adobegcinvoker", "adobearm", "acrobat"], "safe", "Adobe background helpers.", "Adobe apps still work. They check for updates and sign in when you open them instead."],
  [["itunes", "ituneshelper"], "safe", "iTunes helper for iPhones.", "iTunes opens when you open it instead of when you plug in a phone."],
  [["jusched", "java update"], "safe", "Java update checker.", "Java stops checking for updates on its own."],
  [["teamviewer", "anydesk", "rustdesk"], "maybe", "Remote desktop app.", "Nobody can connect to this PC remotely until you open it. Good for safety if you don't use it."],
  [["sharex", "greenshot", "lightshot", "snagit"], "maybe", "Screenshot tool.", "Its screenshot shortcut won't work until you open it."],
  [["powertoys", "everything", "flow launcher", "autohotkey"], "maybe", "A helper tool with shortcuts.", "Its shortcuts won't work until you open it."],
  [["1password", "bitwarden", "lastpass", "dashlane", "keepass"], "maybe", "Your password manager.", "It won't fill passwords until you open it. The browser extension may still work."],
  [["docker"], "safe", "Docker Desktop.", "It starts when you open it. Only matters for coding."],
  [["opera", "brave", "vivaldi", "browser assistant"], "safe", "A browser helper or updater.", "The browser still works and updates when you open it."],
  [["qbittorrent", "utorrent", "bittorrent"], "safe", "Torrent app.", "Downloads pause until you open it."],
  [["hp support", "hpsa", "dell", "supportassist", "lenovo vantage", "myasus"], "safe", "Your PC maker's support app.", "It stops checking for updates and offers on its own. Windows Update still brings drivers."],
];

const SOURCE_HELP = {
  "Starts for you": "Only when you sign in",
  "Starts for everyone": "For every account on this PC",
  "Your Startup folder": "A shortcut in your Startup folder",
  "Everyone's Startup folder": "A shortcut every account gets",
  "Scheduled task at sign in": "Runs when you sign in",
};

function startupAdvice(it) {
  const exe = (it.path || "").split(/[\\/]/).pop().replace(/\.exe$/i, "");
  const hay = `${it.name} ${exe} ${it.description} ${it.publisher}`.toLowerCase();
  // Short keys must be a whole word, so "eset" doesn't match "reset".
  const has = (k) => k.length > 6 || /\s/.test(k) ? hay.includes(k) : new RegExp(`(^|[^a-z0-9])${k.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}([^a-z0-9]|$)`).test(hay);
  for (const [keys, verdict, what, off] of STARTUP_GUIDE) {
    if (keys.some(has)) return { verdict, what, off };
  }
  const path = (it.path || it.command || "").toLowerCase();
  if (/update|updater/.test(hay)) return { verdict: "maybe", what: "Keeps an app up to date.", off: "The app stops updating itself. Fine for most apps, but keep it on for browsers and security apps." };
  if (path.includes("\\driverstore\\") || path.includes("\\windows\\")) return { verdict: "keep", what: "Part of Windows or a hardware driver.", off: "Something on your PC may stop working right. Leave it on unless you know what it is." };
  if (/microsoft/.test(hay)) return { verdict: "maybe", what: "A Microsoft app.", off: "That app won't run in the background. Turn it off if you don't use it." };
  return { verdict: "maybe", what: "Telemetry doesn't know this one yet.", off: "It's safe to try: nothing is removed. If something you use stops working, turn it back on." };
}
const VERDICT = { safe: ["good", "Safe to turn off"], maybe: ["warn", "Your call"], keep: ["muted", "Best left on"] };

let startupP = null;
const getStartup = () => (startupP ??= call("startup_list").then((x) => (startupItems = x || [])));

async function loadBoot() {
  let v = [];
  try { v = (await call("boot_times")) || []; } catch { /* hidden below */ }
  const c = $("#bt-card");
  if (!v.length) { c.classList.add("hidden"); return; }
  const s = (ms) => Math.round(ms / 1000);
  const last = v[0], avg = v.reduce((a, b) => a + b.ms, 0) / v.length;
  const [cls, word] = s(last.ms) <= 30 ? ["good", "Fast"] : s(last.ms) <= 60 ? ["warn", "Okay"] : ["bad", "Slow"];
  const after = last.after_ms ? ` Of that, ${s(last.after_ms)} s was after you signed in, which is when startup apps load.` : "";
  const max = Math.max(...v.map((b) => b.ms));
  const bars = [...v].reverse().map((b) => `<div style="height:${Math.max(8, (b.ms / max) * 100)}%" title="${s(b.ms)} s, ${esc(new Date(b.when * 1000).toLocaleDateString())}"></div>`).join("");
  c.innerHTML = `<div class="bt-big ${cls}">${s(last.ms)} s</div>
    <div><div class="pn">${word} start. Your PC took ${s(last.ms)} seconds to start last time.</div>
    <div class="muted small">Your average over the last ${v.length} starts is ${s(avg)} s.${after}</div></div>
    <div class="bt-bars" title="Recent starts, oldest to newest">${bars}</div>`;
  c.classList.remove("hidden");
}
async function loadStartup() {
  checkAccount();
  loadBoot();
  $("#st-list").innerHTML = '<div class="muted un-empty">Reading startup apps...</div>';
  startupP = null;
  try { await getStartup(); } catch (e) { toast(String(e)); }
  renderStartup();
}
$("#st-refresh").onclick = loadStartup;

function renderStartup() {
  const on = startupItems.filter((i) => i.enabled).length;
  $("#st-count").textContent = startupItems.length ? `${on} of ${startupItems.length} turned on` : "";
  const list = [...startupItems].sort((a, b) => (b.enabled - a.enabled) || a.name.localeCompare(b.name));
  $("#st-list").innerHTML = list.map((it) => {
    const sub = [it.publisher, it.description && it.description !== it.name ? it.description : ""].filter(Boolean).join(" · ") || "Unknown publisher";
    const reveal = it.path ? `<button class="btn ghost small" data-reveal="${esc(it.path)}">Open in Explorer</button>` : "";
    const a = startupAdvice(it);
    const [cls, label] = VERDICT[a.verdict];
    return `<div class="st-row ${it.enabled ? "" : "off"}">
      <div class="pname"><div class="pn" title="${esc(it.name)}">${esc(it.name)}</div><div class="muted small" title="${esc(it.command)}">${esc(sub)}</div></div>
      <div class="small"><div class="muted">${esc(it.source)}</div><div class="st-src muted">${esc(SOURCE_HELP[it.source] || "")}</div></div>
      <div class="st-act">${reveal}<span class="st-state muted">${it.enabled ? "On" : "Off"}</span><input type="checkbox" class="tog" data-st="${esc(it.id)}" ${it.enabled ? "checked" : ""} title="${it.enabled ? "Turn off" : "Turn on"}" /></div>
      <div class="st-advice"><span class="st-pill ${cls}">${label}</span><span><b>${esc(a.what)}</b> <span class="muted">If you turn it off: ${esc(a.off)}</span></span></div>
    </div>`;
  }).join("") || '<div class="muted un-empty">No startup apps found. Nice and clean.</div>';
}

document.addEventListener("change", async (e) => {
  const t = e.target.closest("[data-st]");
  if (!t) return;
  const it = startupItems.find((x) => x.id === t.dataset.st);
  const want = t.checked;
  const a = startupAdvice(it);
  if (!want && a.verdict === "keep") {
    const ok = await confirmBox(`Turn off ${it.name}?`, `${esc(a.what)} If you turn it off: ${esc(a.off)}<br><br>You can turn it back on here any time.`, "Turn off");
    if (!ok) { t.checked = true; return; }
  }
  t.disabled = true;
  try {
    it.enabled = await call("startup_set", { id: it.id, on: want });
    renderHealth();
    toast(it.enabled === want ? `${it.name} will ${want ? "" : "no longer "}open when you sign in` : "Windows didn't take that change.");
  } catch (err) {
    toast(String(err));
  }
  renderStartup();
});


/* ---------- demo data for browser preview ---------- */
const DEMO_WEEKLY = { on: true, day: "Sunday", hour: 19, last: { at: Math.floor(Date.now() / 1000) - 86400 * 3, bytes: 2.4e9, items: 14 }, locked: false, portable: false, unsafe_path: false };
function demo(cmd, args = {}) {
  const GB = 1024 ** 3, MB = 1024 ** 2;
  const wait = (v, ms = 400) => new Promise((r) => setTimeout(() => r(v), ms));
  if (cmd === "overview") return wait({ drives: [{ letter: "C:", free: 58 * GB, total: 952 * GB }, { letter: "D:", free: 1200 * GB, total: 1863 * GB }] }, 100);
  if (cmd === "specs") return wait({
    cpu: { name: "AMD Ryzen 9 7900 12-Core Processor", cores: 12, threads: 24, maxMhz: 3700, socket: "AM5" },
    gpu: [{ name: "NVIDIA GeForce RTX 4070 SUPER", driver: "32.0.16.2147", driverDate: "2026-03-04", vram: 12 * GB, width: 2560, height: 1440, hz: 165 }],
    // Add #mixedram to the address to preview the mismatched RAM warning.
    ram: location.hash.includes("mixedram")
      ? [{ slot: "DIMM 1", maker: "80CE", part: "M378A1K43CB2-CTD", size: 8 * GB, speed: 2666, configured: 2133 }, { slot: "DIMM 2", maker: "SK Hynix", part: "HMA81GU6CJR8N-VK", size: 8 * GB, speed: 2666, configured: 2133 }, { slot: "DIMM 3", maker: "80CE", part: "M378A2K43DB1-CTD", size: 16 * GB, speed: 2666, configured: 2133 }]
      : [{ slot: "DIMM 1", maker: "G.Skill", part: "F5-6000J3038F16G", size: 16 * GB, speed: 6000, configured: 4800 }, { slot: "DIMM 2", maker: "G.Skill", part: "F5-6000J3038F16G", size: 16 * GB, speed: 6000, configured: 4800 }],
    ramSlots: 4, board: { maker: "MSI", model: "MAG X670E TOMAHAWK WIFI" }, bios: { version: "1.A0", date: "2026-08-01" },
    os: { name: "Microsoft Windows 11 Pro", version: "10.0.26300", build: "26300", installed: "2026-06-01", bootedHours: 30 },
    computer: { name: "ANGELO-PC", maker: "Micro-Star International", model: "MS-7E12" },
  }, 600);
  if (cmd === "drives") return wait([
    { name: "Samsung SSD 990 PRO 1TB", media: "SSD", bus: "NVMe", size: 1000 * 1e9, health: "Healthy", wear: 3, temp: 41, tempMax: 70, hours: 4100, readErrors: 0, writeErrors: 0, letters: ["C:"], firmware: "4B2QJXD7" },
    { name: "Seagate ST2000DM008", media: "HDD", bus: "SATA", size: 2000 * 1e9, health: "Healthy", wear: null, temp: 36, hours: 22000, readErrors: 0, writeErrors: 0, letters: ["D:"], firmware: "0001" },
  ], 700);
  if (cmd === "scan") return wait({
    groups: [
      { name: "GPU shader caches", note: "Games rebuild these automatically. The first launch of each game may stutter for a minute." },
      { name: "Coding package caches", note: "Downloaded copies of coding packages." },
      { name: "Browser caches", note: "Only cached page files. You stay logged in." },
      { name: "Windows temp files and leftovers", note: "Temp files and crash reports." },
    ],
    items: [
      { id: "a", group: "GPU shader caches", label: "NVIDIA DirectX shader cache", path: "C:\\Users\\you\\AppData\\Local\\NVIDIA\\DXCache", size: 71.6 * GB },
      { id: "b", group: "GPU shader caches", label: "Windows DirectX shader cache", path: "C:\\Users\\you\\AppData\\Local\\D3DSCache", size: 430 * MB },
      { id: "c", group: "Coding package caches", label: "uv cache", path: "C:\\Users\\you\\AppData\\Local\\uv\\cache", size: 7.25 * GB },
      { id: "d", group: "Coding package caches", label: "pip cache", path: "C:\\Users\\you\\AppData\\Local\\pip\\cache", size: 2.94 * GB },
      { id: "e", group: "Browser caches", label: "Firefox cache (default-release)", path: "C:\\...\\cache2", size: 1.0 * GB },
      { id: "f", group: "Windows temp files and leftovers", label: "Your Temp folder", path: "C:\\Users\\you\\AppData\\Local\\Temp", size: 500 * MB },
    ],
    recycle_bin: 260 * MB, hiberfil: 12.8 * GB, windows_old: false, open_apps: [{ process: "steam", name: "Steam" }, { process: "discord", name: "Discord" }],
  }, 1400);
  if (cmd === "clean") return wait({ free_before: 58 * GB, free_after: 145 * GB, freed_items: 82 * GB, log: [["NVIDIA DirectX shader cache", 71.6 * GB], ["uv cache", 7.25 * GB], ["pip cache", 2.94 * GB]] }, 1500);
  if (cmd === "trim") return wait("ok");
  if (cmd === "space_scan") {
    // Fake a scan with progress so the scanning screen can be previewed.
    let f = 0;
    const tick = setInterval(() => { f += 48213; spaceProgress({ files: f, bytes: f * 410000, current: "C:\\Windows\\WinSxS\\amd64_microsoft-windows-" + f }); }, 150);
    return wait({ root: "C:\\", size: demoTree().size, files: 1203442, folders: 241877, skipped: 0, seconds: 4.2, free: 58 * GB, total: 952 * GB, cancelled: false, fast: true }, 1800).finally(() => clearInterval(tick));
  }
  if (cmd === "space_cancel") return wait(null, 10);
  if (cmd === "space_folder") return wait(demoFolder(args.path), 120);
  if (cmd === "space_biggest") return wait(demoBiggest(args.path, args.count), 150);
  if (cmd === "reveal") { toast("Would open " + args.path + " in Explorer"); return wait(null, 10); }
  if (cmd === "programs") return wait(DEMO_PROGRAMS.map((p) => ({ ...p })), 500);
  if (cmd === "uninstall") return wait({ code: 0, gone: args.id !== "HKLM|Zoom", has_folder: true }, 1500);
  if (cmd === "uninstall_check") return wait({ code: 0, gone: true, has_folder: true }, 400);
  if (cmd === "leftovers") {
    const p = DEMO_PROGRAMS.find((x) => x.id === args.id);
    const folder = p.location || "C:\\Program Files\\" + p.name;
    const paths = ["config", "config\\settings.json", "logs", "logs\\app.log", "logs\\update.log", "cache", "cache\\data_0", "cache\\data_1", "plugins\\old_plugin.dll"].map((x) => folder + "\\" + x);
    return wait({ name: p.name, folder, size: 240 * MB, paths, total: paths.length, blocked: p.id === "HKLM|Vendor" ? "Another installed program uses this folder." : null }, 500);
  }
  if (cmd === "sweep") return wait({ freed: 240 * MB, some_left: false }, 700);
  if (cmd === "processes") return wait(demoProcs(), 200);
  if (cmd === "process_end") return wait(1, 300);
  if (cmd === "updates_list") return wait(DEMO_UPDATES.map((x) => ({ ...x })), 1500);
  if (cmd === "update_app") return wait(args.id === "Zoom.Zoom" ? { ok: false, message: "The app is open. Close it and try again." } : { ok: true, message: "Updated" }, 1200);
  if (cmd === "speed_test") return wait({ ping: 12.4, jitter: 1.8, down: 487.3, up: 41.2, isp: "Comcast Cable", server: "Chicago, US" }, 3000);
  if (cmd === "bench") return wait({ seq_write: 5120.4, seq_read: 6830.9, rand_read: 78.2, rand_write: 214.6, rand_read_iops: 19091, rand_write_iops: 52392, test_size: 1073741824 }, 2800);
  if (cmd === "sensors") return wait(demoSensors(), 120);
  if (cmd === "privacy_list") return wait(DEMO_PRIVACY.map((x) => ({ ...x })), 200);
  if (cmd === "account_check") return wait(true, 50);
  if (cmd === "weekly_status") return wait({ ...DEMO_WEEKLY }, 150);
  if (cmd === "weekly_set") { Object.assign(DEMO_WEEKLY, args.req); return wait({ ...DEMO_WEEKLY }, 400); }
  if (cmd === "weekly_launch_page") return wait(null, 50);
  // Add #portable to the address to preview Settings for a copy that isn't installed.
  if (cmd === "app_installed") return wait(!location.hash.includes("portable"), 50);
  if (cmd === "gaming_ready") return wait(location.hash.includes("notready") ? { gpu_scheduling: false, rebar: false } : { gpu_scheduling: true, rebar: true }, 300);
  if (cmd === "gaming_list") return wait(DEMO_GAMING.map((x) => ({ ...x })), 200);
  if (cmd === "gaming_set") { DEMO_GAMING.find((x) => x.id === args.id).on = args.on; return wait(args.on, 150); }
  if (cmd === "recordings") { const n = Date.now() / 1000, V = "C:\\Users\\you\\Videos"; return wait({ total: 96.4 * DGB, count: 412, sources: [
    { name: "Medal", path: V + "\\Medal", size: 61.2 * DGB, count: 288, oldest: n - 400 * 86400 },
    { name: "NVIDIA", path: V + "\\NVIDIA", size: 22.8 * DGB, count: 71, oldest: n - 200 * 86400 },
    { name: "Videos folder (OBS saves here)", path: V, size: 9.1 * DGB, count: 12, oldest: n - 90 * 86400 },
    { name: "Xbox Game Bar", path: V + "\\Captures", size: 3.3 * DGB, count: 41, oldest: n - 700 * 86400 }],
    clips: [{ path: V + "\\NVIDIA\\Fortnite\\Fortnite 2026.03.02.mp4", name: "Fortnite 2026.03.02.mp4", source: "NVIDIA", size: 4.1 * DGB, modified: n - 280 * 86400 },
      { path: V + "\\2026-05-11 21-04-33.mkv", name: "2026-05-11 21-04-33.mkv", source: "Videos folder (OBS saves here)", size: 3.2 * DGB, modified: n - 220 * 86400 },
      { path: V + "\\Medal\\Clips\\Valorant ace.mp4", name: "Valorant ace.mp4", source: "Medal", size: 0.9 * DGB, modified: n - 30 * 86400 }] }, 900); }
  if (cmd === "old_downloads") { const n = Date.now() / 1000; return wait({ folder: "C:\\Users\\you\\Downloads", total: 14.2 * DGB, files: [
    { path: "C:\\Users\\you\\Downloads\\Win11_25H2_English_x64.iso", name: "Win11_25H2_English_x64.iso", size: 7.1 * DGB, modified: n - 200 * 86400, kind: "disk image" },
    { path: "C:\\Users\\you\\Downloads\\Call of Duty clips.zip", name: "Call of Duty clips.zip", size: 4.4 * DGB, modified: n - 95 * 86400, kind: "archive" },
    { path: "C:\\Users\\you\\Downloads\\Adobe_Premiere_Setup.exe", name: "Adobe_Premiere_Setup.exe", size: 2.2 * DGB, modified: n - 140 * 86400, kind: "installer" },
    { path: "C:\\Users\\you\\Downloads\\SteamSetup.exe", name: "SteamSetup.exe", size: 0.5 * DGB, modified: n - 400 * 86400, kind: "installer" }] }, 900); }
  if (cmd === "wake_info") { const n = Date.now() / 1000; return wait({ wakes: [{ when: n - 3600 * 9, source: "Device -HID-compliant mouse" }, { when: Math.floor(n / 86400) * 86400 - 86400 + 3 * 3600, source: "Timer - Windows will execute 'NT TASK\\Microsoft\\Windows\\UpdateOrchestrator\\Reboot' scheduled task" }, { when: n - 86400 * 2, source: "Power Button" }], armed: ["HID Keyboard Device", "HID-compliant mouse", "Intel(R) Ethernet Connection (17) I219-V"] }, 400); }
  if (cmd === "hibernation") return wait({ ...DEMO_HIB }, 200);
  if (cmd === "hibernation_set") { DEMO_HIB.on = args.on; DEMO_HIB.size = args.on ? 12.8 * DGB : 0; return wait({ ...DEMO_HIB }, 500); }
  if (cmd === "memory_test") return wait(location.hash === "#ramfail" ? { when: Date.now() / 1000 - 4 * 86400, errors: true } : location.hash === "#ramok" ? { when: Date.now() / 1000 - 30 * 86400, errors: false } : null, 300);
  if (cmd === "device_problems") return wait(location.hash === "#nodev" ? [] : [{ name: "PCI Simple Communications Controller", class: "", code: 28, meaning: "No driver is installed. Windows Update or the maker's website usually has one.", disabled: false }, { name: "Integrated Webcam", class: "Camera", code: 22, meaning: "Turned off in Device Manager.", disabled: true }], 600);
  if (cmd === "displays") return wait(location.hash === "#hz" ? [{ name: "LG ULTRAGEAR", width: 2560, height: 1440, hz: 60, max_hz: 165, primary: true }] : [{ name: "LG ULTRAGEAR", width: 2560, height: 1440, hz: 165, max_hz: 165, primary: true }, { name: "DELL P2419H", width: 1920, height: 1080, hz: 60, max_hz: 60, primary: false }], 200);
  if (cmd === "security") { const n = Date.now() / 1000; return wait({ antivirus: [{ name: "Windows Defender", on: true, outdated: false }], defender_realtime: true, defs_updated: n - 3600 * 5, last_scan: n - 86400 * 2, firewall: [["Domain", true], ["Private", true], ["Public", true]] }, 500); }
  if (cmd === "boot_times") { const n = Date.now() / 1000; return wait([41200, 38900, 52300, 44100, 39800, 47600].map((ms, i) => ({ when: n - i * 2 * 86400, ms, after_ms: Math.round(ms * 0.42) })), 400); }
  if (cmd === "dupes_scan") return wait({ files_checked: 48211, cancelled: false, wasted: 15.5 * DGB, groups: [
    { size: 11.8 * DGB, wasted: 11.8 * DGB, paths: ["C:\\Users\\you\\Downloads\\photos-backup.zip", "D:\\Backups\\photos-backup.zip"] },
    { size: 1.9 * DGB, wasted: 3.8 * DGB, paths: ["C:\\Users\\you\\Videos\\Captures\\clip-2026-11-02.mp4", "C:\\Users\\you\\Desktop\\clip-2026-11-02.mp4", "D:\\Clips\\best clip.mp4"] },
  ] }, 2000);
  if (cmd === "dupes_cancel") return wait(null, 10);
  if (cmd === "power_plans") return wait(DEMO_PLANS.map((x) => ({ ...x })), 300);
  if (cmd === "power_plan_set") { DEMO_PLANS.forEach((p) => (p.active = p.guid === args.guid)); return wait(DEMO_PLANS.map((x) => ({ ...x })), 300); }
  if (cmd === "connection") return wait({ links: [{ name: "Wi-Fi", desc: "Intel(R) Wi-Fi 6E AX211 160MHz", wifi: true, speed: 1201000000, ip: "192.168.1.42", gateway: "192.168.1.1", dns: ["192.168.1.1"] }], wifi: { ssid: "Home 5G", signal: 87, radio: "802.11ax", band: "5 GHz" } }, 400);
  if (cmd === "flush_dns") return wait(true, 300);
  if (cmd === "win_status") { const n = Date.now() / 1000; return wait({ last_ok: { title: "2026-12 Cumulative Update for Windows 11 Version 25H2 for x64-based Systems (KB5071234)", when: n - 6 * 86400, ok: true }, failed: [], restart_pending: true, paused_until: null, protection_on: true, restore_points: [{ name: "Windows Update", when: n - 6 * 86400 }, { name: "Installed NVIDIA Graphics Driver", when: n - 19 * 86400 }] }, 700); }
  if (cmd === "restore_point_create") return wait("Restore point made.", 1500);
  if (cmd === "restore_enable") return wait(null, 500);
  if (cmd === "open_windows") return wait(null, 50);
  // Add #laptop to the address to preview the battery card.
  if (cmd === "battery") return wait(location.hash.includes("laptop") ? { batteries: [{ name: "DELL 9JRV083", maker: "SMP", chemistry: "LiP", design: 56000, full: 41720, cycles: 312, health: 75 }], charge: 64, plugged_in: true } : { batteries: [], charge: null, plugged_in: null }, 300);
  if (cmd === "problems") { const n = Date.now() / 1000; return wait({ days: 30, read: true,
    blue_screens: [{ when: n - 3 * 86400, code: "0x116", name: "VIDEO_TDR_FAILURE", meaning: "Your graphics driver stopped responding. Update or reinstall the graphics driver, and undo any GPU overclock." }],
    shutdowns: [n - 12 * 86400], hardware: 0, hardware_last: 0,
    gpu_resets: location.hash.includes("nogpu") ? 0 : 3, gpu_errors: location.hash.includes("nogpu") ? 0 : 1, gpu_last: n - 2 * 86400, gpu_maker: "NVIDIA",
    apps: [{ app: "RobloxPlayerBeta.exe", crashes: 4, hangs: 1, last: n - 86400 }, { app: "Discord.exe", crashes: 0, hangs: 2, last: n - 6 * 86400 }, { app: "explorer.exe", crashes: 1, hangs: 0, last: n - 20 * 86400 }] }, 900); }
  // Add #update to the address to preview the update banner.
  if (cmd === "app_update_check") return wait({ current: "0.12.1", latest: location.hash.includes("update") ? "0.12.2" : null }, 100);
  if (cmd === "app_update_install") return wait(null, 1200);
  if (cmd === "privacy_set") { DEMO_PRIVACY.find((x) => x.id === args.id).on = args.on; return wait(args.on, 120); }
  if (cmd === "nv_cache") return wait({ ...DEMO_NV }, 300);
  if (cmd === "nv_cache_set") { DEMO_NV.limit_mb = args.mb; return wait({ ...DEMO_NV }, 500); }
  if (cmd === "startup_list") return wait(DEMO_STARTUP.map((x) => ({ ...x })), 600);
  if (cmd === "startup_set") { const it = DEMO_STARTUP.find((x) => x.id === args.id); it.enabled = args.on; return wait(args.on, 250); }
  return wait(null);
}

/* demo data for the Space map and Uninstall pages */
const DGB = 1024 ** 3, DMB = 1024 ** 2;
let demoTreeCache;
function demoTree() {
  if (demoTreeCache) return demoTreeCache;
  // folders are objects, files are numbers (bytes)
  const raw = {
    "Windows": { "WinSxS": { "Backup": 0.4 * DGB, "Manifests": 1.1 * DGB, "Temp": 0.3 * DGB, "amd64 components": 9.6 * DGB }, "System32": { "DriverStore": 4.2 * DGB, "drivers": 0.2 * DGB, "config": 0.3 * DGB, "Other files": 2.4 * DGB }, "Installer": 4.8 * DGB, "SoftwareDistribution": { "Download": 2.9 * DGB }, "SysWOW64": 1.4 * DGB, "Fonts": 0.6 * DGB },
    "Program Files": { "NVIDIA Corporation": 2.1 * DGB, "Microsoft Office": 3.4 * DGB, "Adobe": { "Adobe Premiere Pro 2026": 9.2 * DGB, "Adobe Photoshop 2026": 4.1 * DGB }, "Google": { "Chrome": 0.7 * DGB }, "Roblox": 1.2 * DGB, "Docker": 2.6 * DGB },
    "Program Files (x86)": { "Steam": { "steamapps": { "common": { "Call of Duty": 182 * DGB, "Overwatch": 47 * DGB, "Counter-Strike 2": 36 * DGB, "Rust": 31 * DGB, "Baldurs Gate 3": 128 * DGB } }, "appcache": 1.6 * DGB }, "Battle.net": 0.8 * DGB },
    "Users": { "you": { "AppData": { "Local": { "NVIDIA": { "DXCache": 71.6 * DGB }, "Roblox": 2.2 * DGB, "Discord": 0.9 * DGB, "Temp": 0.5 * DGB, "uv": 7.25 * DGB }, "Roaming": { "Spotify": 3.1 * DGB, "Code": 1.4 * DGB } }, "Downloads": { "windows-iso.iso": 6.2 * DGB, "setup_old_game.exe": 3.4 * DGB, "photos-backup.zip": 11.8 * DGB }, "Videos": { "Captures": { "clip-2026-11-02.mp4": 4.4 * DGB, "clip-2026-12-01.mp4": 3.9 * DGB } }, "Documents": 2.3 * DGB, "Pictures": 8.7 * DGB } },
    "ProgramData": { "Microsoft": 2.4 * DGB, "Package Cache": 3.3 * DGB, "NVIDIA": 1.1 * DGB },
    "pagefile.sys": 16 * DGB, "hiberfil.sys": 12.8 * DGB, "swapfile.sys": 0.25 * DGB, "DumpStack.log": 8 * 1024,
  };
  const build = (name, v, path) => {
    if (typeof v === "number") return { name, path, size: v, kind: "file", files: 1 };
    const kids = Object.entries(v).map(([n, x]) => build(n, x, path.endsWith("\\") ? path + n : path + "\\" + n));
    return { name, path, kind: "dir", kids, size: kids.reduce((a, k) => a + k.size, 0), files: kids.reduce((a, k) => a + (k.kind === "file" ? 1 : k.files), 0) + 420 * kids.length };
  };
  return (demoTreeCache = build("C:\\", raw, "C:\\"));
}
function demoFind(path) {
  let node = demoTree();
  if (!path || path === "C:\\") return node;
  for (const part of path.slice(3).split("\\").filter(Boolean)) node = node.kids.find((k) => k.name === part) || node;
  return node;
}
function demoFolder(path) {
  const n = demoFind(path);
  const shallow = (k, deep) => ({ ...k, kids: k.kind === "dir" && deep ? k.kids.map((c) => shallow(c, false)).sort((a, b) => b.size - a.size).slice(0, 12) : [] });
  const items = n.kids.map((k) => shallow(k, true)).sort((a, b) => b.size - a.size);
  return { path: n.path, size: n.size, files: n.files, items };
}
function demoBiggest(path, count = 30) {
  const out = [];
  const walk = (n) => (n.kind === "file" ? out.push({ name: n.name, path: n.path, size: n.size }) : n.kids.forEach(walk));
  walk(demoFind(path));
  return out.sort((a, b) => b.size - a.size).slice(0, count);
}
const DEMO_PROGRAMS = [
  { id: "HKLM|Armoury", name: "ARMOURY CRATE Lite Service", publisher: "ASUSTeK Computer Inc.", version: "5.9.10.0", installed: "2024-06-02", location: "C:\\Program Files\\ASUS\\Armoury Crate Service", estimated: 610 * DMB, scope: "All users", quiet: false },
  { id: "HKLM|RGBFusion", name: "RGB Fusion 2.0", publisher: "GIGABYTE", version: "2.1.2", installed: "2023-11-20", location: "C:\\Program Files (x86)\\GIGABYTE\\RGBFusion", estimated: 240 * DMB, scope: "All users (32-bit)", quiet: false },
  { id: "HKLM|Steam", name: "Steam", publisher: "Valve Corporation", version: "2.10.91.91", installed: "2025-03-14", location: "C:\\Program Files (x86)\\Steam", estimated: 0, scope: "All users (32-bit)", quiet: false },
  { id: "HKCU|Discord", name: "Discord", publisher: "Discord Inc.", version: "1.0.9170", installed: "2026-11-30", location: "C:\\Users\\you\\AppData\\Local\\Discord", estimated: 85 * DMB, scope: "Just you", quiet: false },
  { id: "HKLM|Premiere", name: "Adobe Premiere Pro 2026", publisher: "Adobe Inc.", version: "26.1", installed: "2026-10-02", location: "C:\\Program Files\\Adobe\\Adobe Premiere Pro 2026", estimated: 8.8 * DGB, scope: "All users", quiet: false },
  { id: "HKLM|Chrome", name: "Google Chrome", publisher: "Google LLC", version: "143.0.7499.40", installed: "2026-12-10", location: "C:\\Program Files\\Google\\Chrome\\Application", estimated: 640 * DMB, scope: "All users", quiet: false },
  { id: "HKLM|Office", name: "Microsoft 365 Apps for business", publisher: "Microsoft Corporation", version: "16.0.19328", installed: "2026-06-01", location: "C:\\Program Files\\Microsoft Office", estimated: 3.1 * DGB, scope: "All users", quiet: false },
  { id: "HKLM|NVIDIA", name: "NVIDIA Graphics Driver 581.42", publisher: "NVIDIA Corporation", version: "581.42", installed: "2026-11-21", location: "", estimated: 1.2 * DGB, scope: "All users", quiet: false },
  { id: "HKLM|Zoom", name: "Zoom Workplace (64-bit)", publisher: "Zoom Communications, Inc.", version: "6.6.2", installed: "2025-09-08", location: "C:\\Program Files\\Zoom", estimated: 310 * DMB, scope: "All users", quiet: false },
  { id: "HKLM|Python", name: "Python 3.13.9 (64-bit)", publisher: "Python Software Foundation", version: "3.13.9150.0", installed: "2026-09-19", location: "", estimated: 112 * DMB, scope: "All users", quiet: false },
  { id: "HKLM|VLC", name: "VLC media player", publisher: "VideoLAN", version: "3.0.21", installed: "2025-01-04", location: "C:\\Program Files\\VideoLAN\\VLC", estimated: 172 * DMB, scope: "All users", quiet: true },
  { id: "HKLM|7zip", name: "7-Zip 25.01 (x64)", publisher: "Igor Pavlov", version: "25.01", installed: "2025-08-03", location: "C:\\Program Files\\7-Zip", estimated: 6 * DMB, scope: "All users", quiet: false },
  { id: "HKLM|Vendor", name: "Old Game Launcher", publisher: "Some Games Ltd", version: "4.2", installed: "2024-05-12", location: "C:\\Program Files\\Some Games", estimated: 0, scope: "All users (32-bit)", quiet: false },
  { id: "HKCU|VSCode", name: "Microsoft Visual Studio Code (User)", publisher: "Microsoft Corporation", version: "1.107.0", installed: "2026-12-03", location: "C:\\Users\\you\\AppData\\Local\\Programs\\Microsoft VS Code", estimated: 410 * DMB, scope: "Just you", quiet: false },
];
function demoSizes() {
  const measured = { "HKLM|Steam": 427 * DGB, "HKCU|Discord": 512 * DMB, "HKLM|Premiere": 9.2 * DGB, "HKLM|Chrome": 702 * DMB, "HKLM|Office": 3.4 * DGB, "HKLM|Zoom": 298 * DMB, "HKLM|VLC": 168 * DMB, "HKLM|7zip": 6.1 * DMB, "HKLM|Vendor": 2.3 * DGB, "HKCU|VSCode": 455 * DMB };
  Object.entries(measured).forEach(([id, size], i) => setTimeout(() => onSize({ id, size }), 300 + i * 120));
}
const DEMO_GAMING = [
  { id: "game_mode", title: "Game Mode", detail: "Gives the game you're playing priority and holds back Windows Update restarts while you play.", best: true, on: true },
  { id: "bg_record", title: "Record what happened", detail: "Keeps recording the last few minutes of every game so you can save a clip later. Costs some speed the whole time you play.", best: false, on: true },
  { id: "game_bar_capture", title: "Game Bar clips and screenshots", detail: "Lets Win+Alt+R and Win+G record clips. If you record with the NVIDIA app, AMD or Steam instead, you can turn this off.", best: null, on: true },
  { id: "mouse_accel", title: "Enhance pointer precision", detail: "Mouse acceleration: the pointer goes farther when you move the mouse fast. Most gamers turn it off so the same hand movement always aims the same.", best: false, on: true },
];
const DEMO_HIB = { on: true, size: 12.8 * 1024 ** 3 };
const DEMO_PLANS = [
  { guid: "381b4222-f694-41f0-9685-ff5bb260df2e", name: "Balanced", active: true },
  { guid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", name: "High performance", active: false },
  { guid: "a1841308-3541-4fab-bc81-f71556f20b4a", name: "Power saver", active: false },
];
const DEMO_STARTUP = [
  { id: "hkcu|Steam", name: "Steam", command: "\"C:\\Program Files (x86)\\Steam\\steam.exe\" -silent", path: "C:\\Program Files (x86)\\Steam\\steam.exe", publisher: "Valve Corporation", description: "Steam", source: "Starts for you", enabled: true },
  { id: "hkcu|Discord", name: "Discord", command: "C:\\Users\\you\\AppData\\Local\\Discord\\Update.exe --processStart Discord.exe", path: "C:\\Users\\you\\AppData\\Local\\Discord\\Update.exe", publisher: "Discord Inc.", description: "", source: "Starts for you", enabled: true },
  { id: "hkcu|Spotify", name: "Spotify", command: "C:\\Users\\you\\AppData\\Roaming\\Spotify\\Spotify.exe /minimized", path: "C:\\Users\\you\\AppData\\Roaming\\Spotify\\Spotify.exe", publisher: "Spotify Ltd", description: "Spotify", source: "Starts for you", enabled: true },
  { id: "hklm|SecurityHealth", name: "SecurityHealth", command: "%windir%\\system32\\SecurityHealthSystray.exe", path: "C:\\Windows\\system32\\SecurityHealthSystray.exe", publisher: "Microsoft Corporation", description: "Windows Security notification icon", source: "Starts for everyone", enabled: true },
  { id: "hklm|RtkAudUService", name: "RtkAudUService", command: "C:\\Windows\\System32\\DriverStore\\RtkAudUService64.exe -background", path: "C:\\Windows\\System32\\DriverStore\\RtkAudUService64.exe", publisher: "Realtek Semiconductor", description: "Realtek HD Audio Universal Service", source: "Starts for everyone", enabled: true },
  { id: "hkcu|EpicGamesLauncher", name: "EpicGamesLauncher", command: "\"C:\\Program Files (x86)\\Epic Games\\Launcher\\EpicGamesLauncher.exe\" -silent", path: "C:\\Program Files (x86)\\Epic Games\\Launcher\\EpicGamesLauncher.exe", publisher: "Epic Games, Inc.", description: "Epic Games Launcher", source: "Starts for you", enabled: false },
  { id: "folder|Medal.lnk", name: "Medal", command: "C:\\Users\\you\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Startup\\Medal.lnk", path: "C:\\Users\\you\\AppData\\Local\\Medal\\Medal.exe", publisher: "Medal B.V.", description: "Medal", source: "Your Startup folder", enabled: true },
  { id: "task|\\OneDrive Standalone Update Task", name: "OneDrive Standalone Update Task", command: "%localappdata%\\Microsoft\\OneDrive\\OneDriveStandaloneUpdater.exe", path: "", publisher: "Microsoft Corporation", description: "", source: "Scheduled task at sign in", enabled: true },
];

/* ---------- processes ---------- */
let procData = null, procTimer = null, procBusy = false;
function startProcs() {
  if (procTimer) return;
  loadProcs();
  procTimer = setInterval(loadProcs, 2500);
}
function stopProcs() { clearInterval(procTimer); procTimer = null; }
async function loadProcs() {
  if (procBusy || document.hidden || !$("#modal").classList.contains("hidden")) return;
  procBusy = true;
  try { procData = await call("processes"); renderProcs(); }
  catch (e) { $("#pr-list").innerHTML = `<div class="muted un-empty">Could not read running apps: ${esc(e)}</div>`; }
  finally { procBusy = false; }
}
$("#pr-search").oninput = () => procData && renderProcs();
$("#pr-sort").onchange = () => procData && renderProcs();
const rate = (b) => (b >= 1024 * 1024 ? (b / 1024 / 1024).toFixed(1) + " MB/s" : b >= 1024 ? Math.round(b / 1024) + " KB/s" : "0 MB/s");

function renderProcs() {
  const d = procData;
  const memPct = d.mem_total ? (d.mem_used / d.mem_total) * 100 : 0;
  $("#pr-cpu").textContent = Math.round(d.cpu) + "%";
  $("#pr-cpu-bar").style.width = Math.min(100, d.cpu) + "%";
  $("#pr-mem").textContent = `${fmt(d.mem_used)} of ${fmt(d.mem_total)}`;
  $("#pr-mem-bar").style.width = memPct.toFixed(1) + "%";
  $("#pr-mem-bar").parentElement.className = "meter " + (memPct > 90 ? "bad" : memPct > 80 ? "warn" : "");
  $("#pr-count").textContent = `${d.count} processes`;
  $("#pr-apps").textContent = `from ${d.apps.length} programs`;
  const q = $("#pr-search").value.trim().toLowerCase();
  const by = $("#pr-sort").value;
  const list = d.apps.filter((a) => !q || `${a.name} ${a.description} ${a.publisher}`.toLowerCase().includes(q));
  list.sort({ memory: (a, b) => b.memory - a.memory, cpu: (a, b) => b.cpu - a.cpu || b.memory - a.memory, disk: (a, b) => b.disk - a.disk || b.memory - a.memory, name: (a, b) => a.name.localeCompare(b.name) }[by]);
  $("#pr-list").innerHTML = list.slice(0, 150).map((a) => {
    const sub = [a.description && a.description.toLowerCase() !== a.name.toLowerCase() ? a.description : "", a.publisher].filter(Boolean).join(" · ");
    const endBtn = a.can_end
      ? `<button class="btn ghost small danger" data-end="${esc(a.name)}">End task</button>`
      : `<button class="btn ghost small" disabled title="${esc(a.why_not)}">End task</button>`;
    const reveal = a.path ? `<button class="btn ghost small" data-reveal="${esc(a.path)}">Open in Explorer</button>` : "";
    return `<div class="pr-row">
      <div class="pname"><div class="pn" title="${esc(a.path)}">${esc(a.name)}${a.count > 1 ? `<span class="pr-count">x${a.count}</span>` : ""}</div><div class="muted small">${esc(sub) || "&nbsp;"}</div></div>
      <div class="${a.cpu >= 20 ? "hot" : ""}">${a.cpu.toFixed(1)}%</div>
      <div class="${a.memory >= 2 * 1024 ** 3 ? "hot" : ""}">${fmt(a.memory)}</div>
      <div class="muted">${rate(a.disk)}</div>
      <div class="pact">${reveal}${endBtn}</div>
    </div>`;
  }).join("") || '<div class="muted un-empty">No apps match your search.</div>';
}

document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-end]");
  if (!b) return;
  const name = b.dataset.end;
  const a = procData?.apps.find((x) => x.name === name);
  const many = a && a.count > 1 ? ` all ${a.count} of its processes` : "";
  if (!(await confirmBox(`End ${name}?`, `This closes ${esc(name)}${many} right away. Anything you haven't saved in it will be lost.`, "End task"))) return;
  try {
    const n = await call("process_end", { name });
    toast(n ? `${name} was closed` : `${name} didn't close. It may need to be closed from its own window.`);
  } catch (err) { toast(String(err)); }
  loadProcs();
});
function demoProcs() {
  const j = (v, s = 0.3) => v * (1 - s / 2 + Math.random() * s);
  const app = (name, description, publisher, count, cpu, memory, disk, can_end = true, why_not = "") =>
    ({ name, description, publisher, path: can_end ? `C:\\Program Files\\${name}\\${name}.exe` : `C:\\Windows\\System32\\${name}.exe`, count, cpu: Math.round(j(cpu) * 10) / 10, memory: j(memory, 0.05), disk: j(disk), can_end, why_not });
  const apps = [
    app("chrome", "Google Chrome", "Google LLC", 23, 4.2, 2.9 * DGB, 90000),
    app("Discord", "Discord", "Discord Inc.", 7, 1.1, 780 * DMB, 4000),
    app("steamwebhelper", "Steam Client WebHelper", "Valve Corporation", 9, 0.6, 640 * DMB, 0),
    app("Spotify", "Spotify", "Spotify Ltd", 6, 0.8, 410 * DMB, 12000),
    app("Overwatch", "Overwatch", "Blizzard Entertainment", 1, 31.5, 5.1 * DGB, 4.2 * DMB),
    app("Medal", "Medal", "Medal B.V.", 4, 2.3, 520 * DMB, 1.1 * DMB),
    app("Code", "Visual Studio Code", "Microsoft Corporation", 11, 0.9, 1.3 * DGB, 22000),
    app("svchost", "Host Process for Windows Services", "Microsoft Corporation", 84, 1.4, 1.1 * DGB, 60000, false, "Windows needs this to run."),
    app("explorer", "Windows Explorer", "Microsoft Corporation", 1, 0.4, 210 * DMB, 0, false, "Windows needs this to run."),
    app("MsMpEng", "Antimalware Service Executable", "Microsoft Corporation", 1, 0.7, 330 * DMB, 140000, false, "Windows needs this to run."),
    app("dwm", "Desktop Window Manager", "Microsoft Corporation", 1, 2.1, 160 * DMB, 0, false, "Windows needs this to run."),
    app("NVIDIA app", "NVIDIA App", "NVIDIA Corporation", 3, 0.2, 290 * DMB, 0),
  ];
  return { apps, cpu: Math.round(j(46) * 10) / 10, mem_used: 21.4 * DGB, mem_total: 31.9 * DGB, count: 291 };
}

/* ---------- app updates ---------- */
let updates = null;          // list from winget, or null before the first check
const upState = {};          // id -> { busy, ok, msg }
let upAllRunning = false;
// Updates run one at a time (winget can't install two things at once), in this queue.
let upQueue = Promise.resolve();
const upBusy = () => upAllRunning || Object.values(upState).some((s) => s.busy || s.queued);

/* Progress card, locked buttons and the pulsing sidebar dot while updates run. */
function renderUpProgress() {
  const busy = upBusy();
  setWorking("updates", busy);
  $("#up-check").disabled = busy || $("#up-check").dataset.checking === "1";
  $("#up-check").title = busy ? "Wait for the updates to finish first" : "";
  const now = (updates || []).find((u) => upState[u.id]?.busy);
  const waiting = Object.values(upState).filter((s) => s.queued).length;
  const done = Object.values(upState).filter((s) => !s.busy && !s.queued && s.ran).length;
  $("#up-progress").classList.toggle("hidden", !busy);
  if (!busy) return;
  $("#up-prog-title").textContent = now ? `Updating ${now.name}...` : "Starting updates...";
  $("#up-prog-sub").textContent = [done && `${done} done`, waiting && `${waiting} waiting`].filter(Boolean).join(", ") +
    `${done || waiting ? ". " : ""}Keep Telemetry open until this finishes. You can use other pages meanwhile.`;
}

async function checkUpdates() {
  if (upBusy()) return; // never wipe out updates that are still running
  $("#up-check").dataset.checking = "1";
  $("#up-checking").classList.remove("hidden");
  $("#up-results").classList.add("hidden");
  $("#up-all").classList.add("hidden");
  $("#up-check").disabled = true;
  try {
    updates = (await call("updates_list")) || [];
    Object.keys(upState).forEach((k) => delete upState[k]);
    renderUpdates();
    renderHealth();
  } catch (e) {
    updates = null;
    $("#up-checking").classList.add("hidden");
    $("#up-results").classList.remove("hidden");
    $("#up-list").innerHTML = `<div class="muted un-empty">${esc(e)}</div>`;
    $("#up-count").textContent = "";
  } finally {
    $("#up-check").dataset.checking = "";
    renderUpProgress();
  }
}
$("#up-check").onclick = checkUpdates;

function renderUpdates() {
  $("#up-checking").classList.add("hidden");
  $("#up-results").classList.remove("hidden");
  const left = updates.filter((u) => !upState[u.id]?.ok);
  $("#up-count").textContent = updates.length ? `${left.length} ${left.length === 1 ? "update" : "updates"} ready` : "";
  $("#up-all").classList.toggle("hidden", left.length < 2);
  $("#up-all").disabled = upBusy();
  $("#up-all").textContent = upBusy() ? "Updating..." : "Update all";
  $("#up-list").innerHTML = updates.map((u) => {
    const st = upState[u.id] || {};
    const short = u.id.endsWith("\u2026");
    let act;
    if (st.busy) act = '<span class="up-status muted">Updating...</span>';
    else if (st.queued) act = '<span class="up-status muted">Waiting...</span>';
    else if (st.ok) act = `<span class="badge good">${esc(st.msg || "Updated")}</span>`;
    else if (short) act = '<span class="up-status muted">Update this one from the app itself.</span>';
    else act = `${st.msg ? `<span class="up-status warn">${esc(st.msg)}</span>` : ""}<button class="btn ghost small" data-upd="${esc(u.id)}">${st.msg ? "Try again" : "Update"}</button>`;
    return `<div class="up-row">
      <div class="pname"><div class="pn" title="${esc(u.name)}">${esc(u.name)}</div><div class="muted small">${esc(u.id)}</div></div>
      <div><span class="muted">${esc(u.version)}</span> <span class="muted">to</span> <span class="ver-new">${esc(u.available)}</span></div>
      <div class="pact">${act}</div>
    </div>`;
  }).join("") || '<div class="empty"><div class="cta-title">All up to date</div><div class="muted">winget found no updates for your apps.</div></div>';
  renderUpProgress();
}

function updateOne(id) {
  if (upState[id]?.busy || upState[id]?.queued) return Promise.resolve(false);
  if (!upBusy()) Object.values(upState).forEach((s) => delete s.ran); // new batch, restart the "done" count
  upState[id] = { queued: true };
  renderUpdates();
  const run = upQueue.then(async () => {
    upState[id] = { busy: true };
    renderUpdates();
    try {
      const r = await call("update_app", { id });
      upState[id] = { ok: r.ok, msg: r.message, ran: true };
    } catch (e) {
      upState[id] = { ok: false, msg: String(e), ran: true };
    }
    renderUpdates();
    return upState[id].ok;
  });
  upQueue = run.catch(() => {});
  return run;
}

document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-upd]");
  if (b) updateOne(b.dataset.upd);
});

$("#up-all").onclick = async () => {
  const todo = updates.filter((u) => !upState[u.id]?.ok && !u.id.endsWith("\u2026"));
  if (!(await confirmBox(`Update ${todo.length} apps?`, "Each app updates one after another. Close them first, and save anything open in them. This can take a while.", "Update all"))) return;
  upAllRunning = true;
  const results = await Promise.all(todo.map((u) => updateOne(u.id)));
  upAllRunning = false;
  renderUpdates();
  toast(`${results.filter(Boolean).length} of ${todo.length} apps updated`);
};
const DEMO_UPDATES = [
  { name: "Discord", id: "Discord.Discord", version: "1.0.9170", available: "1.0.9175", source: "winget" },
  { name: "Microsoft Visual Studio Code (User)", id: "Microsoft.VisualStudio.Code", version: "1.106.0", available: "1.107.0", source: "winget" },
  { name: "7-Zip 24.09 (x64)", id: "7zip.7zip", version: "24.09", available: "25.01", source: "winget" },
  { name: "Zoom Workplace", id: "Zoom.Zoom", version: "6.6.2", available: "6.7.0", source: "winget" },
  { name: "Python 3.13", id: "Python.Python.3.13", version: "3.13.9", available: "3.13.11", source: "winget" },
  { name: "Microsoft Visual Studio Community 2022", id: "Microsoft.VisualStudio.2022.Comm\u2026", version: "17.12.3", available: "17.14.5", source: "winget" },
];

/* ---------- your connection ---------- */
const linkSpeed = (bps) => !bps ? "" : bps >= 1e9 ? `${+(bps / 1e9).toFixed(1)} Gbps` : `${Math.round(bps / 1e6)} Mbps`;
let netKind = "";
async function loadConnection() {
  let c = null;
  try { c = await call("connection"); } catch { /* shown below */ }
  netKind = c?.links?.[0] ? (c.links[0].wifi ? "Wi-Fi" : "Cable") : "";
  if (!c || !c.links.length) { $("#net-body").innerHTML = "Not connected to a network right now."; return; }
  $("#net-body").innerHTML = c.links.map((l) => {
    const w = l.wifi ? c.wifi : null;
    const tips = [];
    if (!l.wifi && l.speed && l.speed <= 100e6) tips.push("Your cable only connects at 100 Mbps. That usually means an old or damaged cable, or one plugged into a slow port. A Cat 6 cable (a few dollars) can give 1 Gbps.");
    if (w?.signal != null && w.signal < 50) tips.push("Your Wi-Fi signal is weak. Moving closer to the router, or using a cable, will make things faster and steadier.");
    if (w && w.band.startsWith("2")) tips.push("You're on 2.4 GHz Wi-Fi, the slower band. If your router has a 5 GHz network, join that one when you're nearby.");
    if (l.wifi && !tips.length) tips.push("For online games, a cable is steadier than Wi-Fi even when the signal is good.");
    const sig = w?.signal != null ? `${w.signal}% signal (${w.signal >= 75 ? "strong" : w.signal >= 50 ? "okay" : "weak"})` : "";
    const facts = [l.wifi ? "Wi-Fi" : "Cable", w?.ssid && `"${w.ssid}"`, sig, w?.band, linkSpeed(l.speed) && `link ${linkSpeed(l.speed)}`].filter(Boolean).join(" · ");
    return `<div class="net-link"><div class="pn" style="color:var(--text)">${esc(facts)}</div>
      <div class="muted small">${esc(l.desc)}${l.ip ? ` · this PC ${esc(l.ip)}` : ""}${l.gateway ? ` · router ${esc(l.gateway)}` : ""}</div>
      ${tips.map((t) => `<div class="note net-tip">${esc(t)}</div>`).join("")}</div>`;
  }).join("");
}
$("#net-dns").onclick = async () => {
  const ok = await call("flush_dns").catch(() => false);
  toast(ok ? "DNS cache cleared. Try the site again." : "Windows didn't clear the DNS cache.");
};

/* ---------- speed test ---------- */
let speedRunning = false;
function speedTile(id, value, state) {
  const t = $("#sp-t-" + id);
  t.classList.toggle("active", state === "active");
  t.classList.toggle("done", state === "done");
  $(".sp-num", t).textContent = value == null ? (state === "active" ? "..." : "-") : value >= 100 || id === "ping" ? Math.round(value) : value.toFixed(1);
}
function speedVerdict(r) {
  const d = r.down >= 300 ? "Very fast. Enough for a whole house of 4K streams and big downloads."
    : r.down >= 100 ? "Fast. Great for 4K streaming and online games."
    : r.down >= 25 ? "Good for HD streaming and gaming. Big downloads take a while."
    : r.down >= 10 ? "Slow. HD video may buffer, especially with others online."
    : "Very slow. Expect buffering and slow downloads.";
  const p = r.ping <= 30 ? "Ping is great for gaming." : r.ping <= 70 ? "Ping is fine for most games." : "Ping is high, so online games may feel laggy.";
  return `${d} ${p}`;
}
function showSpeed(r, when) {
  speedTile("ping", r.ping, "done");
  speedTile("down", r.down, "done");
  speedTile("up", r.up, "done");
  $("#sp-jitter").textContent = `Jitter ${r.jitter} ms. Lower is steadier.`;
  $("#spd-title").textContent = speedVerdict(r).split(". ")[0] + ".";
  $("#spd-sub").textContent = speedVerdict(r).split(". ").slice(1).join(". ");
  $("#spd-foot").textContent = [r.isp && `Your provider: ${r.isp}`, r.server && `Test server: ${r.server}`, when && `Tested ${when}`].filter(Boolean).join(" · ");
}
function speedHistory() {
  try { const h = JSON.parse(localStorage.getItem("speedHistory") || "[]"); return Array.isArray(h) ? h : []; } catch { return []; }
}
const median = (a) => { const s = [...a].sort((x, y) => x - y); return s.length ? s[Math.floor(s.length / 2)] : 0; };
function renderSpeedHistory() {
  const h = speedHistory();
  $("#sh-card").classList.toggle("hidden", !h.length);
  if (!h.length) return;
  const mb = (v) => (v >= 100 ? Math.round(v) : v.toFixed(1)) + " Mbps";
  const [last, ...rest] = h;
  const usual = median(rest.map((x) => x.down));
  $("#sh-sum").textContent = rest.length < 2 ? "Run a few more tests over different days to see what's normal for you."
    : last.down < usual * 0.6 ? `Your last test was much slower than usual (${mb(last.down)} vs about ${mb(usual)}). If it stays slow, restart your router${last.via === "Wi-Fi" ? " or move closer to it" : ""}.`
    : last.down > usual * 1.4 ? `Your last test was faster than usual (${mb(last.down)} vs about ${mb(usual)}).`
    : `About the same as usual, around ${mb(usual)} down.`;
  const top = Math.max(...h.map((x) => x.down), 1);
  $("#sh-list").innerHTML = h.slice(0, 10).map((x) => `<div class="pb-row sh-row">
      <div class="muted small" style="flex:0 0 200px">${esc(new Date(x.at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" }))}${x.via ? ` · ${esc(x.via)}` : ""}</div>
      <div class="sh-bar"><div style="width:${Math.max(2, (x.down / top) * 100)}%"></div></div>
      <div class="small" style="flex:0 0 250px;text-align:right">${mb(x.down)} down · ${mb(x.up)} up · ${Math.round(x.ping)} ms</div>
    </div>`).join("");
}
$("#sh-clear").onclick = async () => {
  if (!(await confirmBox("Clear past tests?", "This forgets the speed test results saved in Telemetry. Nothing else changes.", "Clear"))) return;
  localStorage.removeItem("speedHistory");
  renderSpeedHistory();
};
function showLastSpeed() {
  renderSpeedHistory();
  try {
    const last = JSON.parse(localStorage.getItem("lastSpeed") || "null");
    if (last) { showSpeed(last.r, new Date(last.at).toLocaleString()); $("#spd-go").textContent = "Test again"; }
  } catch { /* no saved result */ }
}
$("#spd-go").onclick = async () => {
  if (speedRunning) return;
  speedRunning = true;
  $("#spd-go").disabled = true;
  $("#spd-title").textContent = "Testing...";
  $("#spd-sub").textContent = "Measuring ping first, then download, then upload.";
  ["ping", "down", "up"].forEach((k) => speedTile(k, null, ""));
  const onStep = ({ phase, result }) => {
    if (phase === "ping") speedTile("ping", null, "active");
    if (phase === "down") { speedTile("ping", result.ping, "done"); speedTile("down", null, "active"); }
    if (phase === "down-live" && result.down > 0) speedTile("down", result.down, "active");
    if (phase === "up-live" && result.up > 0) speedTile("up", result.up, "active");
    if (phase === "up") { speedTile("down", result.down, "done"); speedTile("up", null, "active"); }
  };
  let unlisten = null;
  if (DEMO) demoSpeedSteps(onStep); else unlisten = await T.event.listen("speed-progress", (e) => onStep(e.payload));
  try {
    const r = await call("speed_test");
    localStorage.setItem("lastSpeed", JSON.stringify({ r, at: Date.now() }));
    const h = speedHistory();
    h.unshift({ at: Date.now(), down: r.down, up: r.up, ping: r.ping, via: netKind });
    localStorage.setItem("speedHistory", JSON.stringify(h.slice(0, 20)));
    renderSpeedHistory();
    showSpeed(r, "just now");
    $("#spd-go").textContent = "Test again";
  } catch (e) {
    ["ping", "down", "up"].forEach((k) => speedTile(k, null, ""));
    $("#spd-title").textContent = "The test didn't finish";
    $("#spd-sub").textContent = String(e);
  } finally {
    if (unlisten) unlisten();
    speedRunning = false;
    $("#spd-go").disabled = false;
  }
};
function demoSpeedSteps(cb) {
  const r = { ping: 12.4, jitter: 1.8, down: 0, up: 0 };
  cb({ phase: "ping", result: r });
  setTimeout(() => cb({ phase: "down", result: r }), 800);
  [120, 310, 420, 466, 490].forEach((v, i) => setTimeout(() => cb({ phase: "down-live", result: { ...r, down: v } }), 950 + i * 200));
  setTimeout(() => cb({ phase: "up", result: { ...r, down: 487.3 } }), 2000);
  [18, 33, 40].forEach((v, i) => setTimeout(() => cb({ phase: "up-live", result: { ...r, down: 487.3, up: v } }), 2150 + i * 250));
}

/* ---------- drive speed test ---------- */
const BENCH_ROWS = [["seq_read", "Big files, read"], ["seq_write", "Big files, write"], ["rand_read", "Small files, read"], ["rand_write", "Small files, write"]];
const mbsTxt = (v) => (v >= 100 ? Math.round(v).toLocaleString("en-US") : v.toFixed(1)) + " MB/s";
function lastBench(name) { try { return JSON.parse(localStorage.getItem("bench:" + name) || "null"); } catch { return null; } }
function benchVerdict(r) {
  const s = r.seq_read;
  const kind = s >= 5000 ? "a top NVMe SSD" : s >= 1800 ? "a good NVMe SSD" : s >= 380 ? "a SATA SSD" : s >= 100 ? "a hard drive" : "a USB stick or an old hard drive";
  return `About as fast as ${kind}.`;
}
function benchHtml(saved, phase, partial) {
  if (!saved && !phase) return "";
  const r = partial || saved?.r || {};
  const rows = BENCH_ROWS.map(([k, label]) => {
    const running = phase === k;
    const v = r[k];
    const val = running ? '<span class="muted">testing...</span>' : v ? mbsTxt(v) : '<span class="muted">-</span>';
    return `<div class="stat"><div class="k">${label}</div><div class="v ${running ? "pulse" : ""}">${val}</div></div>`;
  }).join("");
  const foot = phase ? "Testing. Try not to use this drive for a moment." : `${benchVerdict(r)} <span class="muted">Tested ${new Date(saved.at).toLocaleDateString()}.</span>`;
  return `<div class="card-title bench-title">Drive speed</div><div class="stats">${rows}</div><div class="small bench-foot">${foot}</div>`;
}

document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-bench]");
  if (!b) return;
  const letter = b.dataset.bench, name = b.dataset.dname;
  const ok = await confirmBox(`Test the speed of ${letter}?`, `Telemetry writes one test file to ${esc(letter)} (up to 1 GB), reads it back, then deletes it. Your own files are not touched. It takes about 30 seconds.`, "Start test");
  if (!ok) return;
  const box = b.closest(".card").querySelector(".bench-box");
  $$("[data-bench]").forEach((x) => (x.disabled = true));
  let partial = {};
  const onStep = (p) => { partial = p.result; box.innerHTML = benchHtml(null, p.phase, p.result); };
  onStep({ phase: "seq_write", result: {} });
  let unlisten = null;
  if (DEMO) demoBenchSteps(onStep); else unlisten = await T.event.listen("bench-progress", (ev) => onStep(ev.payload));
  try {
    const r = await call("bench", { letter });
    const saved = { r, at: Date.now() };
    localStorage.setItem("bench:" + name, JSON.stringify(saved));
    box.innerHTML = benchHtml(saved);
  } catch (err) {
    box.innerHTML = benchHtml(lastBench(name));
    toast(String(err));
  } finally {
    if (unlisten) unlisten();
    $$("[data-bench]").forEach((x) => (x.disabled = false));
  }
});
function demoBenchSteps(cb) {
  const r = { seq_write: 0, seq_read: 0, rand_read: 0, rand_write: 0 };
  setTimeout(() => cb({ phase: "seq_read", result: { ...r, seq_write: 5120.4 } }), 700);
  setTimeout(() => cb({ phase: "rand_read", result: { ...r, seq_write: 5120.4, seq_read: 6830.9 } }), 1400);
  setTimeout(() => cb({ phase: "rand_write", result: { ...r, seq_write: 5120.4, seq_read: 6830.9, rand_read: 78.2 } }), 2100);
}

/* ---------- sensors ---------- */
const SN_POINTS = 60;
const snHist = {};    // key -> recent values
let snTimer = null, snBusy = false, snLast = null;
function startSensors() {
  if (snTimer) return;
  readSensors();
  snTimer = setInterval(readSensors, 1500);
}
function stopSensors() { clearInterval(snTimer); snTimer = null; }
function push(key, v) {
  const h = (snHist[key] ??= []);
  h.push(v == null ? null : Number(v));
  if (h.length > SN_POINTS) h.shift();
  return h;
}
const ghz = (mhz) => (mhz / 1000).toFixed(2) + " GHz";
const mbit = (bps) => { const m = (bps * 8) / 1e6; return (m >= 10 ? Math.round(m) : m.toFixed(1)) + " Mbps"; };
const bytesRate = (b) => (b >= 1e6 ? (b / 1e6).toFixed(1) + " MB/s" : Math.round(b / 1e3) + " KB/s");
function tempClass(t, hot, warm) { return t >= hot ? "bad" : t >= warm ? "warn" : "good"; }

async function readSensors() {
  if (snBusy || document.hidden) return;
  snBusy = true;
  try { snLast = await call("sensors"); renderSensors(snLast); renderThrottle(snLast); }
  catch (e) { $("#sn-tiles").innerHTML = `<div class="card muted">Could not read sensors: ${esc(e)}</div>`; }
  finally { snBusy = false; }
}

/* Throttling: is the CPU or graphics card slowing itself down? Counted over the same 90 seconds as the graphs. */
const thr = { cpuHeat: [], cpuPower: [], gpuHeat: [] };
function renderThrottle(s) {
  const add = (k, v) => { thr[k].push(v); if (thr[k].length > SN_POINTS) thr[k].shift(); };
  add("cpuHeat", s.cpu_thermal_limit != null && s.cpu_thermal_limit < 100);
  add("cpuPower", s.cpu_perf_limit != null && s.cpu_perf_limit < 90 && (s.cpu_load || 0) > 40);
  add("gpuHeat", (s.gpus || []).some((g) => g.thermal_throttle));
  const pct = (k) => thr[k].length ? Math.round((thr[k].filter(Boolean).length / thr[k].length) * 100) : 0;
  const known = s.cpu_perf_limit != null || s.cpu_thermal_limit != null || (s.gpus || []).some((g) => g.thermal_throttle != null);
  const items = [];
  if (pct("cpuHeat")) items.push(["CPU is slowing down because it's too hot", pct("cpuHeat"), "Clean the dust out of the fans and filters and check every fan spins. On a laptop, keep the vents clear and off soft surfaces. Old thermal paste can also cause this."]);
  if (pct("gpuHeat")) items.push(["Graphics card is slowing down because it's too hot", pct("gpuHeat"), "Clean its fans, give the case more airflow, or set a slightly lower frame rate cap in games."]);
  if (pct("cpuPower")) items.push(["CPU is held back by a power limit", pct("cpuPower"), "On a laptop, plug it in and set Windows to Best performance. On a desktop, pick the Balanced or High performance plan in Tweaks, Power."]);
  $("#th-body").innerHTML = !known
    ? "<div class=\"muted\">This PC doesn't report slowdowns, so there's nothing to check here.</div>"
    : items.length
      ? items.map(([t, p, tip]) => `<div class="pb-row"><div><div class="warn">${t}</div><div class="muted small">${tip}</div></div><div class="small warn" title="Over the last 90 seconds">${p}% of the time</div></div>`).join("")
      : '<div class="good" style="font-weight:600">No slowdowns</div><div class="muted small">Your CPU and graphics card are running at full speed. Leave this page open while you play a game to check under load.</div>';
}

// tiles: [key, title, value text, sub text, history, max (null = auto), format for hover]
function renderSensors(s) {
  const tiles = [];
  const memPct = s.mem_total ? (s.mem_used / s.mem_total) * 100 : null;
  if (s.cpu_load != null) {
    const sub = s.cpu_clock ? `${ghz(s.cpu_clock)} right now${s.cpu_base ? ` (base ${ghz(s.cpu_base)})` : ""}` : "";
    tiles.push(["cpu", "CPU", Math.round(s.cpu_load) + "%", sub, push("cpu", s.cpu_load), 100, (v) => Math.round(v) + "%"]);
  }
  (s.gpus || []).forEach((g, i) => {
    const k = "gpu" + i;
    const bits = [];
    if (g.fan != null) bits.push(`fan ${Math.round(g.fan)}%`);
    if (g.power != null) bits.push(`${Math.round(g.power)} W${g.power_limit ? " of " + Math.round(g.power_limit) + " W" : ""}`);
    if (g.clock != null) bits.push(ghz(g.clock));
    if (g.load != null) tiles.push([k, s.gpus.length > 1 ? `GPU ${i + 1}` : "GPU", Math.round(g.load) + "%", bits.join(" · ") || g.name, push(k, g.load), 100, (v) => Math.round(v) + "%"]);
    if (g.temp != null) tiles.push([k + "t", "GPU temperature", deg(g.temp), g.name, push(k + "t", g.temp), null, deg, tempClass(g.temp, 85, 75)]);
    if (g.vram_used != null) {
      const sub = g.vram_total ? `${fmt(g.vram_used)} of ${fmt(g.vram_total)}` : fmt(g.vram_used);
      const pct = g.vram_total ? (g.vram_used / g.vram_total) * 100 : null;
      tiles.push([k + "m", "Video memory", pct != null ? Math.round(pct) + "%" : fmt(g.vram_used), sub, push(k + "m", pct ?? g.vram_used / 1024 ** 3), pct != null ? 100 : null, (v) => (pct != null ? Math.round(v) + "%" : v.toFixed(1) + " GB")]);
    }
  });
  if (memPct != null) tiles.push(["mem", "Memory", Math.round(memPct) + "%", `${fmt(s.mem_used)} of ${fmt(s.mem_total)}`, push("mem", memPct), 100, (v) => Math.round(v) + "%"]);
  if (s.disk_active != null) tiles.push(["disk", "Drive activity", Math.round(s.disk_active) + "%", `Read ${bytesRate(s.disk_read || 0)} · Write ${bytesRate(s.disk_write || 0)}`, push("disk", s.disk_active), 100, (v) => Math.round(v) + "%"]);
  tiles.push(["net", "Internet and network", mbit(s.net_down), `Down now. Up ${mbit(s.net_up)}`, push("net", s.net_down), null, (v) => mbit(v)]);

  $("#sn-tiles").innerHTML = tiles.map(([key, title, val, sub, hist, max, , cls]) => `
    <div class="card" data-sn="${key}">
      <div class="sn-top"><div class="card-title">${esc(title)}</div></div>
      <div class="sn-val ${cls || ""}">${esc(val)}</div>
      <div class="muted small sn-sub">${esc(sub)}</div>
      <div class="spark">${spark(hist, max)}</div>
    </div>`).join("");
  snFormats = Object.fromEntries(tiles.map((t) => [t[0], t[6]]));
  if (snMouse) snHover(snMouse); // keep the hover readout through refreshes

  const temps = [];
  (s.gpus || []).forEach((g) => g.temp != null && temps.push([g.name, g.temp, tempClass(g.temp, 85, 75)]));
  if (s.board_temp != null) temps.push(["Board sensor (rough)", s.board_temp, tempClass(s.board_temp, 90, 75)]);
  getDrives().then((ds) => {
    arr(ds).forEach((d) => d.temp && temps.push([d.name, d.temp, tempCls(d.temp, (d.bus || "").toUpperCase() === "NVME")]));
    $("#sn-temps").innerHTML = temps.map(([n, t, c]) => `<div class="temp-chip"><div class="small">${esc(n)}</div><div class="t ${c}">${deg(t)}</div></div>`).join("") || '<div class="muted">No temperature sensors found.</div>';
  });
}
let snFormats = {};

// A 2px line over a faint fill. Fixed 0 to max for percentages, auto scale for rates.
function spark(hist, max) {
  const W = 300, H = 54;
  const vals = hist.map((v) => v ?? 0);
  const top = max ?? Math.max(1, ...vals) * 1.15;
  const lo = max ? 0 : 0;
  const step = W / (SN_POINTS - 1);
  const x0 = W - (vals.length - 1) * step;
  const pts = vals.map((v, i) => `${(x0 + i * step).toFixed(1)},${(H - ((v - lo) / (top - lo)) * H).toFixed(1)}`);
  const area = pts.length > 1 ? `<polygon class="ar" points="${x0.toFixed(1)},${H} ${pts.join(" ")} ${W},${H}" />` : "";
  return `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none"><line class="grid" x1="0" y1="${H}" x2="${W}" y2="${H}" />${area}<polyline class="ln" points="${pts.join(" ")}" /></svg>`;
}

// Hover a sparkline: crosshair and the value at that moment.
let snMouse = null;
document.addEventListener("mousemove", (e) => {
  snMouse = $("#page-sensors").contains(e.target) ? { clientX: e.clientX, clientY: e.clientY } : null;
  snHover(snMouse);
});
function snHover(m) {
  const el = m && document.elementFromPoint(m.clientX, m.clientY);
  const sp = el && el.closest("#page-sensors .spark");
  const e = m;
  $$("#page-sensors .spark-tip, #page-sensors .spark .cross").forEach((x) => x.remove());
  if (!sp) return;
  const key = sp.closest("[data-sn]").dataset.sn;
  const hist = snHist[key] || [];
  if (!hist.length) return;
  const r = sp.getBoundingClientRect();
  const frac = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
  const fromEnd = Math.round((1 - frac) * (SN_POINTS - 1));
  const idx = hist.length - 1 - fromEnd;
  if (idx < 0 || hist[idx] == null) return;
  const x = ((SN_POINTS - 1 - fromEnd) / (SN_POINTS - 1)) * 300;
  sp.querySelector("svg").insertAdjacentHTML("beforeend", `<line class="cross" x1="${x}" y1="0" x2="${x}" y2="54" />`);
  const ago = Math.round(fromEnd * 1.5);
  sp.insertAdjacentHTML("beforeend", `<div class="spark-tip" style="left:${(x / 300) * 100}%">${esc((snFormats[key] || String)(hist[idx]))} <span class="muted">${ago ? ago + " s ago" : "now"}</span></div>`);
}
let demoT = 0;
function demoSensors() {
  demoT++;
  const w = (base, amp, p = 7) => Math.max(0, base + amp * Math.sin(demoT / p) + (Math.random() - 0.5) * amp);
  return {
    cpu_load: w(38, 14), cpu_clock: w(4950, 180), cpu_base: 3700, mem_used: 21.4 * DGB + w(0, 0.3) * DGB, mem_total: 31.9 * DGB,
    gpus: [{ name: "NVIDIA GeForce RTX 4070 SUPER", load: w(92, 6), temp: w(66, 3, 15), fan: w(48, 4, 15), power: w(198, 14), power_limit: 220, clock: w(2715, 40), vram_used: 9.6 * DGB, vram_total: 12 * DGB, thermal_throttle: location.hash.includes("throttle") && demoT % 4 === 0 }],
    disk_read: w(4e6, 4e6, 3), disk_write: w(1.2e6, 1e6, 4), disk_active: w(6, 5, 3), net_down: w(1.6e6, 1.2e6, 5), net_up: w(90e3, 60e3, 5), board_temp: 41.8,
    cpu_perf_limit: 100, cpu_thermal_limit: location.hash.includes("throttle") && demoT % 3 ? 82 : 100,
  };
}

/* ---------- health score ---------- */
// Each check: [points off, title, detail, page that fixes it]. Only data already loaded is used,
// so nothing slow runs just for the score. App updates and junk count once you've checked them.
let ovData = null;
async function healthChecks() {
  const out = [];
  const [ov, ds, sp, st, pb, win, bat, sec, devs, mem] = await Promise.all([
    ovData ? Promise.resolve(ovData) : call("overview"),
    getDrives().catch(() => null),
    getSpecs().catch(() => null),
    getStartup().catch(() => null),
    problemsData ? Promise.resolve(problemsData) : call("problems").then((x) => (problemsData = x)).catch(() => null),
    getWin().catch(() => null),
    getBattery().catch(() => null),
    getSec().catch(() => null),
    getDevices(),
    getMem(),
  ]);
  if (mem?.errors) out.push([12, "Your RAM failed Windows' memory test", "Faulty or unstable memory causes crashes. See the Problems page.", "problems"]);
  for (const d of ov?.drives || []) {
    const tr = spaceTrend(d.letter, d.free);
    if (tr && tr.days < 60) out.push([5, `${d.letter} will be full in ${Math.max(1, Math.round(tr.days / 7))} ${tr.days < 14 ? "week or two" : "weeks"}`, tr.text, "space"]);
  }
  const badDev = (devs || []).filter((d) => !d.disabled);
  if (badDev.length) out.push([Math.min(6, 3 * badDev.length), badDev.length === 1 ? `${badDev[0].name} has a problem` : `${badDev.length} devices have a problem`, "Usually a missing or broken driver.", "problems"]);
  if (sec?.antivirus?.length) {
    const on = sec.antivirus.filter((a) => a.on);
    const defsDays = sec.defs_updated ? (Date.now() / 1000 - sec.defs_updated) / 86400 : 0;
    if (!on.length) out.push([15, "No antivirus is running", "Turn on Microsoft Defender in Windows Security.", "windows"]);
    else if (on.some((a) => a.outdated) || defsDays > 7) out.push([4, "Your antivirus is out of date", "Its virus list needs an update. Windows Update usually handles it.", "windows"]);
  }
  if (sec?.firewall?.some(([, v]) => !v)) out.push([5, "Your firewall is partly off", "Turn it back on in Windows Security.", "windows"]);
  if (win?.last_ok) {
    const d = Math.floor((Date.now() / 1000 - win.last_ok.when) / 86400);
    if (d > 70) out.push([10, `Windows hasn't updated in ${d} days`, "Missing updates leave security holes open.", "windows"]);
    else if (d > 45) out.push([5, `Windows hasn't updated in ${d} days`, "Check Windows Update.", "windows"]);
  }
  if (win?.restart_pending) out.push([2, "A restart is waiting to finish updates", "Restart when you get a chance.", "windows"]);
  for (const b of bat?.batteries || []) {
    if (b.health < 50) out.push([8, "Your battery is worn out", `It holds ${b.health}% of its original charge. A new battery would last much longer.`, "specs"]);
    else if (b.health < 70) out.push([3, "Your battery is wearing", `It holds ${b.health}% of its original charge.`, "specs"]);
  }
  if (pb?.read) {
    const b = pb.blue_screens.length, sd = pb.shutdowns.length;
    if (b) out.push([Math.min(20, 6 * b), `${b} blue ${b === 1 ? "screen" : "screens"} in the last 30 days`, b === 1 ? "Windows crashed once. See what caused it." : "Windows keeps crashing. See what's causing it.", "problems"]);
    if (sd >= 2) out.push([Math.min(10, 2 * sd), `${sd} sudden shutdowns in the last 30 days`, "The PC turned off without shutting down properly.", "problems"]);
    if (pb.hardware >= 5) out.push([8, `${pb.hardware} hardware errors in the last 30 days`, "Often an unstable overclock or XMP setting.", "problems"]);
    const gn = (pb.gpu_resets || 0) + (pb.gpu_errors || 0);
    if (gn >= 2) out.push([Math.min(10, 2 * gn), `Your graphics driver crashed ${gn} times in 30 days`, "Screen freezes, black flashes or games closing. See how to fix it.", "problems"]);
  }
  ovData = ov;
  for (const d of ov?.drives || []) {
    const pct = d.total ? (d.free / d.total) * 100 : 100;
    const isC = d.letter.toUpperCase() === "C:";
    if (isC && pct < 5) out.push([25, `${d.letter} is almost full`, `Only ${fmt(d.free)} left. Windows slows down and updates fail when it's this full.`, "clean"]);
    else if (isC && pct < 10) out.push([15, `${d.letter} is getting full`, `${fmt(d.free)} left. Aim for at least 15% free.`, "clean"]);
    else if (isC && pct < 15) out.push([6, `${d.letter} is fairly full`, `${fmt(d.free)} left.`, "space"]);
    else if (!isC && pct < 5) out.push([4, `${d.letter} is almost full`, `${fmt(d.free)} left.`, "space"]);
  }
  for (const d of arr(ds)) {
    const h = (d.health || "").toLowerCase();
    const life = typeof d.wear === "number" ? 100 - d.wear : null;
    if (h === "unhealthy") out.push([35, `${d.name} reports a problem`, "Back up anything important on it now.", "drives"]);
    else if (h === "warning") out.push([15, `${d.name} has a health warning`, "Keep a backup of what's on it.", "drives"]);
    if (life != null && life < 50) out.push([15, `${d.name} is worn`, `${life}% life left. Plan to replace it.`, "drives"]);
    else if (life != null && life < 80) out.push([4, `${d.name} has some wear`, `${life}% life left.`, "drives"]);
    const nvme = (d.bus || "").toUpperCase() === "NVME";
    if (d.temp && d.temp >= (nvme ? 70 : 55)) out.push([5, `${d.name} is running hot`, `${deg(d.temp)}. Check the airflow around it.`, "drives"]);
    if ((d.readErrors || 0) + (d.writeErrors || 0) > 0) out.push([8, `${d.name} has read or write errors`, "Keep a backup of what's on it.", "drives"]);
  }
  if (Array.isArray(st)) {
    const on = st.filter((x) => x.enabled).length;
    if (on > 12) out.push([10, `${on} apps open when you sign in`, "Turning a few off makes startup faster.", "startup"]);
    else if (on > 8) out.push([5, `${on} apps open when you sign in`, "Turning a few off makes startup faster.", "startup"]);
  }
  const up = sp?.os?.bootedHours;
  if (up > 24 * 14) out.push([5, `Your PC has been on for ${hours(up)}`, "A restart clears out memory and finishes updates.", null]);
  else if (up > 24 * 7) out.push([2, `Your PC has been on for ${hours(up)}`, "A restart now and then keeps things smooth.", null]);
  for (const d of await getDisplays()) {
    if (lowHz(d)) out.push([4, `Your screen runs at ${d.hz} Hz but can do ${d.max_hz} Hz`, "Switching makes games and the mouse feel much smoother.", "specs"]);
  }
  for (const g of arr(sp?.gpu)) {
    const m = driverMonths(g.driverDate);
    if (m >= 6 && GAMING_GPU.test(g.name || "")) out.push([m >= 12 ? 4 : 2, `Your graphics driver is ${m} months old`, `Newer drivers from ${/nvidia|geforce|rtx|gtx/i.test(g.name) ? "the NVIDIA app" : /radeon|amd/i.test(g.name) ? "AMD Software" : "Intel's driver tool"} fix bugs and speed up new games.`, "specs"]);
  }
  const ram = arr(sp?.ram);
  const rated = Math.max(0, ...ram.map((r) => r.speed || 0)), running = Math.max(0, ...ram.map((r) => r.configured || 0));
  const mix = ramMix(ram);
  const crashy = pb?.read && (pb.blue_screens.length || pb.hardware >= 5);
  if (mix.length) out.push([crashy ? 8 : 4, "Your RAM sticks don't match", `Different ${andList(mix)}. Mixed sticks can cause random crashes.${crashy ? " Your PC has been crashing, so this is worth fixing." : ""}`, "specs"]);
  else if (rated && running && running < rated * 0.9) out.push([3, "Your RAM runs below its rated speed", `${running} of ${rated} MT/s. Turning on XMP or EXPO in the BIOS gives free speed.`, "specs"]);
  if (Array.isArray(updates)) {
    const n = updates.filter((u) => !upState[u.id]?.ok).length;
    if (n >= 10) out.push([6, `${n} apps have updates`, "Updates fix bugs and security holes.", "updates"]);
    else if (n >= 3) out.push([3, `${n} apps have updates`, "Updates fix bugs and security holes.", "updates"]);
  }
  if (scanData) {
    const junk = sum(scanData.items);
    if (junk > 20 * 1024 ** 3) out.push([8, `${fmt(junk)} of junk found`, "Clear it on the Clean page.", "clean"]);
    else if (junk > 5 * 1024 ** 3) out.push([4, `${fmt(junk)} of junk found`, "Clear it on the Clean page.", "clean"]);
  }
  return out.sort((a, b) => b[0] - a[0]);
}

let healthBusy = false;
let lastHealth = null;
// Tips are hidden by their title with the numbers taken out, so "12 apps" and "13 apps" stay hidden together.
const tipKey = (t) => t.replace(/[\d.,]+/g, "#").trim();
document.addEventListener("click", (e) => {
  const h = e.target.closest("[data-hide]");
  if (!h) return;
  if (!settings.hidden.includes(h.dataset.hide)) settings.hidden.push(h.dataset.hide);
  saveSettings();
  renderHealth();
  toast("Hidden. You can show it again in Settings.");
});
async function renderHealth() {
  if (healthBusy) { renderHealth.again = true; return; }
  healthBusy = true;
  try {
    const checks = (await healthChecks()).filter((c) => !settings.hidden.includes(tipKey(c[1])));
    const score = Math.max(0, 100 - checks.reduce((a, c) => a + c[0], 0));
    const [label, cls] = score >= 90 ? ["Great shape", "good"] : score >= 75 ? ["Good, with a few things to fix", "good"] : score >= 50 ? ["Needs a tune up", "warn"] : ["Needs attention", "bad"];
    lastHealth = { score, label, checks };
    const color = { good: "var(--good)", warn: "var(--warn)", bad: "var(--bad)" }[cls];
    const C = 2 * Math.PI * 54;
    $("#hs-ring").innerHTML = `<svg viewBox="0 0 132 132"><circle class="bg" cx="66" cy="66" r="54" fill="none" stroke-width="12" /><circle class="fg" cx="66" cy="66" r="54" fill="none" stroke-width="12" stroke-linecap="round" stroke="${color}" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - score / 100)}" /></svg><div class="hs-num"><b>${score}</b><span class="muted small">of 100</span></div>`;
    $("#hs-title").textContent = label;
    $("#hs-list").innerHTML = checks.length
      ? checks.slice(0, 6).map(([pts, t, d, page]) => `<div class="hs-item"><span class="hs-pts warn">-${pts}</span><div class="hs-t"><div>${esc(t)}</div><div class="muted small">${esc(d)}</div></div>${page ? `<button class="btn ghost small" data-goto="${page}">Fix</button>` : ""}<button class="hs-hide" title="Hide this tip" data-hide="${esc(tipKey(t))}">&times;</button></div>`).join("")
      : '<div class="hs-ok">Nothing to fix right now. Check app updates and run a junk scan for the full picture.</div>';
  } finally {
    healthBusy = false;
    if (renderHealth.again) { renderHealth.again = false; renderHealth(); }
  }
}

/* ---------- copy a report for whoever helps you ---------- */
async function buildReport() {
  if (!lastHealth) await renderHealth();
  if (!specsText) await renderSpecs().catch(() => {});
  const [ov, ds, win, sec] = await Promise.all([
    ovData ? Promise.resolve(ovData) : call("overview").catch(() => null),
    getDrives().catch(() => null),
    getWin().catch(() => null),
    getSec().catch(() => null),
  ]);
  const pb = problemsData;
  const L = [];
  const inst = await getInstalled();
  L.push(`Telemetry report (v${$("#app-ver")?.textContent?.replace(/^v/, "") || "?"}${inst === true ? ", installed" : inst === false ? ", portable" : ""}), ${new Date().toLocaleString()}`);
  if (lastHealth) {
    L.push("", `Health score: ${lastHealth.score}/100, ${lastHealth.label}`);
    lastHealth.checks.forEach(([pts, t, d]) => L.push(`  -${pts} ${t}. ${d}`));
  }
  if (specsText) L.push("", "Specs:", ...specsText.split("\n").map((x) => "  " + x));
  if (ov?.drives?.length) L.push("", "Space:", ...ov.drives.map((d) => `  ${d.letter} ${fmt(d.free)} free of ${fmt(d.total)}`));
  if (Array.isArray(ds) && ds.length) L.push("", "Drive health:", ...ds.map((d) => `  ${d.name} (${[d.media, d.bus].filter(Boolean).join(" ")}): ${d.health}${d.wear != null ? `, ${100 - d.wear}% life left` : ""}${d.temp ? `, ${deg(d.temp)}` : ""}${(d.readErrors || 0) + (d.writeErrors || 0) ? `, ${(d.readErrors || 0) + (d.writeErrors || 0)} read/write errors` : ""}`));
  if (pb?.read) {
    L.push("", `Problems in the last ${pb.days} days:`);
    L.push(`  Blue screens: ${pb.blue_screens.length}${pb.blue_screens.length ? " (" + pb.blue_screens.slice(0, 5).map((b) => `${b.name || b.code} ${when(b.when)}`).join("; ") + ")" : ""}`);
    L.push(`  Sudden shutdowns: ${pb.shutdowns.length}`, `  Hardware errors: ${pb.hardware}`, `  Graphics driver resets: ${pb.gpu_resets || 0}, driver errors: ${pb.gpu_errors || 0}${pb.gpu_maker ? ` (${pb.gpu_maker})` : ""}`);
    pb.apps.slice(0, 5).forEach((a) => L.push(`  ${a.app}: ${a.crashes} crashes, ${a.hangs} hangs`));
  }
  const devs = (await getDevices()) || [];
  const mt = await getMem();
  if (mt) L.push("", `Memory test: ${mt.errors ? "FOUND ERRORS" : "passed"} ${ago(mt.when)}`);
  if (devs.some((d) => !d.disabled)) L.push("", "Devices with problems:", ...devs.filter((d) => !d.disabled).map((d) => `  ${d.name} (code ${d.code})`));
  if (win) {
    L.push("", "Windows:");
    if (win.last_ok) L.push(`  Last update ${ago(win.last_ok.when)}: ${win.last_ok.title}`);
    if (win.restart_pending) L.push("  A restart is waiting to finish updates");
    if (win.failed.length) L.push(`  ${win.failed.length} failed updates recently`);
    L.push(`  Restore points: ${win.restore_points.length}${win.protection_on === false ? " (System Protection is off)" : ""}`);
  }
  if (sec?.antivirus?.length) {
    const on = sec.antivirus.filter((a) => a.on).map((a) => a.name);
    L.push(`  Antivirus: ${on.length ? on.join(", ") : "none running"}${sec.firewall.some(([, v]) => !v) ? ", firewall partly off" : ""}`);
  }
  return L.join("\n");
}
$("#hs-copy").onclick = async () => {
  const b = $("#hs-copy");
  b.disabled = true; b.textContent = "Putting it together...";
  try { await navigator.clipboard.writeText(await buildReport()); toast("Report copied. Paste it into a message."); }
  catch { toast("Could not copy"); }
  b.disabled = false; b.textContent = "Copy report for help";
};

/* ---------- windows: updates and restore points ---------- */
let winData = null, winP = null;
const getWin = () => (winP ??= call("win_status").then((x) => (winData = x)));
let secData = null, secP = null;
const getSec = () => (secP ??= call("security").then((x) => (secData = x)));
async function loadWin() {
  $("#ws-body").innerHTML = '<div class="card muted">Checking Windows...</div>';
  winP = null; secP = null;
  try { await Promise.all([getWin(), getSec().catch(() => null)]); } catch (e) { toast(String(e)); }
  renderWin();
  renderHealth();
}
$("#ws-refresh").onclick = loadWin;
function renderWin() {
  const w = winData;
  if (!w) { $("#ws-body").innerHTML = '<div class="card muted">Couldn\'t check Windows.</div>'; return; }
  const days = w.last_ok ? Math.floor((Date.now() / 1000 - w.last_ok.when) / 86400) : null;
  const [ucls, utitle] = days == null ? ["warn", "Couldn't read the update history"] : days <= 35 ? ["good", "Windows is up to date"] : days <= 70 ? ["warn", `No updates for ${days} days`] : ["bad", `No updates for ${days} days`];
  const notes = [];
  if (w.restart_pending) notes.push('<div class="note">A restart is waiting to finish installing updates. Restart when you get a chance.</div>');
  if (w.paused_until) notes.push(`<div class="note">Updates are paused until ${esc(when(w.paused_until))}.</div>`);
  if (w.failed.length) notes.push(`<div class="note">${w.failed.length} ${w.failed.length === 1 ? "update" : "updates"} failed to install recently. Windows usually retries on its own. If it keeps failing, run Windows Update and restart.<div class="muted small" style="margin-top:6px">${w.failed.map((f) => esc(f.title)).join("<br>")}</div></div>`);
  const upd = `<div class="card"><div class="card-title">Windows Update</div>
    <div class="cta-title ${ucls}">${esc(utitle)}</div>
    <div class="muted">${w.last_ok ? `Last update: ${esc(w.last_ok.title)}, ${ago(w.last_ok.when)}.` : "Open Windows Update to check."}</div>
    ${notes.join("")}
    <div class="ws-actions"><button class="btn ghost" data-openwin="windowsupdate">Open Windows Update</button></div></div>`;
  const on = w.protection_on;
  const pts = w.restore_points.slice(0, 6).map((r) => `<div class="pb-row"><div>${esc(r.name || "Restore point")}</div><div class="muted small" title="${esc(when(r.when))}">${ago(r.when)}</div></div>`).join("");
  const rp = `<div class="card"><div class="card-title">Restore points</div>
    <div class="cta-title ${on === false ? "warn" : "good"}">${on === false ? "System Protection is off" : w.restore_points.length ? "You can undo bad changes" : "No restore points yet"}</div>
    <div class="muted">A restore point is a snapshot of Windows settings, drivers and programs. If an update or driver breaks something, you can go back to it. Your files aren't touched either way.</div>
    ${pts ? `<div style="margin-top:10px">${pts}</div>` : ""}
    <div class="ws-actions">
      ${on === false ? '<button class="btn primary" id="ws-enable">Turn on System Protection</button>' : '<button class="btn primary" id="ws-make">Make a restore point</button>'}
      <button class="btn ghost" data-openwin="restore">Go back to a restore point</button>
    </div></div>`;
  $("#ws-body").innerHTML = upd + secCard() + rp;
  $("#ws-make")?.addEventListener("click", makeRestorePoint);
  $("#ws-enable")?.addEventListener("click", enableRestore);
}
function secCard() {
  const s = secData;
  if (!s) return "";
  const on = s.antivirus.filter((a) => a.on);
  const now = Date.now() / 1000;
  const defsDays = s.defs_updated ? Math.floor((now - s.defs_updated) / 86400) : null;
  const fwOff = s.firewall.filter(([, v]) => !v).map(([n]) => n);
  const [cls, title] = !s.antivirus.length ? ["warn", "Couldn't read your antivirus"] : !on.length ? ["bad", "No antivirus is running"] : on.some((a) => a.outdated) || defsDays > 7 ? ["warn", "Your antivirus is out of date"] : fwOff.length ? ["warn", "Your firewall is partly off"] : ["good", "You're protected"];
  const rows = [];
  if (s.antivirus.length) rows.push(["Antivirus", on.length ? on.map((a) => esc(a.name)).join(", ") : `${esc(s.antivirus[0].name)} (off)`]);
  if (defsDays != null) rows.push(["Virus definitions", defsDays <= 0 ? "Updated today" : `Updated ${ago(s.defs_updated)}`]);
  if (s.last_scan) rows.push(["Last scan", ago(s.last_scan).replace(/^./, (c) => c.toUpperCase())]);
  if (s.firewall.length) rows.push(["Firewall", fwOff.length ? `Off for ${fwOff.map(esc).join(", ")} networks` : "On"]);
  const why = !on.length && s.antivirus.length ? '<div class="note">Turn on Microsoft Defender in Windows Security. It\'s free, built in and good enough for most people.</div>'
    : fwOff.includes("Public") ? '<div class="note">The firewall is off for public networks, like cafe or hotel Wi-Fi. Turn it back on in Windows Security.</div>' : "";
  return `<div class="card"><div class="card-title">Security</div>
    <div class="cta-title ${cls}">${esc(title)}</div>
    <div style="margin-top:6px">${rows.map(([k, v]) => `<div class="pb-row"><div class="muted">${k}</div><div>${v}</div></div>`).join("")}</div>
    ${why}
    <div class="ws-actions"><button class="btn ghost" data-openwin="security">Open Windows Security</button></div></div>`;
}
async function makeRestorePoint() {
  const b = $("#ws-make");
  b.disabled = true; b.textContent = "Making one... (up to a minute)";
  try { toast(await call("restore_point_create")); winP = null; await getWin(); } catch (e) { toast(String(e)); }
  renderWin();
}
async function enableRestore() {
  if (!(await confirmBox("Turn on System Protection?", "Windows will keep restore points for your Windows drive. It uses a bit of disk space (Windows picks the amount, usually a few GB) and deletes the oldest points when that fills up.", "Turn on"))) return;
  try { await call("restore_enable"); toast("System Protection is on"); winP = null; await getWin(); } catch (e) { toast(String(e)); }
  renderWin();
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-openwin]");
  if (b) call("open_windows", { id: b.dataset.openwin }).catch((err) => toast(String(err)));
});

/* ---------- screens ---------- */
let displaysP = null;
const getDisplays = () => (displaysP ??= call("displays").catch(() => []));
// Running well below what the screen can do. Ignore 59 vs 60 style rounding.
const lowHz = (d) => d.max_hz >= 100 && d.hz < d.max_hz - 5;

/* ---------- graphics driver age ---------- */
const GAMING_GPU = /nvidia|geforce|radeon|\bamd\b|intel\(r\) arc|\barc\b/i;
function driverMonths(d) {
  const t = Date.parse(d || "");
  return isNaN(t) ? 0 : Math.max(0, Math.floor((Date.now() - t) / (30.44 * 86400000)));
}
function driverAge(d) {
  const m = driverMonths(d);
  return m < 1 ? "this month" : m < 12 ? `${m} ${m === 1 ? "month" : "months"} old` : `${Math.floor(m / 12)} ${m < 24 ? "year" : "years"} old`;
}

/* ---------- battery ---------- */
let batteryP = null;
const getBattery = () => (batteryP ??= call("battery"));

/* ---------- problems ---------- */
let problemsData = null;
const ago = (t) => {
  const d = Math.floor((Date.now() / 1000 - t) / 86400);
  return d <= 0 ? "today" : d === 1 ? "yesterday" : `${d} days ago`;
};
const when = (t) => new Date(t * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
async function loadProblems() {
  $("#pb-body").innerHTML = '<div class="card muted">Reading Windows\' logs...</div>';
  devicesP = null; memP = null;
  getDevices().then(renderDevices);
  try { problemsData = await call("problems"); } catch (e) { problemsData = null; toast(String(e)); }
  renderProblems();
  getMem().then(renderMem);
  renderHealth();
}
$("#pb-refresh").onclick = loadProblems;
let memP = null;
const getMem = () => (memP ??= call("memory_test").catch(() => undefined));
function renderMem(m) {
  if (m === undefined) { $("#mt-body").innerHTML = ""; return; }
  const bsods = problemsData?.blue_screens?.length || 0;
  const [cls, title, sub] = !m ? ["muted", "Never tested", bsods ? "You've had blue screens lately. A memory test is a good way to rule out bad RAM." : "Worth running if you get blue screens or random crashes."]
    : m.errors ? ["bad", "Your RAM failed the memory test", `Windows' memory test found errors ${ago(m.when)}. If you use XMP or EXPO, turn it off and test again. If errors stay, a RAM stick is faulty.`]
    : ["good", "Your RAM passed", `Windows' memory test found no errors ${ago(m.when)}.`];
  $("#mt-body").innerHTML = `<div class="card"><div class="card-title">Memory test</div>
    <div class="cta-title ${cls}">${title}</div><div class="muted">${sub}</div>
    <div class="ws-actions"><button class="btn ghost" id="mt-run">Run a memory test</button></div></div>`;
  $("#mt-run").onclick = async () => {
    if (!(await confirmBox("Run a memory test?", "This opens Windows Memory Diagnostic. It asks whether to restart now or at your next restart. The test runs before Windows starts and takes about 10 to 20 minutes. Save your work first if you pick restart now. The result shows up here afterwards.", "Open it"))) return;
    call("open_windows", { id: "memtest" }).catch((e) => toast(String(e)));
  };
}
let devicesP = null;
const getDevices = () => (devicesP ??= call("device_problems").catch(() => null));
function renderDevices(list) {
  if (!Array.isArray(list)) { $("#dv-body").innerHTML = ""; return; }
  const bad = list.filter((d) => !d.disabled), off = list.filter((d) => d.disabled);
  const row = (d) => `<div class="pb-row"><div><div>${esc(d.name)}</div><div class="muted small">${esc(d.meaning)}</div></div><div class="muted small">${esc(d.class || "")}</div></div>`;
  $("#dv-body").innerHTML = `<div class="card"><div class="card-title">Devices</div>
    <div class="cta-title ${bad.length ? "warn" : "good"}">${bad.length ? `${bad.length} ${bad.length === 1 ? "device has" : "devices have"} a problem` : "All devices are working"}</div>
    <div class="muted">${bad.length ? "These show a yellow warning in Device Manager. A missing or broken driver is the usual cause." : "Nothing shows a warning in Device Manager."}</div>
    ${bad.length ? `<div style="margin-top:10px">${bad.map(row).join("")}</div>` : ""}
    ${off.length ? `<div class="muted small" style="margin-top:10px">Turned off on purpose: ${off.map((d) => esc(d.name)).join(", ")}</div>` : ""}
    <div class="ws-actions"><button class="btn ghost" data-openwin="devices">Open Device Manager</button></div></div>`;
}
function renderProblems() {
  const p = problemsData;
  if (!p || !p.read) { $("#pb-body").innerHTML = '<div class="card muted">Telemetry couldn\'t read Windows\' logs on this PC.</div>'; return; }
  const appCount = p.apps.reduce((a, x) => a + x.crashes + x.hangs, 0);
  const gr = p.gpu_resets || 0, ge = p.gpu_errors || 0, gn = gr + ge;
  const serious = p.blue_screens.length + p.shutdowns.length + (p.hardware ? 1 : 0) + gn;
  const [cls, title, sub] = serious === 0 && appCount === 0 ? ["good", "No problems", "Nothing crashed in the last 30 days. Nice."]
    : serious === 0 ? ["good", "Windows is stable", `Only app crashes, ${appCount} in total. Those are usually the app's own bugs.`]
    : p.blue_screens.length >= 3 || p.hardware >= 5 || gn >= 5 ? ["bad", "Your PC is crashing", "Look at the details below. Repeated crashes usually have one cause you can fix."]
    : ["warn", "A few problems", "One off crashes happen. Keep an eye on it if they repeat."];
  const card = (head, body) => `<div class="card"><div class="card-title">${head}</div>${body}</div>`;
  const none = (t) => `<div class="muted">${t}</div>`;
  const bs = p.blue_screens.map((b) => `<div class="pb-row"><div><div class="pn">${esc(b.name || "Blue screen")} ${b.code ? `<span class="muted pb-code">${esc(b.code)}</span>` : ""}</div><div class="muted small">${esc(b.meaning)}</div></div><div class="muted small" title="${esc(when(b.when))}">${ago(b.when)}</div></div>`).join("");
  const sd = p.shutdowns.length ? `<div class="muted small" style="margin-bottom:8px">The PC turned off without shutting down properly. Causes: a power cut, holding the power button, a frozen PC, or a power supply or overheating problem if it happens during games.</div>` + p.shutdowns.slice(0, 8).map((t) => `<div class="pb-row"><div>${esc(when(t))}</div><div class="muted small">${ago(t)}</div></div>`).join("") : none("None. Every shutdown was a normal one.");
  const hw = p.hardware ? `<div class="pb-row"><div><div class="pn">${p.hardware} hardware ${p.hardware === 1 ? "error" : "errors"}</div><div class="muted small">Your CPU, memory or PCIe devices reported errors that Windows fixed on the fly. A few is fine. Many usually means an unstable overclock or XMP setting, or a loose or failing part.</div></div><div class="muted small">${ago(p.hardware_last)}</div></div>` : none("None reported.");
  const app = p.gpu_maker === "NVIDIA" ? "the NVIDIA app" : p.gpu_maker === "AMD" ? "AMD Software" : "your graphics maker's app";
  const gpu = gn ? `<div class="pb-row"><div><div class="pn">${[gr && `Stopped responding ${gr === 1 ? "once" : gr + " times"}`, ge && `${ge} driver ${ge === 1 ? "error" : "errors"}`].filter(Boolean).join(", ")}</div><div class="muted small">Your ${esc(p.gpu_maker || "graphics")} driver hit a problem and Windows restarted it. You'd notice the screen freezing or going black for a few seconds, or a game closing. ${gn < 3 ? "Once or twice can just be a game's bug." : "This keeps happening, so it has a cause you can fix."}</div></div><div class="muted small" title="${esc(when(p.gpu_last))}">${ago(p.gpu_last)}</div></div>`
    + (gn >= 3 ? `<div class="note">Try these in order, and stop when it stops:<ol class="pb-steps"><li>Reinstall the graphics driver with a clean install (in ${app}, pick the clean install option).</li><li>Undo any graphics card overclock or undervolt (for example, reset MSI Afterburner to default).</li><li>Watch the graphics card temperature on the Sensors page while gaming. Over 85°C, clean the dust out.</li><li>Check that the power cables to the graphics card are pushed all the way in.</li><li>If it still happens, the card or power supply may be failing.</li></ol></div>` : "")
    : none("No crashes. Your graphics driver has been stable.");
  const apps = p.apps.length ? p.apps.map((a) => `<div class="pb-row"><div><div class="pn">${esc(a.app)}</div><div class="muted small">${[a.crashes && `${a.crashes} ${a.crashes === 1 ? "crash" : "crashes"}`, a.hangs && (a.hangs === 1 ? "stopped responding once" : `stopped responding ${a.hangs} times`)].filter(Boolean).join(", ")}</div></div><div class="muted small">${ago(a.last)}</div></div>`).join("") + '<div class="muted small" style="margin-top:8px">Apps that crash a lot: update them on the App updates page, or reinstall them.</div>' : none("No app crashes.");
  $("#pb-body").innerHTML = `
    <div class="card pb-summary"><div class="pb-count"><div class="big ${cls}">${serious + appCount}</div><div class="muted small">in 30 days</div></div><div><div class="cta-title ${cls}">${title}</div><div class="muted">${sub}</div></div></div>
    ${card("Blue screens", bs || none("None. Windows hasn't crashed."))}
    ${card("Graphics driver", gpu)}
    <div class="pb-grid">${card("Sudden shutdowns", sd)}${card("Hardware errors", hw)}</div>
    ${card("Apps that crashed", apps)}`;
}

/* ---------- duplicate files ---------- */
let dupesRunning = false;
$("#dp-go").onclick = async () => {
  if (dupesRunning) { call("dupes_cancel"); $("#dp-go").disabled = true; $("#dp-go").textContent = "Stopping..."; return; }
  dupesRunning = true;
  $("#dp-go").textContent = "Stop";
  $("#dp-body").innerHTML = '<div class="muted" id="dp-status" style="margin-top:12px">Starting...</div>';
  let unlisten = null;
  if (!DEMO) unlisten = await T.event.listen("dupes-progress", (e) => {
    const p = e.payload;
    $("#dp-status").textContent = p.total ? `${p.stage}: ${num(p.done)} of ${num(p.total)}` : `${p.stage}: ${num(p.done)} files so far`;
  });
  try { renderDupes(await call("dupes_scan")); }
  catch (e) { $("#dp-body").innerHTML = `<div class="muted" style="margin-top:12px">${esc(e)}</div>`; }
  finally {
    if (unlisten) unlisten();
    dupesRunning = false;
    $("#dp-go").disabled = false;
    $("#dp-go").textContent = "Search again";
  }
};
function renderDupes(r) {
  if (!r.groups.length) {
    $("#dp-body").innerHTML = `<div class="muted" style="margin-top:12px">${r.cancelled ? "Stopped." : `No duplicates found among ${num(r.files_checked)} files. Nice and tidy.`}</div>`;
    return;
  }
  const head = `<div class="cta-title good" style="margin-top:14px">${fmt(r.wasted)} in extra copies</div>
    <div class="muted small">${r.cancelled ? "Stopped early, so there may be more. " : ""}Keep one copy of each and delete the rest in File Explorer. Check a file isn't needed in both places first.</div>`;
  $("#dp-body").innerHTML = head + r.groups.map((g) => {
    const name = g.paths[0].split("\\").pop();
    return `<div class="dp-group"><div class="row-between" style="display:flex;justify-content:space-between"><div class="pn">${esc(name)}</div><div class="muted small">${g.paths.length} copies of ${fmt(g.size)} · ${fmt(g.wasted)} extra</div></div>
      ${g.paths.map((p) => `<div class="dp-path"><span class="muted small" title="${esc(p)}">${esc(p)}</span><button class="btn ghost small" data-reveal="${esc(p)}">Open in Explorer</button></div>`).join("")}</div>`;
  }).join("");
}

/* ---------- power plans ---------- */
const PLAN_INFO = {
  "381b4222-f694-41f0-9685-ff5bb260df2e": "Recommended. Speeds up when you need it and saves power when you don't. Modern CPUs boost just as high on this.",
  "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c": "Keeps the CPU ready at all times. Can smooth out games a little, but uses more power and runs warmer. Not great on a laptop battery.",
  "a1841308-3541-4fab-bc81-f71556f20b4a": "Slows things down to save battery. Fine for a laptop on the go, not for games.",
  "e9a42b02-d5df-448d-aa00-03f14749eb61": "Like High performance, but even less power saving. Meant for workstations. Rarely makes a difference in games.",
};
let powerPlans = [];
async function loadPower() {
  try { powerPlans = (await call("power_plans")) || []; } catch { powerPlans = []; }
  renderPower();
}
function renderPower() {
  $("#pw-list").innerHTML = powerPlans.map((p) => `<button class="pw-plan ${p.active ? "on" : ""}" data-plan="${esc(p.guid)}">
    <span class="radio"></span><span><div class="pn">${esc(p.name || "Power plan")}${p.active ? ' <span class="badge good">In use</span>' : ""}</div>
    <div class="muted small">${esc(PLAN_INFO[p.guid] || "A custom plan, made by you or your PC's maker.")}</div></span></button>`).join("") || '<div class="muted">Couldn\'t read the power plans.</div>';
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-plan]");
  if (!b || b.classList.contains("on")) return;
  try { powerPlans = await call("power_plan_set", { guid: b.dataset.plan }); renderPower(); toast("Power plan switched"); }
  catch (err) { toast(String(err)); }
});

/* ---------- gaming switches ---------- */
let gaming = [];
async function loadGaming() {
  try { gaming = (await call("gaming_list")) || []; } catch (e) { toast(String(e)); }
  renderGaming();
  renderReady();
}

/* Gaming checklist: each item is [ok (true/false, or null to skip), title, good text, fix text, button html]. */
let readyP;
async function renderReady() {
  const [sp, screens, ready, plans] = await Promise.all([
    getSpecs().catch(() => null),
    getDisplays(),
    (readyP ??= call("gaming_ready").catch(() => ({}))),
    powerPlans.length ? Promise.resolve(powerPlans) : call("power_plans").catch(() => []),
  ]);
  const items = [];
  const slow = arr(screens).filter((d) => d.max_hz && d.hz < d.max_hz);
  items.push([arr(screens).length ? !slow.length : null, "Screen at its full refresh rate",
    "Every screen runs at its fastest setting.",
    slow.map((d) => `${esc(d.name || "A screen")} is set to ${d.hz} Hz but can do ${d.max_hz} Hz.`).join(" ") + " Pick the higher one under Choose a refresh rate.",
    '<button class="btn ghost small" data-openwin="display">Open display settings</button>']);
  const ram = arr(sp?.ram);
  const rated = Math.max(0, ...ram.map((r) => r.speed || 0)), running = Math.max(0, ...ram.map((r) => r.configured || 0));
  const mixed = ramMix(ram).length > 0;
  items.push([rated && running ? running >= rated * 0.9 : null, "RAM at its rated speed",
    `Running at ${running} MT/s.`,
    mixed ? `Running at ${running} of ${rated} MT/s, but your sticks don't match, so leave XMP/EXPO off. A matched kit would fix both.`
      : `Running at ${running} of ${rated} MT/s. Turn on XMP (Intel) or EXPO (AMD) in the BIOS for free speed. It's one setting, usually on the first BIOS screen.`, ""]);
  const off = gaming.filter((g) => g.best != null && g.best !== g.on);
  items.push([gaming.length ? !off.length : null, "Windows game settings",
    "Game Mode and the other switches below are set for games.",
    `Change these switches below: ${andList(off.map((g) => g.title))}.`, ""]);
  items.push([ready.gpu_scheduling ?? null, "Hardware GPU scheduling",
    "On. Your graphics card plans its own work, which can lower lag a little.",
    "Off. Turning it on can lower lag a little, and NVIDIA Frame Generation needs it. Turn it on under Graphics, Change default graphics settings, then restart.",
    '<button class="btn ghost small" data-openwin="graphics">Open graphics settings</button>']);
  items.push([ready.rebar ?? null, "Resizable BAR",
    "On. The processor can reach all of the video memory at once, which helps in many newer games.",
    "Off. Turn on Resizable BAR in the BIOS (sometimes called Re-Size BAR Support, with Above 4G Decoding on). It helps on RTX 30 series and newer cards.", ""]);
  const g = arr(sp?.gpu).find((x) => GAMING_GPU.test(x.name || ""));
  const m = g ? driverMonths(g.driverDate) : null;
  items.push([m == null ? null : m < 6, "Graphics driver up to date",
    `${m === 0 ? "Less than a month" : m === 1 ? "1 month" : m + " months"} old.`,
    `It's ${m} months old. New drivers fix bugs and speed up new games. Update it in ${/nvidia|geforce|rtx|gtx/i.test(g?.name || "") ? "the NVIDIA app" : /radeon|amd/i.test(g?.name || "") ? "AMD Software" : "your graphics maker's app"}.`, ""]);
  const active = arr(plans).find((p) => p.active);
  const saver = active && /saver/i.test(active.name);
  items.push([active ? !saver : null, "Power plan",
    `${esc(active?.name || "")} is fine for games.`,
    "Power saver slows your PC down. Pick Balanced or High performance.",
    '<button class="btn ghost small" data-go="power">Open Power</button>']);
  const shown = items.filter((x) => x[0] !== null);
  const good = shown.filter((x) => x[0]).length;
  const cls = good === shown.length ? "good" : shown.length - good <= 2 ? "warn" : "bad";
  $("#gr-body").innerHTML = `
    <div class="gr-head"><div class="big ${cls}">${good}<span class="muted small"> of ${shown.length}</span></div>
      <div class="muted">${good === shown.length ? "Your PC is set up for games. Nice." : "Some settings are holding your games back. Each fix is below."}</div></div>
    ${shown.map(([ok, title, yes, no, btn]) => `<div class="pb-row gr-row"><div><div class="pn"><span class="gr-mark ${ok ? "good" : "warn"}">${ok ? "\u2713" : "!"}</span>${esc(title)}</div>
      <div class="muted small">${ok ? yes : esc(no)}</div></div><div>${ok ? "" : btn}</div></div>`).join("")}`;
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-go]");
  if (b) go(b.dataset.go);
});
function renderGaming() {
  $("#gm-list").innerHTML = gaming.map((g) => {
    const tip = g.best == null ? "" : g.best === g.on ? `<span class="pv-state good">${g.on ? "On" : "Off"}, good for games</span>` : `<span class="pv-state warn">Best ${g.best ? "on" : "off"} for games</span>`;
    return `<div class="pv-row">
      <div class="pv-text"><div class="pv-title">${esc(g.title)}</div><div class="muted small">${esc(g.detail)}</div></div>
      ${tip || `<span class="pv-state muted">${g.on ? "On" : "Off"}</span>`}
      <input type="checkbox" class="tog" data-gm="${esc(g.id)}" ${g.on ? "checked" : ""} />
    </div>`;
  }).join("") || '<div class="muted">No settings found.</div>';
}
document.addEventListener("change", async (e) => {
  const t = e.target.closest("[data-gm]");
  if (!t) return;
  t.disabled = true;
  const g = gaming.find((x) => x.id === t.dataset.gm);
  try { g.on = await call("gaming_set", { id: g.id, on: t.checked }); } catch (err) { toast(String(err)); }
  renderGaming();
  renderReady();
});

/* ---------- what wakes the PC ---------- */
function wakeSource(src) {
  const t = (src || "").replace(/^\s*(Device|Timer)\s*-\s*/i, "").trim();
  if (!src) return "Unknown";
  if (/power button/i.test(src)) return "Power button";
  if (/^\s*timer/i.test(src)) {
    const task = (src.match(/'([^']+)'/)?.[1] || "").split("\\").filter(Boolean).slice(-2).join(", ");
    return /updateorchestrator|windowsupdate/i.test(src) ? "Windows Update (to install updates)" : task ? `A scheduled task (${task})` : "A scheduled task";
  }
  return t || src;
}
async function loadWake() {
  let w = null;
  try { w = await call("wake_info"); } catch { /* shown below */ }
  if (!w) { $("#wk-body").innerHTML = '<div class="muted">Couldn\'t read this.</div>'; return; }
  const night = w.wakes.filter((x) => { const h = new Date(x.when * 1000).getHours(); return h < 6; });
  const rows = w.wakes.slice(0, 6).map((x) => `<div class="pb-row"><div>${esc(wakeSource(x.source))}</div><div class="muted small">${esc(when(x.when))}</div></div>`).join("");
  $("#wk-body").innerHTML = `
    ${w.wakes.length ? `<div class="muted small">Recent wake ups from sleep and what caused them.</div><div style="margin-top:6px">${rows}</div>` : '<div class="muted">No wake ups from sleep recorded recently.</div>'}
    ${night.length ? `<div class="note">Your PC woke up ${night.length === 1 ? "once" : night.length + " times"} in the middle of the night. A mouse, a network adapter or a Windows maintenance timer is the usual cause.</div>` : ""}
    ${w.armed.length ? `<div class="muted small" style="margin-top:12px">Devices allowed to wake your PC: ${w.armed.map(esc).join(", ")}. To stop one, open it in Device Manager, go to Power Management and untick "Allow this device to wake the computer".</div>` : ""}
    <div class="ws-actions"><button class="btn ghost small" data-openwin="devices">Open Device Manager</button></div>`;
}

/* ---------- hibernation ---------- */
let hib = null;
async function loadHib() {
  try { hib = await call("hibernation"); } catch { hib = null; }
  renderHib();
}
async function renderHib() {
  if (!hib) { $("#hb-body").innerHTML = '<div class="muted">Couldn\'t read the hibernation setting.</div>'; return; }
  const laptop = ((await getBattery().catch(() => null))?.batteries || []).length > 0;
  const text = hib.on
    ? `Hibernation is on. Windows keeps a file called hiberfil.sys${hib.size ? ` that takes <b>${fmt(hib.size)}</b>` : ""} on your Windows drive. Turning it off deletes that file and gives you the space back. You lose Fast Startup (cold starts get a few seconds slower) and the Hibernate option.${laptop ? " On a laptop, Windows also uses it to save your work when the battery runs out, so think twice." : " Sleep still works as normal."}`
    : "Hibernation is off, so there's no hiberfil.sys taking space. Turn it back on to get Fast Startup and the Hibernate option back.";
  $("#hb-body").innerHTML = `<div class="row-between tw-head" style="display:flex;justify-content:space-between;align-items:center;gap:16px"><div class="muted small">${text}</div>
    <div class="row-gap" style="display:flex;align-items:center;gap:10px;flex:none"><span class="muted small">${hib.on ? "On" : "Off"}</span><input type="checkbox" class="tog" id="hb-tog" ${hib.on ? "checked" : ""} /></div></div>`;
  $("#hb-tog").onchange = async (e) => {
    const want = e.target.checked;
    if (!want && !(await confirmBox("Turn off hibernation?", `This removes hiberfil.sys${hib.size ? ` (${fmt(hib.size)})` : ""} and turns off Fast Startup. You can turn it back on here any time.`, "Turn off"))) { e.target.checked = true; return; }
    e.target.disabled = true;
    try { hib = await call("hibernation_set", { on: want }); toast(want ? "Hibernation is on" : `Hibernation is off${hib.size ? "" : ", space freed"}`); }
    catch (err) { toast(String(err)); }
    renderHib();
  };
}

/* ---------- privacy and tweaks ---------- */
let privacy = [];
let acctP = null;
const checkAccount = () => (acctP ??= call("account_check").then((same) => {
  document.querySelectorAll(".acct-note").forEach((n) => n.classList.toggle("hidden", same !== false));
}).catch(() => {}));
async function loadPrivacy() {
  checkAccount();
  try { privacy = (await call("privacy_list")) || []; } catch (e) { toast(String(e)); }
  renderPrivacy();
}
function renderPrivacy() {
  const offCount = privacy.filter((p) => !p.on).length;
  $("#pv-all").disabled = offCount === privacy.length;
  $("#pv-list").innerHTML = privacy.map((p) => `
    <div class="pv-row">
      <div class="pv-text"><div class="pv-title">${esc(p.title)}</div><div class="muted small">${esc(p.detail)}</div></div>
      <span class="pv-state ${p.on ? "muted" : "good"}">${p.on ? "On" : "Off, private"}</span>
      <input type="checkbox" class="tog" data-pv="${esc(p.id)}" ${p.on ? "checked" : ""} />
    </div>`).join("") || '<div class="muted">No settings found.</div>';
}
async function setPrivacy(id, on) {
  const p = privacy.find((x) => x.id === id);
  try { p.on = await call("privacy_set", { id, on }); }
  catch (e) { toast(String(e)); }
}
document.addEventListener("change", async (e) => {
  const t = e.target.closest("[data-pv]");
  if (!t) return;
  t.disabled = true;
  await setPrivacy(t.dataset.pv, t.checked);
  renderPrivacy();
});
$("#pv-all").onclick = async () => {
  const todo = privacy.filter((p) => p.on);
  if (!(await confirmBox("Turn all of these off?", `This switches off ${todo.length} tracking and suggestion features. You can turn any of them back on here later.`, "Turn all off"))) return;
  for (const p of todo) await setPrivacy(p.id, false);
  renderPrivacy();
  toast("Done. A few changes show up after you sign out.");
};

const NV_SIZES = [[1024, "1 GB"], [5120, "5 GB"], [10240, "10 GB"], [102400, "100 GB"], [4294967295, "Unlimited"]];
const nvLabel = (mb) => (mb == null ? "Driver default" : NV_SIZES.find((x) => x[0] === mb)?.[1] || (mb === 0 ? "Off" : fmt(mb * 1024 * 1024)));
let nvInfo = null;
async function loadNvCache() {
  try { nvInfo = await call("nv_cache"); } catch (e) { nvInfo = { available: false, error: String(e) }; }
  renderNv();
}
function renderNv() {
  const n = nvInfo;
  if (!n.available) {
    $("#nv-body").innerHTML = `<div class="muted">${esc(n.error || "No NVIDIA graphics found.")} This setting is only for NVIDIA graphics cards.</div>`;
    return;
  }
  $("#nv-body").innerHTML = `
    <div class="muted small">Games save ready-made shaders here so they load faster and stutter less. Left alone, the cache can grow to tens of GB. A cap of 10 GB is plenty for most people.</div>
    <div class="nv-now"><div><div class="muted small">Size cap</div><div class="v">${esc(nvLabel(n.limit_mb))}</div></div><div><div class="muted small">Cache holds now</div><div class="v">${fmt(n.used)}</div></div></div>
    <div class="seg">${NV_SIZES.map(([mb, l]) => `<button class="btn ghost small ${n.limit_mb === mb ? "on" : ""}" data-nv="${mb}">${l}${mb === 10240 ? " (best for most)" : ""}</button>`).join("")}</div>
    <div class="muted small" style="margin-top:10px">A new cap doesn't delete anything now. The driver trims the cache over time, or clear it on the <button class="linkish" data-goto="clean">Clean</button> page.</div>`;
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-nv]");
  if (!b) return;
  const mb = Number(b.dataset.nv);
  if (!(await confirmBox(`Set the shader cache cap to ${nvLabel(mb)}?`, "This changes one NVIDIA driver setting, the same one as NVIDIA App > Graphics > Global Settings > Shader Cache Size. You can change it back any time.", "Set cap"))) return;
  try { nvInfo = await call("nv_cache_set", { mb }); toast(`Shader cache capped at ${nvLabel(mb)}`); }
  catch (err) { toast(String(err)); }
  renderNv();
});
const DEMO_NV = { available: true, limit_mb: null, used: 71.6 * DGB, error: null };
const DEMO_PRIVACY = [
  ["ads", "Personalized ads in apps", "Apps can use an advertising ID to show you ads based on what you do.", true],
  ["tailored", "Tips based on your diagnostic data", "Microsoft uses the data your PC sends to pick tips, ads and suggestions for you.", true],
  ["silent_apps", "Suggested apps install themselves", "Windows can quietly install suggested apps and games, like the ones that appear in Start.", true],
  ["start_suggest", "App suggestions in Start", "Ads for apps from the Microsoft Store in the Start menu.", true],
  ["settings_suggest", "Suggestions in the Settings app", "Suggested content and offers shown inside Settings.", false],
  ["tips", "Tips and tricks pop ups", "Notifications with tips and suggestions as you use Windows.", true],
  ["lock_facts", "Fun facts and tips on the lock screen", "Extra text, tips and promotions on top of your lock screen picture.", true],
  ["web_search", "Web results in Start search", "Searching in Start also searches Bing and shows web results. Takes effect after you sign out.", true],
  ["app_tracking", "Track which apps you open", "Windows keeps a list of the apps you launch to improve Start and search.", true],
  ["language", "Websites see your language list", "Sites can read the languages you've added to Windows to show local content.", true],
  ["typing", "Learn from your typing and handwriting", "Windows collects what you type and write to build a personal dictionary.", true],
  ["feedback", "Windows asks for feedback", "Pop ups asking you to rate Windows or give feedback.", true],
].map(([id, title, detail, on]) => ({ id, title, detail, on }));

/* ---------- what's new (shown once after an update) ---------- */
// Update this with each version bump: the popup only shows when NEWS.version matches the sidebar version.
const NEWS = {
  version: "0.12.1",
  items: [
    "Safer on real PCs: a checkup of the cleaning, uninstall and switch code, with about a dozen fixes.",
    "Closing open apps before a clean no longer closes games a launcher started, or another account's apps.",
    "The leftover check after an uninstall is stricter: it never removes a folder another program or your personal files still use.",
    "The weekly junk check now needs the installed Telemetry, and its window no longer closes after 30 minutes.",
  ],
};
let installedP;
const getInstalled = () => (installedP ??= call("app_installed").catch(() => null));
const appVersion = () => $("#app-ver").textContent.replace(/^v/, "");
function showNews() {
  return confirmBox(`What's new in v${NEWS.version}`, `<ul class="news">${NEWS.items.map((t) => `<li>${esc(t)}</li>`).join("")}</ul>`, null, { no: "Nice" });
}
const TOUR = [
  ["Welcome to Telemetry", "It checks your PC's health, frees up space and explains problems in plain words. Nothing changes on your PC unless you press a button, and anything that deletes files shows you a list first."],
  ["Start with the Overview", "The health score shows what's costing points, with a <b>Fix</b> button for each. <b>Copy report for help</b> makes a summary you can send to someone who helps you with your PC."],
  ["Free up space safely", "<b>Clean</b> finds junk Windows keeps hidden: caches, temp files, old installers. You see every item before anything is deleted. Your games, files and passwords are never touched."],
  ["Changed your mind?", "<b>Settings</b> lists every change Telemetry made, with <b>Undo</b>. Turn on <b>Simple view</b> there if you'd like fewer pages."],
];
async function showTour() {
  for (let i = 0; i < TOUR.length; i++) {
    const last = i === TOUR.length - 1;
    const next = await confirmBox(`${TOUR[i][0]} (${i + 1} of ${TOUR.length})`, TOUR[i][1], last ? "Let's go" : "Next", { no: last ? "Close" : "Skip" });
    if (!next || last) return;
  }
}
function maybeShowNews() {
  // Versions before 0.10 never saved seenVersion, but any earlier use saved a spaceLog.
  const v = appVersion(), seen = localStorage.getItem("seenVersion") || (localStorage.getItem("spaceLog") ? "old" : null);
  localStorage.setItem("seenVersion", v);
  // A brand new user gets the tour instead. Add #tour to the address to preview it.
  if ((!seen && !DEMO) || (DEMO && location.hash.includes("tour"))) { setTimeout(showTour, DEMO ? 400 : 1200); return; }
  // First launch gets no popup; only an update does. Add #news to the address to preview it.
  if ((seen && seen !== v && NEWS.version === v) || (DEMO && location.hash.includes("news"))) setTimeout(showNews, DEMO ? 400 : 1200);
}

/* ---------- app updates (Telemetry itself) ---------- */
let appUpdate = null;
async function checkAppUpdate() {
  let info = null;
  try { info = await call("app_update_check"); } catch { return; }
  if (!info || !info.latest) return;
  appUpdate = info.latest;
  $("#upd-btn").textContent = `Update to v${appUpdate}`;
  $("#upd-btn").classList.remove("hidden");
  $("#upd-text").textContent = `A new version of Telemetry (v${appUpdate}) is ready.`;
  $("#upd-note").classList.remove("hidden");
}
async function installAppUpdate() {
  if (!appUpdate) return;
  const ok = await confirmBox(`Update to v${appUpdate}?`, "Telemetry downloads the new version, checks that it's the real one, then restarts. Takes under a minute. Your settings stay as they are.", "Update");
  if (!ok) return;
  $("#upd-btn").disabled = true;
  $("#upd-btn").textContent = "Updating...";
  try {
    await call("app_update_install");
    if (DEMO) toast("Demo: this is where Telemetry would restart.");
  } catch (e) {
    toast(String(e));
  } finally {
    $("#upd-btn").disabled = false;
    $("#upd-btn").textContent = `Update to v${appUpdate}`;
  }
}
$("#upd-btn").onclick = installAppUpdate;
document.addEventListener("click", (e) => { if (e.target.closest("[data-update]")) installAppUpdate(); });

/* ---------- settings page ---------- */
/* weekly junk check (on the Settings page) */
const WK_DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
let weekly = null;
const hourName = (h) => `${h % 12 || 12} ${h < 12 ? "AM" : "PM"}`;
async function loadWeekly() {
  checkAccount();
  $("#wk-day").innerHTML = WK_DAYS.map((d) => `<option value="${d}">${d}</option>`).join("");
  $("#wk-hour").innerHTML = Array.from({ length: 24 }, (_, h) => `<option value="${h}">${hourName(h)}</option>`).join("");
  try { weekly = await call("weekly_status"); } catch (e) { weekly = null; toast(String(e)); }
  renderWeekly();
}
function renderWeekly() {
  const w = weekly;
  // A portable copy can only turn the check off: the task runs Telemetry as admin, so it
  // must point at the installed copy in Program Files.
  $("#wk-on").disabled = !w || w.locked || (w.portable && !w.on);
  const note = !w ? "" : w.unsafe_path
    ? "The weekly check is set up for a copy of Telemetry outside Program Files. Turn it off, then install Telemetry with Telemetry-Setup.exe and turn it on there."
    : w.portable && !w.on ? "The weekly check needs the installed Telemetry. Install it with Telemetry-Setup.exe, then turn this on there." : "";
  $("#wk-note").textContent = note;
  $("#wk-note").classList.toggle("hidden", !note);
  $("#wk-on").checked = !!(w && w.on);
  $("#wk-day").value = w ? w.day : "Sunday";
  $("#wk-hour").value = String(w ? w.hour : 19);
  $("#wk-day").disabled = $("#wk-hour").disabled = !w || w.locked || !w.on;
  const l = w && w.last;
  $("#wk-last").textContent = !w ? "Couldn't read the weekly check." : l
    ? `Last check: ${new Date(l.at * 1000).toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" })}, found ${fmt(l.bytes)} of junk.`
    : w.on ? "No check has run yet." : "";
}
async function setWeekly(on) {
  const req = { on, day: $("#wk-day").value, hour: +$("#wk-hour").value };
  $("#wk-on").disabled = true;
  try {
    weekly = await call("weekly_set", { req });
    toast(on ? `Weekly check on: ${req.day}s at ${hourName(req.hour)}` : "Weekly check off");
  } catch (e) { toast(String(e)); }
  renderWeekly();
}
$("#wk-on").onchange = (e) => setWeekly(e.target.checked);
$("#wk-day").onchange = $("#wk-hour").onchange = () => { if (weekly && weekly.on) setWeekly(true); };

function renderSettings() {
  loadWeekly();
  renderChanges();
  $("#set-simple").checked = settings.simple;
  $("#set-units").value = settings.units;
  $("#set-autoupd").checked = settings.autoUpdate;
  $("#set-start").innerHTML = GROUPS.filter((g) => g.id !== "settings").map((g) => `<option value="${g.pages[0][0]}">${esc(g.label)}</option>`).join("");
  $("#set-start").value = GROUPS.some((g) => g.pages[0][0] === settings.start) ? settings.start : "overview";
  getInstalled().then((inst) => {
    $("#set-ver").innerHTML = inst === false
      ? `You have ${esc($("#app-ver").textContent)}, running without installing. The installer gives Telemetry a Start menu entry and a proper uninstaller. <button class="btn ghost small" data-openwin="download">Get the installer</button>`
      : `You have ${esc($("#app-ver").textContent)}${inst ? ", installed" : ""}.`;
  });
  $("#set-hidden").innerHTML = settings.hidden.length
    ? settings.hidden.map((h, i) => `<div class="pb-row"><div>${esc(h)}</div><button class="btn ghost small" data-unhide="${i}">Show again</button></div>`).join("")
    : '<div class="muted small">None hidden.</div>';
}
$("#set-simple").onchange = (e) => {
  settings.simple = e.target.checked; saveSettings(); renderNav();
  toast(settings.simple ? "Simple view on" : "Simple view off");
};
$("#set-units").onchange = (e) => {
  settings.units = e.target.value; saveSettings();
  loaded.drives = false; // redrawn with the new unit next time
  renderOverview();
};
$("#set-start").onchange = (e) => { settings.start = e.target.value; saveSettings(); };
$("#set-autoupd").onchange = (e) => { settings.autoUpdate = e.target.checked; saveSettings(); };
$("#set-check").onclick = async () => {
  const b = $("#set-check");
  b.disabled = true; b.textContent = "Checking...";
  await checkAppUpdate();
  b.disabled = false; b.textContent = "Check now";
  toast(appUpdate ? `Version ${appUpdate} is ready. Use the Update button.` : "You have the newest version.");
};
document.addEventListener("click", async (e) => {
  const u = e.target.closest("[data-unhide]");
  if (u) { settings.hidden.splice(+u.dataset.unhide, 1); saveSettings(); renderSettings(); renderHealth(); return; }
  const f = e.target.closest("[data-forget]");
  if (f) {
    const key = f.dataset.forget;
    if (!(await confirmBox("Clear this?", "Telemetry forgets these saved results. Nothing else on your PC changes.", "Clear"))) return;
    Object.keys(localStorage).filter((k) => k === key || k.startsWith(key + ":")).forEach((k) => localStorage.removeItem(k));
    if (key === "speedHistory") renderSpeedHistory();
    toast("Cleared");
  }
});
$("#set-news").onclick = () => showNews();
$("#set-tour").onclick = () => showTour();
$("#set-reset").onclick = async () => {
  if (!(await confirmBox("Reset all settings?", "Simple view, start page, temperature unit, update checks and hidden tips go back to how they were at first. Saved history stays.", "Reset"))) return;
  settings = { ...SETTINGS_DEFAULT, hidden: [] }; saveSettings(); renderNav(); renderSettings(); renderHealth();
  toast("Settings reset");
};

/* ---------- start (last, so all demo data above is ready) ---------- */
renderNav();
renderOverview();
go(DEMO && location.hash.startsWith("#page=") ? location.hash.slice(6) : settings.start);
// Opened from the weekly check's "open Telemetry?" question: show the Clean page.
call("weekly_launch_page").then((p) => { if (p) go(p); }).catch(() => {});
if (settings.autoUpdate) setTimeout(checkAppUpdate, DEMO ? 300 : 4000);
maybeShowNews();
