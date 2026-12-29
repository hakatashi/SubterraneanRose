#pragma once
#include "../shared/host.h"

// Loads the recorder. Returns true if it is running in this process. Must not be called from DllMain.
bool LoaderStart(ThroseRoute route);

// Same as LoaderStart, but loads the recorder on another thread, so it can be called from DllMain.
void LoaderStartAsync(ThroseRoute route, HINSTANCE self);

// Call from DllMain when the process ends normally.
void LoaderProcessExit();
