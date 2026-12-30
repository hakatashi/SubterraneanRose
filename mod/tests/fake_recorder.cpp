// Stands in for the recorder in loader_test. mode.txt in its folder decides what it does.
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>

#include <string>

#include "../src/shared/abort.h"
#include "../src/shared/host.h"

namespace {
std::string Mode(const std::wstring& folder) {
    char mode[16] = {};
    if (FILE* f = _wfopen((folder + L"\\mode.txt").c_str(), L"rb")) {
        fread(mode, 1, sizeof(mode) - 1, f);
        fclose(f);
    }
    return mode;
}

DWORD WINAPI CrashLater(void* how) {
    Sleep(100);
    if (how)
        abort();
    *static_cast<volatile int*>(nullptr) = 0;
    return 0;
}
}  // namespace

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID) {
    if (reason != DLL_PROCESS_ATTACH)
        return TRUE;
    wchar_t path[MAX_PATH] = L"";
    GetModuleFileNameW(inst, path, MAX_PATH);
    const std::wstring p = path;
    if (Mode(p.substr(0, p.find_last_of(L'\\'))) == "slow load")
        Sleep(4000);
    return TRUE;
}

extern "C" __declspec(dllexport) int32_t __cdecl throse_start(const ThroseHost* host) {
    const std::wstring folder = host->folder;
    if (FILE* f = _wfopen((std::wstring(_wgetenv(L"LOCALAPPDATA")) + L"\\ran.txt").c_str(), L"ab")) {
        fprintf(f, "%ls:%s ", folder.substr(folder.find_last_of(L'\\') + 1).c_str(),
                host->route == kThroseProxy ? "proxy" : "thcrap");
        fclose(f);
    }
    if (host->version != kThroseInterface || host->size != sizeof(ThroseHost))
        return kThroseFailed;
    const std::string m = Mode(folder);
    TerminateOnAbort();
    if (m == "slow start")
        Sleep(4000);
    if (m == "violation")
        CloseHandle(CreateThread(nullptr, 0, CrashLater, nullptr, 0, nullptr));
    if (m == "abort")
        CloseHandle(CreateThread(nullptr, 0, CrashLater, const_cast<char*>(""), 0, nullptr));
    if (m == "crash")
        TerminateProcess(GetCurrentProcess(), 99);
    if (m == "healthy")
        host->healthy();
    return m == "dormant" ? kThroseDormant : m == "fail" ? kThroseFailed : kThroseRunning;
}
