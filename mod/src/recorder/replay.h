#pragma once
#include <stddef.h>
#include <stdint.h>

#include <string>
#include <string_view>
#include <vector>

#include "frame.h"

// A copy of the replay that the game is recording, in the layout that the game compresses when it saves one.
// Made on the game thread, so the memory is a part of the object.
struct ReplayCopy {
    static constexpr size_t kMaxBody = 4 << 20;  // More than three hours of th11, where six stages take about 1 MB.

    int64_t tick;   // Of the frame that it belongs to.
    bool finished;  // The run is over. If not, this is only kept in case the game crashes.
    uint8_t header[0x24];
    size_t size;
    uint8_t body[kMaxBody];
};

enum class ReplayWanted { kNothing, kPartial, kFinished };

// Decides in which frames the replay is copied. The game throws it away soon after a choice in a menu, so this cannot
// wait for the writer thread, which finds the runs. Has to see every frame.
class ReplaySchedule {
public:
    static constexpr int kInterval = 600;  // Frames between two partial copies, without those in a menu.

    // Asks again in the next frame until Done is called.
    ReplayWanted Add(const Frame& f);
    void Done(ReplayWanted what);

private:
    bool finished_ = false;
    int frames_ = 0;
    int32_t stage_frame_ = 0;
};

// The compression and the encryption of the replays since th10.
std::vector<uint8_t> CompressReplay(const uint8_t* data, size_t size);
void EncryptReplay(std::vector<uint8_t>& data, uint8_t key, uint8_t step, size_t block, size_t limit);
// Appends a block of text that follows the encrypted part.
void AddReplayText(std::vector<uint8_t>& file, uint8_t type, std::string_view text);
