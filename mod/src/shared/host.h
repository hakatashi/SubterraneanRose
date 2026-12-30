#pragma once
#include <stddef.h>
#include <stdint.h>
#include <windows.h>

// The interface between the loader and the recorder. See mod/README.md before changing anything here:
// loaders that were already distributed keep using the interface they were built with.
constexpr uint32_t kThroseInterface = 1;

enum ThroseRoute : uint32_t { kThroseProxy = 1, kThroseThcrap = 2 };

struct ThroseHost {
    uint32_t size;             // Size of this struct in the loader. New fields are only added at the end.
    uint32_t version;          // kThroseInterface of the loader.
    uint32_t route;            // ThroseRoute.
    const wchar_t* folder;     // Folder of the recorder, without a trailing backslash. Copy it to keep it.
    void(__cdecl* healthy)();  // Call once the game is running normally. May be called from any thread.
    const char* loader;        // Version of the loader. Only for the header of the logs. Copy it to keep it.
};

// Every loader with interface 1 has at least the fields up to here. Check the size before reading a later field.
constexpr uint32_t kThroseHostMinSize = offsetof(ThroseHost, healthy) + sizeof(ThroseHost::healthy);

enum ThroseResult : int32_t {
    kThroseRunning = 0,  // The DLL stays loaded until the process ends.
    kThroseDormant = 1,  // Nothing to do in this process. The loader unloads the DLL.
    kThroseFailed = 2,   // Could not start. The loader unloads the DLL, and counts it as a failed start.
};

// Exported by the recorder as "throse_start".
using ThroseStart = int32_t(__cdecl*)(const ThroseHost* host);
