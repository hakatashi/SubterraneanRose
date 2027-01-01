#include "replay.h"

#include <string.h>

#include <algorithm>

ReplayWanted ReplaySchedule::Add(const Frame& f) {
    if (f.replay)
        return ReplayWanted::kNothing;
    if (f.ending || (f.playing && (f.screen != Screen::kNone || f.choice != Choice::kNone)))
        return finished_ ? ReplayWanted::kNothing : ReplayWanted::kFinished;
    if (!f.playing)
        return ReplayWanted::kNothing;
    finished_ = false;
    if (f.stage_frame != stage_frame_)
        frames_++;
    stage_frame_ = f.stage_frame;
    return frames_ >= kInterval ? ReplayWanted::kPartial : ReplayWanted::kNothing;
}

void ReplaySchedule::Done(ReplayWanted what) {
    frames_ = 0;
    if (what == ReplayWanted::kFinished)
        finished_ = true;
}

namespace {
constexpr size_t kWindow = 1 << 13;  // Of the decompressor. It writes its first byte to position 1.
constexpr size_t kMaxDistance = 0x1f00;
constexpr size_t kMinMatch = 3, kMaxMatch = 18;
constexpr int kMaxTries = 64;

class BitWriter {
public:
    void Put(uint32_t value, int bits) {
        for (int i = bits - 1; i >= 0; i--) {
            byte_ = static_cast<uint8_t>(byte_ << 1 | (value >> i & 1));
            if (++count_ == 8) {
                out_.push_back(byte_);
                byte_ = 0;
                count_ = 0;
            }
        }
    }
    std::vector<uint8_t> Finish() {
        while (count_)
            Put(0, 1);
        return std::move(out_);
    }

private:
    std::vector<uint8_t> out_;
    uint8_t byte_ = 0;
    int count_ = 0;
};
}  // namespace

// LZSS: a bit 1 and a byte, or a bit 0, the position in the window (13 bits) and the length (4 bits).
// The position 0 is the end.
std::vector<uint8_t> CompressReplay(const uint8_t* data, size_t size) {
    constexpr size_t kNone = ~size_t{0};
    BitWriter out;
    std::vector<size_t> last(1 << 15, kNone), before(size, kNone);  // Places that start with the same three bytes.
    const auto hash = [&](size_t i) { return (data[i] << 10 ^ data[i + 1] << 5 ^ data[i + 2]) & 0x7fff; };
    for (size_t i = 0; i < size;) {
        size_t length = 0, from = 0;
        if (i + kMinMatch <= size) {
            const size_t most = std::min(kMaxMatch, size - i);
            int tries = kMaxTries;
            for (size_t j = last[hash(i)]; j != kNone && i - j <= kMaxDistance && tries-- > 0; j = before[j]) {
                size_t n = 0;
                while (n < most && data[j + n] == data[i + n])
                    n++;
                if (n > length && (j + 1) % kWindow != 0) {
                    length = n;
                    from = j;
                }
            }
        }
        if (length >= kMinMatch) {
            out.Put(0, 1);
            out.Put((from + 1) % kWindow, 13);
            out.Put(length - kMinMatch, 4);
        } else {
            length = 1;
            out.Put(1, 1);
            out.Put(data[i], 8);
        }
        for (; length; length--, i++) {
            if (i + kMinMatch > size)
                continue;
            size_t& first = last[hash(i)];
            before[i] = first;
            first = i;
        }
    }
    out.Put(0, 14);
    return out.Finish();
}

// In every block, the bytes at odd distances from the end come first, both halves from the end to the start.
// A short rest and the last byte of an odd size stay as they are.
void EncryptReplay(std::vector<uint8_t>& data, uint8_t key, uint8_t step, size_t block, size_t limit) {
    const std::vector<uint8_t> source = data;
    size_t left = data.size();
    if (left % block < block / 4)
        left -= left % block;
    if (left)
        left -= data.size() & 1;
    size_t to = 0, start = 0;
    while (left > 0 && limit > 0) {
        block = std::min(block, left);
        for (const size_t skip : {1, 2})
            for (size_t back = skip; back <= block; back += 2, key += step)
                data[to++] = source[start + block - back] ^ key;
        start += block;
        left -= block;
        limit -= std::min(limit, block);
    }
}

void AddReplayText(std::vector<uint8_t>& file, uint8_t type, std::string_view text) {
    constexpr size_t kHead = 12;
    const size_t at = file.size();
    const auto size = static_cast<uint32_t>((kHead + text.size() + 1 + 3) & ~size_t{3});
    file.resize(at + size);
    memcpy(&file[at], "USER", 4);
    memcpy(&file[at + 4], &size, sizeof(size));
    file[at + 8] = type;
    memcpy(&file[at + kHead], text.data(), text.size());
}
