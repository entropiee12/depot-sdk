#!/usr/bin/env sh
# Pack and verify disposable distribution .dpk fixtures (libdepot, depot-cli, depot)
# in a temporary directory. Local-only helper: never uploads or publishes artifacts.
set -eu

OUT_DIR="${1:-}"
CLEANUP_OUT=0
if [ -z "$OUT_DIR" ]; then
    OUT_DIR="$(mktemp -d "${TMPDIR:-/tmp}/depot-dist-dpks.XXXXXX")"
    CLEANUP_OUT=1
fi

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

KEY_FILE="$(mktemp "${TMPDIR:-/tmp}/depot-dist-key.XXXXXX.json")"
cleanup() {
    rm -f "$KEY_FILE"
    if [ "$CLEANUP_OUT" -eq 1 ]; then
        rm -rf "$OUT_DIR"
    fi
}
trap cleanup EXIT

FIXTURES_DIR="${DEPOT_FIXTURES_DIR:-fixtures/distribution}"
mkdir -p "$OUT_DIR/packages" "$OUT_DIR/metadata"

for pkg in libdepot depot-cli depot; do
    SRC="$FIXTURES_DIR/$pkg"
    DPK="$OUT_DIR/packages/${pkg}.dpk"
    "$SDK_BIN" check "$SRC"
    "$SDK_BIN" pack "$SRC" --out "$DPK"
    "$SDK_BIN" check "$DPK"
done

"$SDK_BIN" index "$OUT_DIR/packages" --format json --out "$OUT_DIR/index.json"
"$SDK_BIN" keygen --out "$KEY_FILE" >/dev/null
DEPOT_SIGNING_KEY="$KEY_FILE" "$SDK_BIN" sign-repo "$OUT_DIR/packages" \
    --metadata-dir "$OUT_DIR/metadata" \
    --target-prefix packages \
    --meta-version 1 \
    --expires-days 30
"$SDK_BIN" verify-repo "$OUT_DIR/metadata" --targets-dir "$OUT_DIR"

echo "Built and verified distribution .dpk fixtures in $OUT_DIR"
