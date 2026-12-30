#pragma once
#include <stdint.h>

#include "frame.h"

// What the recorder has to know about each supported exe.
struct Game {
    const char* id;
    uint8_t sha256[32];     // Hash of the exe file.
    uintptr_t device;       // Address of the IDirect3DDevice9*.
    int score_unit;         // How many points on the screen are 1 in the memory.
    const wchar_t* vpatch;  // Name of the DLL of VsyncPatch.
    uintptr_t thprac_hook;  // An instruction that thprac replaces, and its first byte without thprac.
    uint8_t thprac_original;
    void (*read)(
        Frame& frame);  // Fills in everything except `tick`, `clock` and `dropped`. Only called on the game thread.
    // If `dropped` is set, frames were skipped, so nothing may be concluded from the last call.
};

// Returns nullptr if the exe of this process is not a supported version.
const Game* IdentifyGame();

void ReadTh11(Frame& frame);
