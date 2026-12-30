#pragma once
// Only in the build for measurements (`make measure`), which is never distributed.
// Writes the time that the game thread spends in the recorder, and all frames as they were read, to
// %LOCALAPPDATA%\throse\measure. tests/rows_test.cpp can turn the frames into rows again without the game.
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>

#include <string>

#include "frame.h"

inline int64_t g_measuredTicks, g_measuredMax, g_measuredFrames;
struct SlowFrame {
    int64_t tick, time;
};
inline SlowFrame g_slow[100];  // Those that took more than a millisecond.
inline int g_slowCount;

struct Stopwatch {
    LARGE_INTEGER start;
    Stopwatch() { QueryPerformanceCounter(&start); }
    void Stop(int64_t tick) const {
        LARGE_INTEGER end;
        QueryPerformanceCounter(&end);
        const int64_t t = end.QuadPart - start.QuadPart;
        g_measuredTicks += t;
        g_measuredFrames++;
        if (t > g_measuredMax)
            g_measuredMax = t;
        LARGE_INTEGER frequency;
        QueryPerformanceFrequency(&frequency);
        if (t * 1000 > frequency.QuadPart && g_slowCount < 100)
            g_slow[g_slowCount++] = {tick, t};
    }
};

inline FILE* OpenMeasurement(const wchar_t* name) {
    const std::wstring folder = std::wstring(_wgetenv(L"LOCALAPPDATA")) + L"\\throse\\measure";
    CreateDirectoryW(folder.c_str(), nullptr);
    return _wfopen((folder + L"\\" + name).c_str(), L"wb");
}

inline void KeepFrame(const Frame& f) {
    static FILE* const file = OpenMeasurement(L"frames.bin");
    if (file)
        fwrite(&f, sizeof(f), 1, file);
}

inline void WriteMeasurement() {
    LARGE_INTEGER frequency;
    QueryPerformanceFrequency(&frequency);
    FILE* const file = OpenMeasurement(L"time.txt");
    if (!file || !g_measuredFrames)
        return;
    const double us = 1e6 / static_cast<double>(frequency.QuadPart);
    fprintf(file, "frames %.0f\naverage %.2f us\nlongest %.2f us\n", static_cast<double>(g_measuredFrames),
            static_cast<double>(g_measuredTicks) * us / static_cast<double>(g_measuredFrames),
            static_cast<double>(g_measuredMax) * us);
    for (int i = 0; i < g_slowCount; i++)
        fprintf(file, "frame %.0f: %.0f us\n", static_cast<double>(g_slow[i].tick),
                static_cast<double>(g_slow[i].time) * us);
    fclose(file);
}
