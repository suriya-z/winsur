# Winsur Whole-App Migration Map

- **Goal:** Migrate `suriya-z/winsur` to a pure native Rust Windows application incrementally under `rust-anything`, keeping the original implementation as the behavioral specification while eliminating Electron/Chromium, PowerShell, WMI/`csc.exe`, and `SendInput`/double-IPC architectural debt.
- **Generated Ledger:** [PORT_MAP.md](PORT_MAP.md) (maintained by `rust-anything map --write`)
- **Handoff & Standing:** [HANDOFF.md](HANDOFF.md)
- **ADRs:** [DECISIONS.md](DECISIONS.md) (ADR-001 .. ADR-006, including accepted `ADR-002`)
- **Glossary:** [GLOSSARY.md](GLOSSARY.md)
- **Rules:** [RULES.md](RULES.md)

## Migration Units & Waves

| Wave | Unit | Source | State | Gate / Diff | Notes |
|---:|---|---|---|---|---|
| 0 | `app` (Front Door) | `electron/server.cjs` | `verified` (`0.0%` fallback wired) | `172/172` replay passed (`REPLAY_EXIT=0`), `1/1` Rust HTTP/FIFO test | `axum` 0.8 + `win-ops` + `win-ui` (`ui`, `serve`, `hook`, `win`, `run`) |
| 0 | `navigation` | `electron/navigation.cjs` | `deferred-boundary` | `bridge` refused callback arg (`openExternal`) | Shell boundary policy (no webview needed under native Win32 UI) |
| 0 | `agents-registry` | `electron/agents-registry.cjs` | `gate-passed` | `2/2` exact diff, Gate passed (`20/20`, `1.9x`) | 27-agent host matrix + 22 terminal hints |
| 0 | `usage` | `electron/usage.cjs` | `gate-passed` | `1/1` exact diff, Gate passed (`1.3x` faster, `1.5x`) | Linked in `winsur.exe` (`desktop.rs` Usage tab) |
| 0 | `ssh-remote` | `electron/ssh-remote.cjs` | `gate-passed` | `43/43` diff, Gate passed (`1.1x` size, `listRemotes` `1.1x` faster) | Linked in `winsur.exe` (`desktop.rs` SSH tab); `connectRemote`/`disconnectAll` at boundary |
| 1 | `agent` | `electron/agent.cjs` | `gate-passed` + wired | `303/303` exact diff, Gate passed (`1.8x`), `7/7` Rust tests (`remove_session`, `clear_plan`, `clear_question`, `mark_reply_sent` added) | Pure-Rust `SessionManager` + FIFO permission queues wired in-process |
| 1 | `hooks` | `electron/hooks.cjs` | `diff-passed` + wired | `247/247` diff (`5.1x–6.2x` faster via `build_path_index()`), Gate blocked earlier on `CARGO_MANIFEST_DIR` & `error:657` | Linked in `winsur.exe` (`desktop.rs` Agents/Hooks tab + native `.exe hook` upgrade option) |
| 2 | `server` | `electron/server.cjs` | `wired` | Replaced in `rust/app/src/units/agent.rs` (`winsur.exe serve`) | `1.53 MB` headless private RAM (`15.7x` lower than Node), `1,297.4 req/s` |
| 2 | `win-ops` (`hook`, `win32`, `conpty`) | `hooks/winsur-hook.ps1`, `electron/window.cjs` | `verified` | `cargo clippy` clean + `5/5` tests (`0.08s`) | Replaces `powershell.exe` shim (`14.8x` faster), `Add-Type csc.exe` + WMI (`23.5x–126.1x` faster), plus `ConPtySession` |
| 3 | `win-ui` (Desktop Notch & Tray) | `electron/main.cjs`, `electron/preload.cjs`, `src/*` | `verified` (live Win32 + Direct2D) | `cargo clippy` clean + `3/3` unit tests (`0.00s`) + live expand/allow/collapse verified (`107.32 ms` cold start, `22.49 MB` WS / `6.76 MB` Private idle) | `WS_EX_LAYERED \| WS_EX_TOPMOST \| WS_EX_TOOLWINDOW` offscreen Direct2D/DirectWrite + `Shell_NotifyIconW` tray + WinMM PCM 8-bit chiptunes (`PostMessageW` zero-poll wakeup) |

## Out of Scope (for `rust/` backend migration)
- `scripts/readme-shots.cjs`, `scripts/release-record.cjs` (developer build/release helpers)
- `test/` harness files (kept as reference test suite alongside `rust/app-cases/`)
