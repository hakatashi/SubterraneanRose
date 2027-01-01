// Copies the replay that th11 ver 1.00a is recording, and makes a file of it like the one that the game saves.
// The function of the game is not used, because it changes the recording. See appendix A.4 of docs/design.md.
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <windows.h>

#include <algorithm>
#include <iterator>
#include <string>
#include <vector>

#include "game.h"
#include "memory.h"
#include "replay.h"

namespace {
constexpr uintptr_t kScore = 0x4a56e4, kSlowdown = 0x4a8d80, kReplay = 0x4a8eb8, kScoreFile = 0x4a8ebc;
constexpr uintptr_t kTitleText = 0x4955f4, kCommentText = 0x4956ec;  // In Shift_JIS.
constexpr uintptr_t kLastName = 0x2dde0;                             // In the score file.

constexpr int kStages = 8, kExtraStage = 7;
constexpr int32_t kCleared = 8;  // Instead of the number of the last stage.
constexpr size_t kNameLength = 8;
constexpr size_t kBodyHeader = 0x70, kStageHeader = 0x90;
// Offsets in the header of the body. The byte 0xa has the mark of the practice mode, without which the game would go on
// to the next stage at the end of the replay, and crash.
constexpr size_t kTime = 0xc, kFinalScore = 0x14, kSlowRate = 0x54, kStageCount = 0x58, kCharacter = 0x5c, kShot = 0x60,
                 kDifficulty = 0x64, kLastStage = 0x68;
// Offsets in the header of a stage.
constexpr size_t kInputCount = 4, kStageSize = 8;
// The input of a stage is in a list of blocks: 900 frames of 6 bytes, and a byte for the frame rate every 30 frames.
constexpr size_t kInputSize = 6, kBlockInput = 900 * kInputSize, kBlockRates = 0x151c, kMaxRates = 0x384;
constexpr int kMaxBlocks = 4096;
constexpr uint8_t kEndOfInput[kInputSize] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff};

Memory g_memory;

template <typename T>
void Put(uint8_t* at, T value) {
    memcpy(at, &value, sizeof(value));
}
template <typename T = int32_t>
T Get(const uint8_t* at) {
    T value;
    memcpy(&value, at, sizeof(value));
    return value;
}

// Appends to the body of a copy. After a failure, nothing more is added.
class Body {
public:
    explicit Body(ReplayCopy& out) : out_(out) { out.size = 0; }

    bool ok() const { return ok_; }
    void Fail() { ok_ = false; }
    size_t size() const { return out_.size; }
    uint8_t* at(size_t offset) { return out_.body + offset; }

    void Add(uintptr_t from, size_t size) {
        if (g_memory.Readable(from) < size)
            ok_ = false;
        Add(reinterpret_cast<const uint8_t*>(from), size);
    }
    void Add(const uint8_t* from, size_t size) {
        ok_ = ok_ && size <= ReplayCopy::kMaxBody - out_.size;
        if (!ok_)
            return;
        memcpy(at(out_.size), from, size);
        out_.size += size;
    }

private:
    ReplayCopy& out_;
    bool ok_ = true;
};

// Adds the input of a stage, and then the frame rates. Returns the number of the inputs.
size_t AddInput(Body& body, uintptr_t first, bool add_end) {
    const size_t start = body.size();
    const auto for_each = [&](auto add) {
        int count = 0;
        for (uintptr_t node = first; node && body.ok(); node = g_memory.Pointer(node + 4)) {
            if (++count > kMaxBlocks)  // The list may be a circle.
                body.Fail();
            else
                add(g_memory.Pointer(node));
        }
    };
    for_each([&](uintptr_t block) {
        const size_t size = g_memory.Pointer(block + 0x1518) - block;
        body.Add(block, size <= kBlockInput ? size / kInputSize * kInputSize : ReplayCopy::kMaxBody + 1);
    });
    if (add_end)
        body.Add(kEndOfInput, kInputSize);
    const size_t inputs = (body.size() - start) / kInputSize;
    for_each([&](uintptr_t block) {
        const size_t size = g_memory.Pointer(block + 0x18a0) - (block + kBlockRates);
        body.Add(block + kBlockRates, size <= kMaxRates ? size : ReplayCopy::kMaxBody + 1);
    });
    return inputs;
}

// The name that the player has entered last, which the game also suggests when it saves a replay.
void PutName(uint8_t* name) {
    memcpy(name, "AUTO    ", kNameLength);
    const uintptr_t last = g_memory.Pointer(kScoreFile) + kLastName;
    if (last == kLastName || g_memory.Readable(last) < kNameLength)
        return;
    char text[kNameLength];
    memcpy(text, reinterpret_cast<const void*>(last), kNameLength);
    const auto printable = [](char c) { return c >= ' ' && c <= '~'; };
    if (std::all_of(text, text + kNameLength, printable) &&
        std::any_of(text, text + kNameLength, [](char c) { return c != ' '; }))
        memcpy(name, text, kNameLength);
}

std::string GameText(uintptr_t at) {
    const auto text = reinterpret_cast<const char*>(at);
    return std::string(text, strnlen(text, 64));
}
}  // namespace

// Returns false if there is no replay, or if it is not as expected.
bool CopyTh11Replay(const Frame& f, bool finished, ReplayCopy& out) {
    g_memory.NewFrame();
    const uintptr_t replay = g_memory.Pointer(kReplay);
    if (!replay || g_memory.Get(replay + 0x10) != 0)  // 1 while a replay is played.
        return false;
    const uintptr_t header = g_memory.Pointer(replay + 0x14);
    if (g_memory.Readable(header) < sizeof(out.header))
        return false;
    memcpy(out.header, reinterpret_cast<const void*>(header), sizeof(out.header));

    Body body(out);
    body.Add(g_memory.Pointer(replay + 0x18), kBodyHeader);
    // The game needs to know where the input ends, if that is neither the end of the lives nor of a stage.
    // If the player has saved this replay in the pause menu, the game has already put the mark into its recording.
    const bool saved = g_memory.Get(replay + 0x1d8).value_or(0) & 1;
    const bool add_end = !saved && !f.ending && f.screen == Screen::kNone;
    int32_t stages = 0;
    for (int i = 0; i < kStages; i++) {
        const uintptr_t stage = g_memory.Pointer(replay + 0x1c + 4 * i);
        if (!stage)
            continue;
        const size_t start = body.size();
        body.Add(stage, kStageHeader);
        const size_t inputs = AddInput(body, g_memory.Pointer(replay + 0x40 + 0xc * i), add_end && i == f.stage);
        if (!body.ok())
            return false;
        Put(body.at(start + kInputCount), static_cast<int32_t>(inputs));
        Put(body.at(start + kStageSize), static_cast<int32_t>(body.size() - start - kStageHeader));
        stages++;
    }
    if (!stages)
        return false;

    PutName(out.body);
    Put(out.body + kTime, static_cast<int64_t>(time(nullptr)));
    Put(out.body + kFinalScore, g_memory.Get(kScore).value_or(0));
    const uintptr_t slowdown = g_memory.Pointer(kSlowdown);
    const double all = g_memory.Get<double>(slowdown + 0x2c).value_or(0);
    const double good = g_memory.Get<double>(slowdown + 0x24).value_or(0);
    Put(out.body + kSlowRate, all > 0 ? static_cast<float>(100 - good / all * 100) : 0.0f);
    Put(out.body + kStageCount, stages);
    // A clear of the practice mode is not marked as one.
    const bool cleared = f.ending || (f.screen == Screen::kClear && !f.practice);
    Put(out.body + kLastStage, cleared ? kCleared : f.stage);
    out.tick = f.tick;
    out.finished = finished;
    return true;
}

std::vector<uint8_t> MakeTh11ReplayFile(const ReplayCopy& copy) {
    const uint8_t* const body = copy.body;
    std::vector<uint8_t> packed = CompressReplay(body, copy.size);
    EncryptReplay(packed, 0x3d, 0x7a, 0x40, packed.size());
    EncryptReplay(packed, 0xaa, 0xe1, 0x800, packed.size());

    std::vector<uint8_t> file(copy.header, copy.header + sizeof(copy.header));
    Put(&file[0xc], static_cast<uint32_t>(sizeof(copy.header) + packed.size()));
    Put(&file[0x1c], static_cast<uint32_t>(packed.size()));
    Put(&file[0x20], static_cast<uint32_t>(copy.size));
    file.insert(file.end(), packed.begin(), packed.end());

    int first = 0, last = 0;
    size_t at = kBodyHeader;
    for (int i = 0; i < Get(body + kStageCount); i++) {
        last = Get<uint16_t>(body + at);
        if (!i)
            first = last;
        at += kStageHeader + Get(body + at + kStageSize);
    }
    char stage[32];
    if (Get(body + kLastStage) == kCleared)
        snprintf(stage, sizeof(stage), "%s", first == kExtraStage ? "Extra Stage Clear" : "Stage All Clear");
    else if (first == kExtraStage)
        snprintf(stage, sizeof(stage), "Extra Stage");
    else if (first == last)
        snprintf(stage, sizeof(stage), "Stage %d", first);
    else
        snprintf(stage, sizeof(stage), "Stage %d \x81\x60 %d", first, last);

    static constexpr const char* kShots[] = {"ReimuA ", "ReimuB ", "ReimuC ", "MarisaA", "MarisaB", "MarisaC"};
    static constexpr const char* kRanks[] = {"Easy   ", "Normal ", "Hard   ", "Lunatic", "Extra  "};
    const auto name = [](const auto& names, int32_t i) { return i >= 0 && i < std::ssize(names) ? names[i] : "?"; };
    const auto saved = static_cast<time_t>(Get<int64_t>(body + kTime));
    const tm* const date = localtime(&saved);
    char text[512];
    snprintf(text, sizeof(text),
             "%sVersion 1.00a\r\nName %.8s\r\nDate %.2d/%.2d/%.2d %.2d:%.2d\r\nChara %s\r\nRank %s\r\n%s\r\n"
             "Score %d\r\nSlow Rate %2.2f\r\n",
             GameText(kTitleText).c_str(), reinterpret_cast<const char*>(body), date ? date->tm_year % 100 : 0,
             date ? date->tm_mon + 1 : 0, date ? date->tm_mday : 0, date ? date->tm_hour : 0, date ? date->tm_min : 0,
             name(kShots, Get(body + kCharacter) * 3 + Get(body + kShot)), name(kRanks, Get(body + kDifficulty)), stage,
             static_cast<int>(Get(body + kFinalScore)), static_cast<double>(Get<float>(body + kSlowRate)));
    AddReplayText(file, 0, text);
    AddReplayText(file, 1, GameText(kCommentText));
    return file;
}
