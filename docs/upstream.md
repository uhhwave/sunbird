# Upstream watch

Sunbird is a fork. These are the projects it draws from, the commit each port was
written against, and how to see what changed since.

Agents: run `bun scripts/upstream-diff.ts` before starting a port. It prints
plugins added, removed or renamed upstream since the last recorded state. Add
`--json` for a machine-readable diff and `--update` after recording a port.

## Projects

| Project | Repository | Branch | Recorded commit | What we watch |
| --- | --- | --- | --- | --- |
| Sunbird | https://github.com/sunbird-tools/sunbird | `main` | `9fd0649` (2026-12-05) | `plugins/`, `crates/`, `wit/` |
| Equicord | https://github.com/Equicord/Equicord | `main` | `d4c6a3b` (2026-12-05) | `src/equicordplugins/`, `src/plugins/` |
| Vencord | https://github.com/Vendicated/Vencord | `main` | `cc01694` (2026-12-05) | `src/plugins/` |

Equibop, Equicord's desktop client, is at
https://github.com/Equicord/Equibop. It is only relevant to desktop-specific
patches, not to plugins.

The machine-readable baseline lives in `docs/upstream-state.json`. It holds the
plugin names last seen at each recorded commit. `scripts/upstream-diff.ts
--update` rewrites it.

## Licences

Sunbird is EUPL-1.2, which is compatible with GPL-3.0. Equicord and Vencord are
GPL-3.0. A port that copies their source keeps a GPL-3.0 header and credits the
original authors in the manifest's `author` field. A port that only reimplements
behaviour can use the repository licence, but still credits the original.

## Port status

`docs/port-status.md` lists every plugin considered, its upstream link, whether
it is ported, partial or skipped, and why. Update it when a port lands.
