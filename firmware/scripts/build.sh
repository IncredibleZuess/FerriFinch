#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C
target=xtensa-esp32s3-none-elf
export CARGO_TARGET_DIR="$PWD/target"
elf="$CARGO_TARGET_DIR/$target/release/finch-boot"

if [[ $(rustc +esp --version) != *"(1.100.0.0)" ||
      $(xtensa-esp-elf-gcc --version) != *"esp-16.1.0_20260609"* ]]; then
    echo "Expected Xtensa Rust 1.100.0.0 and GCC 16.1.0. See firmware/README.md." >&2
    exit 1
fi

# Keep the ESP app descriptor independent of wall time.
export SOURCE_DATE_EPOCH=0
FINCH_BUILD_ID=$(cargo +esp metadata --format-version 1 --locked --filter-platform "$target" |
    python3 scripts/build_id.py)
export FINCH_BUILD_ID
echo "FerriFinch build $FINCH_BUILD_ID"

# Cargo 1.100 hashes absolute paths for dependencies outside the manifest
# directory, even with trim-paths. Keep local crates under one build root.
stage="$CARGO_TARGET_DIR/source"
mkdir -p "$stage"
ln -sfn "$PWD"/{Cargo.lock,boot.x,src} "$PWD/../crates" "$stage/"
sed 's|\.\./crates/|crates/|g' Cargo.toml > "$stage/Cargo.toml"

cargo +esp rustc --manifest-path "$stage/Cargo.toml" --bin finch-boot --locked --release \
    --target "$target" -Zbuild-std=core,alloc -Ztrim-paths --config 'profile.release.trim-paths="all"' \
    -- -C link-arg=-Wl,-Map=../finch-boot.map

xtensa-esp-elf-readelf -hlW "$elf"
xtensa-esp-elf-size -A "$elf"
xtensa-esp-elf-nm -SC "$elf" > "$elf.symbols"
grep -w esp_app_desc "$elf.symbols"

esptool=(uv run --no-project --with esptool==5.1.0 python -m esptool --chip esp32s3)
"${esptool[@]}" elf2image --flash-size 8MB --flash-mode dio --flash-freq 40m \
    -o "$elf.app.bin" "$elf"
"${esptool[@]}" image-info "$elf.app.bin"
grep -aFq "$FINCH_BUILD_ID" "$elf.app.bin"
sha256sum "$elf.app.bin"
