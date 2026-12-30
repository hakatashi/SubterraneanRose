#pragma once
#include <stdint.h>
#include <string.h>
#include <windows.h>

#include <optional>

// Reads the memory of the game without ever crashing it. Only used on the game thread.
class Memory {
public:
    // Asking Windows about every address would be slow, so the answers are kept until the next frame.
    void NewFrame() { count_ = 0; }

    // How many bytes can be read from here.
    size_t Readable(uintptr_t at) {
        for (int i = 0; i < count_; i++)
            if (at >= known_[i].begin && at < known_[i].end)
                return known_[i].end - at;
        MEMORY_BASIC_INFORMATION m;
        if (at < 0x10000 || VirtualQuery(reinterpret_cast<const void*>(at), &m, sizeof(m)) != sizeof(m))
            return 0;
        if (m.State != MEM_COMMIT || (m.Protect & (PAGE_NOACCESS | PAGE_GUARD)))
            return 0;
        const uintptr_t begin = reinterpret_cast<uintptr_t>(m.BaseAddress);
        known_[count_ < kKnown ? count_++ : kKnown - 1] = {begin, begin + m.RegionSize};
        return begin + m.RegionSize - at;
    }

    template <typename T = int32_t>
    std::optional<T> Get(uintptr_t at) {
        if (Readable(at) < sizeof(T))
            return std::nullopt;
        T v;
        memcpy(&v, reinterpret_cast<const void*>(at), sizeof(v));
        return v;
    }
    // 0 if it cannot be read.
    uintptr_t Pointer(uintptr_t at) { return Get<uintptr_t>(at).value_or(0); }

private:
    static constexpr int kKnown = 16;
    struct Region {
        uintptr_t begin, end;
    };
    Region known_[kKnown];
    int count_ = 0;
};
