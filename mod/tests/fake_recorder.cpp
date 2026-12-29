// Stands in for the recorder in loader_test. mode.txt in its folder decides what it does.
#include <stdio.h>
#include <windows.h>

#include <string>

#include "../src/shared/host.h"

extern "C" __declspec(dllexport) int32_t __cdecl throse_start(const ThroseHost* host) {
    const std::wstring folder = host->folder;
    char mode[16] = {};
    if (FILE* f = _wfopen((folder + L"\\mode.txt").c_str(), L"rb")) {
        fread(mode, 1, sizeof(mode) - 1, f);
        fclose(f);
    }
    if (FILE* f = _wfopen((std::wstring(_wgetenv(L"LOCALAPPDATA")) + L"\\ran.txt").c_str(), L"ab")) {
        fprintf(f, "%ls:%s ", folder.substr(folder.find_last_of(L'\\') + 1).c_str(),
                host->route == kThroseProxy ? "proxy" : "thcrap");
        fclose(f);
    }
    if (host->version != kThroseInterface || host->size != sizeof(ThroseHost)) return kThroseFailed;
    const std::string m = mode;
    if (m == "crash") TerminateProcess(GetCurrentProcess(), 99);
    if (m == "healthy") host->healthy();
    return m == "dormant" ? kThroseDormant : m == "fail" ? kThroseFailed : kThroseRunning;
}
