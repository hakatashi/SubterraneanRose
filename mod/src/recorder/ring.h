#pragma once
#include <atomic>

// Passes items from one thread to another without locks. Neither side ever waits.
// The memory is a part of the object, so that adding an item never allocates.
template <typename T, unsigned kSize>
class Ring {
    static_assert((kSize & (kSize - 1)) == 0, "the counters wrap around, so the size must be a power of 2");

public:
    // The place for the next item, or nullptr if the ring is full. Call Push after filling it in.
    T* Next() {
        return in_.load(std::memory_order_relaxed) - out_.load(std::memory_order_acquire) == kSize
                   ? nullptr
                   : &items_[in_ % kSize];
    }
    void Push() { in_.store(in_.load(std::memory_order_relaxed) + 1, std::memory_order_release); }

    // The oldest item, or nullptr if there is none. Call Pop after using it.
    const T* Front() const {
        return out_.load(std::memory_order_relaxed) == in_.load(std::memory_order_acquire) ? nullptr
                                                                                           : &items_[out_ % kSize];
    }
    void Pop() { out_.store(out_.load(std::memory_order_relaxed) + 1, std::memory_order_release); }

private:
    std::atomic<unsigned> in_{0}, out_{0};
    T items_[kSize];
};
