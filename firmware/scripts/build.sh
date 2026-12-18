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
digest=$({
    sha256sum boot.x Cargo.toml Cargo.lock .cargo/config.toml scripts/build.sh
    find src -name '*.rs' -print0 | sort -z | xargs -0 sha256sum
} | sha256sum)
export FINCH_BUILD_ID=${digest:0:12}
echo "FerriFinch build $FINCH_BUILD_ID"
cargo +esp rustc --bin finch-boot --locked --release --target "$target" -Zbuild-std=core \
    -Ztrim-paths --config 'profile.release.trim-paths="all"' \
    -- -C link-arg=-Wl,-Map=target/finch-boot.map

xtensa-esp-elf-readelf -h "$elf"
xtensa-esp-elf-size -A "$elf"
xtensa-esp-elf-nm -SC "$elf" > "$elf.symbols"
grep -w esp_app_desc "$elf.symbols"

esptool=(uv run --no-project --with esptool==5.1.0 python -m esptool --chip esp32s3)
"${esptool[@]}" elf2image --flash-size 8MB --flash-mode dio --flash-freq 40m \
    -o "$elf.app.bin" "$elf"
"${esptool[@]}" image-info "$elf.app.bin"
sha256sum "$elf.app.bin"
