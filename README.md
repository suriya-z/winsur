<div align="center">

<img src="assets/icons/128x128.png" width="88" height="88" alt="Winsur">

# Winsur

### Your coding agents are waiting for you. Now you'll know.

A notch at the top of your Windows screen that shows what every AI coding agent is doing,<br>
and lets you approve their commands without leaving what you're working on.

<br>

<img src="docs/images/permission.png" width="484" alt="The Winsur notch: Claude asks to run cargo test, with Deny and Allow buttons; Codex and Gemini sessions below">

<br>
<br>

<a href="https://github.com/suriya-z/winsur/releases/latest/download/Winsur-windows-x64.zip"><img src="https://img.shields.io/badge/Download_for_Windows-Winsur--windows--x64.zip-0078D4?style=for-the-badge" alt="Download Winsur for Windows" height="40"></a>

Free and open source &nbsp;·&nbsp; Windows 10 and 11 &nbsp;·&nbsp; One 3.5 MB program &nbsp;·&nbsp; Nothing leaves your PC

[![Release](https://img.shields.io/github/v/release/suriya-z/winsur?color=2ea44f)](https://github.com/suriya-z/winsur/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/suriya-z/winsur/total?color=2ea44f)](https://github.com/suriya-z/winsur/releases)
[![Stars](https://img.shields.io/github/stars/suriya-z/winsur?style=flat&color=2ea44f)](https://github.com/suriya-z/winsur/stargazers)
[![License: MIT](https://img.shields.io/github/license/suriya-z/winsur?color=2ea44f)](LICENSE)

</div>

---

## You know this feeling

You start Claude Code on a refactor, Codex on the API tests, and Cursor on the landing page.
You switch to something else.

Twenty minutes later you check back. Claude has been sitting on
**"Allow `git push origin main`?"** for nineteen of them. Codex finished ages ago.
Cursor asked you a question nobody answered.

Your agents were fast. Waiting for you was the slow part.

**Winsur puts all of them in one place you can always see**, and taps you on the shoulder
the moment one of them needs you.

## What you get

<div align="center">
<img src="docs/images/collapsed.png" width="192" alt="Collapsed notch: 2 agents working">
<br><sub>Collapsed, it's one line: what your agents are doing, or which one needs you.</sub>
</div>
<br>

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/images/permission.png" alt="A permission card for cargo test with Deny and Allow buttons">
<h3>Approve commands from anywhere</h3>
When Claude Code wants to run a shell command or edit a file, the notch opens and shows
you the exact command. Press <kbd>Enter</kbd> to allow, <kbd>Esc</kbd> to deny.
No hunting for the right terminal.
</td>
<td width="50%" valign="top">
<img src="docs/images/question.png" alt="Claude asks Postgres or SQLite for the cart service, with an answer box">
<h3>Answer questions and review plans</h3>
When an agent asks you something or proposes a plan, read it in the notch and answer
there. Winsur sends your reply to the agent for you.
</td>
</tr>
</table>

<div align="center">
<img src="docs/images/agents.png" width="484" alt="Five sessions: Copilot, Cursor, Gemini, Codex and Claude, each with its own logo">
<br><sub>Every session shows its agent, its folder and how long it has been going.</sub>
</div>
<br>

And the small things that add up:

- **A sound** when an agent needs you or finishes.
- **Click Show to jump to the agent:** its terminal window, or the session inside the Claude or Codex app.
- **Terminals and Apps tabs:** agents in a terminal and agents inside an app (Claude, Codex, Cursor, VS Code) are kept apart.
- **Drag the notch anywhere.** Clicks pass through the empty space around it.
- **Remote agents too:** watch agents on another machine over an SSH tunnel.
- **Light on your PC:** one native process, about 20 MB of memory, no browser engine inside.

## Get started

1. <a href="https://github.com/suriya-z/winsur/releases/latest/download/Winsur-windows-x64.zip"><b>Download Winsur-windows-x64.zip</b></a> and extract it anywhere, for example `%LOCALAPPDATA%\Winsur`.
2. Open `winsur.exe`. The notch appears at the top of your screen and an icon in the tray.
3. Click **Connect agents**. Winsur finds the coding agents on your PC and adds its hooks to them.
4. Restart any agent that was already running so it picks up the connection.

Keep the `hooks` folder next to `winsur.exe`: connecting agents uses it. No installer,
no admin rights. To start Winsur with Windows, put a shortcut to `winsur.exe` in
`shell:startup`.

> [!NOTE]
> Winsur isn't code-signed yet, so Windows shows **"Windows protected your PC"** the first time.
> Click **More info**, then **Run anyway**. Signing certificates cost money; this project is free.

To uninstall: open **Settings > Agents** in the notch and click **Remove** for each agent,
quit Winsur from its tray icon, then delete the folder.

## Works with the agents you already use

| Agent | Live status and alerts | Approve commands from Winsur |
|---|:---:|:---:|
| **Claude Code** (terminal and Claude app) | Yes | Yes |
| **Codex** (CLI and app) | Yes | Not yet |
| **Cursor** | Yes | Not yet |
| **Grok Build** | Yes | Not yet |
| **OpenCode** | Yes | Not yet |
| **Antigravity** | Yes | Not yet |
| **Hermes** | Yes | Not yet |
| Gemini CLI, Windsurf, Qwen Code, Kimi, GitHub Copilot, Amp, Kiro and 10+ more | Best effort | Not yet |

Approving from Winsur means holding the agent's command until you answer, which needs
each agent's exact hook format. It's confirmed for Claude Code so far. Want your agent
added? [Open an issue](https://github.com/suriya-z/winsur/issues/new) with a link to its
hook docs.

## How it works

```mermaid
flowchart TB
    A["Coding agents<br/>Claude Code, Codex, Cursor, ..."]
    W["Winsur on your PC<br/>127.0.0.1:18900"]
    N["The notch"]
    A -->|"1. hook event"| W
    W -->|"2. shows a card"| N
    N -->|"3. you click Allow"| W
    W -->|"4. agent continues"| A
```

Modern coding agents can call a program or send a request at key moments: before running
a tool, when they need input, when they finish. These are called **hooks**. Winsur adds
its hooks to each agent's settings and listens for them on your own machine.

There's no cloud service in between. If Winsur isn't running, your agents keep working
and use their own permission prompts, as they did before.

## Your machine, your data

Winsur is a local app with no servers of its own. Here is everything it does outside
its own window:

| What | Details |
|---|---|
| Adds hooks to your agents' settings | For example `~/.claude/settings.json`. Your own hooks and settings are kept. A settings file that isn't plain JSON is left untouched. |
| Listens on `127.0.0.1:18900` | Reachable only from your PC. Nothing on that port can approve a command: you answer in the notch. The `Host` header is checked, so websites can't send it fake events. |
| Finds which program sent each hook | From Windows' own table of local connections, to put the session in the right tab and make **Show** open the right window. |
| Focuses windows and types replies | Only when you click Show or answer an agent, and only into the window it matched to that agent. |
| Stores settings | In `%USERPROFILE%\.winsur\` |
| Sends data anywhere | Never. No telemetry, no accounts, no update checks. |

## FAQ

<details>
<summary><b>Does it slow my agents down?</b></summary>
<br>
Barely. Each hook is a request to your own PC that takes a few milliseconds. The only
real wait is when an agent asked for permission and is waiting for you.
</details>

<details>
<summary><b>What happens if I don't answer a permission request?</b></summary>
<br>
After 5 minutes the request is denied, so nothing runs without you. If you cancel the
agent yourself, the request disappears from the notch.
</details>

<details>
<summary><b>What if Winsur is closed or crashes?</b></summary>
<br>
Your agents keep working and fall back to their own permission prompts in the terminal.
</details>

<details>
<summary><b>Mac or Linux?</b></summary>
<br>
Not yet. The notch, window focus and hook detection are built on Windows APIs, so Winsur
is Windows-only for now.
</details>

<details>
<summary><b>Is it really free?</b></summary>
<br>
Yes. MIT license, no paid tier, no account.
</details>

## Build from source

Requires [Rust](https://rustup.rs) (stable) and the Windows SDK, which comes with the
Visual Studio Build Tools' "Desktop development with C++" workload.

```powershell
git clone https://github.com/suriya-z/winsur.git
cd winsur\rust\app
cargo build --release
.\target\release\winsur.exe
```

| Command (in a crate folder) | What it does |
|---|---|
| `cargo run --release` | Run the notch (in `rust/app`) |
| `cargo test` | That crate's tests |
| `cargo clippy --all-targets` | Lints |

`winsur.exe` also has command-line modes: `serve` (the hook server without the notch),
`hook <event> [agent]` (what connected agents call) and `win <pick|focus|send>` (window
tools).

<details>
<summary><b>Project layout</b></summary>
<br>

| Path | Contents |
|---|---|
| `rust/app/` | `winsur.exe`: the hook server, the notch and the command-line modes |
| `rust/win-ui/` | The notch: Win32 window, Direct2D rendering, icons, motion |
| `rust/agent/` | Agent sessions: events, permissions, questions, plans |
| `rust/hooks/` | Finds agents on your PC and adds or removes Winsur's hooks |
| `rust/win-ops/` | Windows tools: which program sent a hook, window focus, typing |
| `rust/usage/`, `rust/ssh-remote/` | Usage limits and remote agents over SSH |
| `hooks/` | The hook script agents that run commands call |
| `scripts/make-icon.ps1` | Draws every icon file from the Winsur mark |

</details>

<details>
<summary><b>Releasing</b></summary>
<br>

Bump `version` in `rust/app/Cargo.toml`, then push a matching tag:

```powershell
git tag v0.2.0
git push origin v0.2.0
```

GitHub Actions runs the tests, builds `winsur.exe` and publishes
`Winsur-windows-x64.zip` (the program and its `hooks` folder) as a release.
The download link at the top always points to the newest one.

</details>

## Contributing

Bug reports, agent requests and pull requests are welcome. Before opening a pull request,
run `cargo test` and `cargo clippy --all-targets` in each crate you changed.

---

<div align="center">

**If Winsur saved you a trip to the wrong terminal, a star helps other people find it.**

<a href="https://star-history.com/#suriya-z/winsur&Date">
  <img src="https://api.star-history.com/svg?repos=suriya-z/winsur&type=Date" width="520" alt="Star history">
</a>

<br>

[MIT License](LICENSE) &nbsp;·&nbsp; Built by [Suriya](https://github.com/suriya-z)

</div>
