// Automatic updates: the app asks the public releases page whether a newer
// version exists, and if so offers to download and install it. Every update
// is signed, and the app refuses one whose signature does not match.

import { check, Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { saveNow } from "./state";
import { h, modal, toast } from "./ui";

let busy = false;

/** Checks quietly at startup; says something only when there is an update. */
export function checkOnStartup() {
  if (location.hostname === "localhost") return; // `tauri dev`
  // Give the app a few seconds to open the book before going to the network.
  setTimeout(() => void run(false), 5000);
}

/** The "check for updates" button: always reports the result. */
export function checkNow() {
  void run(true);
}

async function run(manual: boolean) {
  if (busy) return;
  busy = true;
  try {
    const u = await check();
    if (u) {
      if (manual) offer(u);
      else toast(`גרסה חדשה זמינה: ${u.version}`, { action: "פרטים ועדכון", onAction: () => offer(u), ms: 20000 });
    } else if (manual) {
      toast("יש לך את הגרסה האחרונה");
    }
  } catch (e) {
    if (manual) toast(`בדיקת העדכונים נכשלה: ${(e as Error)?.message ?? e}`, { error: true });
  } finally {
    busy = false;
  }
}

function offer(u: Update) {
  const m = modal("עדכון זמין", { width: 460 });
  const status = h("p", { class: "muted small", text: "" });
  const fill = h("div", { style: { width: "0%", height: "100%", background: "var(--accent)" } });
  const bar = h("div", { class: "progress-bar", hidden: true }, fill);
  const go = h("button", { class: "pill primary", text: "עדכן עכשיו" }) as HTMLButtonElement;
  const later = h("button", { class: "pill", text: "אחר כך", onclick: () => m.close() }) as HTMLButtonElement;
  m.body.append(h("p", { class: "para", text: `גרסה ${u.version} זמינה (הגרסה שלך: ${u.currentVersion}).` }));
  if (u.body) m.body.append(h("p", { class: "para small", style: { whiteSpace: "pre-wrap" }, text: u.body }));
  m.body.append(
    h("p", { class: "muted small", text: "הספר נשמר לפני ההתקנה, והתוכנה תיפתח מחדש בסופה." }),
    bar,
    status,
    h("div", { class: "row end" }, later, go),
  );
  go.onclick = async () => {
    go.disabled = later.disabled = true;
    bar.hidden = false;
    status.textContent = "מוריד…";
    try {
      await saveNow();
      let total = 0;
      let got = 0;
      await u.downloadAndInstall((ev) => {
        if (ev.event === "Started") total = ev.data.contentLength ?? 0;
        else if (ev.event === "Progress") {
          got += ev.data.chunkLength;
          if (total) fill.style.width = `${Math.round((got / total) * 100)}%`;
        } else if (ev.event === "Finished") status.textContent = "מתקין…";
      });
      await relaunch();
    } catch (e) {
      status.textContent = `העדכון נכשל: ${(e as Error)?.message ?? e}`;
      go.disabled = later.disabled = false;
    }
  };
}
