#!/usr/bin/env bash
# Installs the JFT Browser server stack on this host.
#
#   ./install.sh            production: Caddy with HTTPS for your domains
#   ./install.sh --dev      development: everything on 127.0.0.1, no TLS
#   ./install.sh --no-start only prepare .env and ./secrets/
#
# Non-interactive use: set JFT_DOMAIN, SYNC_DOMAIN, S3_DOMAIN, GRAFANA_DOMAIN,
# ACME_EMAIL, JFT_ADMIN_EMAIL and JFT_ADMIN_PASSWORD in the environment.
#
# Re-running is safe: existing .env values and secrets are kept.

# shellcheck source=lib.sh
source "$(dirname "$0")/lib.sh"

MODE="production"
START=1
for arg in "$@"; do
  case "$arg" in
    --dev) MODE="dev"; use_dev ;;
    --no-start) START=0 ;;
    -h | --help) sed -n '2,13p' "$0"; exit 0 ;;
    *) die "unknown option $arg (see --help)" ;;
  esac
done

need openssl "Install it with your package manager (e.g. apt install openssl)."
need awk "Install it with your package manager."
if [ "$START" = 1 ]; then
  check_docker
fi

# --- .env ---------------------------------------------------------------------
if [ ! -f .env ]; then
  cp .env.example .env
  chmod 600 .env
  info "Created .env from .env.example"
fi

ask() {
  local key="$1" prompt="$2" current
  current="$(get_env "$key")"
  if [ -n "${!key:-}" ]; then
    set_env "$key" "${!key}"
  elif [ "$MODE" = "dev" ]; then
    return
  elif [ -z "$current" ] || [[ "$current" == *example.com ]]; then
    [ -t 0 ] || die "$key is not set; set it in .env or the environment"
    local answer
    read -r -p "$prompt: " answer
    [ -n "$answer" ] || die "$key is required"
    set_env "$key" "$answer"
  fi
}

if [ "$MODE" = "production" ]; then
  ask JFT_DOMAIN "Domain of the API (e.g. api.example.org)"
  ask SYNC_DOMAIN "Domain of the sync server (e.g. sync.example.org)"
  ask S3_DOMAIN "Domain of the storage endpoint (e.g. s3.example.org)"
  ask GRAFANA_DOMAIN "Domain of Grafana (e.g. grafana.example.org)"
  ask ACME_EMAIL "E-mail for certificate notices"
else
  set_env JFT_DOMAIN localhost
  set_env SYNC_DOMAIN localhost
  set_env S3_DOMAIN localhost
  set_env GRAFANA_DOMAIN localhost
fi

# --- secrets ------------------------------------------------------------------
umask 077
mkdir -p secrets
chmod 700 secrets

generate() {
  local file="secrets/$1" bytes="$2"
  if [ ! -s "$file" ]; then
    openssl rand -hex "$bytes" >"$file"
    info "Generated $file"
  fi
}

generate postgres_password 24
generate jft_token_secret 32
generate sync_backend_key 32
generate s3_secret_access_key 32
generate grafana_admin_password 18
[ -f secrets/oidc_client_secret ] || : >secrets/oidc_client_secret

if [ ! -s secrets/database_url ]; then
  printf 'postgres://jft:%s@postgres:5432/jft\n' "$(cat secrets/postgres_password)" >secrets/database_url
fi

if [ -z "$(get_env S3_ACCESS_KEY_ID)" ]; then
  set_env S3_ACCESS_KEY_ID "jft$(openssl rand -hex 8)"
fi
S3_KEY_ID="$(get_env S3_ACCESS_KEY_ID)"
S3_SECRET="$(cat secrets/s3_secret_access_key)"
cat >secrets/seaweedfs_s3.json <<JSON
{
  "identities": [
    {
      "name": "donut-sync",
      "credentials": [{ "accessKey": "${S3_KEY_ID}", "secretKey": "${S3_SECRET}" }],
      "actions": ["Admin", "Read", "Write", "List", "Tagging"]
    }
  ]
}
JSON

# The sync token key pair: jft-server signs with the private half, donut-sync
# verifies with the public half (SYNC_JWT_PUBLIC_KEY, one line with \n).
if [ ! -s secrets/sync_jwt_private.pem ]; then
  openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out secrets/sync_jwt_private.pem 2>/dev/null
  info "Generated the sync token key pair"
fi
PUBLIC_KEY="$(openssl pkey -in secrets/sync_jwt_private.pem -pubout | awk 'BEGIN { ORS = "" } { if (NR > 1) printf "\\n"; print }')"
set_env SYNC_JWT_PUBLIC_KEY "$PUBLIC_KEY"

# Containers run as their own non-root users and read these files through
# bind mounts; the directory (mode 700) keeps other host users out.
chmod 644 secrets/*

info "Configuration ready: .env and secrets/ (back both up; see backup.sh --with-config)"
[ "$START" = 1 ] || exit 0

# --- start --------------------------------------------------------------------
info "Building and starting the stack (migrations run when jft-server starts)"
compose up -d --build --wait

# --- first Super Administrator ------------------------------------------------
ADMIN_EMAIL="${JFT_ADMIN_EMAIL:-}"
ADMIN_PASSWORD="${JFT_ADMIN_PASSWORD:-}"
if [ -z "$ADMIN_EMAIL" ] && [ -t 0 ]; then
  read -r -p "E-mail of the first Super Administrator (empty to skip): " ADMIN_EMAIL
fi
if [ -n "$ADMIN_EMAIL" ]; then
  if [ -z "$ADMIN_PASSWORD" ]; then
    [ -t 0 ] || die "set JFT_ADMIN_PASSWORD for a non-interactive install"
    read -r -s -p "Password (at least 12 characters): " ADMIN_PASSWORD
    echo
    read -r -s -p "Repeat the password: " REPEAT
    echo
    [ "$ADMIN_PASSWORD" = "$REPEAT" ] || die "the passwords differ"
  fi
  # The password goes through stdin, never the command line or the environment of the container.
  if printf '%s\n' "$ADMIN_PASSWORD" | compose exec -T jft-server jft-server create-admin --email "$ADMIN_EMAIL"; then
    info "Super Administrator $ADMIN_EMAIL created"
  else
    printf 'warning: the administrator was not created (does the account exist already?)\n' >&2
  fi
fi

if [ "$MODE" = "production" ]; then
  cat <<EOF

JFT server stack is running.
  API and Swagger UI:  https://$(get_env JFT_DOMAIN)/api/docs
  Admin panel:         https://$(get_env JFT_DOMAIN)/admin/
  Sync server:         https://$(get_env SYNC_DOMAIN)
  Storage endpoint:    https://$(get_env S3_DOMAIN)
  Grafana:             https://$(get_env GRAFANA_DOMAIN)  (user $(get_env GRAFANA_ADMIN_USER), password in secrets/grafana_admin_password)
Check it with ./healthcheck.sh; back it up with ./backup.sh.
EOF
else
  cat <<EOF

JFT development stack is running.
  API and Swagger UI:  http://127.0.0.1:8080/api/docs
  Admin panel:         cd ../jft-admin && pnpm install && pnpm dev  (http://127.0.0.1:5173/admin/)
  Sync server:         http://127.0.0.1:12342
  Storage endpoint:    http://127.0.0.1:8333
EOF
fi
