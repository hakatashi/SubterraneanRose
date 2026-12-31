#pragma once
#include <stdint.h>

#include <optional>

// The values of the game in one frame, exactly as they were read. The game thread only fills this in; everything else
// is done from it on another thread, or in a test without the game.
// Values without a content could not be read. Names follow packages/event-format/README.md.
using Value = std::optional<int32_t>;

constexpr int kEclFiles = 8, kBossSlots = 8;

struct EclFile {
    bool loaded = false;
    std::optional<uint32_t> layout;
    bool operator==(const EclFile&) const = default;
};

// The next instruction of an enemy: the number of the ECL file, and the offset from its start.
struct Location {
    int32_t file = 0;
    uint32_t offset = 0;
    bool operator==(const Location&) const = default;
};

struct Boss {
    bool present = false;
    std::optional<Location> at;
    Value hp;
    Value timed_out;     // Whether the last attack of this enemy ended because its time was over.
    bool timed = false;  // The current attack has a time limit.
    Value time_left;     // In frames.
};

struct Frame {
    int64_t tick = 0;      // How many times the screen has been updated.
    int64_t clock = 0;     // Real time in milliseconds, from any starting point.
    bool dropped = false;  // Frames before this one were lost, because the writer was too slow.

    bool playing = false;  // In a stage. If not, only `title` and `mode` are filled in.
    bool title = false;    // The game is at the title, or on the way to it.
    bool replay = false, practice = false;
    int32_t stage = 0, stage_frame = 0;

    Value difficulty, character, shot, power_unit, power_max;

    EclFile ecl[kEclFiles];
    std::optional<Location> main;
    std::optional<float> main_time;
    Boss boss[kBossSlots];
    Value spell, spell_flags, player, bombing, lives, life_pieces, continues, keys, msg, flags, mode;
    Value menu, menu_item, menu_clear;

    Value score, piv, signal, graze, power;
    std::optional<float> x, y;
};
