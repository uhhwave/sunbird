// Validates a plugin before you build it.
// Usage: bun scripts/check-plugin.ts <name|--all> [--build] [--json] [--strict]
//
// Checks the things the compiler cannot: the manifest fields the site needs,
// grant and platform names, settings keys, slash-command names and option
// shapes, Mana icon names, and workspace membership. With --build it also runs
// the real compiler for a Rust plugin.
//
// Exit code is 1 on any error, or on a warning with --strict.

import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

const GRANTS = new Set(["gateway", "rewrite", "discord_read", "discord_write", "http", "messages"]);
const JS_PERMISSIONS = new Set(["gateway", "discord", "http", "messages", "hooks"]);
const PLATFORMS = new Set(["mobile", "desktop", "windows", "linux", "macos", "android", "ios"]);
const CPUS = new Set(["x86", "arm", "i686", "x86_64", "armv7", "arm64", "aarch64"]);
const OPTION_KINDS = new Set(["text", "integer", "boolean", "number", "user", "channel"]);
const CHOICE_KINDS = new Set(["text", "integer", "number"]);
const NAME_RE = /^[a-z0-9][a-z0-9_-]*$/;
const SEMVER_RE = /^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/;

/** Mana icon names in CamelCase from the newest extracted schema, or null when there is none. */
const MANA_ICONS: Set<string> | null = (() => {
  const docs = join(root, "docs");
  if (!existsSync(docs)) return null;
  const schema = readdirSync(docs)
    .filter((file) => /^phoenix-.*\.json$/.test(file))
    .sort()
    .at(-1);
  if (!schema) return null;
  try {
    const parsed = JSON.parse(readFileSync(join(docs, schema), "utf8")) as { manaIcons?: unknown };
    if (!Array.isArray(parsed.manaIcons)) return null;
    const names = new Set<string>();
    for (const raw of parsed.manaIcons) {
      const snake = String(raw).replace(/^ic_mana_/, "");
      const camel = snake
        .split("_")
        .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
        .join("");
      names.add(camel);
    }
    return names;
  } catch {
    return null;
  }
})();

interface Problem {
  level: "error" | "warning";
  message: string;
}

interface Report {
  name: string;
  format: "rust" | "javascript" | "unknown";
  problems: Problem[];
  checked: string[];
}

const args = process.argv.slice(2);
const json = args.includes("--json");
const build = args.includes("--build");
const strict = args.includes("--strict");
const all = args.includes("--all");
const target = args.find((arg) => !arg.startsWith("--"));

if (!all && !target) {
  console.error("usage: bun scripts/check-plugin.ts <name|--all> [--build] [--json] [--strict]");
  process.exit(2);
}

/** Reads the text between `open` at `start` and its matching `close`, skipping strings. */
function balanced(source: string, start: number, open: string, close: string): { body: string; end: number } | null {
  let depth = 0;
  let inString = false;
  let escaped = false;
  for (let i = start; i < source.length; i++) {
    const ch = source[i];
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') {
      inString = true;
    } else if (ch === open) {
      depth++;
    } else if (ch === close) {
      depth--;
      if (depth === 0) return { body: source.slice(start + 1, i), end: i + 1 };
    }
  }
  return null;
}

/** Splits on `separator` at the top level, leaving strings and brackets alone. */
function splitTopLevel(source: string, separator: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let inString = false;
  let escaped = false;
  let start = 0;
  for (let i = 0; i < source.length; i++) {
    const ch = source[i];
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') inString = true;
    else if (ch === "(" || ch === "[" || ch === "{") depth++;
    else if (ch === ")" || ch === "]" || ch === "}") depth--;
    else if (ch === separator && depth === 0) {
      parts.push(source.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(source.slice(start));
  return parts;
}

function stringValue(source: string): string | null {
  const match = /^\s*"((?:[^"\\]|\\[\s\S])*)"\s*$/.exec(source);
  if (!match) return null;
  return match[1]!.replace(/\\\r?\n\s*/g, "").replace(/\\(["\\])/g, "$1");
}

function identList(source: string): string[] | null {
  const match = /^\s*\[([\s\S]*)\]\s*$/.exec(source);
  if (!match) return null;
  return splitTopLevel(match[1]!, ",")
    .map((part) => part.trim())
    .filter(Boolean);
}

function stringList(source: string): string[] | null {
  const items = identList(source);
  if (!items) return null;
  const values: string[] = [];
  for (const item of items) {
    const value = stringValue(item);
    if (value === null) return null;
    values.push(value);
  }
  return values;
}

function findAttribute(source: string, needle: string): { body: string; end: number } | null {
  const index = source.indexOf(needle);
  if (index < 0) return null;
  return balanced(source, index + needle.length - 1, "(", ")");
}

function parseManifest(source: string): Map<string, string> {
  const attribute = findAttribute(source, "#[sunbird_sdk::plugin(");
  const fields = new Map<string, string>();
  if (!attribute) return fields;
  for (const part of splitTopLevel(attribute.body, ",")) {
    const match = /^\s*(\w+)\s*:\s*([\s\S]+?)\s*$/.exec(part);
    if (match) fields.set(match[1]!, match[2]!);
  }
  return fields;
}

function validateManifest(report: Report, source: string): void {
  const fields = parseManifest(source);
  if (fields.size === 0) {
    report.problems.push({ level: "error", message: "no #[sunbird_sdk::plugin(..)] attribute" });
    return;
  }
  report.checked.push("manifest");

  for (const key of ["description", "version", "author"]) {
    const raw = fields.get(key);
    if (raw === undefined) {
      report.problems.push({ level: "error", message: `manifest is missing ${key}` });
      continue;
    }
    const value = stringValue(raw);
    if (value === null) {
      report.problems.push({ level: "error", message: `manifest ${key} is not a string` });
    } else if (!value.trim()) {
      report.problems.push({ level: "error", message: `manifest ${key} is empty` });
    } else if (key === "version" && !SEMVER_RE.test(value)) {
      report.problems.push({ level: "warning", message: `manifest version "${value}" is not semver` });
    }
  }

  const badge = fields.get("badge");
  if (badge !== undefined) {
    const value = stringValue(badge);
    if (value === null) report.problems.push({ level: "error", message: "manifest badge is not a string" });
    else if (!value.trim()) report.problems.push({ level: "error", message: "manifest badge is empty" });
    else if (value.length > 16) {
      report.problems.push({ level: "warning", message: `manifest badge "${value}" is longer than 16 characters` });
    }
  }

  const grants = fields.get("grants");
  if (grants === undefined) {
    report.problems.push({ level: "warning", message: "manifest has no grants (add grants: [] if none)" });
  } else {
    const list = identList(grants);
    if (!list) {
      report.problems.push({ level: "error", message: "manifest grants is not a list" });
    } else {
      for (const grant of list) {
        if (!GRANTS.has(grant)) {
          report.problems.push({
            level: "error",
            message: `unknown grant "${grant}" (use ${[...GRANTS].join(", ")})`,
          });
        }
      }
    }
  }

  const platform = fields.get("platform");
  if (platform !== undefined) {
    const single = stringValue(platform);
    const list = single === null ? stringList(platform) : [single];
    if (!list) {
      report.problems.push({ level: "error", message: "manifest platform is not a string or list" });
    } else {
      for (const value of list) {
        const [base, cpu] = value.split("-") as [string, string | undefined];
        if (!PLATFORMS.has(base)) {
          report.problems.push({ level: "error", message: `unknown platform "${value}"` });
        } else if (cpu !== undefined && !CPUS.has(cpu)) {
          report.problems.push({ level: "error", message: `unknown CPU "${cpu}" in platform "${value}"` });
        }
      }
    }
  }

  const settings = fields.get("settings");
  if (settings !== undefined) {
    const ident = settings.trim();
    if (!/^[A-Za-z_]\w*$/.test(ident)) {
      report.problems.push({ level: "error", message: `manifest settings "${ident}" is not a type name` });
    } else if (
      !new RegExp(
        `derive\\([^)]*Settings[^)]*\\)\\]\\s*(?:#\\[[\\s\\S]*?\\]\\s*)*(?:pub\\s+)?struct\\s+${ident}\\b`,
      ).test(source)
    ) {
      report.problems.push({
        level: "error",
        message: `manifest settings "${ident}" has no #[derive(Settings)] struct`,
      });
    }
  }
}

function validateSettings(report: Report, source: string): void {
  const derive = /#\[derive\(([^)]*Settings[^)]*)\)\]\s*(?:#\[[\s\S]*?\]\s*)*(?:pub\s+)?struct\s+(\w+)\s*\{/g;
  let match: RegExpExecArray | null;
  while ((match = derive.exec(source))) {
    const struct = match[2]!;
    const brace = match.index + match[0].length - 1;
    const body = balanced(source, brace, "{", "}")?.body;
    if (body === undefined) continue;
    report.checked.push(`settings ${struct}`);
    const seen = new Set<string>();
    const attrs = /#\[setting\(/g;
    let attr: RegExpExecArray | null;
    while ((attr = attrs.exec(body))) {
      const paren = body.indexOf("(", attr.index);
      const parsed = balanced(body, paren, "(", ")");
      if (!parsed) continue;
      const keys = new Map<string, string>();
      for (const part of splitTopLevel(parsed.body, ",")) {
        const kv = /^\s*(\w+)\s*(?:=\s*([\s\S]+?))?\s*$/.exec(part);
        if (kv) keys.set(kv[1]!, kv[2] ?? "");
      }
      const field = /(?:pub\s+)?(\w+)\s*:\s*([^,}\n]+)/.exec(body.slice(parsed.end));
      if (!field) continue;
      const [, fieldName, rawType] = field as unknown as [string, string, string];
      const type = rawType.trim();

      for (const required of ["key", "title", "default"]) {
        if (!keys.has(required)) {
          report.problems.push({ level: "error", message: `${struct}.${fieldName}: #[setting] is missing ${required}` });
        }
      }
      const key = keys.get("key");
      if (key !== undefined) {
        const value = stringValue(key);
        if (value === null) {
          report.problems.push({ level: "error", message: `${struct}.${fieldName}: setting key is not a string` });
        } else if (seen.has(value)) {
          report.problems.push({ level: "error", message: `${struct}: duplicate setting key "${value}"` });
        } else {
          seen.add(value);
        }
      }
      if (keys.has("secret") && type !== "String") {
        report.problems.push({ level: "error", message: `${struct}.${fieldName}: secret only applies to String` });
      }
      if ((keys.has("tweak") || keys.has("hide")) && type !== "bool") {
        report.problems.push({ level: "error", message: `${struct}.${fieldName}: tweak/hide only applies to bool` });
      }
      if (keys.has("multiline") && type !== "String") {
        report.problems.push({ level: "warning", message: `${struct}.${fieldName}: multiline only applies to String` });
      }
    }
  }
}

function commandName(argsSource: string): string | null {
  const parts = splitTopLevel(argsSource, ",");
  if (parts.length < 2) return null;
  return stringValue(parts[1]!);
}

function validateCommands(report: Report, source: string): void {
  const call = /(?:commands::)?register(_with_options)?\s*\(/g;
  let match: RegExpExecArray | null;
  let commands = 0;
  while ((match = call.exec(source))) {
    const withOptions = match[1] === "_with_options";
    const paren = match.index + match[0].length - 1;
    const parsed = balanced(source, paren, "(", ")");
    if (!parsed) continue;
    if (splitTopLevel(parsed.body, ",").length < 3) continue;
    const name = commandName(parsed.body);
    if (name === null) {
      report.problems.push({ level: "warning", message: "a command call has no literal name as its second argument" });
      continue;
    }
    commands++;
    if (!NAME_RE.test(name) || name.length > 32) {
      report.problems.push({
        level: "error",
        message: `command "${name}" must be lowercase letters, digits, - or _, 1 to 32 characters`,
      });
    }
    if (!withOptions) continue;

    const optionsStart = parsed.body.indexOf("command_options!");
    if (optionsStart < 0) {
      report.problems.push({ level: "error", message: `command "${name}": register_with_options without command_options!` });
      continue;
    }
    const bracket = parsed.body.indexOf("[", optionsStart);
    const options = balanced(parsed.body, bracket, "[", "]");
    if (!options) {
      report.problems.push({ level: "error", message: `command "${name}": unterminated command_options!` });
      continue;
    }
    const seen = new Set<string>();
    let count = 0;
    for (const entry of splitTopLevel(options.body, ";")) {
      if (!entry.trim()) continue;
      const shape = /^\s*"([^"]+)"\s*=>\s*"((?:[^"\\]|\\.)*)"\s*,\s*(\w+)([\s\S]*)$/.exec(entry);
      if (!shape) {
        report.problems.push({ level: "error", message: `command "${name}": cannot parse option "${entry.trim()}"` });
        continue;
      }
      const [, option, , kind, rest] = shape as unknown as [string, string, string, string, string];
      count++;
      if (!NAME_RE.test(option) || option.length > 32) {
        report.problems.push({ level: "error", message: `command "${name}": option "${option}" is not a valid name` });
      }
      if (seen.has(option)) {
        report.problems.push({ level: "error", message: `command "${name}": duplicate option "${option}"` });
      }
      seen.add(option);
      if (!OPTION_KINDS.has(kind)) {
        report.problems.push({
          level: "error",
          message: `command "${name}": option "${option}" has unknown kind "${kind}" (use ${[...OPTION_KINDS].join(", ")})`,
        });
      }
      const choices = /choices\s*=\s*\[([\s\S]*?)\]/.exec(rest);
      if (choices) {
        if (!CHOICE_KINDS.has(kind)) {
          report.problems.push({
            level: "warning",
            message: `command "${name}": option "${option}" has choices but kind ${kind} ignores them`,
          });
        }
        const list = splitTopLevel(choices[1]!, ",")
          .map((item) => item.trim())
          .filter(Boolean);
        if (list.length === 0) {
          report.problems.push({ level: "warning", message: `command "${name}": option "${option}" has empty choices` });
        }
        for (const item of list) {
          if (stringValue(item) === null) {
            report.problems.push({ level: "error", message: `command "${name}": option "${option}" choice ${item} is not a string` });
          }
        }
      }
      const required = /required\s*=\s*(\w+)/.exec(rest);
      if (required && required[1] !== "true" && required[1] !== "false") {
        report.problems.push({ level: "error", message: `command "${name}": option "${option}" required is not true or false` });
      }
    }
    report.checked.push(`command ${name} (${count} option${count === 1 ? "" : "s"})`);
  }
  if (commands > 0) report.checked.push(`${commands} command${commands === 1 ? "" : "s"}`);
}

function validateIcons(report: Report, source: string): void {
  if (!MANA_ICONS) return;
  const call = /Icon::Mana\(\s*"((?:[^"\\]|\\.)*)"\s*\.to_owned\(\)\s*\)/g;
  let match: RegExpExecArray | null;
  let found = 0;
  while ((match = call.exec(source))) {
    found++;
    const name = match[1]!.replace(/\\(["\\])/g, "$1");
    if (!MANA_ICONS.has(name)) {
      report.problems.push({
        level: "warning",
        message: `Icon::Mana("${name}") is not in the extracted icon table, so it draws the fallback icon`,
      });
    }
  }
  if (found > 0) report.checked.push(`${found} mana icon${found === 1 ? "" : "s"}`);
}

function validateRust(name: string): Report {
  const report: Report = { name, format: "rust", problems: [], checked: [] };
  const dir = join(root, "plugins", name);
  const manifestPath = join(dir, "Cargo.toml");
  const libPath = join(dir, "src", "lib.rs");

  if (!existsSync(manifestPath)) {
    report.problems.push({ level: "error", message: `missing ${manifestPath}` });
  } else {
    const manifest = readFileSync(manifestPath, "utf8");
    const packageName = /\[package\][\s\S]*?\bname\s*=\s*"([^"]+)"/.exec(manifest)?.[1];
    if (packageName !== name) {
      report.problems.push({ level: "error", message: `Cargo.toml package name is "${packageName ?? ""}", expected "${name}"` });
    }
    report.checked.push("Cargo.toml");
  }

  const workspace = readFileSync(join(root, "plugins", "Cargo.toml"), "utf8");
  const members = /members\s*=\s*\[([\s\S]*?)\]/.exec(workspace)?.[1] ?? "";
  if (!new RegExp(`"${name}"`).test(members)) {
    report.problems.push({ level: "error", message: `plugins/Cargo.toml members does not list "${name}"` });
  } else {
    report.checked.push("workspace member");
  }

  if (!existsSync(libPath)) {
    report.problems.push({ level: "error", message: `missing ${libPath}` });
    return report;
  }
  const source = readFileSync(libPath, "utf8");
  validateManifest(report, source);
  validateSettings(report, source);
  validateCommands(report, source);
  validateIcons(report, source);
  return report;
}

function validateJavascript(name: string): Report {
  const report: Report = { name, format: "javascript", problems: [], checked: [] };
  const dir = join(root, "plugins", name);
  const manifestPath = join(dir, "manifest.ts");
  const entryPath = join(dir, "src", "index.ts");

  if (!existsSync(entryPath)) {
    report.problems.push({ level: "error", message: `missing ${entryPath}` });
  } else {
    report.checked.push("entry");
  }

  if (!existsSync(manifestPath)) {
    report.problems.push({ level: "error", message: `missing ${manifestPath}` });
    return report;
  }
  const source = readFileSync(manifestPath, "utf8");
  report.checked.push("manifest");
  const field = (key: string) => new RegExp(`\\b${key}\\s*:\\s*"((?:[^"\\\\]|\\\\.)*)"`).exec(source)?.[1];
  for (const key of ["description", "version", "author"]) {
    const value = field(key);
    if (!value) report.problems.push({ level: "error", message: `manifest is missing ${key}` });
    else if (key === "version" && !SEMVER_RE.test(value)) {
      report.problems.push({ level: "warning", message: `manifest version "${value}" is not semver` });
    }
  }
  const permissions = /permissions\s*:\s*\[([\s\S]*?)\]/.exec(source)?.[1];
  if (permissions !== undefined) {
    for (const item of splitTopLevel(permissions, ",")) {
      const value = stringValue(item);
      if (value === null) continue;
      if (!JS_PERMISSIONS.has(value)) {
        report.problems.push({
          level: "error",
          message: `unknown permission "${value}" (use ${[...JS_PERMISSIONS].join(", ")})`,
        });
      }
    }
  }
  return report;
}

function validate(name: string): Report {
  const dir = join(root, "plugins", name);
  if (!existsSync(dir) || !statSync(dir).isDirectory()) {
    return { name, format: "unknown", problems: [{ level: "error", message: `no plugins/${name}` }], checked: [] };
  }
  if (existsSync(join(dir, "src", "lib.rs"))) return validateRust(name);
  if (existsSync(join(dir, "src", "index.ts"))) return validateJavascript(name);
  return {
    name,
    format: "unknown",
    problems: [{ level: "error", message: `plugins/${name} has no src/lib.rs or src/index.ts` }],
    checked: [],
  };
}

function runBuild(report: Report): void {
  if (report.format !== "rust") return;
  const result = spawnSync(
    "cargo",
    ["check", "-p", report.name, "--target", "wasm32-unknown-unknown"],
    { cwd: join(root, "plugins"), encoding: "utf8" },
  );
  if (result.status === 0) {
    report.checked.push("cargo check");
  } else {
    const output = `${result.stdout ?? ""}${result.stderr ?? ""}`.trim().split(/\r?\n/).slice(-12).join("\n");
    report.problems.push({ level: "error", message: `cargo check failed:\n${output}` });
  }
}

function names(): string[] {
  return readdirSync(join(root, "plugins"))
    .filter((entry) => !entry.startsWith(".") && entry !== "target")
    .filter((entry) => {
      const dir = join(root, "plugins", entry);
      return statSync(dir).isDirectory() && (existsSync(join(dir, "src", "lib.rs")) || existsSync(join(dir, "src", "index.ts")));
    })
    .sort();
}

const reports = (all ? names() : [target!]).map(validate);
if (build) for (const report of reports) runBuild(report);

const failed = reports.some((report) => report.problems.some((problem) => problem.level === "error" || (strict && problem.level === "warning")));

if (json) {
  console.log(JSON.stringify({ ok: !failed, reports }, null, 2));
} else {
  for (const report of reports) {
    const errors = report.problems.filter((problem) => problem.level === "error").length;
    const warnings = report.problems.filter((problem) => problem.level === "warning").length;
    console.log(`${report.name} (${report.format})`);
    for (const item of report.checked) console.log(`  ok    ${item}`);
    for (const problem of report.problems) console.log(`  ${problem.level === "error" ? "error" : "warn"}  ${problem.message}`);
    if (errors === 0 && warnings === 0) console.log("  clean");
    else console.log(`  ${errors} error${errors === 1 ? "" : "s"}, ${warnings} warning${warnings === 1 ? "" : "s"}`);
  }
}

process.exit(failed ? 1 : 0);
