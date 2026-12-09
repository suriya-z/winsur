# Port map: winsur-rust

5 of 16 units have a Rust port; no original changed since it was recorded.

## Ports

| Unit | Crate | In Rust | Kept in the original | Cases | Last diff | Last gate | Original | Last change |
| --- | --- | --- | --- | ---: | ---: | --- | --- | --- |
| `electron/agent.cjs` | `rust/agent` | `inferAgentType`, `normalizeHookPayload`, `displayKey` | - | 303 | 303/303 | passed (previous port) | unchanged | 2026-12-07: wired to GET /health, GET /debug/events, GET /agents, GET /hooks/sessions, GET /sessions, POST /hooks/event, POST /hooks/permission, *, gate SKIPPED, replay 172/172 |
| `electron/agents-registry.cjs` | `rust/agents-registry` | `getAgentRegistry`, `getTerminalHints` | - | 2 | 2/2 | passed | unchanged | none |
| `electron/hooks.cjs` | `rust/hooks` | `installAllHooks`, `uninstallAllHooks`, `checkHooksStatus`, `getHookScriptPath`, `getAgentHosts`, `buildHttpHooks`, `stripWinsurHooks`, `hookCommand` | `getHooksDir`, `autoInstallOnLaunch`, `installHooksToConfig` | 247 | 247/247 | failed | unchanged | none |
| `electron/ssh-remote.cjs` | `rust/ssh-remote` | `listRemotes`, `disconnectRemote`, `addRemote`, `removeRemote`, `getRemoteDeployScript` | `connectRemote`, `disconnectAll` | 43 | 43/43 | passed | unchanged | none |
| `electron/usage.cjs` | `rust/usage` | `collectUsage` | - | 1 | 1/1 | passed | unchanged | none |

## Whole app

| Glue | Runs |
| --- | --- |
| `rust/app/src/units/agent.rs` | Rust only |

## Not ported yet

In the order `analyze` suggests.

| Unit | Status | Lines | Exports | Readiness |
| --- | --- | ---: | ---: | ---: |
| `scripts/` | ready | 154 | 2 | 79 |
| `src/components/shared/` | keep | 191 | 4 | 96 |
| `src/hooks/` | keep | 86 | 2 | 95 |
| `src/types/` | ready | 87 | 0 | 93 |
| `src/App.tsx` | keep | 10 | 0 | 100 |
| `src/main.tsx` | keep | 8 | 0 | 100 |
| `src/stores/` | ready | 116 | 0 | 81 |
| `src/components/Island/` | keep | 452 | 3 | 77 |
| `src/lib/` | keep | 250 | 26 | 65 |
| `src/components/Settings/` | keep | 551 | 2 | 62 |
| `src/components/Agent/` | keep | 711 | 3 | 46 |

8 of these units have no port on purpose (0 blocked, 8 kept in the original), so 3 units are left to port:

- `src/components/shared/`: keep, UI code: keep in the original language
- `src/hooks/`: keep, UI code: keep in the original language
- `src/App.tsx`: keep, UI code: keep in the original language
- `src/main.tsx`: keep, UI code: keep in the original language
- `src/components/Island/`: keep, UI code: keep in the original language
- `src/lib/`: keep, UI code: keep in the original language
- `src/components/Settings/`: keep, UI code: keep in the original language
- `src/components/Agent/`: keep, UI code: keep in the original language

Regenerate with `rust-anything map --write`. Commit this file: when the original changes upstream, the next map marks every port whose recording it outdated.
