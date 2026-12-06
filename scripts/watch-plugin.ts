// Hot-reload one plugin while you edit it.
// Usage: bun scripts/watch-plugin.ts <name>
// Works for both TypeScript and Rust WASM plugins. Needs the Desktop Phoenix
// debug shell, which dev.ps1 -Desktop starts with SUNBIRD_DEVTOOLS.

import { watch } from "node:fs";

const name = process.argv[2];
if (!name || !/^[a-z0-9-]+$/.test(name)) {
  console.error("usage: bun scripts/watch-plugin.ts <kebab-case-plugin>");
  process.exit(1);
}

const root = new URL("../", import.meta.url).pathname.replace(/^\/([A-Z]:)/, "$1");
const dir = `${root}plugins/${name}`;
const isRust = await Bun.file(`${dir}/src/lib.rs`).exists();
const entry = isRust ? null : `${dir}/src/index.ts`;
if (isRust === false && !(await Bun.file(entry!).exists())) {
  console.error(`no src/lib.rs or src/index.ts in ${dir}`);
  process.exit(1);
}

const tokenFile = `${process.env.LOCALAPPDATA ?? ""}/DiscordPhoenix/sunbird/debug-shell-token`;
const token = (await Bun.file(tokenFile).exists())
  ? (await Bun.file(tokenFile).text()).trim()
  : "";
const headers: Record<string, string> = { "Content-Type": isRust ? "application/wasm" : "text/javascript" };
if (token) headers["X-Sunbird-Token"] = token;

let busy = false;
let again = false;

async function rebuild(): Promise<Uint8Array | null> {
  if (isRust) {
    const result = Bun.spawnSync({
      cmd: ["cargo", "run", "-q", "-p", "plugin-pack", "--", `plugins/${name}`, "--out", "web/plugins"],
      cwd: root,
      stderr: "pipe",
    });
    if (result.exitCode !== 0) {
      console.error(new TextDecoder().decode(result.stderr));
      return null;
    }
    return Bun.file(`web/plugins/${name}.wasm`).arrayBuffer().then((buffer) => new Uint8Array(buffer));
  }
  const banner: string[] = [];
  if (!(await Bun.file(`${dir}/manifest.ts`).exists())) {
    for (const line of (await Bun.file(entry!).text()).split(/\r?\n/)) {
      if (!line.startsWith("// @")) break;
      banner.push(line);
    }
  }
  const args = [
    "esbuild", entry!, "--bundle", "--format=iife", "--target=es2023",
    "--log-level=warning", `--outfile=web/plugins/${name}.js`,
  ];
  if (banner.length) args.push(`--banner:js=${banner.join("\n")}`);
  const result = Bun.spawnSync({ cmd: args, cwd: root, stderr: "pipe" });
  if (result.exitCode !== 0) {
    console.error(new TextDecoder().decode(result.stderr));
    return null;
  }
  return Bun.file(`web/plugins/${name}.js`).arrayBuffer().then((buffer) => new Uint8Array(buffer));
}

async function run(): Promise<void> {
  if (busy) {
    again = true;
    return;
  }
  busy = true;
  try {
    const body = await rebuild();
    if (!body) return;
    const response = await fetch(`http://127.0.0.1:4242/plugins/${name}`, {
      method: "PUT",
      headers,
      body,
    });
    if (response.ok) console.log(`${new Date().toLocaleTimeString()} reloaded ${name}`);
    else console.error(`${new Date().toLocaleTimeString()} reload failed: ${response.status} ${await response.text()}`);
  } catch (err) {
    console.error(`reload error: ${err}`);
  } finally {
    busy = false;
    if (again) {
      again = false;
      void run();
    }
  }
}

console.log(`watching ${dir}/src (${isRust ? "wasm" : "javascript"}), Ctrl-C to stop`);
await run();
watch(`${dir}/src`, { recursive: true }, (_event, filename) => {
  if (typeof filename === "string" && (filename.endsWith(".rs") || filename.endsWith(".ts"))) {
    void run();
  }
});
