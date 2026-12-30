#pragma once
#include <signal.h>
#include <windows.h>

// abort() ends the process with _exit(), which looks like a normal end to the loader.
// The recorder calls this first, so that abort() and uncaught C++ exceptions are counted as crashes.
inline void TerminateOnAbort() {
    signal(SIGABRT, [](int) { TerminateProcess(GetCurrentProcess(), 3); });
}
