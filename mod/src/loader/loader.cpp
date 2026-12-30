// Finds and loads the recorder. The rules are described in mod/README.md.
// If anything goes wrong, the game must start as if the loader were not there.
#include "loader.h"

#include <stdio.h>

#include <atomic>
#include <string>

#include "../shared/version.h"

namespace {
constexpr int kMaxUnfinishedStarts = 2;

// One byte is appended to this file at every start, and the file is deleted when the start turns out to be fine.
// Its size is therefore the number of consecutive starts that did not finish.
wchar_t g_starts[1024];
ThroseRoute g_route;

// What to do with the count when the process ends.
enum class Start {
    kSettled,  // Nothing. The count is already right.
    kLoading,  // The recorder did not get to run, so take back this start.
    kRunning,  // The game ended normally, so forget all unfinished starts.
};
std::atomic<Start> g_start{Start::kSettled};
std::atomic<bool> g_crashed{false};

// The C runtime of a game may end the process with ExitProcess after a crash, which looks like a normal end.
// This is the last of the vectored handlers, but it also sees errors that the game handles by itself.
LONG CALLBACK NoteCrash(EXCEPTION_POINTERS* e) {
    if ((e->ExceptionRecord->ExceptionCode & 0xF0000000) == 0xC0000000)
        g_crashed = true;
    return EXCEPTION_CONTINUE_SEARCH;
}

void __cdecl ConfirmStart() {
    if (g_start.exchange(Start::kSettled) != Start::kSettled)
        DeleteFileW(g_starts);
}

// Used while the process ends, so it must not allocate memory.
int64_t FileSize(const wchar_t* path) {
    WIN32_FILE_ATTRIBUTE_DATA d;
    if (!GetFileAttributesExW(path, GetFileExInfoStandard, &d))
        return -1;
    if (d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)
        return -1;
    return static_cast<int64_t>(d.nFileSizeHigh) << 32 | d.nFileSizeLow;
}

bool AddStart() {
    const HANDLE f = CreateFileW(g_starts, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                                 nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (f == INVALID_HANDLE_VALUE)
        return false;
    DWORD n = 0;
    const bool ok = WriteFile(f, "x", 1, &n, nullptr) && n == 1;
    CloseHandle(f);
    return ok;
}

// Takes back only the start of this process, so that earlier crashes are still counted.
void UndoStart() {
    if (FileSize(g_starts) <= 1) {
        DeleteFileW(g_starts);
        return;
    }
    const HANDLE f = CreateFileW(g_starts, GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                                 nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (f == INVALID_HANDLE_VALUE)
        return;
    if (SetFilePointer(f, -1, nullptr, FILE_END) != INVALID_SET_FILE_POINTER)
        SetEndOfFile(f);
    CloseHandle(f);
}

// Whichever loader calls this first in the process wins. The handle is kept until the process ends.
// The name must never change: loaders of different versions have to recognize each other.
bool ClaimProcess() {
    wchar_t name[64];
    swprintf(name, 64, L"Local\\throse-loader-%lu", GetCurrentProcessId());
    const HANDLE h = CreateMutexW(nullptr, FALSE, name);
    if (!h)
        return false;
    if (GetLastError() != ERROR_ALREADY_EXISTS)
        return true;
    CloseHandle(h);
    return false;
}

// The name becomes a part of a path, so anything unexpected is rejected.
bool IsVersionName(const std::wstring& s) {
    if (s.empty() || s.size() > 32 || s[0] == L'.')
        return false;
    return s.find_first_not_of(L"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.-") == s.npos;
}

// The first line is the version to use, the second line is the one before it.
void ReadVersions(const std::wstring& path, std::wstring (&out)[2]) {
    const HANDLE f = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                                 nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (f == INVALID_HANDLE_VALUE)
        return;
    char buf[256];
    DWORD n = 0;
    if (!ReadFile(f, buf, sizeof(buf), &n, nullptr))
        n = 0;
    CloseHandle(f);
    int line = 0;
    for (DWORD i = 0; i < n && line < 2; i++) {
        if (buf[i] == '\n')
            line++;
        else if (buf[i] != '\r')
            out[line] += static_cast<wchar_t>(static_cast<unsigned char>(buf[i]));
    }
}

std::wstring DataFolder() {
    wchar_t buf[MAX_PATH];
    const DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", buf, MAX_PATH);
    return n && n < MAX_PATH ? std::wstring(buf) + L"\\throse" : std::wstring();
}

std::wstring LoaderFolder() {
    HMODULE self;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                            reinterpret_cast<LPCWSTR>(&ClaimProcess), &self))
        return {};
    wchar_t buf[MAX_PATH];
    const DWORD n = GetModuleFileNameW(self, buf, MAX_PATH);
    if (!n || n >= MAX_PATH)
        return {};
    const std::wstring path = buf;
    return path.substr(0, path.find_last_of(L'\\'));
}

enum class Outcome { kRunning, kTryNext, kStop };

Outcome Try(const std::wstring& folder, const std::wstring& starts) {
    const std::wstring dll = folder + L"\\throse.dll";
    if (FileSize(dll.c_str()) <= 0 || starts.size() >= sizeof(g_starts) / sizeof(*g_starts))
        return Outcome::kTryNext;
    if (FileSize(starts.c_str()) >= kMaxUnfinishedStarts)
        return Outcome::kTryNext;
    lstrcpyW(g_starts, starts.c_str());
    // Without the count, a broken version could never be abandoned.
    if (!AddStart())
        return Outcome::kStop;
    g_start = Start::kLoading;

    // Keep Windows from showing a message box if the file is broken.
    DWORD mode = 0;
    SetThreadErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX, &mode);
    const HMODULE h = LoadLibraryExW(dll.c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    SetThreadErrorMode(mode, nullptr);
    const auto start = h ? reinterpret_cast<ThroseStart>(GetProcAddress(h, "throse_start")) : nullptr;
    if (!start) {
        if (h)
            FreeLibrary(h);
        if (g_start.exchange(Start::kSettled) == Start::kLoading)
            UndoStart();
        return Outcome::kTryNext;
    }

    const ThroseHost host = {sizeof(host), kThroseInterface, g_route, folder.c_str(), ConfirmStart, THROSE_VERSION};
    const int32_t result = start(&host);
    if (result == kThroseRunning) {
        // The recorder may have called healthy already.
        Start loading = Start::kLoading;
        g_start.compare_exchange_strong(loading, Start::kRunning);
        return Outcome::kRunning;
    }
    // A failed start stays counted even if the game ends normally.
    if (g_start.exchange(Start::kSettled) == Start::kLoading && result == kThroseDormant)
        UndoStart();
    FreeLibrary(h);
    return Outcome::kStop;
}

// The code of this DLL is needed until the process ends.
bool Pin() {
    HMODULE self;
    return GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                              reinterpret_cast<LPCWSTR>(&ClaimProcess), &self);
}

bool FindRecorder() {
    const std::wstring data = DataFolder(), here = LoaderFolder();
    if (data.empty() || here.empty())
        return false;
    const std::wstring starts = data + L"\\starts";
    CreateDirectoryW(data.c_str(), nullptr);
    CreateDirectoryW(starts.c_str(), nullptr);

    std::wstring versions[2];
    ReadVersions(data + L"\\current.txt", versions);
    for (const std::wstring& v : versions) {
        if (!IsVersionName(v))
            continue;
        const Outcome o = Try(data + L"\\versions\\" + v, starts + L"\\" + v);
        if (o != Outcome::kTryNext)
            return o == Outcome::kRunning;
    }

    // The recorder that came with the loader. Its time stamp is in the name, so that a replaced file starts afresh.
    const std::wstring bundled = here + L"\\throse";
    WIN32_FILE_ATTRIBUTE_DATA d;
    if (!GetFileAttributesExW((bundled + L"\\throse.dll").c_str(), GetFileExInfoStandard, &d))
        return false;
    wchar_t name[64];
    swprintf(name, 64, L"\\bundled_%08lx%08lx", d.ftLastWriteTime.dwHighDateTime, d.ftLastWriteTime.dwLowDateTime);
    return Try(bundled, starts + name) == Outcome::kRunning;
}

bool Load() {
    void* const handler = AddVectoredExceptionHandler(0, NoteCrash);
    if (FindRecorder())
        return true;
    if (handler)
        RemoveVectoredExceptionHandler(handler);
    return false;
}

DWORD WINAPI LoadThread(void*) {
    Load();
    return 0;
}
}  // namespace

bool LoaderStart(ThroseRoute route) {
    if (!ClaimProcess())
        return false;
    g_route = route;
    if (!Load())
        return false;
    // thcrap unloads its plugins before the process ends, which would hide the end from this DLL.
    Pin();
    return true;
}

void LoaderStartAsync(ThroseRoute route) {
    if (!ClaimProcess() || !Pin())
        return;
    g_route = route;
    // Windows starts the thread only after DllMain has returned.
    if (const HANDLE t = CreateThread(nullptr, 0, LoadThread, nullptr, 0, nullptr))
        CloseHandle(t);
}

void LoaderProcessExit() {
    if (g_crashed)
        return;
    const Start s = g_start.exchange(Start::kSettled);
    if (s == Start::kLoading)
        UndoStart();
    if (s == Start::kRunning)
        DeleteFileW(g_starts);
}
