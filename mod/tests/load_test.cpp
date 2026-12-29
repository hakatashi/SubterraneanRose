// Loads the built DLLs in a process that is not a game. Usage: load_test.exe <folder of the DLLs>
#include <stdio.h>
#include <windows.h>

#include <string>

#include "../src/shared/host.h"

namespace {
int g_failed = 0;

void Check(bool ok, const char* what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) g_failed++;
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc != 2) return 2;
    wchar_t dir[MAX_PATH];
    if (!GetFullPathNameW(argv[1], MAX_PATH, dir, nullptr)) return 2;
    const std::wstring base = std::wstring(dir) + L"\\";

    // The full path makes sure that the proxy is loaded, not the DLL of Windows.
    const HMODULE proxy = LoadLibraryW((base + L"dinput8.dll").c_str());
    Check(proxy != nullptr, "load the proxy DLL");
    wchar_t loaded[MAX_PATH] = L"";
    GetModuleFileNameW(proxy, loaded, MAX_PATH);
    HRSRC version = FindResourceW(proxy, MAKEINTRESOURCEW(1), MAKEINTRESOURCEW(16));
    Check(!version && !lstrcmpiW(loaded, (base + L"dinput8.dll").c_str()), "it is not the DLL of the system");
    using Create = HRESULT(WINAPI*)(HINSTANCE, DWORD, const GUID*, void**, void*);
    const auto create = proxy ? reinterpret_cast<Create>(GetProcAddress(proxy, "DirectInput8Create")) : nullptr;
    Check(create != nullptr, "find DirectInput8Create");
    if (create) {
        const GUID iid = {0xbf798030, 0x483a, 0x4da2, {0xaa, 0x99, 0x5d, 0x64, 0xed, 0x36, 0x97, 0x00}};  // IDirectInput8A
        IUnknown* input = nullptr;
        const HRESULT hr = create(GetModuleHandleA(nullptr), 0x0800, &iid, reinterpret_cast<void**>(&input), nullptr);
        Check(SUCCEEDED(hr) && input, "forward DirectInput8Create to Windows");
        if (input) input->Release();
    }

    const HMODULE plugin = LoadLibraryW((base + L"throse_thcrap.dll").c_str());
    Check(plugin != nullptr, "load the thcrap plugin");
    using Init = int(__stdcall*)();
    const auto init = plugin ? reinterpret_cast<Init>(GetProcAddress(plugin, "thcrap_plugin_init")) : nullptr;
    Check(init != nullptr, "find thcrap_plugin_init");
    if (init) Check(init() != 0, "the plugin asks to be unloaded outside of a game");

    const HMODULE recorder = LoadLibraryW((base + L"throse.dll").c_str());
    const auto start = recorder ? reinterpret_cast<ThroseStart>(GetProcAddress(recorder, "throse_start")) : nullptr;
    Check(start != nullptr, "find throse_start");
    if (start) {
        ThroseHost host = {sizeof(host), kThroseInterface, kThroseProxy, L"", [] {}};
        Check(start(&host) == kThroseDormant, "the recorder stays dormant outside of a game");
        host.version++;
        Check(start(&host) == kThroseFailed, "the recorder refuses an unknown interface");
    }
    return g_failed ? 1 : 0;
}
