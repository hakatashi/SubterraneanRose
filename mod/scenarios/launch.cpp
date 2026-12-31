// Starts the game with the driver injected: scenario_launch.exe <game exe> <driver dll>
// or injects it into a game that another tool has started: scenario_launch.exe --attach <process ID> <driver dll>
// Then it waits for the end of the game, and prints how it ended.
// In the first case, the driver has to be in place before the game reads the clock or the keyboard, so the game starts
// suspended. Nothing is put in the folder of the game: what is tested there are the files that are distributed.
#include <stdio.h>
#include <windows.h>

namespace {
// Stops the game if there is one, so that a test can never go on without the driver.
int Fail(const char* what, HANDLE process = nullptr) {
    fprintf(stderr, "launch: %s failed (%lu)\n", what, GetLastError());
    if (process)
        TerminateProcess(process, 1);
    return 120;
}

// Returns what failed, or null.
const char* Inject(HANDLE process, const wchar_t* dll) {
    const SIZE_T size = (wcslen(dll) + 1) * sizeof(wchar_t);
    void* const path = VirtualAllocEx(process, nullptr, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!path || !WriteProcessMemory(process, path, dll, size, nullptr))
        return "WriteProcessMemory";
    // kernel32.dll has the same address in all processes of the same bitness.
    const auto load =
        reinterpret_cast<LPTHREAD_START_ROUTINE>(GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "LoadLibraryW"));
    const HANDLE thread = CreateRemoteThread(process, nullptr, 0, load, path, 0, nullptr);
    if (!thread)
        return "CreateRemoteThread";
    WaitForSingleObject(thread, INFINITE);
    DWORD module = 0;
    return GetExitCodeThread(thread, &module) && module ? nullptr : "loading the driver";
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    const bool attach = argc == 4 && !wcscmp(argv[1], L"--attach");
    if (argc != 3 && !attach)
        return Fail("arguments");
    wchar_t dll[MAX_PATH];
    const DWORD length = GetFullPathNameW(argv[argc - 1], MAX_PATH, dll, nullptr);
    if (!length || length >= MAX_PATH)
        return Fail("GetFullPathName");

    PROCESS_INFORMATION pi = {};
    if (attach) {
        pi.hProcess = OpenProcess(PROCESS_ALL_ACCESS, FALSE, wcstoul(argv[2], nullptr, 10));
        if (!pi.hProcess)
            return Fail("OpenProcess");
    } else {
        STARTUPINFOW si = {};
        si.cb = sizeof(si);
        if (!CreateProcessW(argv[1], nullptr, nullptr, nullptr, FALSE, CREATE_SUSPENDED, nullptr, nullptr, &si, &pi))
            return Fail("CreateProcess");
    }
    if (const char* const failed = Inject(pi.hProcess, dll))
        return Fail(failed, pi.hProcess);

    if (!attach)
        ResumeThread(pi.hThread);
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("exit 0x%lx\n", code);
    return 0;
}
