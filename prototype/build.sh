#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
case ${1:-} in
    "") checkout=firmware ;;
    --m5launcher) checkout=target/m5launcher-firmware ;;
    *) echo "usage: $0 [--m5launcher]" >&2; exit 2 ;;
esac
revision=4a8598314d4abc541f21f5481d331ce0dbeedd4f
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
if [ ! -d "$checkout/.git" ]; then
    git init -q "$checkout"
    git -C "$checkout" fetch --depth 1 https://github.com/meshtastic/firmware.git "$revision"
    git -C "$checkout" checkout --detach FETCH_HEAD
fi
root=$PWD
cd "$checkout"
test "$(git rev-parse HEAD)" = "$revision"
git submodule update --init --depth 1
cp "$root"/target/xtensa-esp32s3-none-elf/release/libferrifinch.a .
cp "$root"/Finch.h src/modules/
if ! grep -q 'new Finch' src/modules/Modules.cpp; then
    sed -i '/^#include "configuration.h"/a #include "Finch.h"
            /textMessageModule = new TextMessageModule();/a\    new Finch();' src/modules/Modules.cpp
fi
if ! grep -q libferrifinch.a bin/platformio-custom.py; then
    printf '\nenv.Append(LIBS=[env.File("$PROJECT_DIR/libferrifinch.a")])\n' >> bin/platformio-custom.py
fi
if [[ $checkout != firmware ]]; then
    patch="$root/m5launcher.patch"
    if ! git apply --reverse --check "$patch" 2>/dev/null; then
        git apply "$patch"
    fi
    if ! grep -q -- '--wrap=esp_partition_erase_range' bin/platformio-custom.py; then
        echo 'env.Append(LINKFLAGS=["-Wl,--wrap=esp_partition_erase_range"])' >> bin/platformio-custom.py
    fi
fi
pio run -e m5stack-cardputer-adv -j "${JOBS:-6}"
if [[ $checkout != firmware ]]; then
    python3 "$root/m5launcher.py" .pio/build/m5stack-cardputer-adv/firmware-*.4a85983.bin "$root/target"
fi
