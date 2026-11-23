// Publishes the ornaments library to the public releases page, where the
// program downloads it from (src-tauri/src/libpack.rs, PACK_URL):
//
//   npm run ornaments:publish
//
// It builds the library, then uploads ornaments/keter-ornaments.json to the
// release tagged "ornaments" (made the first time), replacing the old file.
// Raise "version" in ornaments/pack.json first, so the program can tell a new
// library from the one it has. Needs the GitHub CLI (gh), signed in.

import { execSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const REPO = "sh5616107/keter-hasefer";
const TAG = "ornaments";
const root = join(import.meta.dirname, "..", "..");
const file = join(root, "ornaments", "keter-ornaments.json");

execSync(`node "${join(import.meta.dirname, "build.mjs")}"`, { stdio: "inherit" });
const pack = JSON.parse(readFileSync(file, "utf8"));
const run = (cmd) => execSync(cmd, { stdio: "inherit" });
let exists = true;
try {
  execSync(`gh release view ${TAG} --repo ${REPO}`, { stdio: "ignore" });
} catch {
  exists = false;
}
if (!exists) {
  // Not "latest": the app's updater reads the latest release.
  run(`gh release create ${TAG} --repo ${REPO} --latest=false --title "ספריית העיטורים" --notes "ספריית העיטורים והמסגרות של כתר הספר. התוכנה מורידה אותה מכאן."`);
}
run(`gh release upload ${TAG} "${file}" --repo ${REPO} --clobber`);
console.log(`Published the ornaments library ${pack.version} (${pack.items.length} ornaments).`);
