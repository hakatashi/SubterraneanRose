// Proxy DLL, placed in the game folder as dinput8.dll. The real work is forwarded to the DLL of Windows.
#include "loader.h"

namespace {
FARPROC Real(const char* name) {
    static const HMODULE dll = [] {
        wchar_t path[MAX_PATH + 16];
        const UINT n = GetSystemDirectoryW(path, MAX_PATH);
        if (!n || n >= MAX_PATH)
            return HMODULE{};
        lstrcatW(path, L"\\dinput8.dll");
        return LoadLibraryW(path);
    }();
    return dll ? GetProcAddress(dll, name) : nullptr;
}
}  // namespace

extern "C" {
HRESULT WINAPI Proxy_DirectInput8Create(HINSTANCE inst, DWORD ver, const void* iid, void** out, void* outer) {
    using F = HRESULT(WINAPI*)(HINSTANCE, DWORD, const void*, void**, void*);
    const F f = reinterpret_cast<F>(Real("DirectInput8Create"));
    return f ? f(inst, ver, iid, out, outer) : E_FAIL;
}
HRESULT WINAPI Proxy_DllGetClassObject(const void* clsid, const void* iid, void** out) {
    using F = HRESULT(WINAPI*)(const void*, const void*, void**);
    const F f = reinterpret_cast<F>(Real("DllGetClassObject"));
    return f ? f(clsid, iid, out) : E_FAIL;
}
HRESULT WINAPI Proxy_DllCanUnloadNow() { return S_FALSE; }
HRESULT WINAPI Proxy_DllRegisterServer() { return S_OK; }
HRESULT WINAPI Proxy_DllUnregisterServer() { return S_OK; }
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID exiting) {
    if (reason == DLL_PROCESS_ATTACH) {
        DisableThreadLibraryCalls(inst);
        LoaderStartAsync(kThroseProxy);
    } else if (reason == DLL_PROCESS_DETACH && exiting) {
        LoaderProcessExit();
    }
    return TRUE;
}
