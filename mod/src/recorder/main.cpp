// The recorder. It only watches whether the game keeps drawing; recording is not implemented yet.
#include <windows.h>

#include <atomic>

#include "../shared/abort.h"
#include "../shared/host.h"
#include "game.h"

namespace {
constexpr int kPresentIndex = 17;     // IDirect3DDevice9::Present
constexpr int kHealthyFrames = 600;  // About 10 seconds.

using Present = HRESULT(WINAPI*)(void*, const RECT*, const RECT*, HWND, const void*);

const Game* g_game;
void(__cdecl* g_healthy)();
std::atomic<Present> g_present;
std::atomic<int> g_frames;

HRESULT WINAPI OnPresent(void* self, const RECT* from, const RECT* to, HWND window, const void* dirty) {
    if (g_frames < kHealthyFrames && ++g_frames == kHealthyFrames) g_healthy();
    return g_present.load()(self, from, to, window, dirty);
}

// Waits for the device, and replaces Present in its table of functions. The code of the game is not changed.
// The hook stays until the process ends, because another tool may have put its own hook on top of it.
DWORD WINAPI HookThread(void*) {
    void*** device;
    while (!(device = *reinterpret_cast<void*** volatile*>(g_game->device))) Sleep(50);
    void** entry = &(*device)[kPresentIndex];
    DWORD old;
    if (!VirtualProtect(entry, sizeof(*entry), PAGE_EXECUTE_READWRITE, &old)) return 0;
    g_present = reinterpret_cast<Present>(*entry);
    *entry = reinterpret_cast<void*>(&OnPresent);
    VirtualProtect(entry, sizeof(*entry), old, &old);
    return 0;
}
}  // namespace

extern "C" __declspec(dllexport) int32_t __cdecl throse_start(const ThroseHost* host) {
    if (host->version != kThroseInterface || host->size < kThroseHostMinSize) return kThroseFailed;
    g_game = IdentifyGame();
    if (!g_game) return kThroseDormant;
    TerminateOnAbort();
    g_healthy = host->healthy;
    const HANDLE t = CreateThread(nullptr, 0, HookThread, nullptr, 0, nullptr);
    if (!t) return kThroseFailed;
    CloseHandle(t);
    return kThroseRunning;
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) DisableThreadLibraryCalls(inst);
    return TRUE;
}
