#!/usr/bin/env bash
# Update rcontact-sync-server to the latest GitHub release.
#
#  1. Asks the GitHub API for the latest (published, non-draft) release.
#  2. Downloads rcontact-sync-server-linux-x86_64 and SHA256SUMS.txt.
#  3. Verifies the SHA-256 checksum.
#  4. Atomically swaps /usr/local/bin/rcontact-sync-server (keeps the old one).
#  5. Restarts the service and checks http://127.0.0.1:8787/health.
#  6. Rolls back to the previous binary automatically if the check fails.
#
# Usage: rcontact-sync-update.sh [--force] [--dry-run]
# Environment overrides: RCONTACT_REPO, RCONTACT_BIN, RCONTACT_SERVICE,
#   RCONTACT_HEALTH_URL, RCONTACT_ASSET, RCONTACT_API_URL.
set -euo pipefail

REPO="${RCONTACT_REPO:-mjoconr/rContact}"
BIN="${RCONTACT_BIN:-/usr/local/bin/rcontact-sync-server}"
SERVICE="${RCONTACT_SERVICE:-rcontact-sync-server.service}"
HEALTH_URL="${RCONTACT_HEALTH_URL:-http://127.0.0.1:8787/health}"
ASSET="${RCONTACT_ASSET:-rcontact-sync-server-linux-x86_64}"
API="${RCONTACT_API_URL:-https://api.github.com/repos/${REPO}/releases/latest}"

FORCE=0
DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    --force) FORCE=1 ;;
    --dry-run) DRY_RUN=1 ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

log() { echo "rcontact-sync-update: $*"; }
die() { log "ERROR: $*" >&2; exit 1; }

for tool in curl sha256sum systemctl install mktemp; do
  command -v "$tool" >/dev/null 2>&1 || die "missing required tool: $tool"
done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

log "checking ${API}"
curl -fsSL --retry 3 --max-time 60 \
  -H "Accept: application/vnd.github+json" \
  -H "User-Agent: rcontact-sync-update" \
  "$API" -o "$WORK/release.json" || die "could not reach the GitHub API"

# Minimal JSON extraction without jq (jq is used when available).
if command -v jq >/dev/null 2>&1; then
  TAG="$(jq -r '.tag_name' "$WORK/release.json")"
  BIN_URL="$(jq -r --arg n "$ASSET" '.assets[] | select(.name == $n) | .browser_download_url' "$WORK/release.json")"
  SUMS_URL="$(jq -r '.assets[] | select(.name == "SHA256SUMS.txt") | .browser_download_url' "$WORK/release.json")"
else
  TAG="$(grep -o '"tag_name": *"[^"]*"' "$WORK/release.json" | head -1 | sed 's/.*"\([^"]*\)"$/\1/')"
  BIN_URL="$(grep -o '"browser_download_url": *"[^"]*/'"$ASSET"'"' "$WORK/release.json" | head -1 | sed 's/.*"\(https[^"]*\)"$/\1/')"
  SUMS_URL="$(grep -o '"browser_download_url": *"[^"]*/SHA256SUMS.txt"' "$WORK/release.json" | head -1 | sed 's/.*"\(https[^"]*\)"$/\1/')"
fi
[ -n "$TAG" ] && [ "$TAG" != "null" ] || die "no release tag found"
[ -n "$BIN_URL" ] || die "release $TAG has no asset named $ASSET"
[ -n "$SUMS_URL" ] || die "release $TAG has no SHA256SUMS.txt"
WANT="${TAG#v}"

CURRENT=""
if [ -x "$BIN" ]; then
  CURRENT="$("$BIN" --version 2>/dev/null | awk '{print $NF}' || true)"
fi
log "installed: ${CURRENT:-none}, latest: ${WANT}"
if [ "$FORCE" -eq 0 ] && [ "$CURRENT" = "$WANT" ]; then
  log "already up to date"
  exit 0
fi

log "downloading $ASSET ($TAG)"
curl -fsSL --retry 3 --max-time 300 "$BIN_URL" -o "$WORK/$ASSET" || die "download failed"
curl -fsSL --retry 3 --max-time 60 "$SUMS_URL" -o "$WORK/SHA256SUMS.txt" || die "checksum download failed"

( cd "$WORK" && grep -E "[[:space:]]\*?${ASSET}\$" SHA256SUMS.txt > expected.txt ) \
  || die "SHA256SUMS.txt has no entry for $ASSET"
( cd "$WORK" && sha256sum -c expected.txt >/dev/null ) || die "checksum mismatch — refusing to install"
log "checksum OK"
chmod 0755 "$WORK/$ASSET"
"$WORK/$ASSET" --version >/dev/null 2>&1 || die "downloaded binary does not run on this machine"

if [ "$DRY_RUN" -eq 1 ]; then
  log "dry run: would install $TAG to $BIN and restart $SERVICE"
  exit 0
fi

health_ok() {
  for _ in $(seq 1 15); do
    if curl -fsS --max-time 3 "$HEALTH_URL" 2>/dev/null | grep -q '"ok"'; then
      return 0
    fi
    sleep 2
  done
  return 1
}

PREV="${BIN}.previous"
if [ -e "$BIN" ]; then
  cp -p "$BIN" "$PREV"
fi
# Atomic swap: write next to the target, then rename over it.
install -m 0755 "$WORK/$ASSET" "${BIN}.new"
mv -f "${BIN}.new" "$BIN"
log "installed $TAG, restarting $SERVICE"
systemctl restart "$SERVICE" || true

if health_ok; then
  log "health check passed — now running $TAG"
  exit 0
fi

log "health check FAILED after update"
if [ -e "$PREV" ]; then
  log "rolling back to the previous binary"
  install -m 0755 "$PREV" "${BIN}.new"
  mv -f "${BIN}.new" "$BIN"
  systemctl restart "$SERVICE" || true
  if health_ok; then
    log "rollback succeeded; still on ${CURRENT:-previous version}"
  else
    log "rollback did not restore health — check: journalctl -u $SERVICE"
  fi
fi
exit 1
