<div align="center">

# 🍋 Lemon

**Your coding agents run in a VM. You work in the browser.**

Chat with Claude Code, Codex, and Antigravity, review their diffs, and drop into a terminal, all from one browser tab.
**A single binary, ready to go. Private by default. Zero telemetry.**

[![Release](https://img.shields.io/github/v/release/albersola/lemon?include_prereleases&color=facc15&label=release)](https://github.com/albersola/lemon/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-facc15)](LICENSE)
![Built with Rust](https://img.shields.io/badge/built%20with-Rust-black?logo=rust)
![Status: alpha](https://img.shields.io/badge/status-alpha-orange)

</div>

```sh
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash
```

That's it. Open `http://<host>:3456` and sign in with the `LEMON_TOKEN` from `~/.lemon/.env`.

## ✨ What you get

| | |
| --- | --- |
| 🤖 **Three agents, one UI** | **Claude Code**, **Codex**, and **Antigravity**, with model, effort, and permissions set per session |
| ⚡ **Slash commands** | Use your agent's `/commands`, skills, and plugins straight from the composer |
| 🌳 **Git worktrees** | Run each session in the repo or in its own isolated worktree |
| 🔍 **Diffs & files** | Review changes and browse the project right next to the chat |
| 💻 **Built-in terminal** | A persistent shell attached to every session's workspace |
| 🔄 **Agent manager** | Detect, install, and update agent CLIs from Settings |
| 🏷️ **Auto-naming** | Sessions name themselves using a lightweight model |
| 📊 **Usage & stats** | Track quotas and token usage across sessions |
| 🌗 **Light & dark** | Pick the theme you like |
| 🔒 **Private by default** | Self-hosted and token-protected. Your sessions and history are stored only on your server |

## 🤔 Why Lemon?

I run my coding agents in a VM or on a VPS so they stay away from my personal machine. Lemon lets me work with them from **any computer with a browser**.

- **📦 One binary, ready to go.** The server and web UI ship as a single Rust binary. You don't need Docker, a database server, or any runtime. Copy it, run it, done.
- **🕶️ No telemetry. Ever.** Lemon doesn't phone home, track usage, or collect analytics, and it never will. It only talks to your agents' providers to check for updates and show your quotas.
- **🪶 Lightweight.** Low memory and CPU use, so it's happy on a small VPS.

> [!NOTE]
> Lemon is in **alpha**. Expect the interface and configuration to change. Feedback is welcome!

## 📦 Install

Requires a Linux host (`x86_64` or `arm64`) with systemd and `curl`. Install the agents you want to use on the same host, or install them from Lemon's Settings.

The installer sets up a systemd user service on `127.0.0.1:3456`. To upgrade, run the same command again.

<details>
<summary><b>Build from source, rollback, or uninstall</b></summary>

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

<details>
<summary><b>Configuration</b></summary>

Edit `~/.lemon/.env`, then run `systemctl --user restart lemon`.

| Variable | Default | Description |
| --- | --- | --- |
| `HOST` | `127.0.0.1` | Bind address |
| `PORT` | `3456` | Listen port |
| `LEMON_TOKEN` | Generated on install | **Required.** Auth token for the UI and API |
| `LEMON_ROOTS` | `~/dev` | Colon-separated directories to scan for projects |
| `LEMON_WORKTREES` | `~/.lemon/worktrees` | Where session worktrees live |
| `LEMON_DB` | `~/.lemon/lemon.db` | SQLite database path |
| `LEMON_SCROLLBACK_LINES` | `10000` | Terminal scrollback size |
| `RUST_LOG` | `lemon=info` | Log level filter |

</details>

## 🤝 Contributing

PRs and issues are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

<div align="center"><sub>MIT © Alberto Sola · Made with 🍋</sub></div>
