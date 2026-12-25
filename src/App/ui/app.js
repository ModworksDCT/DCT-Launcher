"use strict";
// Texts. The English text is the key of the translation, see src/Core/lang. T marks texts that are translated later.
const T = (text) => text;
let L = { shown: "en", chosen: "auto", texts: {}, names: [], windows: "English" };
const t = (text, ...values) => (L.texts[text] ?? text).replace(/\{(\d)\}/g, (_, i) => values[i]);
const locale = () => (L.shown === "en" ? "en-GB" : L.shown);
const decimal = (n) => (L.shown === "en" ? String(n) : String(n).replace(".", (1.1).toLocaleString(locale())[1]));
const number = (n) => Number(n).toLocaleString(locale());

// Before/after bars and wording for known mods. Other mods show their own description.
const INFO = {
  LongerCables: { name: "Longer Cables", desc: T("Cables reach 50 m instead of 20 m."), bar: [T("Maximum cable length"), 40, "20 m", 100, "50 m"] },
  FewerRepairs: { name: "Fewer Repairs", desc: T("Equipment breaks down half as often."), bar: [T("Breakdown frequency"), 100, T("100%"), 50, T("50%")] },
  QuickHands: { name: "Quick Hands", desc: T("Repairing, selling and harness work take half the time."), bar: [T("Hold time"), 100, T("100%"), 50, T("50%")] },
  LongReach: { name: "Long Reach", desc: T("Interact with equipment from further away."), bar: [T("Reach"), 57, "4 m", 100, "7 m"] },
  BetterBots: { name: "Better Bots", desc: T("Bots carry twice as much and fly 50% faster."), bar: [T("Items per bot"), 50, "2", 100, "4"] },
  SameKindStacking: { name: "Same-Kind Stacking", desc: T("Stack a power strip on a power strip."), bar: [T("Same kind per stack"), 33, "1", 100, "3"] },
};
const STEPS = [[T("Save backup"), T("A copy of your saves, just in case")], ["UE4SS", T("Loads mods into the game")],
  ["DCT ModKit", T("Makes mods work with DataCenter Tycoon")], [T("Final check"), T("Makes sure everything is in place")]];
const SORTS = [["downloads", T("Most downloaded")], ["newest", T("Newest")], ["name", T("Name")]];

const $ = (id) => document.getElementById(id);
// queue: changes the player collected. on: id -> wanted state, order: all ids in the wanted order, or null.
const ui = { tab: "home", sidebarOpen: false, profileBrowse: false, sel: null, filter: "all", query: "", sort: "downloads", had: [], set: null, step: -1, busy: false, queue: { on: {}, order: null } };
const wide = matchMedia("(min-width:1101px)");
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
let S = null;
let maximized = false;

// Talking to the app ------------------------------------------------------------
let nextId = 1;
const waiting = new Map();
function call(cmd, args = {}, files) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    waiting.set(id, { resolve, reject });
    const msg = { ...args, id, cmd };
    if (files) chrome.webview.postMessageWithAdditionalObjects(msg, files); else chrome.webview.postMessage(msg);
  });
}
chrome.webview.addEventListener("message", ({ data: m }) => {
  if (m.ev === "window") { maximized = m.maximized; syncWindowControl(); return; }
  if (m.ev === "step") { ui.step = m.step; render(); return; }
  if (m.ev === "say") { say(m.text, m.bad); return; }
  const w = waiting.get(m.id);
  waiting.delete(m.id);
  if (w) m.ok ? w.resolve(m.result) : w.reject(new Error(m.error));
});

let toastTimer;
function say(text, bad = false) {
  $("toast").textContent = text;
  $("toast").className = bad ? "bad" : "";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $("toast").textContent = ""; }, bad ? 12000 : 5000);
}
function speak(language) {
  L = language;
  document.documentElement.lang = L.shown;
  $("drop").firstChild.textContent = t("Drop the mod ZIP to install it");
}
async function load(refresh = false) {
  S = await call("state", { refresh });
  tidyQueue(); render();
  if (ui.tab === "home") loadNews();
  await loadSettings();
  if (S.updated) say(t("ModRack Launcher was updated to {0}", S.version));
}
// Runs a change, shows the result and reloads what is on disk.
async function act(work, done) {
  if (ui.busy) return;
  ui.busy = true; render();
  try {
    const result = await work();
    const text = typeof done === "function" ? done(result) : done;
    if (text) say(text);
  } catch (e) { say(e.message, true); }
  try { await load(); }
  catch (e) { say(e.message, true); }
  finally { ui.busy = false; render(); }
}

// Small DOM helper. Text always goes in as text, never as HTML.
function h(tag, props = {}, ...kids) {
  const [name, ...cls] = tag.split(".");
  const el = document.createElement(name || "div");
  if (cls.length) el.className = cls.join(" ");
  for (const [k, v] of Object.entries(props)) {
    if (v === false || v == null) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "value") el.value = v;
    else if (k === "width") el.style.width = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  el.append(...kids.flat(Infinity).filter((x) => x != null && x !== false && x !== ""));
  return el;
}
const fill = (el, ...kids) => el.replaceChildren(...kids.flat(Infinity).filter(Boolean));
const btn = (cls, text, onclick, props = {}) => h("button." + cls, { type: "button", onclick, disabled: ui.busy, ...props }, text);
const led = (kind) => h("span.led" + (kind ? "." + kind : ""), { "aria-hidden": "true" });
function svg(view, d, attrs = {}) {
  const [s, p] = ["svg", "path"].map((n) => document.createElementNS("http://www.w3.org/2000/svg", n));
  s.setAttribute("viewBox", view); s.setAttribute("aria-hidden", "true");
  for (const [k, v] of Object.entries(attrs)) s.setAttribute(k, v);
  p.setAttribute("d", d); s.append(p);
  return s;
}
// The rack with three units: the logo.
function logo(size = 34) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 34 34"); s.setAttribute("width", size); s.setAttribute("height", size); s.setAttribute("aria-hidden", "true");
  const add = (name, attrs) => { const e = document.createElementNS("http://www.w3.org/2000/svg", name); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); s.append(e); };
  add("rect", { x: 3, y: 2, width: 28, height: 30, rx: 3, fill: "none", stroke: "#e6ecef", "stroke-width": 2 });
  [7, 15, 23].forEach((y, i) => { add("rect", { x: 7, y, width: 20, height: 5, fill: "#3a4651" }); add("circle", { cx: 24, cy: y + 2.5, r: 1.6, fill: i === 2 ? "#ffb547" : "#3ddc84" }); });
  return s;
}
const searchBox = (label, onInput) => h("label.search", {}, svg("0 0 24 24", "M16 16l4 4M18 11a7 7 0 1 1-14 0 7 7 0 0 1 14 0"),
  h("input", { type: "text", "aria-label": label, placeholder: label, value: ui.query, spellcheck: "false", "data-k": "query", oninput: onInput }));

// Dialogs ------------------------------------------------------------------------
function dialog(wide, title, ...body) {
  const d = $("dialog");
  d.className = wide === true ? "wide" : wide || "";
  d.setAttribute("aria-label", title);
  fill(d, h("h2", {}, title), body);
  if (!d.open) d.showModal();
}
const close = () => $("dialog").close();
function ask(title, texts, yes, no, onYes, more) {
  dialog(false, title, texts.filter(Boolean).map((text) => h("p", {}, text)), more, h("div.row", {},
    h("button.go", { type: "button", onclick: () => { close(); onYes(); } }, yes),
    h("button.alt", { type: "button", autofocus: true, onclick: close }, no)));
}

// Names and states ---------------------------------------------------------------
const nameOf = (m) => INFO[m.id]?.name ?? m.name ?? m.title;
const descOf = (m) => (INFO[m.id] ? t(INFO[m.id].desc) : m.description ?? m.summary);
const newer = (a, b) => { const x = a.split("."), y = b.split("."); for (let i = 0; i < 3; i++) { const d = (parseInt(x[i]) || 0) - (parseInt(y[i]) || 0); if (d) return d > 0; } return false; };
const storeOf = (m) => S.store.find((r) => r.id === m.id);
const updateOf = (m) => { const r = storeOf(m); return r && newer(r.version, m.version) ? r : null; };
const errorsOf = (m) => (S.runHidden ? null : S.run?.errors.find((e) => e.id === m.id));
const countErrors = (e) => (e.messages.length === 1 ? t("1 error") : t("{0} errors", e.messages.length));
const errorName = (e) => (e.id ? nameOf(e) : "DCT ModKit");
const modsOn = (n) => (n === 0 ? t("No mods on") : n === 1 ? t("1 mod on") : t("{0} mods on", n));
const downloads = (n) => (n === 1 ? t("1 download") : t("{0} downloads", number(n)));
const locked = () => ui.busy || S.running;
// Is the release made for the game build the player has? null if nobody knows.
function fit(r) {
  if (!r?.builds?.length || !S.gameBuild) return null;
  return r.builds.includes(S.gameBuild) ? { ok: true, text: t("Works with this build") } : { ok: false, text: t("Made for build {0}", r.builds.at(-1)) };
}
// What the author says about co-op. Short text for the list, full text and advice for the details.
const coop = (status) => ({
  working: { cls: ".ok", short: t("Co-op works"), text: t("Works in co-op") },
  testing: { cls: ".warn", short: t("Co-op in testing"), text: t("Co-op is still being tested"), hint: t("It may cause problems when you play with others.") },
  not_supported: { cls: ".bad", short: t("No co-op"), text: t("Doesn't support co-op"), hint: t("Only use it when you play alone.") },
})[status];
function coopBox(status) {
  const c = coop(status);
  return c ? h("div.box" + c.cls, {}, h("b", {}, c.text), c.hint && h("p", {}, c.hint)) : h("p.dim.small", {}, t("The author has not said whether it works in co-op."));
}
const partsWarning = (m) => [
  m.hasParts && t("{0} adds its own hardware parts. Without the mod, a save loads them as the normal parts they are based on.", nameOf(m)),
  m.hasBuildables && t("{0} adds its own buildables. Without the mod, a save loses the placed ones, together with their cables.", nameOf(m)),
  t("When the game saves after that, the change is permanent. Turning the mod on again does not bring them back, only a backup does.")];
// For several mods: what saves lose when the game saves without them.
const savesLose = (list) => [
  list.some((m) => m.hasParts) && t("New hardware parts from your mods become normal parts in your saves as soon as the game saves without them."),
  list.some((m) => m.hasBuildables) && t("Buildables from your mods disappear from your saves, with their cables, as soon as the game saves without them.")];

// The queue: changes wait until the player applies them ---------------------------
const validId = (id) => /^[A-Za-z0-9_-]+$/.test(id);
const baseOrder = () => [...new Set(S.mods.map((m) => m.id).filter(validId))];
const isOn = (m) => ui.queue.on[m.id] ?? m.on;
const waits = (m) => m.id in ui.queue.on;
function shownMods() {
  if (!ui.queue.order) return S.mods;
  const rest = S.mods.filter((m) => !ui.queue.order.includes(m.id));
  return [...ui.queue.order.map((id) => S.mods.find((m) => m.id === id)), ...rest];
}
const queueCount = () => Object.keys(ui.queue.on).length + (ui.queue.order ? 1 : 0);
const clearQueue = () => { ui.queue = { on: {}, order: null }; };
// After every load: what is done or gone is no longer waiting.
function tidyQueue() {
  if (!S?.mods) return;
  for (const [id, want] of Object.entries(ui.queue.on)) {
    const m = S.mods.find((x) => x.id === id);
    if (!m || m.on === want || m.blocked) delete ui.queue.on[id];
  }
  const base = baseOrder(), order = ui.queue.order;
  if (order && (order.length !== base.length || !order.every((id) => base.includes(id)) || order.join() === base.join())) ui.queue.order = null;
}
function toggle(m) {
  if (locked() || m.blocked) return;
  const want = !isOn(m);
  if (want && m.changesCode && !m.approved) return allowCode(m);
  if (want === m.on) delete ui.queue.on[m.id]; else ui.queue.on[m.id] = want;
  ui.sel = m.id;
  render();
}
function move(m, dir) {
  const order = ui.queue.order ?? baseOrder(), i = order.indexOf(m.id), j = i + dir;
  if (i < 0 || j < 0 || j >= order.length) return;
  [order[i], order[j]] = [order[j], order[i]];
  ui.queue.order = order.join() === baseOrder().join() ? null : order;
  render();
}
function applyQueue(then) {
  const off = S.mods.filter((m) => m.on && m.inSaves && ui.queue.on[m.id] === false);
  // What comes next runs once the changes are on disk and the page shows them.
  const go = async () => {
    await act(async () => { const saved = await call("apply", { on: ui.queue.on, order: ui.queue.order }); clearQueue(); return saved; },
      (saved) => (saved ? t("Saves backed up. Changes applied") : t("Changes applied")));
    if (then && queueCount() === 0) then();
  };
  if (off.length === 0) return go();
  ask(off.length === 1 ? t("Turn off {0}?", nameOf(off[0])) : t("Turn off {0} mods?", off.length),
    off.length === 1 ? partsWarning(off[0]) : [t("These mods go off: {0}.", off.map(nameOf).join(", ")), ...savesLose(off), t("When the game saves after that, the change is permanent. Switching back does not bring them back, only a backup does.")],
    t("Back up saves and apply"), t("Keep them on"), go);
}
// Something else needs the mods as they are on disk: apply or drop the waiting changes first.
function settleQueue(next) {
  if (queueCount() === 0) return next();
  ask(t("Apply your changes first?"), [t("{0} are waiting. They belong to the mods you use now.", queueText())],
    t("Apply changes"), t("Discard them"), () => applyQueue(next));
  $("dialog").querySelector(".alt").onclick = () => { close(); clearQueue(); render(); next(); };
}
const queueText = () => (queueCount() === 1 ? t("1 change") : t("{0} changes", queueCount()));

// Actions ------------------------------------------------------------------------
function allowCode(m) {
  ask(t("Let this mod change game code?"), [
    t("{0} changes the game while it runs. No game file is modified, but a faulty mod could crash the game or damage a save.", nameOf(m)),
    t("What you build with it stays in your save, even after you remove the mod.")],
  m.partial ? t("Back up saves and allow") : t("Back up saves and turn on"), m.partial ? t("Cancel") : t("Keep it off"),
  () => { delete ui.queue.on[m.id]; act(() => call("approve", { mod: m.id }), (saved) => (saved ? t("Saves backed up. {0} turned on", nameOf(m)) : t("{0} turned on", nameOf(m)))); });
}
function installMod(r) {
  if (!r.community || S.mods.some((m) => m.id === r.id)) return withNeeds({ mod: r.id }, r, "install");
  ask(t("Install {0}?", nameOf(r)), [
    t("This is a community mod by {0}, not by MajinBarx. The project is on the launcher's list, but new versions are not reviewed one by one.", r.author),
    t("Mods can run their own code on your PC when the game starts. Only install mods from people you trust.")],
  t("Install mod"), t("Cancel"), () => withNeeds({ mod: r.id }, r, "install"));
}
// Mods from "requires" come along: the player sees which, and can say no.
async function withNeeds(args, what, cmd) {
  if (ui.busy) return;
  ui.busy = true; render(); say(t("Looking at what {0} needs", nameOf(what)));
  let needs;
  try { needs = await call("needs", args); } catch (e) { ui.busy = false; render(); return say(e.message, true); }
  ui.busy = false; render(); say("");
  const deps = needs.install.map((r) => r.id), turnOn = needs.off;
  const run = () => installNow(cmd, { ...args, deps, turnOn }, what);
  if (deps.length + turnOn.length + needs.missing.length === 0) return run();
  const item = (r) => h("li", {}, (r.update ? t("{0}: update to {1}", nameOf(r), r.version) : `${nameOf(r)} ${r.version}`) + (r.community ? " · " + t("community mod by {0}", r.author) : ""));
  dialog(false, t("{0} needs other mods", nameOf(what)),
    deps.length > 0 && [h("p", {}, t("These come with it:")), h("ul", {}, needs.install.map(item))],
    turnOn.length > 0 && [h("p", {}, t("These are turned on:")), h("ul", {}, turnOn.map((id) => h("li", {}, nameOf(S.mods.find((m) => m.id === id) ?? { id }))))],
    needs.missing.length > 0 && [h("p", {}, t("These are not on the list. {0} may not work without them:", nameOf(what))),
      h("ul", {}, needs.missing.map((x) => h("li", {}, x.version ? t("{0}, version {1} or newer", x.id, x.version) : x.id)))],
    needs.install.some((r) => r.community) && h("p", {}, t("Community mods can run their own code on your PC when the game starts. Only install mods from people you trust.")),
    h("div.row", {}, h("button.go", { type: "button", autofocus: true, onclick: () => { close(); run(); } }, deps.length + turnOn.length ? t("Install all") : t("Install anyway")),
      h("button.alt", { type: "button", onclick: close }, t("Cancel"))));
}
function installNow(cmd, args, what) {
  if (cmd === "installProfile") {
    const profile = profileEntries().find((p) => p.id === args.profile);
    return act(() => call(cmd, args), ({ ask }) => [
      t("{0} added to {1}", nameOf(what), profile?.name ?? ""),
      ask.length && t("Allow code patches to use these mods: {0}", ask.join(", ")),
    ].filter(Boolean).join(". "));
  }
  const had = S.mods.some((m) => m.id === what.id);
  act(() => call(cmd, args), ({ mod: m, deps }) => [
    m.partial ? t("{0} updated. Its code patches are off until you allow them again.", nameOf(what)) : m.on ? had ? t("{0} updated", nameOf(what)) : t("{0} installed and turned on", nameOf(what)) : t("{0} installed. Turn it on under My mods.", nameOf(what)),
    deps.done.length > 0 && t("With it: {0}", deps.done.join(", ")),
    deps.ask.length > 0 && t("Allow code patches again: {0}", deps.ask.join(", "))].filter(Boolean).join(". "));
}
function goBack(m) {
  const to = S.older[m.id];
  ask(t("Go back to {0} {1}?", nameOf(m), to), [
    t("The older version comes back with the settings it had then. The current version is moved to the folder Removed mods."),
    m.hasParts && t("If the older version does not have all new parts, they turn into normal parts in your saves. So your saves are backed up first."),
    m.hasBuildables && t("If the older version does not have all buildables, the missing ones disappear from your saves. So your saves are backed up first."),
    m.changesCode && t("If the older version changes game code, you have to allow that again."),
    updateOf(m) ? "" : t("The launcher will offer the newer version again as an update.")],
  t("Go back"), t("Cancel"), () => act(() => call("back", { mod: m.id }), ({ mod }) => (mod.partial || (mod.changesCode && !mod.approved)
    ? t("{0} is back to version {1}. Allow its code patches again to use them.", nameOf(m), mod.version) : t("{0} is back to version {1}.", nameOf(m), mod.version))));
}
function removeMod(m) {
  ask(t("Remove {0}?", nameOf(m)), m.inSaves && m.on ? [...partsWarning(m), t("The mod is moved to the folder Removed mods, so you can bring it back.")]
    : [t("The mod is moved to the folder Removed mods, so you can bring it back. What you built with it stays in your save.")],
  m.inSaves && m.on ? t("Back up saves and remove") : t("Remove mod"), t("Keep it"),
  () => { delete ui.queue.on[m.id]; act(() => call("remove", { mod: m.id }), (saved) => (saved ? t("Saves backed up. {0} removed", nameOf(m)) : t("{0} removed", nameOf(m)))); });
}
async function zip(promise) {
  let z;
  try { z = await promise; } catch (e) { return say(e.message, true); }
  if (!z) return;
  const runs = z.changesCode && z.inSaves && z.replaces ? t("It changes game code. These changes stay off until you allow them again.") : z.changesCode ? t("It changes game code and starts turned off. You decide when to allow it.")
    : z.hasScript ? t("It runs its own code on your PC when the game starts.") : z.hasParts ? t("It adds new hardware parts to the game.")
    : z.hasBuildables ? t("It adds new buildables to the game.") : t("It only changes game values.");
  ask(z.replaces ? t("Update {0}?", z.name) : t("Install {0}?", z.name), [
    (z.author ? t("Version {0} by {1}.", z.version, z.author) : t("Version {0}.", z.version)) + (z.replaces ? " " + t("Replaces version {0}. Your settings stay.", z.replaces) : ""),
    runs, t("Only install mods from people you trust.")],
  z.replaces ? t("Update mod") : t("Install mod"), t("Cancel"), () => withNeeds({}, z, "installZip"));
}
function updateAll(list) {
  if (list.length === 1) return installMod(list[0]);
  act(async () => {
    const off = [], again = [];
    for (const r of list) {
      const { mod: m } = await call("install", { mod: r.id });
      if (S.mods.find((x) => x.id === r.id)?.on && !m.on) off.push(nameOf(m));
      if (m.partial) again.push(nameOf(m));
    }
    return { off, again };
  }, ({ off, again }) => [t("{0} mods updated", list.length), off.length && t("Turn on again: {0}", off.join(", ")), again.length && t("Allow code patches again: {0}", again.join(", "))].filter(Boolean).join(". "));
}
function play() {
  if (ui.busy || S.running) return;
  settleQueue(() => act(() => call("play"), (r) =>
    [r.saved && t("Saves backed up for today."), t("Starting DataCenter Tycoon through Steam"), r.close && t("The launcher closes now.")].filter(Boolean).join(" ")));
}

// Mod settings. Only allowed values can be chosen here, and the app checks them again.
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
function snap(s, text) {
  let n = parseFloat(String(text).replace(",", "."));
  if (!Number.isFinite(n)) return null;
  n = Math.min(s.max, Math.max(s.min, n));
  if (s.step) n = s.min + Math.min(Math.round((n - s.min) / s.step), Math.floor((s.max - s.min) / s.step + 1e-6)) * s.step;
  return +n.toPrecision(12);
}
function control(s, i, save) {
  const id = "set" + i, common = { id, "data-k": id, disabled: locked(), "aria-describedby": s.help || s.notAllowed ? id + "h" : null };
  let now = s.current;
  if (s.type === "bool") {
    const word = document.createTextNode("");
    const el = h("button.switch", { ...common, type: "button", "aria-labelledby": id + "l", onclick: () => { show(!now); save(now); } }, h("i"), word);
    const show = (v) => { now = v; word.data = v ? t("On") : t("Off"); el.setAttribute("aria-pressed", String(v)); };
    return { el, show };
  }
  if (s.type === "number") {
    const range = h("input", { type: "range", min: s.min, max: s.max, step: s.step ?? "any", tabindex: "-1", "aria-hidden": "true", disabled: common.disabled,
      oninput: (e) => show(snap(s, e.target.value)), onchange: () => save(now) });
    const box = h("input", { ...common, type: "text", inputmode: "decimal", autocomplete: "off",
      oninput: (e) => { const v = snap(s, e.target.value); if (v != null) range.value = v; },
      onchange: (e) => { show(snap(s, e.target.value) ?? now); save(now); } });
    const show = (v) => { now = v; range.value = v; box.value = decimal(v); };
    return { el: h("div.num", {}, range, box, s.unit && h("span", {}, s.unit)), show };
  }
  const el = h("select", { ...common, onchange: () => save(s.options[el.selectedIndex].value) }, s.options.map((o) => h("option", {}, o.label)));
  return { el, show: (v) => { el.selectedIndex = s.options.findIndex((o) => same(o.value, v)); } };
}
async function loadSettings() {
  const m = ui.tab === "mods" && S.mods?.find((x) => x.id === ui.sel);
  if (!m || !m.hasSettings) return;
  const set = { id: m.id, list: [], error: "" };
  try { set.list = await call("settings", { mod: m.id }); } catch (e) { set.error = e.message; }
  if (ui.sel !== m.id || JSON.stringify(set) === JSON.stringify(ui.set)) return;
  ui.set = set; render();
}
async function saveSettings(m, values) {
  try { await call("saveSettings", { mod: m.id, values }); say(t("Settings of {0} saved", nameOf(m))); }
  catch (e) { ui.set = null; say(e.message, true); }
  await loadSettings();
}
function settingsOf(m) {
  if (!m.hasSettings || ui.set?.id !== m.id) return null;
  const { list, error } = ui.set;
  return h("section", {}, h("h3", {}, t("Settings")), error ? h("p.bad", {}, error) : [
    list.map((s, i) => {
      const c = control(s, i, (v) => { if (s.notAllowed || !same(v, s.current)) saveSettings(m, { [s.key]: v }); }), id = "set" + i;
      c.show(s.current);
      return h("div.set", {}, h("div", {}, h(s.type === "bool" ? "b" : "label", { id: id + "l", for: s.type === "bool" ? null : id }, s.label),
        (s.help || s.notAllowed) && h("div", { id: id + "h" }, s.help && h("p", {}, s.help),
          s.notAllowed && h("p.bad", {}, t("It is set to {0} now, which this mod does not allow. Choose a new value, or use the default values.", s.notAllowed)))), c.el);
    }),
    h("p.dim.small", {}, S.running ? t("Close the game to change settings.") : t("Changes work the next time you start the game.")),
    list.some((s) => s.notAllowed || !same(s.current, s.default)) && btn("link", t("Use default values"), () => ask(t("Use default values for {0}?", nameOf(m)), [t("Your own values for this mod are replaced.")],
      t("Use default values"), t("Cancel"), () => saveSettings(m, Object.fromEntries(list.map((s) => [s.key, s.default])))), { disabled: locked() })]);
}
async function updateLauncher() {
  if (ui.busy) return;
  ui.busy = ui.updating = true; render();
  // After a success the app closes, so everything stays locked until then.
  try { await call("updateLauncher"); }
  catch (e) { ui.busy = ui.updating = false; render(); say(e.message, true); }
}
async function setup() {
  if (ui.busy) return;
  ui.step = 0;
  await act(() => call("setup").finally(() => { ui.step = -1; }), t("Mod support is installed"));
  if (ui.tab === "setup" && readyToInstall()) go("home");
}
const resetAll = () => ask(t("Remove all mods and tools?"), [
  t("This takes all mods, the DCT ModKit and UE4SS out of the game in one step, also those you installed without this launcher. After that, the game runs as it did before mods."),
  ...savesLose(S.mods.filter((m) => m.on)),
  t("Your saves are backed up and stay as they are. What you built with mods stays in them."),
  t("Mods, settings and tools are kept in the folder Before reset. You can bring everything back with one click.")],
t("Remove everything"), t("Cancel"), () => { clearQueue(); act(() => call("reset"), t("All mods and tools are removed. The game is as it was before.")); });
const undoReset = () => ask(t("Bring back mods and tools?"), [
  t("Everything comes back as it was before the reset on {0}: {1}, their settings, the DCT ModKit and UE4SS.", when(S.reset.time), S.reset.mods === 1 ? t("1 mod") : t("{0} mods", S.reset.mods)),
  (S.mods?.length > 0 || S.modkit?.state === "ok") && t("What you installed since then is moved to the folder Before reset.")],
t("Bring everything back"), t("Cancel"), () => act(() => call("undoReset", { reset: S.reset.id }), t("Your mods and tools are back")));
const removeSupport = () => ask(t("Remove mod support?"), [
  t("Mods stop working until you install it again. Your mods and their settings stay in the game folder, and your saves are not touched."),
  ...savesLose(S.mods.filter((m) => m.on)),
  S.mods.some((m) => m.on && m.inSaves) && t("Back up your saves first under Saves."),
  t("UE4SS is only removed if this launcher installed it and no other mods use it.")], t("Remove mod support"), t("Keep it"),
() => { clearQueue(); act(() => call("removeSupport"), (ue) => (ue ? t("DCT ModKit and UE4SS removed") : t("DCT ModKit removed. UE4SS stays."))); });

// Profiles -----------------------------------------------------------------------
const profileNow = () => S.profiles?.all?.find((p) => p.id === S.profiles.active);
const namesOf = (ids) => ids.map((id) => nameOf(S.mods.find((m) => m.id === id) ?? { id })).join(", ");
const profileDone = (r) => [r.saved && t("Saves backed up"), r.ask.length && t("Allow code patches again: {0}", namesOf(r.ask))].filter(Boolean).join(". ");
function useProfile(id, selected = () => go("mods")) {
  if (id === activeProfile()) return selected();
  if (locked() || !readyToInstall()) return;
  settleQueue(() => {
    const p = S.profiles.all.find((x) => x.id === id);
    if (!p) return;
    const switchTo = async () => {
      await act(() => call("profileUse", { profile: id }), profileDone);
      if (S.profiles?.active === id) selected();
    };
    if (p.losesParts.length === 0) return switchTo();
    ask(t("Switch to {0}?", p.name), profileSwitchWarnings(p),
    t("Back up saves and switch"), t("Stay here"), switchTo);
  });
}
function profileSwitchWarnings(p) {
  if (!p?.losesParts?.length) return [];
  const lost = p.losesParts.map((x) => S.mods.find((m) => m.id === x)).filter(Boolean), of = (key) => namesOf(lost.filter((m) => m[key]).map((m) => m.id));
  return [
    t("These mods go off: {0}.", namesOf(p.losesParts)),
    lost.some((m) => m.hasParts) && t("Without {0}, a save loads their hardware parts as the normal parts they are based on.", of("hasParts")),
    lost.some((m) => m.hasBuildables) && t("Without {0}, a save loses their placed buildables, together with their cables.", of("hasBuildables")),
    t("When the game saves after that, the change is permanent. Switching back does not bring them back, only a backup does."),
  ];
}
// A dialog with a name. The app checks the name, and a mistake is shown here so that nothing typed is lost.
function nameDialog(title, value, yes, send, done, ...more) {
  const box = h("input", { type: "text", value, maxlength: 40, spellcheck: "false", autofocus: true, placeholder: t("for example Co-op"), "aria-describedby": "nameerror", oninput: () => { error.textContent = ""; } });
  const error = h("p.bad", { id: "nameerror", role: "alert" }), ok = h("button.go", { type: "submit" }, yes);
  dialog(false, title, h("form", { onsubmit: async (e) => {
    e.preventDefault();
    if (ui.busy) return;
    ui.busy = ok.disabled = true;
    let result;
    try { result = await send(box.value); } catch (x) { error.textContent = x.message; box.focus(); return; } finally { ui.busy = ok.disabled = false; }
    close(); say(done(result));
    load().catch((x) => say(x.message, true));
  } }, h("label", {}, t("Name"), box), error, more, h("div.row", {}, ok, h("button.alt", { type: "button", onclick: close }, t("Cancel")))));
  box.focus();
  box.select();
}
function newProfile() {
  const parts = S.mods.some((m) => m.on && m.inSaves) && h("p", {}, ...savesLose(S.mods.filter((m) => m.on)).filter(Boolean).map((x) => x + " "), t("Your saves are backed up first."));
  nameDialog(t("New profile"), "", t("Create profile"), (name) => call("profileNew", { name, allOff: true }), profileDone,
    h("p", {}, t("All mods off") + " · " + t("Turn on only what you want")), parts,
    !profileNow() && h("p", {}, t("What you use now is kept as the profile {0}.", t("Default"))),
    h("p", {}, t("Your saves are the same in all profiles.")));
}
function profileEntries() {
  return S.profiles?.all ?? [{ id: "1", name: t("Default") }];
}
const profileTone = (index) => "profile-tone-" + (Math.max(0, index) % 3);
const activeProfile = () => S.profiles?.active ?? "1";
const readyToInstall = () => !!S.game && S.ue4ss?.state === "ok" && S.modkit?.state === "ok";
function profileOptions() {
  if (locked()) return;
  settleQueue(() => profilePage(t("Add profile"), h("div.profile-options", {},
    [[t("Create new"), t("All mods off"), icons.plus, newProfile],
     [t("Duplicate launch profile"), t("Copy its mods, load order and settings"), icons.copy, duplicateProfile],
     [t("Import from code"), t("Use a shared profile code"), icons.code, addCode]].map(([title, info, icon, open]) =>
      h("button.profile-option", { type: "button", onclick: open }, lineIcon(icon),
        h("span", {}, h("b", {}, title), h("small", {}, info)), lineIcon(icons.next))))));
}
function profilePage(title, body, slide = false) {
  const d = $("dialog"), previous = d.querySelector(".profile-page");
  const page = h("div.profile-page", {}, h("div.profile-heading", {}, h("h2", {}, title),
    h("button.window-button", { type: "button", "aria-label": t("Close"), onclick: () => { if (!ui.busy) close(); } }, lineIcon(icons.close))), body);
  const show = () => {
    d.className = "profile-wizard";
    d.setAttribute("aria-label", title);
    fill(d, page);
    d.scrollTop = 0;
    if (!d.open) d.showModal();
    (page.querySelector("[autofocus]") ?? page.querySelector(".profile-option"))?.focus({ preventScroll: true });
  };
  if (!slide || !previous || reducedMotion.matches) { show(); return; }
  if (previous.inert) return;
  previous.inert = true;
  previous.animate([{ transform: "translateX(0)" }, { transform: "translateX(-32px)", opacity: 0 }], { duration: 120, easing: "ease-in", fill: "forwards" }).onfinish = () => {
    if (!d.open || !previous.isConnected) return;
    show();
    page.animate([{ transform: "translateX(32px)", opacity: 0 }, { transform: "translateX(0)", opacity: 1 }], { duration: 180, easing: "ease-out" });
  };
}
function duplicateProfile() {
  const active = profileNow()?.id ?? "1";
  const source = h("select", { autofocus: true }, profileEntries().map((p) => h("option", { value: p.id, selected: p.id === active }, p.name)));
  const name = h("input", { type: "text", required: true, maxlength: 40, spellcheck: "false" });
  profilePage(t("Duplicate launch profile"), profileForm(t("Duplicate"), name,
    h("label", {}, t("Source profile"), source), h("label", {}, t("Name"), name),
    () => call("profileDuplicate", { profile: source.value, name: name.value }),
    async (name) => { close(); say(t("Profile {0} duplicated", name)); await load(); }), true);
}
function renameProfile(p) {
  nameDialog(t("Rename {0}", p.name), p.name, t("Save name"), (name) => call("profileRename", { profile: p.id, name }), (name) => t("Profile renamed to {0}", name));
}
function deleteProfile(p) {
  if (locked() || profileEntries().length < 2) return;
  const current = p.id === activeProfile();
  const remove = () => {
    const fallback = current && profileEntries().find((other) => other.id !== p.id);
    ask(t("Delete {0}?", p.name), [
      t("Only this choice of mods and its settings are deleted. Your mods and saves stay."),
      fallback && t("{0} will open after deletion.", fallback.name),
      ...profileSwitchWarnings(fallback),
    ], t("Delete profile"), t("Cancel"), async () => {
      await act(() => call("profileDelete", { profile: p.id, replacement: fallback?.id ?? "" }), (result) =>
        [t("Profile {0} deleted", p.name), result?.ask?.length && t("Allow code patches again: {0}", namesOf(result.ask))].filter(Boolean).join(". "));
      if (current && fallback?.id === activeProfile() && ui.tab === "mods") go("mods");
    });
  };
  if (current) settleQueue(remove); else remove();
}
async function shareProfile(p) {
  let code;
  try { code = await call("profileCode", { profile: p.id }); } catch (e) { return say(e.message, true); }
  const box = h("textarea", { readonly: true, "aria-label": t("Profile code"), spellcheck: "false" }, code);
  dialog(false, t("Share {0}", p.name),
    h("p", {}, t("The code is copied. Use Import from code to load it.")),
    box, h("p.dim.small", {}, t("It holds mod names, versions and settings, nothing else about you or your PC.")),
    h("div.row", {}, h("button.btn", { type: "button", autofocus: true, onclick: close }, t("Close"))));
  box.select();
}
function addCode() {
  const box = h("textarea", { spellcheck: "false", autofocus: true, required: true, placeholder: "MRL1-…" });
  profilePage(t("Import from code"), profileForm(t("Import from code"), box,
    h("p", {}, t("Paste a code someone shared. It becomes a new profile, so your own mods stay as they are.")),
    h("label", {}, t("Profile code"), box), () => call("profileImport", { code: box.value }), async (r) => {
      await load().catch((x) => say(x.message, true));
      if (r.missing.length === 0) { close(); return say(profileDone(r)); }
      if ($("dialog").open) missingDialog(r);
    }), true);
}
function profileForm(label, input, hint, field, send, done) {
  const error = h("p.bad", { id: "profile-error", role: "alert" });
  const ok = h("button.go", { type: "submit" }, label);
  const back = h("button.alt", { type: "button", onclick: profileOptions }, t("Back"));
  input.setAttribute("aria-describedby", error.id);
  input.addEventListener("input", () => { error.textContent = ""; });
  return h("form", { onsubmit: async (e) => {
    e.preventDefault();
    if (locked()) return;
    ui.busy = ok.disabled = back.disabled = true;
    let result;
    try { result = await send(); }
    catch (x) { error.textContent = x.message; input.focus(); return; }
    finally { ui.busy = ok.disabled = back.disabled = false; }
    await done(result).catch((x) => say(x.message, true));
  } }, hint, field, error, h("div.row", {}, back, ok));
}
function missingDialog(r) {
  const get = r.missing.map((x) => S.store.find((s) => s.id === x.id)).filter(Boolean), gone = r.missing.filter((x) => !S.store.some((s) => s.id === x.id));
  dialog(false, r.name,
    h("p", {}, t("Some mods of this profile are not installed:")),
    h("ul", {}, r.missing.map((x) => h("li", {}, nameOf(S.store.find((s) => s.id === x.id) ?? { id: x.id }) + (x.version ? " " + x.version : "") + (get.some((s) => s.id === x.id) ? "" : " · " + t("not on the list"))))),
    get.some((s) => s.community) && h("p", {}, t("Community mods can run their own code on your PC when the game starts. Only install mods from people you trust.")),
    gone.length > 0 && h("p.dim", {}, t("Mods that are not on the list have to be installed from a ZIP.")),
    h("div.row", {}, get.length > 0 && h("button.go", { type: "button", autofocus: true, onclick: () => { close(); installMissing(get); } }, get.length === 1 ? t("Install it") : t("Install {0} mods", get.length)),
      h("button.alt", { type: "button", onclick: close }, get.length > 0 ? t("Not now") : t("Close"))));
}
function installMissing(list) {
  act(async () => {
    for (const r of list) {
      const needs = await call("needs", { mod: r.id });
      await call("install", { mod: r.id, deps: needs.install.map((x) => x.id), turnOn: needs.off });
    }
    return list.length;
  }, (n) => (n === 1 ? t("{0} installed", nameOf(list[0])) : t("{0} mods installed", n)));
}

// How the last game went ---------------------------------------------------------
const copyReport = () => run("copyReport").then((r) => r !== false && say(t("Report copied. Paste it into your message to the mod's author.")));
function showRun() {
  dialog(true, t("Last game, {0}", when(S.run.ended)),
    S.run.crashed && h("p", {}, t("The game crashed. A mod can be the reason, but it can also have other causes. If it happens again, turn your mods off one after the other to find out.")),
    S.run.errors.length > 0 && h("p", {}, t("An error does not always mean that something is broken in the game. Update the mod first, or send the report to its author.")),
    S.run.errors.map((e) => [h("h3", {}, errorName(e) + ": " + countErrors(e)), h("div.log.short", { tabindex: "0", "aria-label": errorName(e) }, e.messages.map((text) => h("div", {}, text)))]),
    h("p.dim.small", {}, t("The report holds your mod list, the versions and these errors. Your user name is left out.")),
    h("div.row", {}, h("button.go", { type: "button", autofocus: true, onclick: copyReport }, t("Copy report")), h("button.alt", { type: "button", onclick: close }, t("Close"))));
}
function runNote() {
  if (!S.run || S.runHidden || (!S.run.crashed && S.run.errors.length === 0)) return null;
  const list = S.run.errors, what = list.length === 1 ? t("{0} reported {1} in the last game.", errorName(list[0]), countErrors(list[0])) : list.length > 1 ? t("Errors in the last game: {0}.", list.map(errorName).join(", ")) : "";
  return h("div.note.bad", {}, h("p", {}, [S.run.crashed && t("The game crashed last time."), what].filter(Boolean).join(" ")),
    btn("link", t("Hide"), () => act(() => call("hideReport", { run: S.run.id })), { "data-k": "hiderun" }), btn("btn", t("Show details"), showRun, { "data-k": "run" }));
}
// Lines of a release text: "- " starts a list item, anything else is a paragraph.
function changeList(lines) {
  const out = [];
  for (const line of lines) {
    if (!line.startsWith("- ")) { out.push(h("p", {}, line)); continue; }
    if (out.at(-1)?.tagName !== "UL") out.push(h("ul", {}));
    out.at(-1).append(h("li", {}, line.slice(2)));
  }
  return out;
}
// The changes of all versions between the installed one and the new one.
function newsOf(m, up) {
  const news = (up.news ?? []).filter((n) => newer(n.version, m.version) && n.lines.length > 0);
  return h("section", {}, news.length === 0 ? h("p.dim", {}, t("The author has not written what changed in {0}.", up.version))
    : news.map((n) => [h("h3", {}, t("New in {0}", n.version)), changeList(n.lines)]),
  h("button.link", { type: "button", onclick: () => run("open", { what: "page", mod: m.id }) }, t("View on GitHub")));
}
const released = (n) => (n.published && new Date(n.published).getFullYear() > 2000 ? new Date(n.published).toLocaleDateString(locale(), { day: "numeric", month: "long", year: "numeric" }) : "");
// Every version with what its author wrote, newest first.
function showChangelog(r) {
  const have = S.mods.find((m) => m.id === r.id)?.version;
  dialog(false, t("Changelog of {0}", nameOf(r)),
    h("div.clog", {}, r.news.map((n) => h("section", {},
      h("div.vhead", {}, h("h3", {}, t("Version {0}", n.version)), n.experimental && h("span.tag.warn", {}, t("Experimental")),
        have === n.version && h("span.tag.ok", {}, t("Installed")), h("span.dim", {}, released(n))),
      n.lines.length > 0 ? changeList(n.lines) : h("p.dim", {}, t("The author has not written what changed in {0}.", n.version))))),
    h("div.row", {}, h("button.btn", { type: "button", onclick: close }, t("Close")),
      h("button.alt", { type: "button", onclick: () => run("open", { what: "page", mod: r.id }) }, t("View on GitHub"))));
  // Start at the newest version, not at the buttons below.
  const d = $("dialog");
  d.scrollTop = 0;
  d.querySelector(".row button").focus({ preventScroll: true });
}
function bars(id) {
  const b = INFO[id]?.bar;
  return b && h("div.cmp", {}, h("span.lab", {}, t(b[0])), h("i", { width: b[1] + "%" }), h("span", {}, t(b[2])), h("i.new", { width: b[3] + "%" }), h("b", {}, t(b[4])));
}
function pick(id) {
  ui.sel = ui.sel === id && (ui.tab === "mods" || !wide.matches) ? null : id;
  render(); loadSettings();
}
const head = (title, text, ...controls) => h("div.head", {}, h("div", {}, h("h1", {}, title), text && h("p", {}, text)), controls);
const matches = (m) => (nameOf(m) + " " + descOf(m) + " " + (m.author ?? "") + " " + m.id).toLowerCase().includes(ui.query.trim().toLowerCase());
const onQuery = (e) => { ui.query = e.target.value; render(); };
const showAll = () => h("div.empty", {}, h("p", {}, t("No mod matches.")), h("button.link", { type: "button", onclick: () => { ui.query = ""; ui.filter = "all"; render(); } }, t("Show all")));
// The rack and the details of the chosen unit. With little room the details sit below the rack.
function rackWith(units, chosen, details, rack = "div.rack") {
  const panel = chosen && h("section.detail", { "aria-label": t("Details about {0}", nameOf(chosen)), "data-scroll": chosen.id }, details(chosen));
  return h("div.split", {}, h(rack, {}, h("div.rail", { "aria-hidden": "true" }), h("ol.units", {}, units), h("div.rail", { "aria-hidden": "true" })), panel);
}

// My mods ------------------------------------------------------------------------
function ledOf(m) {
  if (!isOn(m)) return "";
  if (m.problem || errorsOf(m)) return "bad";
  return m.partial ? "warn" : "on";
}
function tagOf(m) {
  const e = errorsOf(m);
  if (waits(m)) return ["warn", isOn(m) ? t("On after you apply") : t("Off after you apply")];
  if (m.problem) return ["bad", t("Can't run")];
  if (e) return ["bad", countErrors(e)];
  if (m.partial) return ["warn", t("No code patches")];
  if (storeOf(m)?.experimental) return ["grey", t("Experimental")];
  if (m.hasBuildables) return ["", t("Buildables")];
  if (m.hasParts) return ["", t("New parts")];
  return null;
}
function pageMods() {
  const choose = btn("btn", t("Add a ZIP"), () => zip(call("pickZip")), { disabled: locked() });
  const browse = btn("go", t("Find mods"), () => profileBrowser(true), { "data-k": "findMods" });
  if (S.mods.length === 0) return [h("div.tools.mod-tools", {}, h("div.grow"), choose),
    h("div.empty.rack.mod-empty", {},
      h("div", {}, h("h2", {}, t("You have no mods yet")), h("p", {}, t("Choose one from the list, or drop a ZIP anywhere in this window."))),
      browse)];
  const add = h("div.mod-tools-add", {}, choose, browse);
  const order = shownMods(), ups = S.mods.map(updateOf).filter(Boolean);
  const shown = order.filter((m) => matches(m) && (ui.filter === "all" || (ui.filter === "on") === isOn(m)));
  const chosen = shown.find((m) => m.id === ui.sel);
  const unit = (m) => {
    const sel = m.id === ui.sel, tag = tagOf(m), err = m.problem || (m.partial && t("Runs without code patches"));
    const on = isOn(m), pending = waits(m), update = updateOf(m);
    return [h("li.unit" + (sel ? ".sel" : "") + (on ? "" : ".off") + (pending ? ".pending" : ""), {},
      h("span.slot", {}, String(order.indexOf(m) + 1).padStart(2, "0")),
      h("button.pick", { type: "button", "aria-pressed": wide.matches ? String(sel) : null, "aria-expanded": wide.matches ? null : String(sel), "data-k": "p" + m.id, onclick: () => pick(m.id) },
        h("span.unit-info", {},
          h("span.t", {}, h("b", {}, nameOf(m)),
            h(err ? "span.bad" : "span", {}, err || [m.author, m.version].filter(Boolean).join(", "))),
          tag && !pending && h("span.tag" + (tag[0] ? "." + tag[0] : ""), {}, tag[1])),
        h("span.unit-state", {}, led(pending ? "warn" : ledOf(m)), pending ? tag[1] : (on ? t("On") : t("Off")))),
      update ? iconButton("mod-update", t("Update to {0}", update.version), icons.update, () => installMod(update), { disabled: locked() })
        : h("span.icon-action", { "aria-hidden": "true" }),
      h("button.lever", { type: "button", role: "switch", "aria-checked": String(on), "aria-label": t("Use {0}", nameOf(m)), disabled: locked() || m.blocked, "data-k": "t" + m.id, onclick: () => toggle(m) },
        h("span.mod-switch", { "aria-hidden": "true" })),
      iconButton("mod-more", t("Actions for {0}", nameOf(m)), icons.more, (e) => showModActions(m, e.currentTarget), {
        "aria-haspopup": "dialog", "data-k": "actions" + m.id,
      })),
    sel && !wide.matches && h("li", {}, h("section.detail", { "aria-label": t("Details about {0}", nameOf(m)) }, modDetails(m)))];
  };
  return [h("div.tools.mod-tools", {}, [["all", t("All"), S.mods.length], ["on", t("On"), S.mods.filter(isOn).length], ["off", t("Off"), S.mods.filter((m) => !isOn(m)).length]].map(([id, label, n]) =>
      h("button.chip", { type: "button", "aria-pressed": String(ui.filter === id), "data-k": "f" + id, onclick: () => { ui.filter = id; render(); } }, label + " " + n)),
    searchBox(t("Search mods"), onQuery), h("div.grow"),
    ups.length > 1 && btn("btn", t("Update all"), () => updateAll(ups), { disabled: locked() }), add, queueBar()),
    shown.length === 0 ? showAll() : rackWith(shown.map(unit), wide.matches && chosen, modDetails, "div.rack.installed-rack")];
}
function showModActions(m, source) {
  const rect = source.getBoundingClientRect();
  openActions(source, nameOf(m), rect.right - 220, rect.bottom, (action) => [
    btn("alt", t("Change version"), () => action(() => settleQueue(() => changeModVersion(m))), { disabled: locked() }),
    btn("alt.bad", t("Remove"), () => action(() => removeMod(m)), { disabled: locked() }),
  ]);
}
async function changeModVersion(m) {
  let versions = [];
  let error = "";
  try { versions = await call("modVersions", { mod: m.id }); }
  catch (e) { error = e.message; }
  if (locked() || ui.tab !== "mods" || !S.mods.some((mod) => mod.id === m.id && mod.version === m.version)) return;
  const older = S.older[m.id];
  const choices = versions.filter((r) => r.version !== m.version && r.version !== older);
  const select = h("select", { autofocus: true },
    older && h("option", { value: "rollback" }, t("{0} (local backup)", older)),
    choices.map((r) => h("option", { value: r.version }, r.version + (r.experimental ? " · " + t("Experimental") : ""))));
  const available = !!older || choices.length > 0;
  dialog(false, t("Change version"),
    h("p", {}, nameOf(m) + " · " + t("Version {0}", m.version)),
    error && h("p.dim", {}, error),
    available ? h("label", {}, t("Version"), select) : !error && h("p", {}, t("No other versions are available.")),
    h("div.row", {},
      available && btn("go", t("Change version"), () => {
        close();
        if (select.value === "rollback") return goBack(m);
        const r = choices.find((r) => r.version === select.value);
        if (r) withNeeds({ mod: r.id, version: r.version }, r, "install");
      }),
      btn("alt", t("Cancel"), close)));
}
function modDetails(m) {
  const order = shownMods(), i = order.indexOf(m), up = updateOf(m), off = { disabled: locked() }, e = errorsOf(m), r = storeOf(m);
  const profile = profileNow();
  const state = isOn(m) ? (profile ? t("On in profile {0}", profile.name) : t("On")) : profile ? t("Off in profile {0}", profile.name) : t("Off");
  const needs = [m.minModKit && "DCT ModKit " + m.minModKit, ...Object.keys(m.requires ?? {}).map((id) => nameOf(S.mods.find((x) => x.id === id) ?? storeOf({ id }) ?? { id }))].filter(Boolean);
  const f = r && r.version === m.version ? fit(r) : null;
  return [h("div.state", {}, led(ledOf(m)), state + (waits(m) ? " · " + t("waits for Apply") : "")),
    h("div", {}, h("h2", {}, nameOf(m)), h("p.by", {}, [m.author && t("by {0}", m.author), m.version && t("version {0}", m.version)].filter(Boolean).join(", "))),
    m.problem && h("div.box.bad", {}, h("b", {}, t("Can't run")), h("p", {}, m.problem)),
    descOf(m) && h("p", {}, descOf(m)), bars(m.id),
    m.partial && h("div.box.warn", {}, h("b", {}, t("Runs without code patches")),
      h("p", {}, t("This mod also wants to change game code, and you have not allowed that. The rest of it runs in the game anyway.")),
      h("div.row", {}, btn("go", t("Allow code patches"), () => allowCode(m), { ...off, "data-k": "allow" }), btn("alt", t("Turn off completely"), () => toggle(m), { ...off, "data-k": "alloff" }))),
    e && h("div.box.bad", {}, h("b", {}, t("{0} in the last game", countErrors(e))), h("p.wrap", {}, e.messages[0].split("\n")[0]),
      h("div.row", {}, btn("btn", t("Show details"), showRun, { "data-k": "runmod" }))),
    m.inSaves && isOn(m) && h("div.box.info", {}, h("b", {}, m.hasBuildables ? t("Turning it off removes placed objects") : t("Turning it off changes your saves")),
      h("p", {}, t("The launcher backs up your saves before it turns this mod off."))),
    f && h("div.box" + (f.ok ? ".ok" : ".warn"), {}, h("b", {}, f.text), !f.ok && h("p", {}, t("You play build {0}. It may still work, the author has not said.", S.gameBuild))),
    coopBox(m.coop || (r && r.version === m.version ? r.coop : "")),
    up && h("div.box.up", {}, h("b", {}, t("Version {0} is ready", up.version)), h("p", {}, S.older[m.id] ? t("You can go back to {0} later.", m.version) : t("The old version is kept, so you can go back.")),
      h("div.row", {}, btn("go", t("Update to {0}", up.version), () => installMod(up), off))),
    up && newsOf(m, up),
    h("dl.facts", {},
      h("div", {}, h("dt", {}, t("Slot")), h("dd", {}, i >= 0 ? t("{0} of {1}", i + 1, order.length) : "–")),
      h("div", {}, h("dt", {}, t("Needs")), h("dd", {}, needs.length ? needs.join(", ") : t("Nothing else"))),
      h("div", {}, h("dt", {}, t("Values in co-op")), h("dd", {}, m.multiplayer === "any" ? t("Every player") : t("Host only"))),
      h("div", {}, h("dt", {}, t("Changes saves")), h("dd", {}, m.inSaves ? t("Yes") : t("No")))),
    settingsOf(m),
    order.length > 1 && validId(m.id) && h("div.two", {}, btn("btn", t("Load earlier"), () => move(m, -1), { disabled: locked() || i <= 0, "data-k": "earlier" }),
      btn("btn", t("Load later"), () => move(m, 1), { disabled: locked() || i >= order.length - 1, "data-k": "later" })),
    h("div.row", {}, btn("alt", t("Open folder"), () => run("open", { what: "mod", mod: m.id })),
      r && btn("alt", t("View on GitHub"), () => run("open", { what: "page", mod: m.id })),
      r?.news?.length > 0 && btn("alt", t("Changelog"), () => showChangelog(r)),
      S.older[m.id] && btn("alt", t("Go back to {0}", S.older[m.id]), () => goBack(m), { ...off, "data-k": "back" }),
      btn("alt.bad", t("Remove"), () => removeMod(m), off))];
}

// Get mods -----------------------------------------------------------------------
function storeState(r) { const have = S.mods.find((m) => m.id === r.id); return { have, up: have && newer(r.version, have.version) }; }
function profileBrowser(open) {
  Object.assign(ui, { profileBrowse: open, sel: null, filter: "all", query: "" });
  $("content").scrollTop = 0;
  render();
  animatePage(open ? 1 : -1);
}
function openCatalogItem(r, event) {
  const title = h("div.reader-title", {},
    h("h1", { id: "catalog-title" }, nameOf(r)),
    h("p.small", {}, [t("by {0}", r.author), t("version {0}", r.version), downloads(r.downloads)].join(" · ")));
  showReader($("mod-preview"), event.currentTarget, h("article.catalog-detail", {}, storeDetails(r)), {
    header: [title, catalogInstall(r, "d")],
    point: event.detail ? { x: event.clientX, y: event.clientY } : null,
  });
}
function catalogInstall(r, key) {
  const { have, up } = storeState(r);
  if (ui.profileBrowse && have?.on && !up) return h("button.btn.catalog-install.installed", { type: "button", disabled: true }, t("Installed"));
  const text = ui.profileBrowse && up ? t("Update") : t("Install");
  return btn((key === "d" ? "go" : "alt") + ".catalog-install", text, (e) => {
    e.currentTarget.closest(".reader-popup")?.close();
    if (!readyToInstall()) return ask(t("Install mod support"), [t("Set up mod support before installing mods.")], t("Go to setup"), t("Cancel"), () => go("setup"));
    if (ui.profileBrowse) return installForProfile(r, activeProfile());
    chooseInstallProfile(r);
  }, { "data-k": key + r.id, disabled: locked() || !!S.profiles?.problem, "aria-label": t("Install {0}", nameOf(r)) });
}
function installForProfile(r, id) {
  settleQueue(() => {
    const start = () => withNeeds({ mod: r.id, profile: id }, r, "installProfile");
    if (!r.community || storeState(r).have) return start();
    ask(t("Install {0}?", nameOf(r)), [t("This is a community mod by {0}, not by MajinBarx. The project is on the launcher's list, but new versions are not reviewed one by one.", r.author),
      t("Mods can run their own code on your PC when the game starts. Only install mods from people you trust.")],
      t("Install mod"), t("Cancel"), start);
  });
}
function chooseInstallProfile(r) {
  const profiles = profileEntries();
  const results = h("div.install-targets");
  const show = (value) => {
    const query = value.trim().toLocaleLowerCase(locale());
    const visible = profiles.map((profile, i) => [profile, i]).filter(([p]) => p.name.toLocaleLowerCase(locale()).includes(query));
    fill(results, visible.length === 0 && h("p.dim", {}, t("No matching profiles.")), visible.map(([p, i]) =>
      h("div.install-target", {}, h("span.profile-chip." + profileTone(i), {}, lineIcon(icons.profile)), h("b.grow", {}, p.name),
        btn("btn", t("Install"), () => { close(); installForProfile(r, p.id); }, { "aria-label": t("Install in {0}", p.name) }))));
  };
  const search = h("input", { type: "text", placeholder: t("Find a profile"), "aria-label": t("Find a profile"), autofocus: true, oninput: (e) => show(e.target.value) });
  show("");
  dialog("install-picker", t("Choose an install profile"),
    h("p", {}, nameOf(r) + " · " + t("Version {0}", r.version)),
    search, results,
    h("p.dim.small", {}, t("Mod files and versions are shared. The selected profile controls which mods are enabled.")),
    h("div.row", {}, btn("alt", t("Cancel"), close)));
}
function pageGet() {
  const by = { downloads: (a, b) => b.downloads - a.downloads, newest: (a, b) => (b.published ?? "").localeCompare(a.published ?? ""), name: () => 0 }[ui.sort];
  const filters = [["all", t("All"), () => true], ["own", "MajinBarx", (r) => !r.community], ["community", t("Community"), (r) => r.community]];
  const fits = filters.find(([id]) => id === ui.filter)?.[2] ?? (() => true);
  const mods = S.store.filter((r) => fits(r) && matches(r)).sort((a, b) => by(a, b) || nameOf(a).localeCompare(nameOf(b), locale()));
  return [h("div.head", {}, h("div.explore-heading", {},
    ui.profileBrowse && iconButton("explore-back", t("Back to installed mods"), icons.back, () => profileBrowser(false), { "data-k": "browseBack" }),
    h("h1", {}, t("Explore mods"))),
    btn("link", t("Add your own mods"), () => run("open", { what: "addMods" })),
    btn("btn", t("Look for new mods"), () => act(() => call("state", { refresh: true }), (s) => !s.offline && t("Mod list is up to date")))),
    S.offline && h("div.note.warn", {}, h("p", {}, S.offline)),
    S.missing.length > 0 && h("div.note.warn", {}, h("p", {}, t("Mods by {0} could not be loaded. Try again later.", S.missing.join(", ")))),
    S.store.length > 0 && h("div.tools", {},
      S.store.some((r) => r.community) && filters.map(([id, label, test]) => h("button.chip", { type: "button", "aria-pressed": String(ui.filter === id), "data-k": "f" + id, onclick: () => { ui.filter = id; render(); } }, label + " " + S.store.filter(test).length)),
      searchBox(t("Search mods"), onQuery),
      h("label.sort", {}, t("Sort by"), h("select", { "data-k": "sort", onchange: (e) => { ui.sort = e.target.value; render(); } }, SORTS.map(([id, label]) => h("option", { value: id, selected: ui.sort === id }, t(label)))))),
    S.store.length > 0 && (mods.length === 0 ? showAll() : h("ul.catalog-list", {}, mods.map((r) => {
      const f = fit(r), co = coop(r.coop);
      return h("li.catalog-row", {},
        h("button.catalog-open", { type: "button", onclick: (e) => openCatalogItem(r, e), "data-k": "catalog" + r.id },
          h("span.catalog-copy", {},
            h("span.row", {}, h("b", {}, nameOf(r)), h("small", {}, r.author + " · " + r.version)),
            h("span.catalog-summary", {}, descOf(r)),
            h("span.row.catalog-tags", {}, r.experimental ? h("span.tag.warn", {}, t("Experimental")) : f && h("span.tag" + (f.ok ? ".ok" : ".warn"), {}, f.text),
              co && h("span.tag" + co.cls, {}, co.short), r.community && h("span.tag.grey", {}, t("Community"))))),
        h("div.catalog-actions", {}, h("span.dim.small", {}, downloads(r.downloads)), catalogInstall(r, "i")));
    })))];
}
function storeDetails(r) {
  const { have, up } = storeState(r), f = fit(r);
  return [h("p", {}, descOf(r)), bars(r.id),
    r.experimental && h("div.box.warn", {}, h("b", {}, t("Experimental")), h("p", {}, t("Experimental: it may not work in every situation yet."))),
    f ? h("div.box" + (f.ok ? ".ok" : ".warn"), {}, h("b", {}, f.text), !f.ok && h("p", {}, t("You play build {0}. It may still work, the author has not said.", S.gameBuild)))
      : S.gameBuild && h("p.dim.small", {}, t("The author has not said which game build it was tested with.")),
    coopBox(r.coop),
    r.community && h("div.box.info", {}, h("b", {}, t("Community mod")), h("p", {}, t("Community mod: it can run its own code on your PC when the game starts. Only install mods from people you trust."))),
    r.news?.length > 1 && h("section", {}, h("h3", {}, t("Versions")),
      h("div.vers", {}, r.news.slice(0, 3).map((n) => h("div", {}, h("b", {}, n.version), h("span", {}, released(n)))))),
    h("div.row", {},
      h("button.alt", { type: "button", onclick: () => run("open", { what: "page", mod: r.id }) }, t("View on GitHub")),
      r.news?.length > 0 && btn("link", t("Show changelog"), () => showChangelog(r), { "data-k": "log" + r.id })),
    up && newsOf(have, r)];
}

// Saves --------------------------------------------------------------------------
const clock = (time) => new Date(time).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
function dayOf(time) {
  const start = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const d = new Date(time), ago = Math.round((start(new Date()) - start(d)) / 864e5);
  if (ago !== 0 && ago !== 1) return d.toLocaleDateString(locale(), { day: "numeric", month: "long", year: "numeric" });
  const word = new Intl.RelativeTimeFormat(locale(), { numeric: "auto" }).format(-ago, "day");
  return word[0].toUpperCase() + word.slice(1);
}
const mb = (bytes) => (bytes / 1048576).toLocaleString(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 }) + " MB";
const savesCount = (n) => (n === 1 ? t("1 save") : t("{0} saves", n));
function pageSaves() {
  let day = "";
  if (wide.matches && !S.backups.some((b) => b.id === ui.sel)) ui.sel = S.backups[0]?.id ?? null;
  const chosen = S.backups.find((b) => b.id === ui.sel);
  const tape = (b) => {
    const title = dayOf(b.time) !== day && (day = dayOf(b.time)), sel = b.id === ui.sel;
    return [title && h("h3", {}, title), h("button.tape", { type: "button", "aria-pressed": String(sel), "data-k": "b" + b.id, onclick: () => pick(b.id) },
      h("span.reel", { "aria-hidden": "true" }, h("i"), h("i")), h("span.t", {}, h("b", {}, b.reason || t("Backup")), h("span", {}, clock(b.time))),
      h("span.count", {}, `${savesCount(b.files)}, ${mb(b.bytes)}`)),
    sel && !wide.matches && h("section.detail", {}, backupDetails(b))];
  };
  return [head(t("Saves"), t("Each backup is a copy of all your saves. The launcher also makes one before any change that could cost you hardware parts or buildables."),
    btn("alt", t("Open folder"), () => run("open", { what: "backups" })), btn("go", t("Back up now"), () => act(() => call("backup"), t("Saves backed up")))),
  S.backups.length === 0 ? h("div.empty.rack", {}, h("p", {}, t("There are no backups yet."))) :
    h("div.split", {}, h("div.shelf", {}, S.backups.map(tape)), wide.matches && chosen && h("section.detail", { "aria-label": t("Backup"), "data-scroll": chosen.id }, backupDetails(chosen)))];
}
function backupDetails(b) {
  return [h("div.state", {}, led("info"), t("Backup")),
    h("div", {}, h("h2", {}, b.reason || t("Backup")), h("p.by", {}, when(b.time))),
    h("section", {}, h("h3", {}, t("Saves in it")), h("div.lines", {}, b.saves.map((s) => h("div", {}, h("b.wrap", {}, s.name), h("span", {}, mb(s.bytes))))),
      b.files > b.saves.length && h("p.dim.small", {}, t("And {0} more.", b.files - b.saves.length))),
    h("div.box.info", {}, h("p", {}, t("Your saves go back to {0}. Progress made after that is replaced.", when(b.time)) + " " + t("Your current saves are backed up first, so you can undo this. Saves that are not in the backup stay."))),
    h("div.row", {}, btn("go", t("Restore these saves"), () => ask(t("Restore this backup?"), [
      t("Your saves go back to {0}. Progress made after that is replaced.", when(b.time)),
      t("Your current saves are backed up first, so you can undo this. Saves that are not in the backup stay.")],
    t("Restore saves"), t("Cancel"), () => act(() => call("restore", { backup: b.id }), t("Saves restored"))), { disabled: locked(), "aria-label": t("Restore") + " " + when(b.time) }))];
}
const when = (time) => new Date(time).toLocaleString(locale(), { day: "numeric", month: "long", year: "numeric", hour: "2-digit", minute: "2-digit" });

// Settings -----------------------------------------------------------------------
function watchLog() {
  const out = h("div.log", { tabindex: "0", "aria-label": t("Log") });
  let only = true, last = null;
  const read = async () => {
    if (!out.isConnected || !$("dialog").open) return;
    try {
      const lines = await call("log", { onlyMods: only }), text = lines.join("\n");
      if (text !== last) {
        const end = last === null || out.scrollHeight - out.scrollTop - out.clientHeight < 40;
        last = text;
        out.replaceChildren(...(lines.length ? lines.map((l) => h(/error|warn/i.test(l) ? "div.err" : "div", {}, l)) : [h("div", {}, t("The log is empty. It fills when you start the game with mods."))]));
        if (end) out.scrollTop = out.scrollHeight;
      }
    } catch (e) { out.textContent = e.message; }
    setTimeout(read, 1500);
  };
  dialog(true, t("Log"), h("label.check", {}, h("input", { type: "checkbox", checked: true, onchange: (e) => { only = e.target.checked; last = null; } }), t("Only show messages from mods")), out,
    h("div.row", {}, h("button.btn", { type: "button", onclick: close }, t("Close"))));
  read();
}
// The languages are named in their own language, so everyone finds theirs.
const languages = () => [{ id: "auto", name: t("Like Windows ({0})", L.windows) }, ...L.names];
const languageSelect = () => h("select.language-select", { "aria-label": t("Language"), disabled: ui.busy, "data-k": "language",
  onchange: (e) => setLanguage(e.target.value) },
  languages().map((l) => h("option", { value: l.id, lang: l.id === "auto" ? null : l.id, selected: l.id === L.chosen }, l.name)));
async function setLanguage(to) {
  try { speak(await call("language", { to })); await load(); } catch (e) { render(); say(e.message, true); }
}
async function setOption(key, value) {
  try { S.options = await call("saveOptions", { [key]: value }); render(); } catch (e) { say(e.message, true); }
}
function pageSettings() {
  const row = (title, text, ...controls) => h("div.set", {}, h("div", {}, h("h3", {}, title), text && h("p.wrap", {}, text)), controls);
  const option = (key, title, text) => row(title, text, h("button.switch", { type: "button", "aria-pressed": String(S.options[key]), "aria-label": title, disabled: ui.busy, "data-k": key, onclick: () => setOption(key, !S.options[key]) }, h("i"), S.options[key] ? t("On") : t("Off")));
  return [head(t("Settings")),
    h("section.panel", {}, h("h2", {}, t("Launcher")),
      row(t("Language"), t("Mods use it too for descriptions and settings, if they have texts in this language."), languageSelect()),
      option("dailyBackup", t("Back up saves every day you play"), t("When you press Play and there is no backup from today yet. On top of the backups before risky changes.")),
      option("closeOnPlay", t("Close the launcher when the game starts"), t("Start it again to change mods.")),
      row("ModRack Launcher", t("You have version {0}.", S.version), btn("link", t("What's new"), () => run("open", { what: "launcherPage" })),
        btn("alt", t("Check for updates"), () => act(() => call("checkLauncher"), (v) => (v ? t("ModRack Launcher {0} is available.", v) : t("You have the newest version.")))))),
    h("section.panel", {}, h("h2", {}, t("Game")),
      row(t("Game folder"), S.game, btn("alt", t("Choose another folder"), chooseFolder, { disabled: locked() })),
      row(t("Mod support"), t("{0} and DCT ModKit {1} are installed. Repair puts their files back if mods stopped working.", S.ue4ss.version ? "UE4SS " + S.ue4ss.version : "UE4SS", S.modkit.version),
        btn("alt", t("Repair"), setup, { disabled: locked() })),
      row(t("Log"), t("What the DCT ModKit and your mods write while the game runs."), btn("alt", t("Watch the log"), watchLog)),
      row(t("Problem report"), t("Your mod list, versions and the errors of the last game, to send to a mod's author. Your user name is left out."), btn("alt", t("Copy report"), copyReport)),
      row(t("Backups and removed mods"), S.documents, btn("alt", t("Open folder"), () => run("open", { what: "documents" })))),
    h("section.panel", {}, h("h2", {}, t("Start over")),
      row(t("Remove mod support"), t("Takes the DCT ModKit out of the game, and UE4SS if no other mods use it. Your mods stay in the game folder."),
        btn("alt.bad", t("Remove"), removeSupport, { disabled: locked(), "aria-label": t("Remove mod support") })),
      row(t("Remove everything"), t("Takes all mods, the DCT ModKit and UE4SS out of the game in one step. The game is then as it was before mods. You can bring everything back."),
        S.reset && btn("link", t("Undo last reset"), undoReset, { disabled: locked() }), btn("alt.bad", t("Remove everything"), resetAll, { disabled: locked(), "data-k": "reset" })))];
}
const run = (cmd, args) => call(cmd, args).catch((e) => { say(e.message, true); return false; });
let pageAnimation;
function animatePage(direction = 0) {
  pageAnimation?.cancel();
  if (reducedMotion.matches) return;
  const frames = direction
    ? [{ opacity: 0.5, transform: "translateX(" + (direction * 16) + "px)" }, { opacity: 1, transform: "translateX(0)" }]
    : [{ opacity: 0.5 }, { opacity: 1 }];
  pageAnimation = $("content").animate(frames, { duration: direction ? 185 : 135, easing: "cubic-bezier(.2,.65,.25,1)" });
}
function go(tab) {
  const changed = ui.tab !== tab || ui.profileBrowse;
  Object.assign(ui, { tab, profileBrowse: false, sel: null, filter: "all", query: "", had: S.mods.map((m) => m.id) });
  $("content").scrollTop = 0;
  document.querySelector(".reader-popup[open]")?.close();
  render();
  if (changed) animatePage();
  loadSettings();
  if (tab === "home") loadNews();
}

// First start --------------------------------------------------------------------
function pageSetup() {
  const working = ui.busy && ui.step >= 0, at = ui.step;
  return h("section.setup", {},
    h("div", {},
      h("h1", {}, S.game ? t("Get your game ready for mods") : t("Where is your game?")),
      h("p", {}, S.game ? t("The launcher installs two free tools next to DataCenter Tycoon. Your game files and saves stay as they are.")
        : t("The launcher could not find DataCenter Tycoon in your Steam libraries. Choose its folder to continue.")),
      S.game && h("div", {}, h("b", {}, t("Game folder")), h("p.wrap.dim", {}, S.game)),
      h("div.row", {}, S.game ? (working ? h("b", {}, t("Installing. Keep the game closed.")) : btn("go", t("Install mod support"), setup, { "data-k": "setup" })) : btn("go", t("Choose game folder"), chooseFolder),
        S.game && !working && btn("btn", t("Choose another folder"), chooseFolder)),
      S.reset && !working && [h("p", {}, t("All mods and tools were removed on {0}.", when(S.reset.time))), btn("btn", t("Bring everything back"), undoReset, { disabled: locked(), "data-k": "undo" })],
      h("label.lang", {}, t("Language"), languageSelect())),
    h("ol", { "aria-label": t("Steps") }, STEPS.map(([name, hint], i) => h("li" + (at > i ? ".done" : at === i ? ".now" : ""), {},
      h("span", {}, String(i + 1).padStart(2, "0")), led(at > i ? "on" : at === i ? "warn.blink" : "dark"),
      h("span.t", {}, h("b", {}, t(name)), h("span", {}, t(hint))), h("b", {}, at > i ? t("Done") : at === i ? t("Working…") : t("Waiting"))))));
}
const chooseFolder = () => act(() => call("chooseFolder"));

const newsByLanguage = new Map();
async function loadNews(retry = false) {
  const language = L.shown;
  const previous = newsByLanguage.get(language);
  if (!retry && previous && (!previous.checked || Date.now() - previous.checked < 300000)) return;
  newsByLanguage.set(language, {});
  if (ui.tab === "home") render();
  try { newsByLanguage.set(language, { articles: await call("steamNews"), checked: Date.now() }); }
  catch (e) { newsByLanguage.set(language, { error: e.message, checked: Date.now() }); }
  if (L.shown === language && ui.tab === "home") render();
}
function showNews(article, source) {
  showReader($("news-preview"), source, h("article.news-preview-body", {},
    h("time.dim.small", { datetime: article.published }, dayOf(article.published)),
    h("h2", { id: "news-title" }, article.title),
    h("p.news-text", {}, article.body)),
  { header: [btn("alt", t("Open in browser"), () => run("openSteamNews", { article: article.id }))] });
}
const readerAnimations = new WeakMap();
const readerStart = (reader) => reader.id === "mod-preview" ? "scale(.94)" : "scale(.985)";
function showReader(reader, source, content, { header = [], point } = {}) {
  const dismiss = iconButton("reader-close", t("Close"), icons.close, () => dismissReader(reader));
  fill(reader, h("header.reader-tools", {}, header, dismiss), content);
  if (!reader.open) {
    readerAnimations.get(reader)?.cancel();
    reader.removeAttribute("data-closing");
    const trigger = source.getBoundingClientRect();
    source.focus({ preventScroll: true });
    reader.showModal();
    if (reader.id === "mod-preview") {
      const box = reader.getBoundingClientRect();
      const x = point?.x ?? trigger.left + trigger.width / 2;
      const y = point?.y ?? trigger.top + trigger.height / 2;
      const percent = (value, start, length) => Math.max(0, Math.min(100, (value - start) / length * 100));
      reader.style.transformOrigin = percent(x, box.left, box.width) + "% " + percent(y, box.top, box.height) + "%";
    }
    if (!reducedMotion.matches) readerAnimations.set(reader, reader.animate(
      [{ opacity: 0, transform: readerStart(reader) }, { opacity: 1, transform: "scale(1)" }],
      { duration: reader.id === "mod-preview" ? 200 : 160, easing: "cubic-bezier(.2,.7,.25,1)" },
    ));
  }
  reader.scrollTop = 0;
  dismiss.focus({ preventScroll: true });
}
function dismissReader(reader) {
  if (!reader.open || reader.hasAttribute("data-closing")) return;
  if (reducedMotion.matches) { reader.close(); return; }
  const styles = getComputedStyle(reader);
  const start = { opacity: Number(styles.opacity), transform: styles.transform };
  readerAnimations.get(reader)?.cancel();
  reader.setAttribute("data-closing", "");
  const animation = reader.animate([start, { opacity: 0, transform: readerStart(reader) }],
    { duration: 120, easing: "ease-in", fill: "forwards" });
  readerAnimations.set(reader, animation);
  animation.onfinish = () => reader.close();
}
reducedMotion.addEventListener("change", () => {
  if (!reducedMotion.matches) return;
  pageAnimation?.cancel();
  for (const reader of document.querySelectorAll(".reader-popup[open]")) {
    if (reader.hasAttribute("data-closing")) reader.close();
    else readerAnimations.get(reader)?.cancel();
  }
});
function pageHome() {
  const news = newsByLanguage.get(L.shown);
  const profileCards = profileEntries().map((p, index) => {
    const ready = readyToInstall();
    return h("article.home-profile." + profileTone(index), {},
      h("button.home-profile-open", { type: "button", disabled: !ready || (locked() && p.id !== activeProfile()),
        "data-k": "homeProfile" + p.id, "aria-label": t("Open {0}", p.name), onclick: () => useProfile(p.id) },
        h("span.profile-chip", {}, lineIcon(icons.profile)),
        h("span.home-profile-info", {}, h("span.row", {}, h("b", {}, p.name), p.shared && h("span.tag.up", {}, t("Shared"))),
          h("small", {}, modsOn(p.on ?? S.mods.filter((m) => m.on).length)))),
      h("div.home-profile-actions", {},
        playButton(() => useProfile(p.id, play), {
          running: S.running && p.id === activeProfile(), disabled: !ready || locked(),
          key: "homePlay" + p.id, label: t("Play {0}", p.name),
        }),
        profileMenu(p, "homeActions", !ready)));
  });
  return [head(t("Home")), h("div.home-grid", {},
    h("section.home-panel", {},
      h("div.home-panel-head", {}, h("h2", {}, t("Your profiles")), readyToInstall() && !S.profiles?.problem &&
        btn("alt", t("Add profile"), profileOptions, { disabled: locked() })),
      S.profiles?.problem ? [h("p.bad", {}, S.profiles.problem), btn("alt", t("Open folder"), () => run("open", { what: "mods" }))]
        : S.game && h("div.home-profiles", {}, profileCards),
      !readyToInstall() && btn("go", t("Go to setup"), () => go("setup"))),
    h("section.home-panel", {}, h("div.home-panel-head", {}, h("h2", {}, t("DataCenter Tycoon news")),
      btn("link", "Steam", () => run("openSteamNews"))),
      news?.error ? h("div.news-state", {}, h("p", {}, news.error), btn("alt", t("Try again"), () => loadNews(true)))
        : !news?.articles ? h("p.dim", { role: "status" }, t("Loading Steam news…"))
        : news.articles.length === 0 ? h("p.dim", {}, t("No Steam news is available."))
        : h("div.news-list", {}, news.articles.map((article) =>
          h("button.news-item", { type: "button", onclick: (e) => showNews(article, e.currentTarget), "data-k": "news" + article.id },
            h("time", { datetime: article.published }, dayOf(article.published)), h("b", {}, article.title), lineIcon(icons.next))))))];
}

// The frame ----------------------------------------------------------------------
function queueBar() {
  const n = queueCount();
  return n > 0 && h("div.queue", { role: "region", "aria-label": t("Changes waiting") }, h("span", {}, n === 1 ? t("1 change waiting") : t("{0} changes waiting", n)),
      btn("alt", t("Discard"), () => { clearQueue(); render(); }, { "data-k": "discard" }),
      btn("apply", t("Apply changes"), () => applyQueue(), { disabled: locked(), "data-k": "apply" }));
}
const icons = {
  home: "M3 10l9-7 9 7M5 9v12h5v-7h4v7h5V9",
  browse: "M16 16l5 5M18 11a7 7 0 1 1-14 0 7 7 0 0 1 14 0",
  saves: "M4 6a8 3 0 1 0 16 0 8 3 0 0 0-16 0m0 0v12a8 3 0 0 0 16 0V6M4 12a8 3 0 0 0 16 0",
  settings: "M4 6h16M4 12h16M4 18h16M8 3v6m8 0v6m-6 0v6",
  update: "M12 3v12m-4-4 4 4 4-4M4 17v4h16v-4",
  profile: "M5 4h14v16H5zM5 10h14M5 15h14M15 7h1m-1 5.5h1m-1 5h1",
  plus: "M12 5v14M5 12h14",
  copy: "M8 8h12v12H8zM16 4H4v12",
  code: "m8 7-5 5 5 5m8-10 5 5-5 5m-2-14-4 18",
  next: "m9 6 6 6-6 6",
  minimize: "M5 12h14",
  maximize: "M5 5h14v14H5z",
  restore: "M5 8h11v11H5zM8 5h11v11",
  close: "m6 6 12 12M18 6 6 18",
  panel: "M3 5h18v14H3zM9 5v14m5-10 3 3-3 3",
  more: "M12 5h.01M12 12h.01M12 19h.01",
  clock: "M12 6v6l4 2M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0",
  back: "M20 12H4m7-7-7 7 7 7",
};
const lineIcon = (path) => svg("0 0 24 24", path);
const iconButton = (className, label, icon, onclick, props = {}) =>
  h("button.icon-action." + className, { type: "button", title: label, "aria-label": label, onclick, ...props }, lineIcon(icon));
const hasUpdates = () => !!(S?.launcherUpdate || S?.modkitUpdate);
const windowAction = (action) => chrome.webview.postMessage({ id: 0, cmd: "window" + action });
function syncWindowControl() {
  const button = $("maximize");
  if (!button) return;
  const label = maximized ? t("Restore window") : t("Maximize window");
  button.setAttribute("aria-label", label);
  button.title = label;
  fill(button, lineIcon(maximized ? icons.restore : icons.maximize));
}
function renderTopBar() {
  const control = (action, label, icon, props = {}) => h("button.window-button", {
    type: "button", title: label, "aria-label": label, "data-k": "window" + action, onclick: () => windowAction(action), ...props,
  }, icon && lineIcon(icon));
  fill($("chrome"), h("div.brand", {}, logo(27), h("b", {}, "ModRack Launcher")),
    h("div.title-meta", {}, S?.game && h("span.build", {}, [
      S.gameBuild && t("DataCenter Tycoon build {0}", S.gameBuild),
      S.modkit?.version && "DCT ModKit " + S.modkit.version,
    ].filter(Boolean).join(", ")), S?.version && h("span.version", {}, S.version)),
    h("div.window-actions", {},
      control("Minimize", t("Minimize window"), icons.minimize),
      control("Maximize", null, null, { id: "maximize" }),
      control("Close", t("Close window"), icons.close, { class: "window-button window-close" })));
  syncWindowControl();
}
function playButton(onclick, { running = S.running, disabled = locked(), key = "play", label = t("Play") } = {}) {
  return h("button.power", { type: "button", onclick, disabled, "data-k": key, "aria-label": running ? t("The game is running") : label },
    svg("0 0 24 24", running ? "M5 5h14v14H5z" : "M5 3l16 9-16 9z"), running ? t("Running") : t("Play"));
}
function launchPanel() {
  const profile = profileNow() ?? profileEntries()[0];
  const tone = profileTone(profileEntries().findIndex((p) => p.id === profile.id));
  return h("section.profile-header", { "aria-labelledby": "launch-title" },
    h("div.profile-emblem." + tone, {}, h("img", { src: "launch-racks.webp", alt: "", width: "576", height: "384" })),
    h("div.profile-title", {},
      h("div.row", {}, h("h1", { id: "launch-title" }, profile.name),
        profile.shared && h("span.tag.up", {}, t("Shared"))),
      h("div.profile-playtime", {}, lineIcon(icons.clock), h("span", { id: "playtime" }, playtimeText(S.playSeconds)))),
    h("div.profile-header-actions", {},
      btn("alt", t("Share code"), () => shareProfile(profile), { disabled: !!S.profiles?.problem, "data-k": "shareProfile" }),
      profileMenu(profile, "profileActions", !!S.profiles?.problem), playButton(play)));
}
function playtimeText(seconds = 0) {
  if (seconds === 0) return t("No playtime recorded");
  if (seconds < 60) return t("Played less than a minute");
  const unit = (unit, value) => new Intl.NumberFormat(locale(), { style: "unit", unit, unitDisplay: "short" }).format(value);
  const hours = Math.floor(seconds / 3600), minutes = Math.floor(seconds / 60) % 60;
  const duration = [hours && unit("hour", hours), minutes && unit("minute", minutes)].filter(Boolean).join(" ");
  return t("Played {0}", duration);
}
function toggleSidebar() {
  ui.sidebarOpen = !ui.sidebarOpen;
  hideRailTip();
  $("sidebar").classList.toggle("expanded", ui.sidebarOpen);
  updateSidebarToggle(document.querySelector('[data-k="rail-toggle"]'));
}
function updateSidebarToggle(button) {
  const label = ui.sidebarOpen ? t("Collapse sidebar") : t("Expand sidebar");
  button.setAttribute("aria-label", label);
  button.setAttribute("aria-expanded", String(ui.sidebarOpen));
  button.dataset.tip = label;
  button.querySelector(".rail-label").textContent = label;
}
function profileMenu(p, key, disabled) {
  return iconButton("profile-more", t("Actions for {0}", p.name), icons.more, (e) => showProfileActions(e, p), {
    "aria-haspopup": "dialog", "data-k": key + p.id, disabled: ui.busy || disabled,
  });
}
function showProfileActions(e, p) {
  e.preventDefault();
  const source = e.currentTarget;
  const rect = source.getBoundingClientRect();
  const x = e.type === "contextmenu" && e.clientX ? e.clientX : e.type === "click" ? rect.right - 220 : rect.right;
  const y = e.type === "contextmenu" && e.clientY ? e.clientY : rect.bottom;
  const canDelete = profileEntries().length > 1 && !locked();
  openActions(source, p.name, x, y, (doAction) => [
    btn("alt", t("Share code"), () => doAction(() => shareProfile(p))),
    btn("alt", t("Rename"), () => doAction(() => renameProfile(p)), { disabled: locked() }),
    btn("alt.bad", t("Delete"), () => doAction(() => deleteProfile(p)), {
      disabled: !canDelete, title: profileEntries().length < 2 ? t("Keep at least one profile.") : null,
    })]);
}
function openActions(source, label, x, y, actions) {
  const menu = $("profile-actions");
  const doAction = (action) => { menu.hidePopover(); source.focus({ preventScroll: true }); action(); };
  menu.setAttribute("aria-label", label);
  fill(menu, h("p", {}, label), actions(doAction));
  menu.showPopover({ source });
  const width = menu.offsetWidth, height = menu.offsetHeight, trigger = source.getBoundingClientRect();
  const left = Math.max(8, Math.min(x, innerWidth - width - 8));
  const top = Math.max(8, Math.min(y, innerHeight - height - 8));
  menu.style.left = left + "px";
  menu.style.top = top + "px";
  const anchorX = Math.max(0, Math.min(width, trigger.left + trigger.width / 2 - left));
  const anchorY = Math.max(0, Math.min(height, trigger.top + trigger.height / 2 - top));
  menu.style.transformOrigin = anchorX + "px " + anchorY + "px";
  menu.querySelector("button:not(:disabled)")?.focus();
}
let railTimer;
function hideRailTip() {
  clearTimeout(railTimer);
  $("rail-tooltip").hidden = true;
}
function showRailTip(button) {
  hideRailTip();
  if (ui.sidebarOpen || !button.dataset.tip) return;
  railTimer = setTimeout(() => {
    if (!button.isConnected || ui.sidebarOpen) return;
    const tip = $("rail-tooltip"), rect = button.getBoundingClientRect();
    tip.textContent = button.dataset.tip;
    tip.hidden = false;
    tip.style.left = Math.round(rect.right + 12) + "px";
    tip.style.top = Math.max(6, Math.min(innerHeight - tip.offsetHeight - 6, rect.top + (rect.height - tip.offsetHeight) / 2)) + "px";
  }, 250);
}
function renderSidebar(side) {
  const item = (label, icon, props) => h("button.rail-button", { type: "button", "aria-label": label, "data-tip": label,
    onmouseenter: (e) => showRailTip(e.currentTarget), onmouseleave: hideRailTip,
    onfocus: (e) => { if (e.currentTarget.matches(":focus-visible")) showRailTip(e.currentTarget); }, onblur: hideRailTip, ...props },
    h("span.rail-icon", {}, lineIcon(icon)), h("span.rail-label", { "aria-hidden": "true" }, label));
  const section = (id, label, icon) => item(label, icon, { "aria-current": ui.tab === id && "page", "data-k": "n" + id, onclick: () => go(id) });
  const active = activeProfile();
  const toggle = item(t("Expand sidebar"), icons.panel, { "data-k": "rail-toggle", "aria-controls": "sidebar-nav", onclick: toggleSidebar });
  updateSidebarToggle(toggle);
  const scroll = side.querySelector("nav")?.scrollTop ?? 0;
  const nav = h("nav", { id: "sidebar-nav", "aria-label": t("Sections") },
    section("home", t("Home"), icons.home),
    section("get", t("Explore mods"), icons.browse),
    section("saves", t("Saves"), icons.saves),
    h("hr"),
    h("div.rail-profiles", { role: "group", "aria-label": t("Profiles") },
      S.profiles?.problem
        ? item(t("Profiles"), icons.profile, { onclick: () => go("home") })
        : S.game && profileEntries().map((p, index) => item(p.name, icons.profile, {
          class: "rail-button " + profileTone(index),
          "aria-current": ui.tab === "mods" && p.id === active ? "page" : null,
          "aria-disabled": p.id !== active && locked() ? "true" : null,
          "aria-haspopup": "dialog", "data-k": "pr" + p.id,
          onclick: () => useProfile(p.id),
          oncontextmenu: (e) => showProfileActions(e, p),
          onkeydown: (e) => { if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) showProfileActions(e, p); },
        }))),
    h("hr"),
    readyToInstall() && item(t("Add profile"), icons.plus, { disabled: locked() || !!S.profiles?.problem, "data-k": "addprofile", onclick: profileOptions }));
  fill(side, nav, h("div.rail-footer", {}, hasUpdates() && item(t("Updates"), icons.update, {
    "data-k": "nupdates", "data-tip": t("New updates are available"), onclick: showUpdates,
  }),
    section("settings", t("Settings"), icons.settings), toggle));
  nav.scrollTop = scroll;
}
function showUpdates() {
  const choices = [];
  if (S.launcherUpdate) choices.push({ name: "ModRack Launcher", version: S.launcherUpdate, update: updateLauncher, disabled: locked() });
  if (S.modkitUpdate) choices.push({ name: "DCT ModKit", version: S.modkitUpdate, update: setup, disabled: locked() });
  if (!choices.length) return;
  let selected = choices.find((option) => !option.disabled);
  const now = btn("go", t("Update now"), () => {
    if (!selected || locked()) return;
    close();
    selected.update();
  }, { disabled: !selected });
  dialog(false, t("New updates are available"),
    h("div.update-options", {}, choices.map((option) =>
      h("label.update-choice", {},
        choices.length > 1 && h("input", { type: "radio", name: "update", checked: option === selected, disabled: option.disabled,
          onchange: () => { selected = option; now.disabled = false; } }),
        h("b", {}, option.name), h("span.dim", {}, t("Version {0}", option.version))))),
    h("div.row", {}, now, btn("alt", t("Not now"), close)));
}
function render() {
  if (!S) return;
  const key = document.activeElement?.dataset?.k, caret = document.activeElement?.selectionStart;
  const old = document.querySelector("[data-scroll]"), seen = old && [old.dataset.scroll, old.scrollTop];
  const app = $("app");
  hideRailTip();
  const ready = readyToInstall();
  renderTopBar();
  app.className = "shell";
  {
    if (!$("sidebar")) fill(app, h(ui.sidebarOpen ? "aside.sidebar.expanded" : "aside.sidebar", { id: "sidebar" }), h("main", { id: "content" }));
    renderSidebar($("sidebar"));
    const main = $("content"), y = main.scrollTop;
    const setupView = ui.tab === "setup" || (!ready && ["mods", "settings"].includes(ui.tab)) || ui.step >= 0;
    fill(main, [
      ui.updating && h("div.note.up", {}, h("p", { role: "status" }, t("Downloading ModRack Launcher {0}. The launcher closes and opens again by itself.", S.launcherUpdate))),
      (ui.tab !== "mods" || ui.profileBrowse) && queueBar(),
      setupView ? pageSetup() : [
        ui.tab === "mods" && launchPanel(),
        S.running && ui.tab === "saves" && h("div.note.warn", {}, h("p", {}, t("Close the game to change mods or restore saves."))),
        ui.tab === "mods" && !ui.profileBrowse && runNote(),
        ({ home: pageHome, mods: ui.profileBrowse ? pageGet : pageMods, get: pageGet, saves: pageSaves, settings: pageSettings })[ui.tab](),
      ]].flat(Infinity));
    const now = document.querySelector("[data-scroll]");
    if (seen && now?.dataset.scroll === seen[0]) now.scrollTop = seen[1];
    main.scrollTop = y;
  }
  if (key) {
    const el = document.querySelector(`[data-k="${CSS.escape(key)}"]`);
    el?.focus({ preventScroll: true });
    if (el?.type === "text" && caret != null) el.setSelectionRange(caret, caret);
  }
}
wide.addEventListener("change", render);
const modal = $("dialog");
const wizardBusy = () => ui.busy && modal.classList.contains("profile-wizard");
for (const popup of document.querySelectorAll("dialog")) {
  const reader = popup.classList.contains("reader-popup");
  function clickedBackdrop(e) {
    if (e.target !== popup) return false;
    const box = popup.getBoundingClientRect();
    return e.clientX < box.left || e.clientX >= box.right || e.clientY < box.top || e.clientY >= box.bottom;
  }
  let pressedBackdrop = false;
  popup.addEventListener("pointerdown", (e) => { pressedBackdrop = clickedBackdrop(e); });
  popup.addEventListener("click", (e) => {
    const dismiss = pressedBackdrop && clickedBackdrop(e);
    pressedBackdrop = false;
    if (!dismiss || (popup === modal && wizardBusy())) return;
    e.stopPropagation();
    if (reader) dismissReader(popup);
    else popup.close();
  });
  if (reader) {
    popup.addEventListener("cancel", (e) => { e.preventDefault(); dismissReader(popup); });
    popup.addEventListener("close", () => {
      if (popup.open) return;
      readerAnimations.get(popup)?.cancel();
      readerAnimations.delete(popup);
      popup.removeAttribute("data-closing");
    });
  }
}
modal.addEventListener("cancel", (e) => {
  if (wizardBusy()) e.preventDefault();
});

// Dropping a ZIP anywhere --------------------------------------------------------
let depth = 0;
const hasFiles = (e) => e.dataTransfer?.types.includes("Files");
const canDropZip = () => S?.game && !locked() && !document.querySelector("dialog:modal");
addEventListener("dragenter", (e) => { if (hasFiles(e) && canDropZip()) { depth++; $("drop").hidden = false; } });
addEventListener("dragleave", (e) => { if (hasFiles(e) && depth > 0 && --depth === 0) $("drop").hidden = true; });
addEventListener("dragover", (e) => e.preventDefault());
addEventListener("drop", (e) => {
  e.preventDefault(); depth = 0; $("drop").hidden = true;
  if (e.dataTransfer?.files.length && canDropZip()) zip(call("dropZip", {}, e.dataTransfer.files));
});

// The game or an editor may change things while the launcher is open.
addEventListener("focus", () => { if (S && !ui.busy) load().catch(() => {}); });
let checkingRun = false;
setInterval(async () => {
  if (!S?.game || ui.busy || checkingRun) return;
  const state = S;
  checkingRun = true;
  const status = await call("running").catch(() => null);
  checkingRun = false;
  if (!status || state !== S || ui.busy) return;
  if (status.running !== state.running) return load().catch(() => {});
  S.playSeconds = status.playSeconds;
  const label = $("playtime");
  if (label) label.textContent = playtimeText(S.playSeconds);
}, 3000);
renderTopBar();
call("texts").then(speak).then(() => { renderTopBar(); return load(); }).catch((e) => say(e.message, true));
