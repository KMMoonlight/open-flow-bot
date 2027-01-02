import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, mkdirSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../backend-rs/", import.meta.url));
const target = process.env.TAURI_ENV_TARGET_TRIPLE || execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/^host: (.+)$/m)?.[1];
if (!target?.endsWith("-apple-darwin")) throw new Error("桌面运行环境需要 macOS");
const browser = resolve(root, "../browser");
const release = !process.argv.includes("--dev");
const dir = resolve(root, process.env.CARGO_TARGET_DIR || "target");
const out = fileURLToPath(new URL("../src-tauri/binaries/", import.meta.url));
execFileSync("cargo", ["build", "--locked", "--bin", "desktop-host", "--target", target, ...(release ? ["--release"] : [])], { cwd: root, stdio: "inherit" });
mkdirSync(out, { recursive: true });
rmSync(resolve(out, "browser", "handoff.js"), { force: true });
for (const file of ["package.json", "server.js", "effects.js", "node_modules/playwright", "node_modules/playwright-core"]) {
  cpSync(resolve(browser, file), resolve(out, "browser", file), { recursive: true, filter: path => !/\.(exe|dll|node)$/.test(path) });
}
copyFileSync(resolve(dir, target, release ? "release" : "debug", "desktop-host"), resolve(out, "desktop-host-" + target));
