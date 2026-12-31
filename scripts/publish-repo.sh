#!/usr/bin/env bash
# Adds a release to the APT and RPM repositories at https://repo.donutbrowser.com
# (R2) and signs both. Linux only: CI runs it after each stable release
# (publish-repos.yml); on macOS run it in Docker.
#
#   publish-repo.sh [tag] [--no-upload DIR]
#
# --no-upload builds and signs the repositories in DIR from the packages in
# DIR/packages, and touches neither GitHub nor R2.
#
# Needs FLATPAK_GPG_PRIVATE_KEY, the key that signs every Donut repository:
# base64 of the armored secret key of packaging/flatpak/repo-signing-key.asc.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK_DIR="$(mktemp -d)"
export GNUPGHOME="$WORK_DIR/gnupg"
cleanup() {
  gpgconf --kill gpg-agent 2>/dev/null || true
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

GITHUB_REPO="donutbrowser/donutbrowser"
PUBLIC_KEY="$REPO_ROOT/packaging/flatpak/repo-signing-key.asc"

LOCAL_DIR=""
if [[ "${2:-}" == "--no-upload" ]]; then
  LOCAL_DIR="$(cd "${3:?--no-upload needs a folder}" && pwd)"
else
  # shellcheck source=scripts/r2-env.sh
  source "$REPO_ROOT/scripts/r2-env.sh"
fi
[[ -n "${FLATPAK_GPG_PRIVATE_KEY:-}" ]] || {
  echo "Error: FLATPAK_GPG_PRIVATE_KEY is not set." >&2
  exit 1
}

# Determine version tag
if [[ $# -ge 1 ]]; then
  TAG="$1"
else
  echo "Fetching latest release tag..."
  TAG=$(gh release view --repo "$GITHUB_REPO" --json tagName -q .tagName)
  echo "Latest release: $TAG"
fi

VERSION="${TAG#v}"
echo "Publishing repositories for version $VERSION"

# Check required tools
required=(dpkg-scanpackages gzip createrepo_c gpg rpmsign)
[[ -n "$LOCAL_DIR" ]] || required+=(aws gh)
for cmd in "${required[@]}"; do
  if ! command -v "$cmd" &>/dev/null; then
    echo "Error: $cmd is not installed."
    case "$cmd" in
      dpkg-scanpackages) echo "  Install with: sudo apt-get install dpkg-dev" ;;
      createrepo_c) echo "  Install with: sudo apt-get install createrepo-c" ;;
      rpmsign) echo "  Install with: sudo apt-get install rpm" ;;
      aws) echo "  Install with: pip install awscli" ;;
      gh) echo "  Install with: https://cli.github.com/" ;;
    esac
    exit 1
  fi
done

PACKAGES_DIR="${LOCAL_DIR:-$WORK_DIR}/packages"
REPO_DIR="${LOCAL_DIR:-$WORK_DIR}/repo"
mkdir -p "$PACKAGES_DIR" "$REPO_DIR"

echo "==> Loading the signing key"
mkdir -m 700 "$GNUPGHOME"
printf '%s' "$FLATPAK_GPG_PRIVATE_KEY" | base64 -d | gpg --batch --quiet --import
fingerprint() { awk -F: '/^fpr/ && !found { print $10; found = 1 }'; }
KEY_ID="$(gpg --batch --with-colons --list-secret-keys | fingerprint)"
if [[ -z "$LOCAL_DIR" && "$KEY_ID" != "$(gpg --batch --with-colons --show-keys "$PUBLIC_KEY" | fingerprint)" ]]; then
  echo "Error: FLATPAK_GPG_PRIVATE_KEY is not the key in packaging/flatpak/repo-signing-key.asc." >&2
  exit 1
fi
gpg --batch --armor --export "$KEY_ID" > "$REPO_DIR/donut.asc"

# ---------------------------------------------------------------------------
# Download .deb and .rpm from GitHub release
# ---------------------------------------------------------------------------
echo ""
if [[ -z "$LOCAL_DIR" ]]; then
  echo "==> Downloading packages from GitHub release $TAG..."
  gh release download "$TAG" --repo "$GITHUB_REPO" --pattern "*.deb" --pattern "*.rpm" --dir "$PACKAGES_DIR"
fi

echo "Downloaded:"
ls -lh "$PACKAGES_DIR/"

# ---------------------------------------------------------------------------
# DEB repository
# ---------------------------------------------------------------------------
echo ""
echo "==> Building DEB repository..."

DEB_DIR="$REPO_DIR/deb"
mkdir -p "$DEB_DIR/pool/main"
mkdir -p "$DEB_DIR/dists/stable/main/binary-amd64"
mkdir -p "$DEB_DIR/dists/stable/main/binary-arm64"

# Pull existing pool from R2 (incremental)
if [[ -z "$LOCAL_DIR" ]]; then
  echo "  Syncing existing DEB pool from R2..."
  aws s3 sync "s3://${R2_BUCKET_NAME}/deb/pool" "$DEB_DIR/pool" \
    --endpoint-url "$R2_ENDPOINT" 2>/dev/null || true
fi

# Copy new .deb files into pool
for deb in "$PACKAGES_DIR"/*.deb; do
  [[ -f "$deb" ]] || continue
  cp "$deb" "$DEB_DIR/pool/main/"
done

# Generate Packages and Packages.gz for each arch
for arch in amd64 arm64; do
  echo "  Generating Packages for $arch..."
  BINARY_DIR="$DEB_DIR/dists/stable/main/binary-${arch}"

  # dpkg-scanpackages needs to run from the repo root
  # and needs paths relative to that root.
  # -m / --multiversion keeps every version present in the pool in the index
  # (without it only the newest is listed, making older releases uninstallable
  # via apt — createrepo_c already keeps all versions for the RPM repo).
  (cd "$DEB_DIR" && dpkg-scanpackages -m --arch "$arch" pool/main) \
    > "$BINARY_DIR/Packages"

  gzip -9c "$BINARY_DIR/Packages" > "$BINARY_DIR/Packages.gz"

  echo "    $(grep -c '^Package:' "$BINARY_DIR/Packages" 2>/dev/null || echo 0) package(s)"
done

# Generate Release file
echo "  Generating Release file..."
{
  echo "Origin: Donut Browser"
  echo "Label: Donut Browser"
  echo "Suite: stable"
  echo "Codename: stable"
  echo "Architectures: amd64 arm64"
  echo "Components: main"
  echo "Date: $(date -u '+%a, %d %b %Y %H:%M:%S UTC')"
  echo "MD5Sum:"
  for arch in amd64 arm64; do
    for file in "main/binary-${arch}/Packages" "main/binary-${arch}/Packages.gz"; do
      filepath="$DEB_DIR/dists/stable/$file"
      if [[ -f "$filepath" ]]; then
        size=$(wc -c < "$filepath")
        md5=$(md5sum "$filepath" | awk '{print $1}')
        printf " %s %8d %s\n" "$md5" "$size" "$file"
      fi
    done
  done
  echo "SHA256:"
  for arch in amd64 arm64; do
    for file in "main/binary-${arch}/Packages" "main/binary-${arch}/Packages.gz"; do
      filepath="$DEB_DIR/dists/stable/$file"
      if [[ -f "$filepath" ]]; then
        size=$(wc -c < "$filepath")
        sha256=$(sha256sum "$filepath" | awk '{print $1}')
        printf " %s %8d %s\n" "$sha256" "$size" "$file"
      fi
    done
  done
} > "$DEB_DIR/dists/stable/Release"

gpg --batch --yes --local-user "$KEY_ID" --clearsign --output "$DEB_DIR/dists/stable/InRelease" "$DEB_DIR/dists/stable/Release"
gpg --batch --yes --local-user "$KEY_ID" --armor --detach-sign --output "$DEB_DIR/dists/stable/Release.gpg" "$DEB_DIR/dists/stable/Release"
echo "  DEB Release file created and signed."

# ---------------------------------------------------------------------------
# RPM repository
# ---------------------------------------------------------------------------
echo ""
echo "==> Building RPM repository..."

RPM_DIR="$REPO_DIR/rpm"
mkdir -p "$RPM_DIR/x86_64"
mkdir -p "$RPM_DIR/aarch64"

# Pull existing RPMs from R2 (incremental)
if [[ -z "$LOCAL_DIR" ]]; then
  echo "  Syncing existing RPM packages from R2..."
  aws s3 sync "s3://${R2_BUCKET_NAME}/rpm/x86_64" "$RPM_DIR/x86_64" \
    --endpoint-url "$R2_ENDPOINT" --exclude "repodata/*" 2>/dev/null || true
  aws s3 sync "s3://${R2_BUCKET_NAME}/rpm/aarch64" "$RPM_DIR/aarch64" \
    --endpoint-url "$R2_ENDPOINT" --exclude "repodata/*" 2>/dev/null || true
fi

# Copy new .rpm files into arch directories
for rpm in "$PACKAGES_DIR"/*.rpm; do
  [[ -f "$rpm" ]] || continue
  filename=$(basename "$rpm")
  if [[ "$filename" == *x86_64* ]]; then
    cp "$rpm" "$RPM_DIR/x86_64/"
  elif [[ "$filename" == *aarch64* ]]; then
    cp "$rpm" "$RPM_DIR/aarch64/"
  fi
done

# Sign every package that has no signature yet, also those of older releases.
# A signed file differs from the one on GitHub, so SHA256SUMS.txt does not list
# it. The repository metadata does.
echo "  Signing RPM packages..."
for rpm in "$RPM_DIR"/*/*.rpm; do
  [[ -f "$rpm" ]] || continue
  if [[ "$(rpm -qp --nosignature --qf '%{RSAHEADER}%{DSAHEADER}' "$rpm" 2>/dev/null)" == "(none)(none)" ]]; then
    # Debian's rpm looks for gpg in another place than Debian's gnupg puts it.
    rpmsign --define "_gpg_name $KEY_ID" --define "__gpg $(command -v gpg)" --addsign "$rpm" > /dev/null
  fi
done

# Generate repodata using createrepo_c
# We point createrepo_c at the top-level rpm dir so it indexes all subdirs
echo "  Generating RPM repodata..."
createrepo_c --update "$RPM_DIR"
gpg --batch --yes --local-user "$KEY_ID" --armor --detach-sign --output "$RPM_DIR/repodata/repomd.xml.asc" "$RPM_DIR/repodata/repomd.xml"
cp "$REPO_DIR/donut.asc" "$RPM_DIR/repodata/repomd.xml.key"

echo "  RPM repodata created and signed."

if [[ -n "$LOCAL_DIR" ]]; then
  echo "The repositories are in $REPO_DIR. Nothing was uploaded."
  exit 0
fi

# ---------------------------------------------------------------------------
# Upload to R2
# ---------------------------------------------------------------------------
echo ""
echo "==> Uploading the public key to R2..."
aws s3 cp "$REPO_DIR/donut.asc" "s3://${R2_BUCKET_NAME}/donut.asc" \
  --endpoint-url "$R2_ENDPOINT" --content-type application/pgp-keys --cache-control no-cache

# The index names its packages, so the packages go up first.
echo "==> Uploading DEB repository to R2..."
aws s3 sync "$DEB_DIR/pool" "s3://${R2_BUCKET_NAME}/deb/pool" \
  --endpoint-url "$R2_ENDPOINT"
aws s3 sync "$DEB_DIR/dists" "s3://${R2_BUCKET_NAME}/deb/dists" \
  --endpoint-url "$R2_ENDPOINT" --delete

echo "==> Uploading RPM repository to R2..."
aws s3 sync "$RPM_DIR" "s3://${R2_BUCKET_NAME}/rpm" \
  --endpoint-url "$R2_ENDPOINT"

# ---------------------------------------------------------------------------
# Verify
# ---------------------------------------------------------------------------
echo ""
echo "==> Verifying upload..."
echo "DEB dists/stable/:"
aws s3 ls "s3://${R2_BUCKET_NAME}/deb/dists/stable/" \
  --endpoint-url "$R2_ENDPOINT" 2>/dev/null || echo "  (empty or not accessible)"
echo "DEB pool/main/:"
aws s3 ls "s3://${R2_BUCKET_NAME}/deb/pool/main/" \
  --endpoint-url "$R2_ENDPOINT" 2>/dev/null || echo "  (empty or not accessible)"
echo "RPM repodata/:"
aws s3 ls "s3://${R2_BUCKET_NAME}/rpm/repodata/" \
  --endpoint-url "$R2_ENDPOINT" 2>/dev/null || echo "  (empty or not accessible)"

echo ""
echo "Done! Repository published for $TAG"
echo ""
echo "Users install it with: curl -fsSL https://donutbrowser.com/install.sh | sh"
