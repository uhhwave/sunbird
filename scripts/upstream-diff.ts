// Compares the plugin lists of the projects Sunbird ports from against the
// recorded baseline, so an agent can ask "what changed upstream?" in one command.
//
// usage: bun scripts/upstream-diff.ts            human diff
//        bun scripts/upstream-diff.ts --json     JSON diff
//        bun scripts/upstream-diff.ts --update   rewrite docs/upstream-state.json
//
// Set GITHUB_TOKEN to avoid the anonymous GitHub API rate limit. The script only
// reads public repository trees; it never writes to GitHub.

import { existsSync, readFileSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const statePath = join(root, "docs", "upstream-state.json");

interface Project {
   repo: string;
   branch: string;
   /** Directories whose immediate children are plugins. */
   paths: string[];
}

const PROJECTS: Record<string, Project> = {
   sunbird: {
      repo: "sunbird-tools/sunbird",
      branch: "main",
      paths: ["plugins"],
   },
   equicord: {
      repo: "Equicord/Equicord",
      branch: "main",
      paths: ["src/equicordplugins", "src/plugins"],
   },
   vencord: {
      repo: "Vendicated/Vencord",
      branch: "main",
      paths: ["src/plugins"],
   },
};

interface Recorded {
   repo: string;
   branch: string;
   commit: string;
   plugins: string[];
}

interface State {
   updated: string;
   projects: Record<string, Recorded>;
}

interface TreeEntry {
   path: string;
   type: string;
}

async function api<T>(url: string): Promise<T> {
   const headers: Record<string, string> = {
      Accept: "application/vnd.github+json",
      "User-Agent": "sunbird-upstream-diff",
   };
   if (process.env.GITHUB_TOKEN) {
      headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
   }
   const response = await fetch(url, { headers });
   if (!response.ok) {
      throw new Error(`${url}: HTTP ${response.status} ${response.statusText}`);
   }
   return (await response.json()) as T;
}

async function commit(repo: string, branch: string): Promise<string> {
   const found = await api<Array<{ sha: string }>>(
      `https://api.github.com/repos/${repo}/commits?sha=${encodeURIComponent(branch)}&per_page=1`,
   );
   return found[0]?.sha.slice(0, 7) ?? "unknown";
}

async function plugins(project: Project): Promise<string[]> {
   const tree = await api<{ tree: TreeEntry[] }>(
      `https://api.github.com/repos/${project.repo}/git/trees/${encodeURIComponent(project.branch)}?recursive=1`,
   );
   const names = new Set<string>();
   for (const entry of tree.tree) {
      if (entry.type !== "tree") continue;
      for (const base of project.paths) {
         if (!entry.path.startsWith(`${base}/`)) continue;
         const rest = entry.path.slice(base.length + 1);
         if (rest && !rest.includes("/") && !rest.startsWith("_") && !rest.startsWith(".")) {
            names.add(rest);
         }
      }
   }
   return [...names].sort();
}

function readState(): State | null {
   if (!existsSync(statePath)) return null;
   try {
      return JSON.parse(readFileSync(statePath, "utf8")) as State;
   } catch {
      return null;
   }
}

// Bun and Node both have readFileSync, imported above with existsSync.

interface Diff {
   project: string;
   repo: string;
   from: string;
   to: string;
   added: string[];
   removed: string[];
}

async function main(): Promise<void> {
   const args = new Set(process.argv.slice(2));
   const update = args.has("--update");
   const json = args.has("--json");
   const state = readState();

   const diffs: Diff[] = [];
   const next: State = {
      updated: new Date().toISOString().slice(0, 10),
      projects: {},
   };

   for (const [name, project] of Object.entries(PROJECTS)) {
      const [to, found] = await Promise.all([commit(project.repo, project.branch), plugins(project)]);
      const recorded = state?.projects[name];
      diffs.push({
         project: name,
         repo: project.repo,
         from: recorded?.commit ?? "none",
         to,
         added: recorded ? found.filter((plugin) => !recorded.plugins.includes(plugin)) : found,
         removed: recorded ? recorded.plugins.filter((plugin) => !found.includes(plugin)) : [],
      });
      next.projects[name] = {
         repo: project.repo,
         branch: project.branch,
         commit: to,
         plugins: found,
      };
   }

   if (update) {
      await writeFile(statePath, `${JSON.stringify(next, null, 2)}\n`);
   }

   if (json) {
      console.log(JSON.stringify({ updated: update, diffs }, null, 2));
      return;
   }

   for (const diff of diffs) {
      const changed = diff.added.length > 0 || diff.removed.length > 0;
      console.log(`\n${diff.project} (${diff.repo}) ${diff.from} -> ${diff.to}`);
      if (!changed) {
         console.log("  no plugin changes");
         continue;
      }
      for (const plugin of diff.added) console.log(`  + ${plugin}`);
      for (const plugin of diff.removed) console.log(`  - ${plugin}`);
   }

   if (!state) {
      console.log("\nNo baseline yet. Run with --update to record one.");
   } else if (!update) {
      console.log("\nRun with --update after recording a port.");
   }
}

main().catch((error: unknown) => {
   console.error(error instanceof Error ? error.message : String(error));
   process.exitCode = 1;
});
