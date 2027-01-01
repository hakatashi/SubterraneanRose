// The recorder. Before every update of the screen, the game thread copies the values of the game into a ring.
// Another thread finds the changes and writes them to a file, so that the game never waits for the disk.
#include <ctype.h>
#include <windows.h>

#include <atomic>
#include <string>

#include "../shared/abort.h"
#include "../shared/host.h"
#include "game.h"
#include "replay.h"
#include "ring.h"
#include "sender.h"
#include "writer.h"
#ifdef THROSE_MEASURE
#include "measure.h"
#endif

namespace {
constexpr int kPresentIndex = 17;    // IDirect3DDevice9::Present
constexpr int kHealthyFrames = 600;  // About 10 seconds.
constexpr DWORD kWriterPause = 100;  // Milliseconds.

using Present = HRESULT(WINAPI*)(void*, const RECT*, const RECT*, HWND, const void*);

const Game* g_game;
void(__cdecl* g_healthy)();
std::atomic<Present> g_present;
std::atomic<int> g_frames;

Ring<Frame, 4096> g_ring;       // More than a minute at 60 frames per second.
Ring<ReplayCopy, 2> g_replays;  // Given to the writer before the frame that they belong to.
ReplaySchedule g_schedule;
Writer* g_writer;  // Never deleted, because the writer thread may use it until the process ends.
std::atomic<bool> g_writing;
int64_t g_tick, g_frequency;
bool g_dropped, g_missed_end;
std::atomic<bool> g_crashed;  // There was a serious error, and no frame since.

// The C runtime of a game may end the process with ExitProcess after a crash, which looks like a normal end.
// This also sees errors that the game handles by itself. After those, the next frame comes.
LONG CALLBACK NoteCrash(EXCEPTION_POINTERS* e) {
    if ((e->ExceptionRecord->ExceptionCode & 0xF0000000) == 0xC0000000)
        g_crashed = true;
    return EXCEPTION_CONTINUE_SEARCH;
}

void CopyReplay(const Frame& f) {
    const ReplayWanted wanted = g_schedule.Add(f);
    if (wanted == ReplayWanted::kNothing)
        return;
    // If the writer is too slow, this is tried again in the next frame.
    ReplayCopy* const copy = g_replays.Next();
    if (!copy)
        return;
    if (g_game->copy_replay(f, wanted == ReplayWanted::kFinished, *copy))
        g_replays.Push();
    g_schedule.Done(wanted);
}

void Capture() {
    g_tick++;
    Frame* const f = g_ring.Next();
    if (!f) {
        // The reader has to see every frame, and the writer has to know if this was the end of a run.
        static Frame lost;
        lost = {};
        g_game->read(lost);
        g_dropped = true;
        g_missed_end |= lost.leaving;
        g_schedule.Add(lost);
        return;
    }
    LARGE_INTEGER now;
    QueryPerformanceCounter(&now);
    *f = {};
    f->tick = g_tick;
    f->clock = now.QuadPart / g_frequency * 1000 + now.QuadPart % g_frequency * 1000 / g_frequency;
    f->dropped = g_dropped;
    f->missed_end = g_missed_end;
    g_dropped = g_missed_end = false;
    g_game->read(*f);
    CopyReplay(*f);
    g_ring.Push();
}

HRESULT WINAPI OnPresent(void* self, const RECT* from, const RECT* to, HWND window, const void* dirty) {
    g_crashed = false;
    if (g_frames < kHealthyFrames && ++g_frames == kHealthyFrames)
        g_healthy();
#ifdef THROSE_MEASURE
    const Stopwatch watch;
#endif
    Capture();
#ifdef THROSE_MEASURE
    watch.Stop(g_tick);
#endif
    return g_present.load()(self, from, to, window, dirty);
}

void Drain(bool may_begin) {
    while (const Frame* f = g_ring.Front()) {
#ifdef THROSE_MEASURE
        KeepFrame(*f);
#endif
        g_writer->Add(*f, may_begin);
        const ReplayCopy* const replay = g_replays.Front();
        if (replay && replay->tick == f->tick) {
            g_writer->SaveReplay(*replay);
            g_replays.Pop();
        }
        g_ring.Pop();
    }
}

// Waits for the device, and replaces Present in its table of functions. The code of the game is not changed.
// The hook stays until the process ends, because another tool may have put its own hook on top of it.
bool Hook() {
    void*** device;
    while (!(device = *reinterpret_cast<void*** volatile*>(g_game->device)))
        Sleep(50);
    void** entry = &(*device)[kPresentIndex];
    DWORD old;
    if (!VirtualProtect(entry, sizeof(*entry), PAGE_EXECUTE_READWRITE, &old))
        return false;
    g_present = reinterpret_cast<Present>(*entry);
    *entry = reinterpret_cast<void*>(&OnPresent);
    VirtualProtect(entry, sizeof(*entry), old, &old);
    return true;
}

DWORD WINAPI WriterThread(void*) {
    if (!Hook())
        return 0;
    for (;;) {
        g_writing = true;
        Drain(true);
        g_writer->Flush();
        g_writing = false;
        Sleep(kWriterPause);
    }
}

// Windows has already stopped the other threads. If the writer was in the middle of something, its data cannot be
// trusted, and the file stays as it is after a crash. This runs in DllMain, so it only completes the current file.
// A run that began after the last round of the writer, less than about 0.1 seconds ago, is not recorded.
void ProcessExit() {
    if (!g_writer || g_writing)
        return;
    Drain(false);
    // Without the last row, the log tells that the game has crashed.
    if (g_crashed)
        g_writer->Flush(true);
    else
        g_writer->Finish("exit");
#ifdef THROSE_MEASURE
    WriteMeasurement();
#endif
}

// Empty if it cannot be made. The loader uses the same parent folder.
std::wstring RunFolder() {
    wchar_t buf[MAX_PATH];
    const DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", buf, MAX_PATH);
    if (!n || n >= MAX_PATH)
        return {};
    std::wstring folder = buf;
    for (const wchar_t* name : {L"\\throse", L"\\runs"}) {
        folder += name;
        if (!CreateDirectoryW(folder.c_str(), nullptr) && GetLastError() != ERROR_ALREADY_EXISTS)
            return {};
    }
    return folder;
}

std::string LoaderJson(const ThroseHost& host) {
    // A version goes into the header as it is, so nothing that would need escaping is accepted.
    std::string version;
    if (host.size >= offsetof(ThroseHost, loader) + sizeof(host.loader) && host.loader)
        for (const char* c = host.loader; *c && version.size() < 32; c++)
            if (isalnum(static_cast<unsigned char>(*c)) || *c == '.' || *c == '-')
                version += *c;
    return "{\"version\":\"" + version + "\",\"route\":\"" + (host.route == kThroseThcrap ? "thcrap" : "proxy") + "\"}";
}
}  // namespace

extern "C" __declspec(dllexport) int32_t __cdecl throse_start(const ThroseHost* host) {
    if (host->version != kThroseInterface || host->size < kThroseHostMinSize)
        return kThroseFailed;
    g_game = IdentifyGame();
    if (!g_game)
        return kThroseDormant;
    TerminateOnAbort();
    g_healthy = host->healthy;
    const std::wstring folder = RunFolder();
    // Not a fault of this version, so it must not be counted as one.
    if (folder.empty())
        return kThroseDormant;
    LARGE_INTEGER frequency;
    QueryPerformanceFrequency(&frequency);
    g_frequency = frequency.QuadPart;
    g_writer = new Writer(*g_game, folder, LoaderJson(*host));
    const HANDLE t = CreateThread(nullptr, 0, WriterThread, nullptr, 0, nullptr);
    if (!t)
        return kThroseFailed;
    CloseHandle(t);
    AddVectoredExceptionHandler(0, NoteCrash);  // Not before, because a DLL that is unloaded must not leave it behind.
    StartSender(host->folder);
    return kThroseRunning;
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID process_ends) {
    if (reason == DLL_PROCESS_ATTACH)
        DisableThreadLibraryCalls(inst);
    if (reason == DLL_PROCESS_DETACH && process_ends)
        ProcessExit();
    return TRUE;
}
