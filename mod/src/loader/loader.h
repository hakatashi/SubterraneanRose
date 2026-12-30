#pragma once
#include <windows.h>

// How the loader got into the game.
enum class Route { kProxy, kThcrap };

// Starts recording. Returns false if there is nothing to do in this process.
// Loading the recorder is not implemented yet, so this always returns false.
bool LoaderStart(Route route);
