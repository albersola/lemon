<div align="center">

<img src="frontend/public/favicon.svg" alt="Lemon" width="72" height="72" />

<h1>Lemon</h1>

<p><b>Your coding agents run in a VM. You work in the browser.</b></p>

<p>
  <a href="https://github.com/albersola/lemon/releases"><img src="https://img.shields.io/github/v/release/albersola/lemon?include_prereleases&style=flat-square&color=facc15&label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-facc15?style=flat-square" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/linux-x86__64%20%7C%20arm64-facc15?style=flat-square&logo=linux&logoColor=white" alt="Linux x86_64 and arm64">
</p>

<p>
  <a href="#install">Install</a> ·
  <a href="#features">Features</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

</div>

Lemon is a self-hosted web UI for **Claude Code**, **Codex**, and **Antigravity**. Your agents run on a VM or VPS, away from your personal machine. You chat with them, review their diffs, and open a terminal from any browser.

**One binary, ready to go.** The server and web UI ship as a single Rust binary. You don't need Docker, a database server, or a runtime. It uses little memory and runs fine on a small VPS.

**Private by default.** Your sessions and history are stored only on your server. Lemon has no telemetry or analytics, and it never will. It only goes online to check for updates and fetch your agents' quotas, and you can turn off Lemon's own update check.

> [!NOTE]
> Lemon is in **alpha**. The interface and configuration may change.

## Install

On a Linux host with systemd:

```sh
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash
```

Then open Lemon in your browser (port `3456` by default) and sign in with the `LEMON_TOKEN` from `~/.lemon/.env`. To upgrade, click **Update** in Lemon when a new release is out, or run the same command again.

<details>
<summary>Build from source, rollback, or uninstall</summary>

Requires Git, Make, a C compiler, stable Rust, and Node.js 22.12+ with pnpm:

```sh
git clone https://github.com/albersola/lemon.git && cd lemon
make install
```

If you run from source (`make run`), create a `.env` file in the repo root with `LEMON_TOKEN=$(openssl rand -hex 32)`.

```sh
# Roll back to the previous version
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash -s -- --rollback
# Uninstall
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash -s -- --uninstall
```

</details>

## Features

- **Three agents, one UI.** Set the model, effort, and permissions for each session.
- **Slash commands.** Use your agent's commands, skills, and plugins from the composer.
- **Git worktrees.** Give each session its own isolated copy of the repo.
- **Projectless chats.** Start a quick chat in its own scratch workspace, with no repo needed.
- **Diffs, files, and a terminal** right next to the chat, attached to the session's workspace.
- **Agent manager.** Detect, install, and update agent CLIs from Settings.
- **Local stats.** Check your agents' quotas and token stats across sessions.
- **Auto-named sessions**, plus light and dark themes.

## Configuration

Lemon reads `~/.lemon/.env`. After editing it, run `systemctl --user restart lemon`.

<details>
<summary>All variables</summary>

| Variable | Default | Description |
| --- | --- | --- |
| `HOST` | `127.0.0.1` | Bind address |
| `PORT` | `3456` | Listen port |
| `LEMON_TOKEN` | Generated on install | **Required.** Auth token for the UI and API |
| `LEMON_ROOTS` | `~/dev` | Colon-separated directories to scan for projects |
| `LEMON_WORKTREES` | `~/.lemon/worktrees` | Where session worktrees live |
| `LEMON_DB` | `~/.lemon/lemon.db` | SQLite database path |
| `LEMON_SCROLLBACK_LINES` | `10000` | Terminal scrollback size |
| `LEMON_UPDATE_CHECK` | `1` | Check GitHub Releases for new Lemon versions. Set to `0` to disable |
| `RUST_LOG` | `lemon=info` | Log level filter |

</details>

## Contributing

Issues and PRs are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

<div align="center"><sub>MIT © Alberto Sola · Made with 🍋</sub></div>
