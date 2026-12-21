#!/usr/bin/env bash
# Checks the JFT server stack: every container running (and healthy where it
# has a health check), and the public endpoints answering.
#
#   ./healthcheck.sh          production (checks https://<domains>)
#   ./healthcheck.sh --dev    development (checks http://127.0.0.1)
#
# Exit status 0 when everything is up, 1 otherwise; suitable for cron or a
# monitoring agent.

# shellcheck source=lib.sh
source "$(dirname "$0")/lib.sh"

for arg in "$@"; do
  case "$arg" in
    --dev) use_dev ;;
    --prod) ;;
    -h | --help) sed -n '2,10p' "$0"; exit 0 ;;
    *) die "unknown option $arg (see --help)" ;;
  esac
done
need curl "Install curl."
check_docker

FAILED=0
fail() {
  printf 'FAIL %s\n' "$*"
  FAILED=1
}
ok() {
  printf 'ok   %s\n' "$*"
}

while read -r service state health; do
  [ -n "$service" ] || continue
  if [ "$state" != "running" ]; then
    fail "$service is $state"
  elif [ -n "$health" ] && [ "$health" != "healthy" ]; then
    fail "$service is $health"
  else
    ok "$service ${health:-running}"
  fi
done < <(compose ps --all --format '{{.Service}} {{.State}} {{.Health}}')

probe() {
  local url="$1"
  if curl -fsS --max-time 10 -o /dev/null "$url"; then
    ok "$url"
  else
    fail "$url"
  fi
}

if [ "$COMPOSE_FILE" = "docker-compose.yml" ]; then
  probe "http://127.0.0.1:8080/api/v1/ready"
  probe "http://127.0.0.1:12342/readyz"
else
  probe "https://$(get_env JFT_DOMAIN)/api/v1/ready"
  probe "https://$(get_env JFT_DOMAIN)/admin/"
  probe "https://$(get_env SYNC_DOMAIN)/health"
  probe "https://$(get_env GRAFANA_DOMAIN)/api/health"
  # The internal endpoints must not be reachable from outside.
  code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 10 "https://$(get_env JFT_DOMAIN)/metrics" || true)"
  if [ "$code" = "404" ]; then ok "/metrics is not public"; else fail "/metrics answered $code from outside"; fi
fi

exit "$FAILED"
