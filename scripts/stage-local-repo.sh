#!/usr/bin/env sh
# Stage a reproducible, TUF-signed local repository from a package directory.
# Local-only helper: never uploads or publishes artifacts publicly.
set -eu

if [ "$#" -lt 2 ]; then
    echo "usage: $0 <package-dir> <output-repo-dir> [meta-version]" >&2
    exit 1
fi

PKG_DIR="$1"
REPO_DIR="$2"
META_VERSION="${3:-1}"
SDK_BIN="${DEPOT_SDK_BIN:-depot-sdk}"

if ! command -v "$SDK_BIN" >/dev/null 2>&1; then
    if [ -x "./target/debug/depot-sdk" ]; then
        SDK_BIN="./target/debug/depot-sdk"
    elif [ -x "./target/release/depot-sdk" ]; then
        SDK_BIN="./target/release/depot-sdk"
    else
        echo "error: depot-sdk binary not found (set DEPOT_SDK_BIN or run cargo build)" >&2
        exit 1
    fi
fi

KEY_FILE="${DEPOT_SIGNING_KEY:-}"
TMP_KEY=""
cleanup() {
    if [ -n "$TMP_KEY" ] && [ -f "$TMP_KEY" ]; then
        rm -f "$TMP_KEY"
    fi
}
trap cleanup EXIT

if [ -z "$KEY_FILE" ]; then
    TMP_KEY="$(mktemp "${TMPDIR:-/tmp}/depot-local-key.XXXXXX.json")"
    "$SDK_BIN" keygen --out "$TMP_KEY" >/dev/null
    KEY_FILE="$TMP_KEY"
fi

mkdir -p "$REPO_DIR/packages" "$REPO_DIR/metadata"

"$SDK_BIN" check "$PKG_DIR"
PKG_NAME="$(basename "$PKG_DIR")"
"$SDK_BIN" pack "$PKG_DIR" --out "$REPO_DIR/packages/${PKG_NAME}.dpk"
"$SDK_BIN" index "$REPO_DIR/packages" --format json --out "$REPO_DIR/index.json"

DEPOT_SIGNING_KEY="$KEY_FILE" "$SDK_BIN" sign-repo "$REPO_DIR/packages" \
    --metadata-dir "$REPO_DIR/metadata" \
    --target-prefix packages \
    --meta-version "$META_VERSION" \
    --expires-days 30

"$SDK_BIN" verify-repo "$REPO_DIR/metadata" --targets-dir "$REPO_DIR"
echo "Staged local repository at $REPO_DIR"
