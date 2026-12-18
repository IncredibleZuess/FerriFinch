// Host adapters for the unmodified SD parser extracted by check_launcher.py.
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

struct File {
    std::ifstream stream;
    explicit File(const char *path) : stream(path, std::ios::binary | std::ios::ate) {
        assert(stream);
        length = stream.tellg();
    }
    uint32_t length;
    uint32_t size() const { return length; }
    bool seek(uint32_t offset) { return bool(stream.seekg(offset)); }
    size_t readBytes(char *out, size_t n) {
        stream.read(out, n);
        return stream.gcount();
    }
    size_t read(uint8_t *out, size_t n) { return readBytes(reinterpret_cast<char *>(out), n); }
};

struct String : std::string {
    using std::string::string;
    bool isEmpty() const { return empty(); }
};

struct LauncherInstallDataPartition {
    String label;
    uint32_t subtype, sourceOffset, partitionSize, copySize;
};
struct LauncherPartitionPayloadPlan { uint32_t partitionSize, copySize; };
LauncherPartitionPayloadPlan launcherPartitionFatPayloadPlan(const char *, uint32_t, int, uint32_t) {
    std::abort();
}
uint32_t launcherPartitionBoundedPayloadSize(uint32_t, int, uint32_t, uint32_t) { std::abort(); }

bool getFlashSize(uint32_t &size, String *) {
    size = 0x800000;
    return true;
}
uint32_t LAUNCHER_DEFAULT_SPIFFS_SIZE, LAUNCHER_DEFAULT_FAT_SIZE;
constexpr uint32_t LAUNCHER_DEFAULT_SPIFFS_THRESHOLD = 0x500000;
constexpr uint32_t LAUNCHER_INSTALL_USE_REMAINING_SPIFFS_SIZE = 0xffffffff;
constexpr uint32_t LAUNCHER_PARTITION_TABLE_SIZE = 4096, LAUNCHER_PARTITION_ENTRY_SIZE = 32;
constexpr int ESP_IMAGE_HEADER_MAGIC = 0xe9, ESP_IMAGE_MAX_SEGMENTS = 16, ESP_IMAGE_HASH_LEN = 32;
struct esp_image_header_t { uint8_t magic, segment_count, fields[21], hash_appended; };
struct esp_image_segment_header_t { uint32_t address, size; };
#define launcherConsolePrintf std::printf
#include "sd_parser.inc"

int main(int argc, char **argv) {
    launcherPartitionInitDefaultSizes();
    for (int i = 1; i < argc; ++i) {
        File file(argv[i]);
        uint32_t size = 0, offset = 0;
        std::vector<LauncherInstallDataPartition> data;
        assert(readSdInstallImage(file, size, offset, data));
        assert(offset == 0x10000 && size > 0 && size == file.size() - offset);
        assert(data.size() == 1);
        const auto &prefs = data.front();
        assert(prefs.label == "ffprefs" && prefs.subtype == 0x82);
        assert(prefs.partitionSize == 0x70000 && prefs.copySize == 0);
        assert(prefs.sourceOffset == launcherAlignUp(file.size(), 0x10000));
        std::printf("PASS %s\n", argv[i]);
    }
}
