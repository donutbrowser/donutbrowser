#!/usr/bin/env bash
# Shared helpers for the deploy scripts. Sourced, not run.

set -euo pipefail

DEPLOY_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$DEPLOY_DIR"

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

info() {
  printf '==> %s\n' "$*"
}

need() {
  command -v "$1" >/dev/null 2>&1 || die "$1 is required. $2"
}

check_docker() {
  need docker "Install Docker Engine: https://docs.docker.com/engine/install/"
  docker compose version >/dev/null 2>&1 || die "the Docker Compose v2 plugin is required (docker compose ...)"
  docker info >/dev/null 2>&1 || die "the Docker daemon is not reachable (is it running, may this user use it?)"
}

# Selects the compose file: production unless --dev was given.
COMPOSE_FILE="docker-compose.production.yml"
use_dev() {
  COMPOSE_FILE="docker-compose.yml"
}

compose() {
  docker compose -f "$COMPOSE_FILE" "$@"
}

# The value of KEY in .env, without surrounding quotes.
get_env() {
  local value
  value="$(sed -n "s/^$1=//p" .env 2>/dev/null | tail -n 1)"
  value="${value#\'}"
  value="${value%\'}"
  value="${value#\"}"
  value="${value%\"}"
  printf '%s' "$value"
}

# Sets KEY to VALUE in .env (single-quoted, so backslashes stay literal).
set_env() {
  local key="$1" value="$2" tmp
  tmp="$(mktemp "${DEPLOY_DIR}/.env.XXXXXX")"
  KEY="$key" VALUE="'$value'" awk '
    BEGIN { done = 0 }
    index($0, ENVIRON["KEY"] "=") == 1 { print ENVIRON["KEY"] "=" ENVIRON["VALUE"]; done = 1; next }
    { print }
    END { if (!done) print ENVIRON["KEY"] "=" ENVIRON["VALUE"] }
  ' .env >"$tmp"
  chmod 600 "$tmp"
  mv "$tmp" .env
}

# The compose project name (the `name:` in the compose file).
project_name() {
  compose config --format json 2>/dev/null | sed -n 's/^ *"name": *"\([^"]*\)".*/\1/p' | head -n 1
}
