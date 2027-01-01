#pragma once
#include <stdint.h>

#include <vector>

#include "frame.h"
#include "replay.h"

// What the recorder has to know about each supported exe.
struct Game {
    const char* id;
    uint8_t sha256[32];     // Hash of the exe file.
    uintptr_t device;       // Address of the IDirect3DDevice9*.
    int score_unit;         // How many points on the screen are 1 in the memory.
    const wchar_t* vpatch;  // Name of the DLL of VsyncPatch.
    uintptr_t thprac_hook;  // An instruction that thprac replaces, and its first byte without thprac.
    uint8_t thprac_original;
    // Fills in everything except `tick`, `clock`, `dropped` and `missed_end`. Called on the game thread for every
    // frame.
    void (*read)(Frame& frame);
    // Copies the replay that the game is recording. Called on the game thread. Returns false if that is not possible.
    bool (*copy_replay)(const Frame& frame, bool finished, ReplayCopy& out);
    // Makes the file of a replay, which the game can play.
    std::vector<uint8_t> (*make_replay_file)(const ReplayCopy& copy);
};

// Returns nullptr if the exe of this process is not a supported version.
const Game* IdentifyGame();

void ReadTh11(Frame& frame);
bool CopyTh11Replay(const Frame& frame, bool finished, ReplayCopy& out);
std::vector<uint8_t> MakeTh11ReplayFile(const ReplayCopy& copy);
