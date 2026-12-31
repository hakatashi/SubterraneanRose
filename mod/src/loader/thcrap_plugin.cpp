// thcrap plugin, placed in the bin folder of thcrap.
#include "loader.h"

// thcrap unloads the DLL if this returns a nonzero value.
extern "C" int __stdcall thcrap_plugin_init() { return LoaderStart(kThroseThcrap) ? 0 : 1; }

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID exiting) {
    if (reason == DLL_PROCESS_ATTACH)
        DisableThreadLibraryCalls(inst);
    else if (reason == DLL_PROCESS_DETACH && exiting)
        LoaderProcessExit();
    return TRUE;
}
