// The Otzaria side of checking a book's sources: takes the list of references
// Keter offers on this computer (http://127.0.0.1:36917), finds each with
// Otzaria's own "find a source" (library.resolveRef), reads its text and
// sends it back. Keter compares the quotes and shows the results.
"use strict";

const BASE = "http://127.0.0.1:36917/keter/v1";
/** Lines read after a reference found only to its chapter or folio. */
const ROUGH_LINES = 60;
/** Answers sent back together. */
const BATCH = 20;

const $ = (id) => document.getElementById(id);
let busy = false;
let lastJob = "";

/** One HTTP request to Keter, through Otzaria (a plain fetch() is blocked). */
async function http(method, path, body) {
  const req = { url: BASE + path, method, timeoutMs: 30000 };
  if (body !== undefined) {
    req.headers = { "Content-Type": "application/json" };
    req.body = JSON.stringify(body);
  }
  let status = 0;
  let text = "";
  for await (const c of Otzaria.call("network.fetchStream", req)) {
    if (c.type === "response") status = c.status;
    else if (c.type === "data") text += c.body;
  }
  if (status < 200 || status >= 300) throw new Error("HTTP " + status);
  return text ? JSON.parse(text) : null;
}

async function api(method, payload) {
  const r = await Otzaria.call(method, payload);
  if (!r || !r.success) throw new Error((r && r.error && r.error.message) || method);
  return r.data;
}

/** The place in Otzaria for one reference, with its text. */
async function answer(ref) {
  let hit = null;
  for (const q of ref.queries) {
    let hits = [];
    try {
      hits = (await api("library.resolveRef", { ref: q, limit: 3 })) || [];
    } catch {
      hits = [];
    }
    hit = hits.find((h) => h.isSourceLine) || hits[0] || null;
    if (hit) break;
  }
  if (!hit) return { id: ref.id, ok: false };
  const out = { id: ref.id, ok: true, reference: hit.reference || hit.title || "", text: "", rough: !hit.isSourceLine };
  // A PDF has no text to compare.
  if (hit.isPdf || hit.index == null) return out;
  const link = { targetTitle: hit.title, targetLine: hit.index, targetIsUserBook: !!hit.isUserBook };
  if (!hit.isSourceLine) link.targetLineEnd = hit.index + ROUGH_LINES;
  try {
    const data = await api("library.getLinkContent", { links: [link], rawDivineNames: true });
    const item = data && data.items && data.items[0];
    if (item && item.content) out.text = item.content;
  } catch {
    // Found, but its text could not be read: reported as found.
  }
  return out;
}

async function run(job) {
  busy = true;
  lastJob = job.id;
  const refs = job.refs || [];
  $("bar").hidden = false;
  $("summary").replaceChildren();
  let pending = [];
  let ok = 0;
  let missing = 0;
  try {
    for (let i = 0; i < refs.length; i++) {
      $("status").textContent = `בודק ${i + 1} מתוך ${refs.length}…`;
      $("fill").style.width = `${Math.round((100 * i) / refs.length)}%`;
      const a = await answer(refs[i]);
      if (a.ok) ok++;
      else missing++;
      pending.push(a);
      if (pending.length >= BATCH) {
        await http("POST", "/results", { id: job.id, items: pending, done: false });
        pending = [];
      }
    }
    await http("POST", "/results", { id: job.id, items: pending, done: true });
    $("fill").style.width = "100%";
    $("status").textContent = "הבדיקה הסתיימה. התוצאות נמצאות בכתר הספר.";
    $("summary").replaceChildren(li(`${ok} מקורות נמצאו`), li(`${missing} לא נמצאו`));
  } catch (e) {
    $("status").innerHTML = "";
    $("status").append(span("err", "הקשר עם כתר הספר נקטע. ודא שכתר הספר פתוח ולחץ ״בדוק שוב״."));
    lastJob = "";
  } finally {
    busy = false;
  }
}

const li = (t) => Object.assign(document.createElement("li"), { textContent: t });
const span = (c, t) => Object.assign(document.createElement("span"), { className: c, textContent: t });

/** Looks for a check waiting in Keter, and runs it once. */
async function poll(force) {
  if (busy) return;
  let job;
  try {
    job = await http("GET", "/job");
  } catch {
    $("status").textContent = "כתר הספר לא פתוח, או שלא התחילה בו בדיקה. בכתר הספר: מפתח מקורות ← ״בדוק מול אוצריא״.";
    return;
  }
  if (!job || !job.id) {
    if (!lastJob) $("status").textContent = "אין בדיקה שממתינה. בכתר הספר: מפתח מקורות ← ״בדוק מול אוצריא״.";
    return;
  }
  if (job.id !== lastJob || force) await run(job);
}

$("again").addEventListener("click", () => void poll(true));
Otzaria.on("plugin.boot", () => void poll(false));
// Keter opens this tab when it starts a check; while the tab is open, a check
// started later is taken too.
setInterval(() => {
  if (!document.hidden) void poll(false);
}, 3000);
