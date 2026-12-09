# Architectural Decision Records (Winsur Rust Migration)

## ADR-001: Migration Workspace & Branch Isolation (Q1)
Status: accepted (2026-12-07)
Context: `C:\Users\acer\Winsur` holds the active `main` branch with uncommitted work (`test/hooks.test.cjs`, `brag-output/`).
Decision: Execute the entire incremental Rust migration inside a dedicated git worktree at `C:\Users\acer\winsur-rust` on branch `rust-migration`, leaving `main` and the dirty working tree untouched.
Consequences: Original JS/Electron code remains cleanly inspectable and runnable as the behavioral specification on `main` and in the worktree until cutover.

## ADR-002: Desktop & UI Shell End-State (Q2)
Status: accepted (2026-12-08)
Context: `rust-anything analyze --whole-app` classifies `src/` UI components (`1,898` LOC) as `keep-in-js` for JS-preserving migrations, while profiling proved Electron's idle footprint (`458.94 MB` WS / `194.26 MB` Private Commit) is dominated by Chromium (`gpu-process`, `renderer`, `utility`). Toolchain probing also verified no `cl.exe` compiler on PATH (`missing cc`), while `wry`/`tao` (`EdgeWebView2 158.0`) still pulls `msedgewebview2.exe` multi-process memory (`~100-150 MB`). User selected Pure Native Rust Win32 + Direct2D (`Option A1`) to fulfill the complete zero-browser native Rust migration.
Decision: Implement Wave 3 as a pure native Rust Win32 + Direct2D + DirectWrite + WIC (`UpdateLayeredWindow`) crate (`rust/win-ui`) inside the single `winsur.exe` binary (`windows 0.60` + `windows-sys 0.61`), with native `Shell_NotifyIconW` system tray and in-memory PCM `PlaySoundW` alerts. Eliminate Electron, Node.js, and Chromium/WebView2 completely. Push session updates directly from `rust/app`'s in-process `SessionManager` to the Win32 UI thread (`PostMessageW`), eliminating double-IPC and 2s renderer polling.
Consequences: Single ~4-5 MB native binary with ~5-15 MB idle RAM and zero external runtime or browser processes; `src/*` TSX components are superseded by `rust/win-ui` and require user sign-off (`obligations waive`) prior to `app lift`.

## ADR-003: Behavioral Spec First, Tracked Debt Elimination Second (Q3)
Status: accepted (2026-12-07)
Context: Profiling proved Winsur's actual bottlenecks are `window.cjs` spawning `powershell.exe` + `csc.exe` + `Get-CimInstance` (`1,115.65 ms` p50 + `1,510–1,780 ms` hardcoded sleeps), `hooks/winsur-hook.ps1` (`458.78 ms` p50), `autoInstallOnLaunch` synchronous `PATH` `existsSync` scanning (`202.46 ms` / `25.5%` V8 CPU), and `main.cjs` double-IPC (`agents-sync` + `agent-update` + 2s poll), alongside open bugs `BUG-2` and `BUG-3` in `test/REPORT.md`.
Decision: Follow `rust-anything`'s two-stage discipline:
  1. Port each backend unit faithfully to match the original JS behavior (`diff` and `gate` green first).
  2. Eliminate legacy architectural debt cleanly in explicit, verified steps (`known-diffs.jsonl` where behavior intentionally diverges, and post-lift reshape with `app replay` green): native `winsur hook` (`winsur-hook-rs`), direct `windows-sys` (`CreateToolhelp32Snapshot` + `EnumWindows` + `IUIAutomation`) + optional ConPTY session broker (`winsur run`), async/cached `PATH` scan, single-diff IPC, and fixes for `BUG-2`/`BUG-3`.
Consequences: No PowerShell runtime compilation, WMI polling loops, or `SendInput` focus races survive into the final native Rust architecture, while every step retains differential proof.

## ADR-004: Unit Decomposition, End State & First Wave (Q4)
Status: accepted (2026-12-07)
Context: `rust-anything analyze` grouped all 10 `electron/*.cjs` files (`2,893` LOC) into one coarse `electron/` unit (`readiness: 0, caution`). `rust-anything doctor` reports `missing cc` (`cl.exe`), `missing pwsh`, and `missing wasm-bindgen` / `wasm32-unknown-unknown`. `rust-anything bridge` accepts individual source files inside a unit.
Decision:
  - Carve `electron/` into clean single-responsibility units bridged with `--end-state scaffold` (and `--allocator rusty_alloc` where needed to avoid C compiler dependencies):
    - Wave 0 (leaves): `electron/navigation.cjs`, `electron/agents-registry.cjs`, `electron/usage.cjs`, `electron/ssh-remote.cjs`
    - Wave 1 (core): `electron/agent.cjs`, `electron/hooks.cjs`
    - Wave 2 (server + native Win32/hook): `electron/server.cjs` wired into `rust/app` (`axum` front-door), plus native `winsur-hook` & `winsur-win` (`windows-sys` + ConPTY)
  - Skip `scripts/` and `wasm-bindgen` UI stores (`src/types/`, `src/stores/`) for backend waves.
  - Anchor the whole-app HTTP contract via `app record --http` + `app front-door` (`axum` on `127.0.0.1:18900` / `{port}`).
Consequences: Each unit crate stays small, testable, and under `rust-anything`'s 3x+50 line budget and strict `gate`.

## ADR-005: Equivalence & Normalization Contract (Q5)
Status: accepted (2026-12-07)
Context: `electron/agent.cjs` generates ISO-8601 timestamps (`nowIso()`) and random UUIDs (`crypto.randomUUID()`), `electron/server.cjs:108` logs `toLocaleTimeString()`, and `SessionManager` relies on JS `Map` insertion order and sorted `getSessions()`.
Decision: Normalize only volatile timestamps and UUIDs during recording/replay (`--normalize timestamps,uuids` and `--pin-clock` for unit recordings). Preserve exact HTTP status codes (`200`, `403`, `415`, `404`), JSON schemas, error classes/messages (`--messages` where verified), and `Map` insertion order (`indexmap`).
Consequences: Deterministic differential suites with zero false negatives or loosened correctness invariants.

## ADR-006: Platform & Toolchain Targets (Q6)
Status: accepted (2026-12-07)
Context: User specified "any windows" (`Windows 10/11`, `x86_64` and `aarch64`). Rust `1.97.1` is installed (`x86_64-pc-windows-msvc`).
Decision: Target Windows 10/11 across `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` using pure Rust and `windows-sys` Win32 APIs (avoiding x86-only inline assembly or MSVC C/C++ compiler requirements). Minimum Rust edition 2024 / toolchain 1.97. Stop at each unit/wave checkpoint to report `gate`, `diff`, `bench`, and `app replay` metrics.
Consequences: Portable Windows binary without runtime `.ps1` or `csc.exe` dependencies.
