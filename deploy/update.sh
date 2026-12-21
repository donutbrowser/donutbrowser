#!/usr/bin/env bash
# Updates the JFT server stack: backup, new images and builds, restart,
# health check. Migrations run when jft-server starts.
#
#   ./update.sh               production
#   ./update.sh --dev         the development stack
#   ./update.sh --pull        also `git pull --ff-only` this checkout first
#   ./update.sh --skip-backup do not dump the database first (not recommended)

# shellcheck source=lib.sh
source "$(dirname "$0")/lib.sh"

GIT_PULL=0
BACKUP=1
MODE_FLAG="--prod"
for arg in "$@"; do
  case "$arg" in
    --dev) use_dev; MODE_FLAG="--dev" ;;
    --pull) GIT_PULL=1 ;;
    --skip-backup) BACKUP=0 ;;
    -h | --help) sed -n '2,9p' "$0"; exit 0 ;;
    *) die "unknown option $arg (see --help)" ;;
  esac
done

check_docker
[ -f .env ] || die ".env is missing; run ./install.sh first"

if [ "$GIT_PULL" = 1 ]; then
  need git "Install git."
  info "Pulling the repository"
  git -C "$DEPLOY_DIR/.." pull --ff-only
fi

if [ "$BACKUP" = 1 ] && [ -n "$(compose ps -q jft-server 2>/dev/null)" ]; then
  if [ "$MODE_FLAG" = "--dev" ]; then
    "$DEPLOY_DIR/backup.sh" --dev
  else
    "$DEPLOY_DIR/backup.sh"
  fi
fi

info "Pulling images"
compose pull --ignore-buildable
info "Building jft-server, donut-sync and Caddy with the admin panel"
compose build --pull
info "Restarting"
compose up -d --wait --remove-orphans
"$DEPLOY_DIR/healthcheck.sh" "$MODE_FLAG"
docker image prune -f >/dev/null
info "Update finished"
