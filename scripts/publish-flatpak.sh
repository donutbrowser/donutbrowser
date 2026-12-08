#!/usr/bin/env bash
# Adds a release's Flatpak bundle to the signed OSTree repository served at
# https://repo.donutbrowser.com/flatpak/ (R2), and publishes the .flatpakref
# and .flatpakrepo that point to it. Linux only: CI runs it after each stable
# release (publish-repos.yml); on macOS run it in Docker.
#
#   publish-flatpak.sh <tag>
#
# Needs flatpak, ostree, gpg, curl and the AWS CLI, the R2 settings of
# r2-env.sh, and FLATPAK_GPG_PRIVATE_KEY: base64 of the armored secret key of
# packaging/flatpak/repo-signing-key.asc.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/r2-env.sh
source "$REPO_ROOT/scripts/r2-env.sh"

APP_ID="com.donutbrowser.DonutBrowser"
REF="app/$APP_ID/x86_64/master"
BASE_URL="https://repo.donutbrowser.com/flatpak"
DEST="s3://${R2_BUCKET_NAME}/flatpak"
PUBLIC_KEY="$REPO_ROOT/packaging/flatpak/repo-signing-key.asc"
# Older commits kept besides the newest, so a client that read the previous
# summary still finds its objects. Older ones are pruned to keep the repo small.
KEEP_PARENTS=2

die() {
  echo "Error: $*" >&2
  exit 1
}

TAG="${1:-}"
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "usage: publish-flatpak.sh vX.Y.Z"
VERSION="${TAG#v}"
[[ -n "${FLATPAK_GPG_PRIVATE_KEY:-}" ]] || die "FLATPAK_GPG_PRIVATE_KEY is not set."
for cmd in flatpak ostree gpg curl aws; do
  command -v "$cmd" >/dev/null || die "$cmd is not installed."
done

WORK_DIR="$(mktemp -d)"
export GNUPGHOME="$WORK_DIR/gnupg"
cleanup() {
  gpgconf --kill gpg-agent 2>/dev/null || true
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

s3() {
  aws s3 "$@" --endpoint-url "$R2_ENDPOINT" --only-show-errors
}

echo "==> Loading the signing key"
mkdir -m 700 "$GNUPGHOME"
printf '%s' "$FLATPAK_GPG_PRIVATE_KEY" | base64 -d | gpg --batch --quiet --import
KEY_ID="$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^fpr/ && !found { print $10; found = 1 }')"
expected="$(gpg --batch --with-colons --show-keys "$PUBLIC_KEY" | awk -F: '/^fpr/ && !found { print $10; found = 1 }')"
[[ "$KEY_ID" == "$expected" ]] || die "FLATPAK_GPG_PRIVATE_KEY is not the key in packaging/flatpak/repo-signing-key.asc."
gpg --batch --export "$KEY_ID" >"$WORK_DIR/key.gpg"
SIGN=(--gpg-sign="$KEY_ID" --gpg-homedir="$GNUPGHOME")

echo "==> Downloading Donut_${VERSION}_x86_64.flatpak"
curl -fsSL --retry 5 -o "$WORK_DIR/bundle.flatpak" \
  "https://github.com/donutbrowser/donutbrowser/releases/download/$TAG/Donut_${VERSION}_x86_64.flatpak"

echo "==> Downloading the repository"
REPO="$WORK_DIR/repo"
mkdir -p "$REPO"
s3 sync "$DEST/repo" "$REPO"
ostree init --repo="$REPO" --mode=archive-z2
# R2 keeps no empty directories, and ostree needs these.
mkdir -p "$REPO"/refs/{heads,mirrors,remotes} "$REPO"/{extensions,objects,state,tmp}

if ostree rev-parse --repo="$REPO" "$REF" >/dev/null 2>&1; then
  metainfo="$(ostree cat --repo="$REPO" "$REF" "/files/share/metainfo/$APP_ID.metainfo.xml")"
  published="$(sed -n '/<release version=/{s/.*<release version="\([^"]*\)".*/\1/p;q;}' <<<"$metainfo")"
  echo "  The repository has $published."
  if [[ "$(printf '%s\n%s\n' "$published" "$VERSION" | sort -V | head -n 1)" != "$published" ]]; then
    die "$VERSION is older than the published $published."
  fi
fi

echo "==> Committing $VERSION"
ostree init --repo="$WORK_DIR/bundle-repo" --mode=archive-z2
flatpak build-import-bundle --no-update-summary "$WORK_DIR/bundle-repo" "$WORK_DIR/bundle.flatpak"
# A new signed commit whose parent is the published one, so clients get a
# delta from the previous release. Same content as the published commit: no
# new commit.
flatpak build-commit-from "${SIGN[@]}" --no-update-summary \
  --src-repo="$WORK_DIR/bundle-repo" --subject="Donut Browser $VERSION" "$REPO" "$REF"
flatpak build-update-repo "${SIGN[@]}" --gpg-import="$WORK_DIR/key.gpg" \
  --title="Donut Browser" --homepage="https://donutbrowser.com" --default-branch=master \
  --generate-static-deltas --prune --prune-depth="$KEEP_PARENTS" "$REPO"
HEAD="$(ostree rev-parse --repo="$REPO" "$REF")"

GPG_KEY="$(base64 -w0 "$WORK_DIR/key.gpg")"
cat >"$WORK_DIR/$APP_ID.flatpakref" <<EOF
[Flatpak Ref]
Name=$APP_ID
Branch=master
Title=Donut Browser
Url=$BASE_URL/repo/
SuggestRemoteName=donut
Homepage=https://donutbrowser.com
RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo
IsRuntime=false
GPGKey=$GPG_KEY
EOF
cat >"$WORK_DIR/donut.flatpakrepo" <<EOF
[Flatpak Repo]
Title=Donut Browser
Url=$BASE_URL/repo/
Homepage=https://donutbrowser.com
Comment=Donut Browser, the open source anti-detect browser
DefaultBranch=master
GPGKey=$GPG_KEY
EOF

# Objects and deltas go up first, then the refs and summaries that name them,
# and only then are pruned files deleted, so a client never reads a summary
# whose objects are missing.
echo "==> Uploading the repository"
s3 sync "$REPO/objects" "$DEST/repo/objects" --size-only
s3 sync "$REPO/deltas" "$DEST/repo/deltas" --size-only
s3 sync "$REPO" "$DEST/repo" --delete --cache-control no-cache \
  --exclude 'objects/*' --exclude 'deltas/*' --exclude 'tmp/*' --exclude 'state/*' --exclude '.lock'
s3 sync "$REPO/objects" "$DEST/repo/objects" --size-only --delete
s3 sync "$REPO/deltas" "$DEST/repo/deltas" --size-only --delete
s3 cp "$WORK_DIR/$APP_ID.flatpakref" "$DEST/$APP_ID.flatpakref" \
  --content-type application/vnd.flatpak.ref --cache-control no-cache
s3 cp "$WORK_DIR/donut.flatpakrepo" "$DEST/donut.flatpakrepo" \
  --content-type application/vnd.flatpak.repo --cache-control no-cache

echo "==> Checking what clients see"
export FLATPAK_USER_DIR="$WORK_DIR/flatpak-user"
flatpak remote-add --user --from donut "$BASE_URL/donut.flatpakrepo"
served="$(flatpak remote-info --user --arch=x86_64 --show-commit donut "$APP_ID")"
[[ "$served" == "$HEAD" ]] || die "$BASE_URL serves commit $served, not $HEAD."
flatpak remote-info --user --arch=x86_64 donut "$APP_ID"
echo "Repository size: $(du -sh "$REPO" | cut -f1)"

echo ""
echo "Done: Donut Browser $VERSION is in the Flatpak repository."
echo "  flatpak install --user $BASE_URL/$APP_ID.flatpakref"
