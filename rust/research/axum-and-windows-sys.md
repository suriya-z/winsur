# Primary-Source Research: Axum 0.8 & windows-sys 0.61

## `axum` 0.8 (`docs.rs/axum`, `docs.rs/axum-extra`)
- `Host` extractor was removed from `axum::extract` in 0.8 and moved to `axum_extra::extract::Host` (`axum-extra = "0.10"`). Alternative: extract `http::HeaderMap` directly from `axum::http::HeaderMap` and read `headers.get(axum::http::header::HOST)` so zero extra dependencies are needed and malformed/missing `Host` headers produce an explicit `403 {"error":"forbidden host"}` JSON response matching `electron/server.cjs:61`.
- Route syntax in Axum 0.8 uses `{param}` instead of `:param`.
- `State<T>` remains in `axum::extract::State`.

## `windows-sys` 0.61 (`docs.rs/windows-sys`)
- Pure raw Win32 FFI bindings with zero C++ toolchain requirement on `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` (using `rust-lld` / Windows SDK import libraries).
- Required feature flags:
  - `Win32_Foundation`
  - `Win32_System_Diagnostics_ToolHelp` (`CreateToolhelp32Snapshot`, `Process32FirstW`, `Process32NextW`)
  - `Win32_System_Threading` (`OpenProcess`, `QueryFullProcessImageNameW`)
  - `Win32_UI_WindowsAndMessaging` (`EnumWindows`, `IsWindowVisible`, `IsWindow`, `IsIconic`, `GetWindowTextW`, `GetWindowTextLengthW`, `GetClassNameW`, `GetWindowThreadProcessId`, `GetForegroundWindow`, `SetForegroundWindow`, `BringWindowToTop`, `ShowWindow`, `AllowSetForegroundWindow`, `AttachThreadInput`, `PostMessageW`)
  - `Win32_UI_Input_KeyboardAndMouse` (`SendInput`, `INPUT`, `KEYBDINPUT`)
  - `Win32_System_Console` (`CreatePseudoConsole`, `ResizePseudoConsole`, `ClosePseudoConsole` for the ConPTY session broker)
- Trap: in `windows-sys` 0.61, `HANDLE` / `HWND` are `*mut c_void` (not `isize` as in older `windows-sys` 0.48), and UTF-16 Win32 strings (`*mut u16` / `*const u16`) map cleanly without ANSI codepage mojibake.

## JS-to-Rust Semantic Traps (`typescript.md`)
- `electron/agent.cjs`: `Map` insertion order (`indexmap` + `shift_remove`), `normCwd` lowercasing + `/` -> `\` + trailing slash stripping, `displayKey` formatting.
- `electron/navigation.cjs`: JS regex `/^(https?|mailto):/i` has no Unicode case folding — use `(?i-u)^(https?|mailto):` or `eq_ignore_ascii_case`.
- `electron/hooks.cjs`: UTF-8 BOM stripping (`\u{FEFF}`) before `serde_json::from_str`, PowerShell `psQuote` doubling straight AND curly quotes (`'\u{2018}\u{2019}\u{201A}\u{201B}`).
