# Wave 0/1 Semantic Traps: `navigation.cjs`, `usage.cjs`, `ssh-remote.cjs`, `hooks.cjs`

## `electron/navigation.cjs`
- `EXTERNAL = /^(https?|mailto):/i`: in JS without `/u`, `/i` only folds ASCII (`http`, `https`, `mailto`). Rust `regex` with `(?i)` folds Unicode Kelvin `K`/`ſ` too; use `(?i-u)` or `ascii_lowercase` prefix check.
- `withoutHash(url)`: `String(url || "").split("#")[0]` returns `""` for `null`/`undefined`/empty string.

## `electron/usage.cjs`
- `safeReadJson`: returns `null` if file missing or JSON invalid (no error thrown).
- `remaining`: Claude & Codex clamp `Math.max(0, limit - used)`; Kimi/DeepSeek/GLM compute `j.limit - j.used` unclamped! Port must preserve this exact distinction until any post-gate cleanup.
- `used ?? null` vs `j?.used ?? null`: exact field fallback chains (`used ?? tokensUsed ?? five_hour?.used`).

## `electron/ssh-remote.cjs`
- `CONFIG_PATH` is computed at module load (`~/.winsur/ssh-remotes.json`).
- `addRemote`: rejects empty/whitespace/dash-prefixed hosts with `Error("Invalid host: use user@hostname")`.
- `connectRemote`: throws `Error("Remote not found")` for missing id; spawns `ssh` with `--` before host so arguments cannot inject flags; registers `error` listener so `ENOENT` does not crash the host process.

## `electron/hooks.cjs`
- `readJsonConfig`: strips leading UTF-8 BOM `\u{FEFF}`; empty/whitespace returns `{}`; invalid JSON (comments, trailing commas) throws `${configPath} is not plain JSON (${e.message}); left unchanged`.
- `hookCommand`: spaces trigger `& '${quoted}' ...` quoting with `'`, `\u2018`, `\u2019`, `\u201A`, `\u201B` doubled? Wait: `hookCommand` uses `scriptPath.replace(/'/g, "''")` (ASCII `'`), whereas `window.cjs` `psQuote` doubles straight + curly quotes.
- Architectural debt to fix post-gate: `findBinInPath()` synchronously scans every `PATH` directory x 5 extensions x 27 hosts on startup (`~202 ms` CPU / `~174 ms` blocking `createWindow`). Cache `PATH` entries once per scan or make `autoInstallOnLaunch` async off the critical boot path.
