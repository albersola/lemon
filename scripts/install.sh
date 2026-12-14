#!/usr/bin/env bash
set -euo pipefail

LEMON_HOME="${LEMON_HOME:-$HOME/.lemon}"
UNIT="${LEMON_UNIT:-lemon}"
KEEP=5
UNIT_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/$UNIT.service"
ENV_FILE="$LEMON_HOME/.env"
SCRIPT="$(realpath "$0")"
REPO="$(dirname "$(dirname "$SCRIPT")")"

mode=install
bin="$REPO/target/release/lemon"
yes=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin) bin="$2"; shift 2 ;;
    --yes|-y) yes=1; shift ;;
    --rollback) mode=rollback; shift ;;
    --uninstall) mode=uninstall; shift ;;
    -h|--help)
      echo "Usage: $0 [--bin PATH | --rollback | --uninstall] [--yes]"
      exit 0
      ;;
    *) echo "unknown argument: $1 (see --help)" >&2; exit 2 ;;
  esac
done

say()  { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;31m!!\033[0m %s\n' "$*" >&2; }
die()  { warn "$*"; exit 1; }

export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
command -v systemctl >/dev/null || die "systemctl not found: this installer needs systemd"
command -v curl >/dev/null || die "curl not found (needed for the health check)"
systemctl --user show-environment >/dev/null 2>&1 \
  || die "can't talk to the systemd user manager (is XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR right?)"
sctl() { systemctl --user "$@"; }

env_get() { [[ -f $ENV_FILE ]] && grep -E "^$1=" "$ENV_FILE" | tail -n1 | cut -d= -f2- || true; }

base_url() {
  local host port
  host="$(env_get HOST)"; port="$(env_get PORT)"
  case "$host" in ""|0.0.0.0|"::"|"[::]") host=127.0.0.1 ;; esac
  [[ $host == *:* && $host != \[* ]] && host="[$host]"
  echo "http://$host:${port:-3000}"
}

write_env() {
  [[ -f $ENV_FILE ]] && return 0
  local token
  token="$(openssl rand -hex 32 2>/dev/null || head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
  umask 077
  cat >"$ENV_FILE" <<EOF

HOST=127.0.0.1
PORT=3000

LEMON_TOKEN=$token

LEMON_ROOTS=~/dev

LEMON_WORKTREES=$LEMON_HOME/worktrees

PATH=$PATH

RUST_LOG=lemon=info
EOF
  say "created $ENV_FILE (token generated; review HOST/PORT/LEMON_ROOTS)"
}

write_unit() {
  mkdir -p "$(dirname "$UNIT_FILE")"
  cat >"$UNIT_FILE" <<EOF
[Unit]
Description=Lemon (web orchestrator for CLI agents)
After=network-online.target

[Service]
Type=simple
WorkingDirectory=$LEMON_HOME
EnvironmentFile=$ENV_FILE
ExecStart=$LEMON_HOME/current/lemon
Restart=on-failure
RestartSec=2
KillMode=mixed
TimeoutStopSec=15

[Install]
WantedBy=default.target
EOF
  sctl daemon-reload
}

ensure_linger() {
  [[ ${LEMON_LINGER:-1} == 1 ]] || return 0
  [[ $(loginctl show-user "$USER" -p Linger --value 2>/dev/null) == yes ]] && return 0
  if loginctl enable-linger "$USER" 2>/dev/null; then
    say "enabled linger: lemon will start at boot without an open session"
  else
    warn "couldn't enable linger; run: sudo loginctl enable-linger $USER (or lemon stops when you log out)"
  fi
}

relink() {
  ln -sfn "$2" "$LEMON_HOME/.$1.tmp"
  mv -Tf "$LEMON_HOME/.$1.tmp" "$LEMON_HOME/$1"
}
link_target() { readlink "$LEMON_HOME/$1" 2>/dev/null || true; }

restart_and_check() {
  local want="$1" got=""
  sctl enable --quiet "$UNIT"
  sctl reset-failed "$UNIT" 2>/dev/null || true
  sctl restart "$UNIT"
  for _ in $(seq 1 30); do
    got="$(curl -fsS --max-time 1 "$(base_url)/api/health" 2>/dev/null \
      | sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true)"
    [[ $got == "$want" ]] && return 0
    sleep 0.5
  done
  warn "health check failed at $(base_url)/api/health (got '${got:-nothing}', want '$want')"
  sctl status "$UNIT" --no-pager -n 20 >&2 || true
  return 1
}

version_of() { "$LEMON_HOME/$1/lemon" --version 2>/dev/null | awk '{print $2}'; }

prune() {
  local cur prev n=0
  cur="$(basename "$(link_target current)")"; prev="$(basename "$(link_target previous)")"
  for d in $(ls -1t "$LEMON_HOME/releases"); do
    n=$((n + 1))
    [[ $n -le $KEEP || $d == "$cur" || $d == "$prev" ]] && continue
    rm -rf "${LEMON_HOME:?}/releases/$d"
  done
}

switch_to() {
  local target="$1" old_cur old_prev want
  old_cur="$(link_target current)"; old_prev="$(link_target previous)"
  want="$(version_of "$target")"
  relink current "$target"
  [[ -n $old_cur && $old_cur != "$target" ]] && relink previous "$old_cur"
  write_unit
  if restart_and_check "$want"; then
    say "lemon $want is up at $(base_url)"
    return 0
  fi
  if [[ -n $old_cur && $old_cur != "$target" ]]; then
    warn "rolling back to $(basename "$old_cur")"
    relink current "$old_cur"
    if [[ -n $old_prev ]]; then relink previous "$old_prev"; else rm -f "$LEMON_HOME/previous"; fi
    restart_and_check "$(version_of "$old_cur")" || warn "rollback didn't come up either"
  fi
  exit 1
}

case "$mode" in
  install)
    [[ -x $bin ]] || die "binary not found: $bin (run \`make build\` first or pass --bin)"
    bin="$(realpath "$bin")"
    out="$(timeout 5 "$bin" --version 2>/dev/null || true)"
    [[ $out =~ ^lemon\ ([0-9A-Za-z.+-]+)$ ]] || die "$bin --version didn't print 'lemon <version>' (got: '$out')"
    ver="${BASH_REMATCH[1]}"
    mkdir -p "$LEMON_HOME/releases/$ver" "$LEMON_HOME/worktrees"
    write_env
    install -m 755 "$bin" "$LEMON_HOME/releases/$ver/.lemon.new"
    mv -f "$LEMON_HOME/releases/$ver/.lemon.new" "$LEMON_HOME/releases/$ver/lemon"
    say "installing lemon $ver into $LEMON_HOME/releases/$ver"
    ensure_linger
    switch_to "releases/$ver"
    prune
    echo
    echo "  config:  $ENV_FILE   (then: systemctl --user restart $UNIT)"
    echo "  logs:    journalctl --user -u $UNIT -f"
    echo "  token:   grep LEMON_TOKEN $ENV_FILE"
    ;;
  rollback)
    prev="$(link_target previous)"
    [[ -n $prev && -x $LEMON_HOME/$prev/lemon ]] || die "no previous release to roll back to"
    say "rolling back to $(basename "$prev")"
    switch_to "$prev"
    ;;
  uninstall)
    sctl disable --now "$UNIT" 2>/dev/null || true
    rm -f "$UNIT_FILE"
    sctl daemon-reload
    say "service removed; $LEMON_HOME (config, releases, worktrees) left in place"
    ;;
esac
