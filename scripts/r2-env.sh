# shellcheck shell=bash
# Sourced by the publish scripts. Loads .env when it exists, trims stray quotes
# and whitespace from the R2 settings, checks them, exports the AWS CLI
# credentials and sets R2_ENDPOINT. The caller sets REPO_ROOT.

if [[ -f "$REPO_ROOT/.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$REPO_ROOT/.env"
  set +a
fi

for var in R2_ACCESS_KEY_ID R2_SECRET_ACCESS_KEY R2_ENDPOINT_URL R2_BUCKET_NAME; do
  value="$(printf '%s' "${!var:-}" | tr -d '\r\n' | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/")"
  if [[ -z "$value" ]]; then
    echo "Error: $var is not set. Configure it in .env or export it." >&2
    exit 1
  fi
  printf -v "$var" '%s' "$value"
done
unset value

export AWS_ACCESS_KEY_ID="$R2_ACCESS_KEY_ID"
export AWS_SECRET_ACCESS_KEY="$R2_SECRET_ACCESS_KEY"
export AWS_DEFAULT_REGION="auto"
# aws-cli v2.23+ sends integrity checksums by default; R2 rejects them
# with `Unauthorized` on ListObjectsV2. Disable.
export AWS_REQUEST_CHECKSUM_CALCULATION="WHEN_REQUIRED"
export AWS_RESPONSE_CHECKSUM_VALIDATION="WHEN_REQUIRED"

R2_ENDPOINT="$R2_ENDPOINT_URL"
if [[ "$R2_ENDPOINT" != https://* ]]; then
  R2_ENDPOINT="https://$R2_ENDPOINT"
fi
