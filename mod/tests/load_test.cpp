// Loads the built DLLs in a process that is not a game. Usage: load_test.exe <folder of the DLLs>
#include <stdio.h>
#include <windows.h>

#include <string>

namespace {
int g_failed = 0;

void Check(bool ok, const char* what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) g_failed++;
}
}  // namespace

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    char dir[MAX_PATH];
    if (!GetFullPathNameA(argv[1], sizeof(dir), dir, nullptr)) return 2;
    const std::string base = std::string(dir) + "\\";

    // The full path makes sure that the proxy is loaded, not the DLL of Windows.
    const HMODULE proxy = LoadLibraryA((base + "dinput8.dll").c_str());
    Check(proxy != nullptr, "load the proxy DLL");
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

    const HMODULE plugin = LoadLibraryA((base + "throse_thcrap.dll").c_str());
    Check(plugin != nullptr, "load the thcrap plugin");
    using Init = int(__stdcall*)();
    const auto init = plugin ? reinterpret_cast<Init>(GetProcAddress(plugin, "thcrap_plugin_init")) : nullptr;
    Check(init != nullptr, "find thcrap_plugin_init");
    if (init) Check(init() != 0, "the plugin asks to be unloaded outside of a game");

    Check(LoadLibraryA((base + "throse.dll").c_str()) != nullptr, "load the recorder");
    return g_failed ? 1 : 0;
}
