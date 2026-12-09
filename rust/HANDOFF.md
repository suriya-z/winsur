# Winsur Rust Migration — Complete Native Stack (`Wave 0–3`)

## Current Architecture
Single `4.56 MB` self-contained native Windows binary (`C:\Users\acer\winsur-rust\rust\app\target\release\winsur.exe`, pure Rust + `windows 0.60` / `windows-sys 0.61`, zero Chromium / WebView2 / Electron / Node / PowerShell runtime dependencies):
- `winsur.exe ui` (`--expanded`): Pure Win32 `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` obsidian Dynamic Island rendered via Direct2D + DirectWrite + WIC (`UpdateLayeredWindow` per-pixel alpha click-through outside the pill, HiDPI aware), `Shell_NotifyIconW` system tray icon with right-click menu, in-memory PCM `.wav` 8-bit alerts (`PlaySoundW`), global keyboard shortcuts (`Enter`/`Esc`), interactive inline reply/feedback boxes, 4-tab Settings panel (`Agents`, `Usage`, `SSH`, `Sound`), and in-process `PostMessageW` push wakeups from the `127.0.0.1:{httpPort}` Axum server (with explicit busy-port recovery banner for `BUG-2`).
- `winsur.exe serve`: Headless pure-Rust Axum HTTP daemon on `127.0.0.1:PORT` (default `18900`).
- `winsur.exe hook <event> [host]`: Native WinHTTP hook forwarder replacing `hooks/winsur-hook.ps1`.
- `winsur.exe win <pick|focus|send> ...`: Native `CreateToolhelp32Snapshot` + `EnumWindows` + `SendInput(KEYEVENTF_UNICODE)` replacement for `electron/window.cjs` (`Add-Type csc.exe` + WMI loops + clipboard paste).
- `winsur.exe run <cmd...>`: `CreatePseudoConsole` (`ConPtySession`) broker streaming child output without desktop focus stealing.
- `winsur.exe` (zero args, e.g. a double-click): same as `winsur.exe ui`.
- `winsur.exe replay`: `rust-anything` front door (needs Node and this repository); run `app replay --build "winsur.exe replay"`, or `--build "winsur.exe serve"` for the pure-Rust server (`172/172`).
- Security: every server mode listens on `127.0.0.1` only. The HTTP server has no control routes: answering a held permission, clearing sessions, and `win pick|focus|send` happen in process (notch) or via the `winsur win` CLI, never over HTTP, so no other program or machine can approve a command or type into a terminal.
- Where a session runs: the hook server finds the process that sent each hook from the OS table of loopback TCP connections (`win_ops::origin`), never from the request body, then walks its ancestors for the agent process (watched: its rows go when it exits), its window ("Show" focuses it) and the app around it (Claude app, Codex app, Cursor, VS Code...). That decides the Terminals/Apps tab. "Show" opens only links built from validated parts: `claude://code/continue?session=local_...` (the Claude app's id, sent in the `X-Winsur-Host-Session` HTTP hook header, and only when the app itself started the agent) and `codex://threads/<uuid>`.

## Verification & Differential Proof
- **`win-ui`:** `cargo fmt` + `cargo clippy --all-targets -- -D warnings` clean; `cargo test` `3/3` passed in `0.00s`. Live end-to-end HWND cycle (`verify-expanded.ps1`) confirmed `COLLAPSED visible=True w=248 h=62` -> held `POST /hooks/permission` -> `EXPANDED w=483 h=236` -> `POST /hooks/permission/respond` returned `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","permissionDecisionReason":"Allowed in Winsur"}}` -> auto-collapsed `w=249 h=62`, zero stderr. (`/hooks/permission/respond` has since been removed: any local program could approve held commands with it. The notch answers in process.)
- **`app`:** `cargo fmt` + `cargo clippy --all-targets -- -D warnings` clean; `cargo test` `1/1` passed in `0.26s` (`security_headers_and_permission_fifo_and_disconnect`); `cargo build --release` clean (`4.56 MB`).
- **`agent`:** `cargo fmt` + `cargo test` `7/7` passed in `0.00s` (earlier `rust-anything diff` `303/303` + Gate passed).
- **`win-ops`:** `cargo clippy` clean; `5/5` passed in `0.08s` (including live ConPTY `cmd.exe` echo/exit).
- **`app replay`:** Re-run after Wave 3 wiring passed `172/172 cases passed` (`REPLAY_EXIT=0`). (`malformed-json-permission` `trap-051` excluded during initial recording because original JS `server.cjs` holds `{}` for 300s.)

## Measured Native Desktop Comparison (`Electron 37` vs Native Rust `winsur.exe ui`)
| Metric | Electron (`electron/main.cjs`, `N=5`) | Native Rust (`winsur.exe ui`, `N=3`) | Reduction / Speedup |
|---|---:|---:|---|
| Process count (idle) | `5` (`main`, `renderer`, `gpu-process`, 2 utilities) | **`1`** | **`5x` fewer processes** |
| Thread count (idle) | `123` threads | **`19`** threads | **`6.5x` fewer threads** |
| Idle/visible Working Set RAM | `458.94 MB` | **`22.49 MB`** (expanded perm: `32.32 MB`) | **`20.4x` less idle WS RAM** |
| Idle/visible Private Commit RAM | `194.26 MB` | **`6.76 MB`** (expanded perm: `16.53 MB`) | **`28.7x` less idle private RAM** |
| Cold-start to visible window (`windowShow` / HWND+HTTP) | `798.61 ms` p50 | **`107.32 ms`** p50 | **`7.4x` faster** |
| Hook server idle RAM (`serve`) | `41.92 MB` WS / `23.99 MB` Private (Node) | `6.85 MB` WS / `1.53 MB` Private | `15.7x` less private RAM |
| Hook forwarder cold spawn (`N=12`) | `582.97 ms` p50 (`winsur-hook.ps1`) | `39.38 ms` p50 (`winsur.exe hook`) | `14.8x` faster |
| Window discovery (`scoreAndPick`) | `1,115.65 ms` p50 (`window.cjs`) | `47.52 ms` CLI / `8.85 ms` HTTP `/win/pick` (HTTP route since removed) | `23.5x` CLI / `126.1x` HTTP |
| Single release binary size | Electron + Node + PS runtime | **`4.56 MB`** | Single standalone `.exe` |

## Open Frontier Before Final `app lift`
- `rust-anything obligations . --check` reports **`77` blocking items** (`71` uncovered: `58` exports across `src/*`, `scripts/*`, `test/*`, and kept JS shell/boundary symbols; `6` env vars; `7` error paths; plus `6` unenumerated `.ps1` families starting at `capture.ps1:1`). Item-by-item user approval for `obligations waive` / `obligations attest` is required before running `app lift` to retire `src/`/`electron/`.
- Also optionally finish fixing the 2 `rust/hooks` `gate` blockers (`CARGO_MANIFEST_DIR` in `find_hooks_dir()` and `error:installAllHooks#657`) if running `rust-anything gate` across all crates cleanly.
