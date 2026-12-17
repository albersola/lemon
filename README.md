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

On your Linux VM (`x86_64` or `arm64`, with systemd and `curl`):

```sh
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash
```

This downloads the latest release and starts Lemon as a systemd user service listening on `127.0.0.1:3456` by default. Run the same command again to upgrade.

Open `http://<host>:<port>` in your browser (configured via `HOST` and `PORT` in `~/.lemon/.env`) and sign in with your `LEMON_TOKEN`.

<details>
<summary>Build from source, rollback, or uninstall</summary>

To build from source, you’ll need Git, Make, a C compiler, stable Rust with Cargo, and Node.js 22.12+ with pnpm:

```sh
git clone https://github.com/albersola/lemon.git
cd lemon
make install
```

To roll back to the previous version or remove the systemd service:

```sh
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash -s -- --rollback
curl -fsSL https://github.com/albersola/lemon/releases/latest/download/install.sh | bash -s -- --uninstall
```

</details>

## Configuration

The installer creates `~/.lemon/.env`. Edit it and run `systemctl --user restart lemon` to apply changes.

Running from source (`make run` / `cargo run`)? Create a `.env` in the repo root with at least `LEMON_TOKEN=$(openssl rand -hex 32)`; without a token the API stays locked.

| Variable | Default | Description |
| --- | --- | --- |
| `HOST` | `127.0.0.1` | Bind address |
| `PORT` | `3456` | Listen port |
| `LEMON_TOKEN` | Generated on install | Auth token for the web UI and API. **Required:** if unset, the API stays locked and the UI shows setup instructions |
| `LEMON_ROOTS` | `~/dev` | Colon-separated directories where Lemon looks for projects |
| `LEMON_WORKTREES` | `~/.lemon/worktrees` | Directory for session Git worktrees |
| `LEMON_DB` | `~/.lemon/lemon.db` | SQLite database path |
| `LEMON_SCROLLBACK_LINES` | `10000` | Terminal scrollback buffer size |
| `LEMON_UPDATE_CHECK` | `1` | Check GitHub Releases for new Lemon versions and offer a one-click update. Set to `0` to disable |
| `RUST_LOG` | `lemon=info` | Log level filter |

## Why Lemon?

For security, I run my coding agents in a local virtual machine or on a VPS. I built Lemon to keep them separate from my personal environment while letting me work from any computer with a browser.

Lemon bundles the server and web interface into **a single Rust binary**. The goal is to keep setup simple and resource usage low. You install your agents separately on the VM.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).
