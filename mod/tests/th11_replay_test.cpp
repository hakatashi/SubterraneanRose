// Tests the copy of the replay of th11 without the game, with a memory like the one of the game.
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "../src/recorder/game.h"

namespace {
bool g_failed;

void Check(bool ok, const char* what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    g_failed |= !ok;
}

// The memory of the game with one stage of 1000 frames, at the addresses of the game.
void TestCopy() {
    // They are in this array, because the program is at the same base address as the game.
    static uint8_t memory[0x200000];
    const auto begin = reinterpret_cast<uintptr_t>(memory);
    if (begin > 0x490000 || begin + sizeof(memory) < 0x4b0000)
        return Check(false, "the addresses of the game are in the array");
    const auto put = [](uintptr_t at, auto value) { memcpy(reinterpret_cast<void*>(at), &value, sizeof(value)); };
    static uint8_t header[0x24], body[0x70], stage[0x90], replay[0x1e0], blocks[2][0x18b0];
    static uintptr_t nodes[2][2];
    const auto at = [](const auto& p) { return reinterpret_cast<uintptr_t>(&p); };
    put(0x4a8eb8, at(replay));
    put(at(replay) + 0x14, at(header));
    put(at(replay) + 0x18, at(body));
    put(at(replay) + 0x1c + 4, at(stage));
    put(at(replay) + 0x40 + 0xc, at(nodes[0]));
    stage[0] = 1;
    for (int i = 0; i < 2; i++) {
        const int frames = i ? 100 : 900;
        nodes[i][0] = at(blocks[i]);
        nodes[i][1] = i ? 0 : at(nodes[1]);
        memset(blocks[i], i + 1, frames * 6);
        put(at(blocks[i]) + 0x1518, at(blocks[i]) + frames * 6);
        put(at(blocks[i]) + 0x18a0, at(blocks[i]) + 0x151c + frames / 30);
    }
    Frame f{};
    f.stage = 1;
    f.screen = Screen::kGameOver;
    ReplayCopy& copy = *new ReplayCopy;
    const auto get = [&](size_t offset) { return *reinterpret_cast<const int32_t*>(copy.body + offset); };
    constexpr size_t kInput = 0x70 + 0x90;
    Check(CopyTh11Replay(f, true, copy) && copy.finished && copy.size == kInput + 6000 + 33 && get(0x58) == 1 &&
              get(0x68) == 1 && get(0x70 + 4) == 1000 && get(0x70 + 8) == 6033,
          "copy a replay of th11");
    Check(copy.body[kInput + 5399] == 1 && copy.body[kInput + 5400] == 2 && !memcmp(copy.body, "AUTO    ", 8),
          "the blocks are in order, and there is a name");
    f.screen = Screen::kNone;
    Check(CopyTh11Replay(f, false, copy) && get(0x70 + 4) == 1001 && copy.body[kInput + 6000] == 0xff,
          "the end of the input is marked");
    nodes[1][1] = at(nodes[1]);
    put(at(blocks[1]) + 0x1518, at(blocks[1]));
    put(at(blocks[1]) + 0x18a0, at(blocks[1]) + 0x151c);
    Check(!CopyTh11Replay(f, false, copy), "a list without an end");
    nodes[1][1] = 0;
    put(at(blocks[1]) + 0x1518, 0);
    Check(!CopyTh11Replay(f, false, copy), "a block without a size");
    put(at(replay) + 0x10, 1);
    Check(!CopyTh11Replay(f, false, copy), "not while a replay is played");
}
}  // namespace

int wmain() {
    TestCopy();
    return g_failed ? 1 : 0;
}
