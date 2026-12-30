// thcrap plugin, placed in the bin folder of thcrap.
#include "loader.h"

// thcrap unloads the DLL if this returns a nonzero value.
extern "C" int __stdcall thcrap_plugin_init() { return LoaderStart(Route::kThcrap) ? 0 : 1; }

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) DisableThreadLibraryCalls(inst);
    return TRUE;
}
