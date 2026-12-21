#!/usr/bin/env bash
# Backs up the JFT server stack.
#
#   ./backup.sh                  database dump (pg_dump -Fc) into the jft_backups
#                                volume, copied to ./backups/ on the host
#   ./backup.sh --with-storage   also archives the SeaweedFS volume (synced
#                                profiles); SeaweedFS is paused while it is read
#   ./backup.sh --with-config    also archives .env and secrets/ (keep it safe:
#                                it holds every key of the installation)
#   ./backup.sh --dev            the development stack
#
# BACKUP_KEEP (default 14) is how many database dumps to keep, on the host and
# in the volume. Run it from cron, e.g. `15 3 * * * /opt/jft/deploy/backup.sh`.

# shellcheck source=lib.sh
source "$(dirname "$0")/lib.sh"

WITH_STORAGE=0
WITH_CONFIG=0
for arg in "$@"; do
  case "$arg" in
    --dev) use_dev ;;
    --with-storage) WITH_STORAGE=1 ;;
    --with-config) WITH_CONFIG=1 ;;
    -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
    *) die "unknown option $arg (see --help)" ;;
  esac
done
KEEP="${BACKUP_KEEP:-14}"
[[ "$KEEP" =~ ^[0-9]+$ ]] && [ "$KEEP" -ge 1 ] || die "BACKUP_KEEP must be a positive number"

check_docker
mkdir -p backups
chmod 700 backups
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"

info "Dumping the database"
MANIFEST="$(compose exec -T jft-server jft-server backup create)"
FILE="$(printf '%s' "$MANIFEST" | sed -n 's/.*"file_name": *"\([^"]*\)".*/\1/p')"
ID="$(printf '%s' "$MANIFEST" | sed -n 's/.*"id": *"\([^"]*\)".*/\1/p' | head -n 1)"
[ -n "$FILE" ] && [ -n "$ID" ] || die "unexpected answer from jft-server backup create: $MANIFEST"
compose cp "jft-server:/var/lib/jft/backups/$FILE" "backups/$FILE"
compose cp "jft-server:/var/lib/jft/backups/jft-backup-$ID.json" "backups/jft-backup-$ID.json"
EXPECTED="$(printf '%s' "$MANIFEST" | sed -n 's/.*"sha256": *"\([0-9a-f]*\)".*/\1/p')"
if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "backups/$FILE" | cut -d' ' -f1)"
else
  ACTUAL="$(shasum -a 256 "backups/$FILE" | cut -d' ' -f1)"
fi
[ "$EXPECTED" = "$ACTUAL" ] || die "the copy of $FILE does not match its SHA-256"
info "Database backup $ID -> backups/$FILE (sha256 $ACTUAL)"

if [ "$WITH_STORAGE" = 1 ]; then
  VOLUME="$(project_name)_seaweedfs_data"
  ARCHIVE="seaweedfs-$STAMP.tar.gz"
  info "Archiving storage volume $VOLUME (SeaweedFS paused)"
  compose pause seaweedfs
  trap 'compose unpause seaweedfs >/dev/null 2>&1 || true' EXIT
  docker run --rm -v "$VOLUME:/data:ro" -v "$DEPLOY_DIR/backups:/backup" alpine:3 \
    tar -czf "/backup/$ARCHIVE" -C /data .
  compose unpause seaweedfs
  trap - EXIT
  info "Storage backup -> backups/$ARCHIVE"
fi

if [ "$WITH_CONFIG" = 1 ]; then
  ARCHIVE="config-$STAMP.tar.gz"
  tar -czf "backups/$ARCHIVE" .env secrets
  chmod 600 "backups/$ARCHIVE"
  info "Configuration backup -> backups/$ARCHIVE (contains secrets)"
fi

# Retention: the newest $KEEP backups stay, in the volume and on the host.
compose exec -T jft-server jft-server backup prune --keep "$KEEP"
# shellcheck disable=SC2012 # names are ours: jft-backup-<time>-<uuid>.dump
ls -1t backups/jft-backup-*.dump 2>/dev/null | tail -n +"$((KEEP + 1))" | while read -r old; do
  base="$(basename "$old" .dump)"
  rm -f "$old" "backups/jft-backup-${base#jft-backup-*Z-}.json"
done
info "Done. Copy ./backups/ off this host as well."
