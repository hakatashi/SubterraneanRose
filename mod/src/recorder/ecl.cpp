#include "ecl.h"

#include <string.h>

namespace {
constexpr uint32_t kMaxProcedures = 8192;
constexpr size_t kMaxFile = 0x100000;

template <typename T>
T Get(const uint8_t* p) {
    T v;
    memcpy(&v, p, sizeof(v));
    return v;
}

uint32_t Crc32(const uint8_t* p, size_t size) {
    uint32_t crc = ~0u;
    for (size_t i = 0; i < size; i++) {
        crc ^= p[i];
        for (int k = 0; k < 8; k++)
            crc = crc >> 1 ^ (crc & 1 ? 0xedb88320 : 0);
    }
    return ~crc;
}

bool LeadsStage(const uint8_t* name, size_t length) {
    if (length < 4)
        return false;
    for (int i = 0; i < 4; i++)
        if ((name[i] | 0x20) != "main"[i])
            return false;
    return true;
}
}  // namespace

bool ReadEcl(const uint8_t* file, size_t size, EclIndex& out) {
    out = {};
    if (size > kMaxFile)
        size = kMaxFile;
    if (size < 36 || memcmp(file, "SCPT", 4))
        return false;
    const size_t list = static_cast<size_t>(Get<uint32_t>(file + 8)) + Get<uint16_t>(file + 6);
    const uint32_t count = Get<uint32_t>(file + 16);
    if (list > size || !count || count > kMaxProcedures || 4 * count > size - list)
        return false;

    size_t name = list + 4 * count;
    for (uint32_t i = 0; i < count; i++) {
        const void* const zero = memchr(file + name, 0, size - name);
        if (!zero)
            return false;
        const size_t length = static_cast<const uint8_t*>(zero) - (file + name);
        if (LeadsStage(file + name, length) && out.count < EclIndex::kMaxRanges) {
            const uint32_t at = Get<uint32_t>(file + list + 4 * i);
            if (at > size - 8)
                return false;
            const uint32_t begin = at + Get<uint32_t>(file + at + 4);
            uint32_t end = begin;
            if (i + 1 < count) {
                end = Get<uint32_t>(file + list + 4 * (i + 1));
            } else {
                // The size of the file is not known here, so follow the instructions to the one that ends the
                // procedure.
                while (end <= size - 16) {
                    const uint16_t id = Get<uint16_t>(file + end + 4), length = Get<uint16_t>(file + end + 6);
                    if (length < 16)
                        break;
                    end += length;
                    if (id == 1)
                        break;
                }
            }
            out.main[out.count++] = {begin, end};
        }
        name += length + 1;
    }
    out.layout = Crc32(file, name);
    return true;
}
