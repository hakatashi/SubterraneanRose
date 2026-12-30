#pragma once
#include <stdint.h>

// What the recorder has to know about each supported exe.
struct Game {
    const char* id;
    uint8_t sha256[32];  // Hash of the exe file.
    uintptr_t device;    // Address of the IDirect3DDevice9*.
};

// Returns nullptr if the exe of this process is not a supported version.
const Game* IdentifyGame();
