// Builds a signed installer and publishes it as a GitHub release, together
// with the latest.json file the installed apps check for updates.
//
//   npm run release -- "מה חדש בגרסה הזאת"
//   npm run release -- "מה חדש" --skip-build   (publishes the installer already built)
//
// Before running: raise the version in package.json, src-tauri/Cargo.toml and
// src-tauri/tauri.conf.json (all three the same), and commit.
//
// The same script runs on GitHub (.github/workflows/release.yml). There the
// signing key comes from the TAURI_SIGNING_PRIVATE_KEY secret instead of the
// key file, and gh publishes with the RELEASE_TOKEN secret.

import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

/** The public repository the apps download updates from. */
const REPO = "sh5616107/keter-hasefer";
/** The installer's file name on the release page (ASCII, so GitHub keeps it as is). */
const ASSET = (v) => `Keter-HaSefer_${v}_x64-setup.exe`;
const KEY = join(homedir(), ".tauri", "sefer-layout.key");
/** The public source repository (TOK-NCCL 1.2, section 4.2: every installer links to its full source). */
const SOURCE_REPO = "sh5616107/sefer-layout";

const root = join(import.meta.dirname, "..");
const conf = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8"));
const version = conf.version;
const args = process.argv.slice(2);
const skipBuild = args.includes("--skip-build");
const notes = args.filter((a) => a !== "--skip-build")[0] ?? "";

const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
const cargo = /^version\s*=\s*"([^"]+)"/m.exec(readFileSync(join(root, "src-tauri", "Cargo.toml"), "utf8"))?.[1];
if (pkg !== version || cargo !== version) {
  console.error(`The versions differ: tauri.conf.json ${version}, package.json ${pkg}, Cargo.toml ${cargo}`);
  process.exit(1);
}
// On GitHub the key's contents arrive in the environment; at home it is a file.
const keyFromEnv = process.env.TAURI_SIGNING_PRIVATE_KEY;
if (!keyFromEnv && !existsSync(KEY)) {
  console.error(`The signing key is missing: ${KEY}`);
  process.exit(1);
}
try {
  execSync(`gh release view v${version} --repo ${REPO}`, { stdio: "ignore" });
  console.error(`Version ${version} was already released. Raise the version first.`);
  process.exit(1);
} catch {
  /* not released yet: good */
}

const run = (cmd, env = {}) => execSync(cmd, { cwd: root, stdio: "inherit", env: { ...process.env, ...env } });

if (!skipBuild) {
  console.log(`Building ${version}…`);
  // tauri build signs the update when it is given the key. The key stays in
  // the user's folder and never enters the project.
  run("npx tauri build", {
    TAURI_SIGNING_PRIVATE_KEY: keyFromEnv || KEY,
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "",
  });
}

// CARGO_TARGET_DIR moves the build output (on Yoni's computer it is shared).
const target = process.env.CARGO_TARGET_DIR || join(root, "src-tauri", "target");
const nsis = join(target, "release", "bundle", "nsis");
const exe = readdirSync(nsis).find((f) => f.endsWith(`_${version}_x64-setup.exe`));
if (!exe || !existsSync(join(nsis, exe + ".sig"))) {
  console.error(`No signed installer for ${version} in ${nsis}`);
  process.exit(1);
}

const out = join(root, "release", version);
mkdirSync(out, { recursive: true });
const asset = ASSET(version);
copyFileSync(join(nsis, exe), join(out, asset));
const sig = readFileSync(join(nsis, exe + ".sig"), "utf8").trim();
writeFileSync(
  join(out, "latest.json"),
  JSON.stringify(
    {
      version,
      notes,
      pub_date: new Date().toISOString(),
      platforms: { "windows-x86_64": { signature: sig, url: `https://github.com/${REPO}/releases/download/v${version}/${asset}` } },
    },
    null,
    2,
  ),
);
const commit = execSync("git rev-parse HEAD", { cwd: root, encoding: "utf8" }).trim();
const sourceLine = `קוד המקור המלא של גרסה זו: https://github.com/${SOURCE_REPO}/tree/${commit}`;
writeFileSync(join(out, "notes.md"), `${notes || `גרסה ${version}`}\n\n${sourceLine}\n`);

console.log(`Publishing v${version} to ${REPO}…`);
run(`gh release create v${version} --repo ${REPO} --title "${version}" --notes-file "${join(out, "notes.md")}" "${join(out, asset)}" "${join(out, "latest.json")}"`);
console.log("Done.");
