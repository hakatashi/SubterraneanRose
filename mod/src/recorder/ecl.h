#pragma once
#include <stddef.h>
#include <stdint.h>

// The list of procedures at the start of an ECL file, the script format of th10 and later.
struct EclIndex {
    static constexpr int kMaxRanges = 32;
    struct Range {
        uint32_t begin, end;
    };
    uint32_t layout = 0;  // CRC-32 from the start of the file to the end of the list. See packages/sections.
    int count = 0;
    Range main[kMaxRanges];  // The procedures that lead the stage.

    bool InMain(uint32_t offset) const {
        for (int i = 0; i < count; i++)
            if (offset >= main[i].begin && offset < main[i].end)
                return true;
        return false;
    }
};

// `size` is how many bytes may be read, which can be more than the file has. Returns false if this is not an ECL file.
bool ReadEcl(const uint8_t* file, size_t size, EclIndex& out);
