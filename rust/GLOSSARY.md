# Winsur Rust Domain Glossary

| Original Term (`electron/` / `src/`) | Meaning | Canonical Rust Name |
|---|---|---|
| `AgentType` (`agent.cjs`, `agents-registry.cjs`) | Normalized identifier for a supported coding agent (`"claude-code"`, `"grok-build"`, `"codex"`, `"antigravity"`, `"hermes"`, etc.) | `AgentType` / string slug (`&'static str` or `String` for extensibility) |
| `displayKey(agentType, cwd, remoteHost)` | Deduplication key collapsing multiple raw agent session UUIDs in the same product + folder + remote host into one UI card: `"{agentType}\|{normCwd}\|{remoteHost}"` | `display_key(agent_type, cwd, remote_host) -> String` |
| `normCwd(cwd)` | Lowercased Windows path with `/` -> `\` and trailing backslashes stripped | `norm_cwd(cwd: &str) -> String` |
| `Session` (`SessionManager`) | State record for one active/waiting/idle/disconnected agent card | `AgentSession` struct |
| `pending_permission` (`PendingPermission`) | Currently surfaced tool-approval request (`tool_name`, `tool_input`, `description`, `timestamp`) | `PendingPermission` struct |
| `permissionQueues` | FIFO queue of held `/hooks/permission` HTTP callers per session id; head is shown on card | `permission_queues: IndexMap<String, VecDeque<HeldPermission>>` |
| `holdPermission(payload, timeoutMs, signal)` | Enqueues a blocking permission gate returning a decision (`"allow"` \| `"deny"` \| `"cancel"`) | `hold_permission(...)` async future / `tokio::sync::oneshot` |
| `normalizeHookPayload(raw)` | Unifies camelCase (Grok/Cursor), Antigravity (`conversationId`/`toolCall`/`workspacePaths`), and snake_case (Claude/Codex) event names & fields | `normalize_hook_payload(raw: Value) -> Value` |
| `isLoopbackHost(host)` | DNS-rebinding guard accepting only `127.0.0.1`, `localhost`, or `[::1]` (with optional `:port`) | `is_loopback_host(host: Option<&str>) -> bool` |
| `guardNavigation(webContents, openExternal)` | Navigation boundary allowing only same-page/hash reloads and routing `http`/`https`/`mailto` externally while denying `file:`/`javascript:` | `guard_navigation` / URL policy `classify_navigation(current, target)` |
| `HostSpec` (`agents-registry.cjs`) | Supported agent metadata: `name`, `key`, `typeId`, `kind`, `configPath`, `hooksKey`, `detectDirs`, `binNames`, `windowHints` | `AgentHost` struct |
| `GATED_TOOLS` | Exact-match pipe regex list `"Bash\|Write\|Edit\|NotebookEdit"` held on `/hooks/permission` | `GATED_TOOLS` constant |
| `SshRemote` (`ssh-remote.cjs`) | Saved reverse-SSH tunnel definition forwarding remote hook events back to local `18900` | `SshRemote` struct |
