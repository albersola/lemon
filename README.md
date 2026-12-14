# 🍋 Lemon

**Your coding agents run in a VM. You work in the browser.**

Chat with your agents, review their changes, and open a terminal in the same browser tab. There’s nothing to install on your computer.

> [!NOTE]
> Lemon is in **alpha**. The interface and configuration may change.

## Features

- **Coding agents:** Currently supports **Claude Code** (`claude`), **Codex** (`codex`), and **Antigravity** (`agy`), with per-session model, effort, and permission controls.
- **Git worktrees:** Run sessions directly in a repository or in an isolated worktree.
- **Changes & files:** Review Git diffs and browse project files right next to the chat.
- **Built-in terminal:** Open a persistent terminal attached to each session’s workspace.
- **Usage & stats:** Track agent quotas and token usage across sessions.

## Install

On your Linux VM, you’ll need systemd, Git, Make, a C compiler, stable Rust with Cargo, Node.js 22.12+ with npm, and curl.

```sh
git clone https://github.com/albersola/lemon.git
cd lemon
make install
```

This builds Lemon and starts it as a systemd user service. It listens on `127.0.0.1:3000` by default.

On your computer, replace `user@your-vm` with your SSH login and keep this tunnel open.

```sh
ssh -N -L 3000:127.0.0.1:3000 user@your-vm
```

Open [Lemon](http://127.0.0.1:3000) and sign in with the `LEMON_TOKEN` value from `~/.lemon/.env` on the VM.

## Configuration

`make install` creates `~/.lemon/.env`. Edit it and run `systemctl --user restart lemon` to apply changes.

| Variable | Default | Description |
| --- | --- | --- |
| `HOST` | `127.0.0.1` | Bind address |
| `PORT` | `3000` | Listen port |
| `LEMON_TOKEN` | Generated on install | Auth token for the web UI (leave empty to disable auth) |
| `LEMON_ROOTS` | `~/dev` | Colon-separated directories where Lemon looks for projects |
| `LEMON_WORKTREES` | `~/.lemon/worktrees` | Directory for session Git worktrees |
| `LEMON_DB` | `~/.lemon/lemon.db` | SQLite database path |
| `LEMON_SCROLLBACK_LINES` | `10000` | Terminal scrollback buffer size |
| `RUST_LOG` | `lemon=info` | Log level filter |

## Why Lemon?

For security, I run my coding agents in a local virtual machine or on a VPS. I built Lemon to keep them separate from my personal environment while letting me work from any computer with a browser.

Lemon bundles the server and web interface into **a single Rust binary**. The goal is to keep setup simple and resource usage low. You install your agents separately on the VM.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).
