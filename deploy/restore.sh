#!/usr/bin/env bash
# Restores the JFT server stack from a backup made by backup.sh.
#
#   ./restore.sh --list                          backups jft-server knows about
#   ./restore.sh <backup-id>                     restore the database from the
#                                                jft_backups volume
#   ./restore.sh <backup-id> --from-host         copy ./backups/<dump> into the
#                                                volume first (new host, lost volume)
#   ./restore.sh <backup-id> --storage <file>    also replace the SeaweedFS volume
#                                                with ./backups/<file>
#   ./restore.sh ... --dev                       the development stack
#   ./restore.sh ... --yes                       do not ask for confirmation
#
# The database restore replaces every table in one transaction: on any error
# nothing changes. jft-server and donut-sync are stopped while it runs.

# shellcheck source=lib.sh
source "$(dirname "$0")/lib.sh"

ID=""
FROM_HOST=0
STORAGE=""
YES=0
LIST=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dev) use_dev ;;
    --from-host) FROM_HOST=1 ;;
    --storage)
      shift
      [ $# -gt 0 ] || die "--storage needs a file name"
      STORAGE="$1"
      ;;
    --yes) YES=1 ;;
    --list) LIST=1 ;;
    -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
    -*) die "unknown option $1 (see --help)" ;;
    *) ID="$1" ;;
  esac
  shift
done

check_docker
if [ "$LIST" = 1 ]; then
  compose exec -T jft-server jft-server backup list
  exit 0
fi
[[ "$ID" =~ ^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$ ]] || die "give the backup id (see ./restore.sh --list)"

if [ "$FROM_HOST" = 1 ]; then
  MANIFEST="backups/jft-backup-$ID.json"
  [ -f "$MANIFEST" ] || die "$MANIFEST not found"
  FILE="$(sed -n 's/.*"file_name": *"\([^"]*\)".*/\1/p' "$MANIFEST")"
  [ -f "backups/$FILE" ] || die "backups/$FILE not found"
  info "Copying $FILE into the jft_backups volume"
  compose up -d --wait postgres jft-server
  compose cp "backups/$FILE" "jft-server:/var/lib/jft/backups/$FILE"
  compose cp "$MANIFEST" "jft-server:/var/lib/jft/backups/jft-backup-$ID.json"
fi
if [ -n "$STORAGE" ]; then
  [ -f "backups/$STORAGE" ] || die "backups/$STORAGE not found"
fi

if [ "$YES" != 1 ]; then
  [ -t 0 ] || die "confirm with --yes when not running interactively"
  printf 'This replaces the whole database%s with backup %s.\n' "${STORAGE:+ and the storage volume}" "$ID"
  read -r -p "Type the backup id to continue: " CONFIRM
  [ "$CONFIRM" = "$ID" ] || die "not confirmed"
fi

info "Stopping jft-server and donut-sync"
compose stop donut-sync jft-server
info "Restoring the database"
compose run --rm --no-deps jft-server backup restore "$ID" --yes

if [ -n "$STORAGE" ]; then
  VOLUME="$(project_name)_seaweedfs_data"
  info "Restoring storage volume $VOLUME from backups/$STORAGE"
  compose stop seaweedfs
  docker run --rm -v "$VOLUME:/data" -v "$DEPLOY_DIR/backups:/backup:ro" alpine:3 \
    sh -c 'find /data -mindepth 1 -delete && tar -xzf "/backup/$1" -C /data' sh "$STORAGE"
fi

info "Starting the stack"
compose up -d --wait
"$DEPLOY_DIR/healthcheck.sh" "$([ "$COMPOSE_FILE" = docker-compose.yml ] && echo --dev || echo --prod)"
info "Restore of $ID finished. Sessions and API keys are those of the backup time."
