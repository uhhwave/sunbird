// Scaffolds a Rust WASM plugin in the plugins/ workspace.
// Usage: bun scripts/new-plugin.ts <name> [description] [author]
// Example: bun scripts/new-plugin.ts my-plugin "Does a thing" "you"

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const [name, description = "Describe the plugin", author = "you"] = process.argv.slice(2);
if (!name || !/^[a-z0-9-]+$/.test(name)) {
  console.error("usage: bun scripts/new-plugin.ts <kebab-case-name> [description] [author]");
  process.exit(1);
}

const root = new URL("../", import.meta.url).pathname.replace(/^\/([A-Z]:)/, "$1");
const dir = `${root}plugins/${name}`;
if (readFileSync(`${root}plugins/Cargo.toml`, "utf8").includes(`"${name}"`)) {
  console.error(`${name} is already in the plugins workspace`);
  process.exit(1);
}

mkdirSync(`${dir}/src`, { recursive: true });
// The plugin macro generates `trait Plugin`, so the implementing type needs another name.
const typeName = name
  .split("-")
  .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
  .join("");
writeFileSync(
  `${dir}/Cargo.toml`,
  `[package]\nname = "${name}"\nversion = "0.1.0"\nedition.workspace = true\npublish.workspace = true\n\n[lib]\ncrate-type = ["cdylib"]\n\n[dependencies]\nsunbird-sdk = { workspace = true }\n`,
);
writeFileSync(
  `${dir}/src/lib.rs`,
  `use sunbird::plugin::log::{Level, write};

struct ${typeName};

#[sunbird_sdk::plugin(
   description: ${JSON.stringify(description)},
   version: "0.1.0",
   author: ${JSON.stringify(author)},
   grants: [],
)]
impl Plugin for ${typeName} {
   async fn init() -> Result<(), String> {
      write(Level::Info, "hello from ${name}");
      Ok(())
   }
}
`,
);

const manifest = `${root}plugins/Cargo.toml`;
const source = readFileSync(manifest, "utf8");
if (!source.includes(`"${name}"`)) {
  const newline = source.includes("\r\n") ? "\r\n" : "\n";
  writeFileSync(
    manifest,
    source.replace(
      new RegExp(`(  "view-raw",\\r?\\n)`),
      `$1  "${name}",${newline}`,
    ),
  );
}

console.log(`Created plugins/${name}. Next:`);
console.log(`  bun scripts/check-plugin.ts ${name}`);
console.log(`  cd plugins && cargo check -p ${name} --target wasm32-unknown-unknown`);
console.log(`  cargo run -p plugin-pack -- plugins/${name} --out web/plugins`);
console.log("Add a grant to the #[sunbird_sdk::plugin(...)] attribute when you need one:");
console.log("  gateway, rewrite, discord_read, discord_write, http, messages");
