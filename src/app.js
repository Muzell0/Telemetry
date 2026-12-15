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
  if (DEMO) return demo(cmd, args);
  return T.core.invoke(cmd, args);
}

function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.classList.remove("hidden");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => t.classList.add("hidden"), 2600);
}

function confirmBox(title, body, yes = "Yes") {
  return new Promise((resolve) => {
    $("#modal-title").textContent = title;
    $("#modal-body").innerHTML = body;
    $("#modal-yes").textContent = yes;
    $("#modal").classList.remove("hidden");
    const done = (v) => { $("#modal").classList.add("hidden"); resolve(v); };
    $("#modal-yes").onclick = () => done(true);
    $("#modal-no").onclick = () => done(false);
  });
}

/* ---------- navigation ---------- */
const loaded = {};
function go(page) {
  $$(".nav").forEach((n) => n.classList.toggle("active", n.dataset.page === page));
  $$(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + page));
  if (page === "drives" && !loaded.drives) { loaded.drives = true; renderDrives(); }
  if (page === "specs" && !loaded.specs) { loaded.specs = true; renderSpecs(); }
}
$$(".nav[data-page]").forEach((n) => (n.onclick = () => go(n.dataset.page)));
document.addEventListener("click", (e) => {
  const g = e.target.closest("[data-goto]");
  if (g) go(g.dataset.goto);
});

/* ---------- shared data (loaded once) ---------- */
let specsP, drivesP;
const getSpecs = () => (specsP ??= call("specs"));
const getDrives = () => (drivesP ??= call("drives"));

/* ---------- overview ---------- */
async function renderOverview() {
  const ov = await call("overview");
  $("#ov-drives").innerHTML = (ov.drives || []).map((d) => {
    const used = d.total - d.free;
    const pct = d.total ? (used / d.total) * 100 : 0;
    const cls = pct > 92 ? "bad" : pct > 80 ? "warn" : "";
    return `<div class="drive-row">
      <div class="top"><span><span class="letter">${esc(d.letter)}</span> <span class="muted">${fmt(used)} used of ${fmt(d.total)}</span></span><span>${fmt(d.free)} free</span></div>
      <div class="meter ${cls}"><div style="width:${pct.toFixed(1)}%"></div></div></div>`;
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
        <div><div>${esc(d.name)}</div><div class="muted small">${esc(kind(d))}${d.temp ? " · " + d.temp + "°C" : ""}</div></div></div>`;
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
    ? "Tip: stop the NVIDIA shader cache from growing back. In the NVIDIA App go to Graphics > Global Settings > Shader Cache Size and pick 10 GB."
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
      ["Temperature", d.temp ? `<span class="${tempCls(d.temp, nvme)}">${d.temp}°C</span>${d.tempMax ? ` <span class="muted small">max ${d.tempMax}°C</span>` : ""}` : "Not reported"],
      ["Powered on", age(d.hours) || "Not reported"],
      ["Read errors", d.readErrors ?? "Not reported"],
      ["Write errors", d.writeErrors ?? "Not reported"],
      ["Capacity", fmt(d.size)],
      ["Drive letters", (d.letters || []).join(" ") || "None"],
      ["Firmware", esc(d.firmware) || "Unknown"],
      ["Connection", esc(d.bus) || "Unknown"],
    ];
    const trim = ssd && (d.letters || []).length ? `<div class="row-gap end">${d.letters.map((l) => `<button class="btn ghost small" data-trim="${esc(l)}">TRIM ${esc(l)}</button>`).join("")}</div>` : "";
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
  card("Processor", s.cpu?.name, [["Cores", s.cpu?.cores], ["Threads", s.cpu?.threads], ["Max clock", s.cpu?.maxMhz ? (s.cpu.maxMhz / 1000).toFixed(2) + " GHz" : ""], ["Socket", s.cpu?.socket]]);
  gpus.forEach((g, i) => card(gpus.length > 1 ? `Graphics ${i + 1}` : "Graphics", g.name, [["Video memory", g.vram ? fmt(g.vram) : ""], ["Driver", g.driver], ["Display", g.width ? `${g.width} x ${g.height} @ ${g.hz} Hz` : ""]]));
  const sticks = ram.map((r) => `<div class="stick"><span>${esc(r.slot)}</span><span>${fmt(r.size)} · ${esc(r.configured || r.speed)} MT/s</span><span class="muted">${esc(r.maker)} ${esc(r.part)}</span></div>`).join("");
  const rated = Math.max(...ram.map((r) => r.speed || 0), 0);
  const running = Math.max(...ram.map((r) => r.configured || 0), 0);
  const xmpNote = rated && running && running < rated ? `<div class="note">Your RAM is rated for ${rated} MT/s but running at ${running}. Turning on XMP/EXPO in the BIOS could give you free speed.</div>` : "";
  card("Memory", fmt(ramTotal), [["Sticks", `${ram.length}${s.ramSlots ? " of " + s.ramSlots + " slots" : ""}`], ["Speed", running ? running + " MT/s" : ""]], `<div class="ram-sticks">${sticks}</div>${xmpNote}`);
  card("Motherboard", [s.board?.maker, s.board?.model].filter(Boolean).join(" "), [["BIOS", s.bios?.version], ["BIOS date", s.bios?.date]]);
  card("Windows", s.os?.name, [["Version", s.os?.version], ["Build", s.os?.build], ["Installed", s.os?.installed], ["Uptime", hours(s.os?.bootedHours)]]);
  card("Computer", s.computer?.name, [["Maker", s.computer?.maker], ["Model", s.computer?.model]]);
  $("#specs-body").innerHTML = cards.join("");

  specsText = [
    `CPU: ${s.cpu?.name} (${s.cpu?.cores} cores / ${s.cpu?.threads} threads)`,
    ...gpus.map((g) => `GPU: ${g.name}${g.vram ? " " + fmt(g.vram) : ""} (driver ${g.driver})`),
    `RAM: ${fmt(ramTotal)} (${ram.length} sticks @ ${running || rated} MT/s)`,
    `Motherboard: ${[s.board?.maker, s.board?.model].filter(Boolean).join(" ")} (BIOS ${s.bios?.version})`,
    `OS: ${s.os?.name} build ${s.os?.build}`,
  ].join("\n");
}
$("#specs-copy").onclick = async () => {
  if (!specsText) await renderSpecs();
  try { await navigator.clipboard.writeText(specsText); toast("Specs copied"); } catch { toast("Could not copy"); }
};

/* ---------- start ---------- */
renderOverview();

/* ---------- demo data for browser preview ---------- */
function demo(cmd) {
  const GB = 1024 ** 3, MB = 1024 ** 2;
  const wait = (v, ms = 400) => new Promise((r) => setTimeout(() => r(v), ms));
  if (cmd === "overview") return wait({ drives: [{ letter: "C:", free: 58 * GB, total: 952 * GB }, { letter: "D:", free: 1200 * GB, total: 1863 * GB }] }, 100);
  if (cmd === "specs") return wait({
    cpu: { name: "AMD Ryzen 9 7900 12-Core Processor", cores: 12, threads: 24, maxMhz: 3700, socket: "AM5" },
    gpu: [{ name: "NVIDIA GeForce RTX 4070 SUPER", driver: "32.0.16.2147", vram: 12 * GB, width: 2560, height: 1440, hz: 165 }],
    ram: [{ slot: "DIMM 1", maker: "G.Skill", part: "F5-6000J3038F16G", size: 16 * GB, speed: 6000, configured: 4800 }, { slot: "DIMM 2", maker: "G.Skill", part: "F5-6000J3038F16G", size: 16 * GB, speed: 6000, configured: 4800 }],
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
  return wait(null);
}
