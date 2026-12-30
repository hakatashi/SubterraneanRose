// Starts the game with the driver injected: scenario_launch.exe <game exe> <driver dll>
// The driver has to be in place before the game reads the clock or the keyboard, so the game starts suspended.
// Nothing is put in the folder of the game: what is tested there are the files that are distributed.
#include <stdio.h>
#include <windows.h>

namespace {
int Fail(const char* what, HANDLE process = nullptr) {
    fprintf(stderr, "launch: %s failed (%lu)\n", what, GetLastError());
    if (process)
        TerminateProcess(process, 1);
    return 120;
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc != 3)
        return Fail("arguments");
    wchar_t dll[MAX_PATH];
    const DWORD length = GetFullPathNameW(argv[2], MAX_PATH, dll, nullptr);
    if (!length || length >= MAX_PATH)
        return Fail("GetFullPathName");

    STARTUPINFOW si = {};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi;
    if (!CreateProcessW(argv[1], nullptr, nullptr, nullptr, FALSE, CREATE_SUSPENDED, nullptr, nullptr, &si, &pi))
        return Fail("CreateProcess");

    const SIZE_T size = (length + 1) * sizeof(wchar_t);
    void* const path = VirtualAllocEx(pi.hProcess, nullptr, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!path || !WriteProcessMemory(pi.hProcess, path, dll, size, nullptr))
        return Fail("WriteProcessMemory", pi.hProcess);
    // kernel32.dll has the same address in all processes of the same bitness.
    const auto load =
        reinterpret_cast<LPTHREAD_START_ROUTINE>(GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "LoadLibraryW"));
    const HANDLE thread = CreateRemoteThread(pi.hProcess, nullptr, 0, load, path, 0, nullptr);
    if (!thread)
        return Fail("CreateRemoteThread", pi.hProcess);
    WaitForSingleObject(thread, INFINITE);
    DWORD module = 0;
    if (!GetExitCodeThread(thread, &module) || !module)
        return Fail("loading the driver", pi.hProcess);

    ResumeThread(pi.hThread);
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("exit 0x%lx\n", code);
    return 0;
}
