// Tests how the loader chooses the recorder. Usage: loader_test.exe <folder of the DLLs>
// Every start runs in a child process. The groups of tests run at the same time, each with its own LOCALAPPDATA.
#include <stdio.h>
#include <windows.h>

#include <filesystem>
#include <fstream>
#include <iterator>
#include <string>

namespace fs = std::filesystem;

namespace {
int g_failed = 0;
fs::path g_build, g_root, g_self;

void Write(const fs::path& p, const std::string& s) {
    fs::create_directories(p.parent_path());
    std::ofstream(p, std::ios::binary) << s;
}

std::string ReadAll(const fs::path& p) {
    std::ifstream f(p, std::ios::binary);
    return {std::istreambuf_iterator<char>(f), {}};
}

void Recorder(const fs::path& folder, const char* mode) {
    fs::create_directories(folder);
    fs::copy_file(g_build / "fake_recorder.dll", folder / "throse.dll", fs::copy_options::overwrite_existing);
    Write(folder / "mode.txt", mode);
}

void Reset() {
    fs::remove_all(g_root);
    fs::create_directories(g_root / "game");
    fs::copy_file(g_build / "dinput8.dll", g_root / "game/dinput8.dll");
    fs::copy_file(g_build / "throse_thcrap.dll", g_root / "game/throse_thcrap.dll");
}

fs::path Version(const char* v) { return g_root / "throse/versions" / v; }
void Select(const std::string& s) { Write(g_root / "throse/current.txt", s); }

// Starts a process like a game. routes: p = proxy, t = thcrap plugin. end: exit or kill.
// Returns the recorders that ran in it. If one should run, it gets much more time than it needs: Windows can take
// seconds to load a DLL that it has not seen before.
std::string Start(const char* routes, const char* end, bool should_run) {
    fs::remove(g_root / "ran.txt");
    std::wstring cmd = L"\"" + g_self.wstring() + L"\" child " + fs::path(routes).wstring() + L" " +
                       fs::path(end).wstring() + (should_run ? L" 15000" : L" 2000");
    STARTUPINFOW si = {};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi;
    if (!CreateProcessW(nullptr, cmd.data(), nullptr, nullptr, FALSE, 0, nullptr, nullptr, &si, &pi))
        return "no process";
    const bool ended = WaitForSingleObject(pi.hProcess, 30000) == WAIT_OBJECT_0;
    if (!ended)
        TerminateProcess(pi.hProcess, 1);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    if (!ended)
        return "timeout";
    if (code != 0 && code != 99 && code != 3)
        return "exit code " + std::to_string(code);
    return ReadAll(g_root / "ran.txt");
}

void Expect(const char* what, const char* routes, const char* end, const std::string& want) {
    const ULONGLONG begin = GetTickCount64();
    const std::string got = Start(routes, end, !want.empty());
    const bool ok = got == want;
    printf("%s %s (%llu ms)", ok ? "ok  " : "FAIL", what, GetTickCount64() - begin);
    if (!ok)
        printf(": got \"%s\", expected \"%s\"", got.c_str(), want.c_str());
    printf("\n");
    if (!ok)
        g_failed++;
}

void ExpectCount(const char* what, const char* version, int64_t want) {
    std::error_code e;
    const fs::path p = g_root / "throse/starts" / version;
    const int64_t got = fs::exists(p) ? static_cast<int64_t>(fs::file_size(p, e)) : 0;
    printf("%s %s: count %lld\n", got == want ? "ok  " : "FAIL", what, static_cast<long long>(got));
    if (got != want)
        g_failed++;
}

// The C runtime of the games ends the process like this after a crash.
LONG WINAPI ExitOnCrash(EXCEPTION_POINTERS*) { ExitProcess(99); }

int Child(const std::string& routes, const std::string& end, int wait) {
    wchar_t root[MAX_PATH];
    GetEnvironmentVariableW(L"LOCALAPPDATA", root, MAX_PATH);
    const fs::path game = fs::path(root) / "game";
    SetUnhandledExceptionFilter(ExitOnCrash);
    HMODULE plugin = nullptr;
    for (const char r : routes) {
        const HMODULE h = LoadLibraryW((game / (r == 'p' ? "dinput8.dll" : "throse_thcrap.dll")).c_str());
        if (!h)
            return 13;
        if (r != 't')
            continue;
        const auto init = reinterpret_cast<int(__stdcall*)()>(GetProcAddress(h, "thcrap_plugin_init"));
        if (!init)
            return 14;
        // As thcrap does.
        if (init())
            FreeLibrary(h);
        else
            plugin = h;
    }
    // The proxy works on another thread. Wait for the recorder, then for the loader to finish.
    for (int t = 0; t < wait && !fs::exists(fs::path(root) / "ran.txt"); t += 10)
        Sleep(10);
    Sleep(300);
    if (plugin && !fs::exists(fs::path(root) / "ran.txt"))
        return 15;  // Active without a recorder.
    if (end == "kill")
        TerminateProcess(GetCurrentProcess(), 99);
    if (plugin)
        FreeLibrary(plugin);  // thcrap unloads its plugins before the process ends.
    return 0;
}

void Selection() {
    Reset();
    Expect("no recorder: nothing happens (proxy)", "p", "exit", "");
    Expect("no recorder: nothing happens (thcrap)", "t", "exit", "");

    Recorder(g_root / "game/throse", "run");
    Expect("bundled recorder (proxy)", "p", "exit", "throse:proxy ");
    Expect("bundled recorder (thcrap)", "t", "exit", "throse:thcrap ");

    Recorder(Version("1.0.0"), "run");
    Recorder(Version("1.1.0"), "run");
    Select("1.0.0\n");
    Expect("selected version (proxy)", "p", "exit", "1.0.0:proxy ");
    Expect("selected version (thcrap)", "t", "exit", "1.0.0:thcrap ");
    Expect("both routes: once, proxy first", "pt", "exit", "1.0.0:proxy ");
    Expect("both routes: once, plugin first", "tp", "exit", "1.0.0:thcrap ");
    Select("1.1.0\r\n1.0.0\r\n");
    Expect("switch to a new version", "p", "exit", "1.1.0:proxy ");
}

void KilledEarly() {
    Reset();
    Recorder(g_root / "game/throse", "run");
    Recorder(Version("1.0.0"), "run");
    Recorder(Version("1.1.0"), "run");
    Select("1.1.0\n1.0.0\n");
    Expect("killed early, 1st", "p", "kill", "1.1.0:proxy ");
    Expect("killed early, then a normal end", "p", "exit", "1.1.0:proxy ");
    Expect("the count was reset", "p", "kill", "1.1.0:proxy ");
    Expect("killed early, 2nd in a row", "p", "kill", "1.1.0:proxy ");
    Expect("back to the previous version", "p", "kill", "1.0.0:proxy ");
    Expect("the previous version again", "p", "kill", "1.0.0:proxy ");
    Expect("back to the bundled recorder", "p", "kill", "throse:proxy ");
    Expect("the bundled recorder again", "p", "kill", "throse:proxy ");
    Expect("nothing is left to try", "p", "exit", "");
    Recorder(Version("1.2.0"), "run");
    Select("1.2.0\n1.1.0\n");
    Expect("a new version works after that", "p", "exit", "1.2.0:proxy ");
}

void Healthy() {
    Reset();
    Recorder(Version("1"), "healthy");
    Select("1\n");
    for (int i = 0; i < 3; i++)
        Expect("killed after it was healthy", "p", "kill", "1:proxy ");
}

void Crash() {
    Reset();
    Recorder(Version("2"), "crash");
    Recorder(Version("1"), "run");
    Select("2\n1\n");
    Expect("crash while starting, 1st", "t", "exit", "2:thcrap ");
    Write(Version("2") / "mode.txt", "dormant");
    Expect("another program in between", "t", "exit", "2:thcrap ");
    Write(Version("2") / "mode.txt", "crash");
    Expect("crash while starting, 2nd", "t", "exit", "2:thcrap ");
    Expect("crash: back to the previous version", "t", "exit", "1:thcrap ");
}

void NormalEnd() {
    Reset();
    Recorder(Version("1"), "run");
    Select("1\n");
    for (const char* route : {"p", "t"}) {
        Expect("a normal end before it is healthy", route, "exit",
               std::string("1:") + (*route == 'p' ? "proxy " : "thcrap "));
        ExpectCount("a normal end before it is healthy", "1", 0);
    }
}

void CrashThroughExit() {
    for (const char* mode : {"violation", "abort"}) {
        Reset();
        Recorder(Version("2"), mode);
        Recorder(Version("1"), "run");
        Select("2\n1\n");
        Expect(mode, "p", "exit", "2:proxy ");
        ExpectCount(mode, "2", 1);
        Expect(mode, "t", "exit", "2:thcrap ");
        Expect("back to the previous version", "p", "exit", "1:proxy ");
    }
}

void EndWhileLoading() {
    for (const char* mode : {"slow load", "slow start"}) {
        Reset();
        Recorder(Version("1"), mode);
        Select("1\n");
        const char* ran = *(mode + 5) == 's' ? "1:proxy " : "";
        Expect(mode, "p", "exit", ran);
        ExpectCount("a normal end is not counted", "1", 0);
        Write(g_root / "throse/starts/1", "x");
        Expect(mode, "p", "exit", ran);
        ExpectCount("an earlier crash is still counted", "1", 1);
    }
}

void Shipped() {
    Reset();
    fs::create_directories(Version("1"));
    fs::copy_file(g_build / "throse.dll", Version("1") / "throse.dll");
    Select("1\n");
    for (const char* route : {"p", "t"}) {
        Expect("the real recorder stays dormant outside of a game", route, "exit", "");
        ExpectCount("the real recorder stays dormant outside of a game", "1", 0);
    }
}

void FailedStart() {
    Reset();
    Recorder(Version("2"), "fail");
    Recorder(Version("1"), "run");
    Select("2\n1\n");
    Expect("failed start, 1st", "p", "exit", "2:proxy ");
    Expect("failed start, 2nd", "p", "exit", "2:proxy ");
    Expect("failed: back to the previous version", "p", "exit", "1:proxy ");
}

void BrokenFiles() {
    Reset();
    Recorder(Version("1"), "run");
    for (const char* broken : {"", "This is not a DLL."}) {
        Write(Version("2") / "throse.dll", broken);
        Select("2\n1\n");
        Expect("broken file: the previous version at once", "p", "exit", "1:proxy ");
    }
    fs::copy_file(g_build / "throse_thcrap.dll", Version("2") / "throse.dll", fs::copy_options::overwrite_existing);
    Expect("a DLL without throse_start", "p", "exit", "1:proxy ");
    Select("3\n1\n");
    Expect("missing version", "p", "exit", "1:proxy ");
}

void InvalidSelection() {
    Reset();
    Recorder(Version("1"), "run");
    Recorder(g_root / "outside", "run");
    for (const char* bad : {"..\\..\\outside\n", "../../outside\n", "..\n", "", "\n\n"}) {
        Select(bad);
        Expect("invalid version name", "p", "exit", "");
    }
    Write(g_root / "throse/current.txt", std::string(100000, 'a'));
    Expect("oversized selection", "p", "exit", "");
    fs::remove_all(g_root / "throse/starts");
    Write(g_root / "throse/starts", "");
    Select("1\n");
    Expect("starts cannot be counted: nothing happens", "p", "exit", "");
}

void (*const kGroups[])() = {Selection,       KilledEarly, Healthy,     Crash,       NormalEnd,       CrashThroughExit,
                             EndWhileLoading, Shipped,     FailedStart, BrokenFiles, InvalidSelection};
constexpr int kGroupCount = sizeof(kGroups) / sizeof(*kGroups);

int RunGroup(int i) {
    // A name outside of ASCII, as in many user folders.
    g_root = fs::temp_directory_path() / (L"throse-\u6771\u65b9-" + std::to_wstring(GetCurrentProcessId()));
    SetEnvironmentVariableW(L"LOCALAPPDATA", g_root.c_str());
    // Printed at once, because the groups share the output.
    static char buffer[65536];
    setvbuf(stdout, buffer, _IOFBF, sizeof(buffer));
    try {
        kGroups[i]();
        fs::remove_all(g_root);
    } catch (const std::exception& e) {
        printf("FAIL group %d: %s\n", i, e.what());
        g_failed++;
    }
    fflush(stdout);
    return g_failed ? 1 : 0;
}

int RunAll() {
    HANDLE groups[kGroupCount];
    for (int i = 0; i < kGroupCount; i++) {
        std::wstring cmd = L"\"" + g_self.wstring() + L"\" \"" + g_build.wstring() + L"\" " + std::to_wstring(i);
        STARTUPINFOW si = {};
        si.cb = sizeof(si);
        PROCESS_INFORMATION pi;
        if (!CreateProcessW(nullptr, cmd.data(), nullptr, nullptr, TRUE, 0, nullptr, nullptr, &si, &pi))
            return 1;
        CloseHandle(pi.hThread);
        groups[i] = pi.hProcess;
    }
    int failed = 0;
    for (const HANDLE g : groups) {
        DWORD code = 1;
        WaitForSingleObject(g, INFINITE);
        if (!GetExitCodeProcess(g, &code) || code)
            failed++;
    }
    printf("%d of %d groups failed\n", failed, kGroupCount);
    return failed ? 1 : 0;
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    // A crash in a child must not wait for a person. The children inherit this.
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    if (argc == 5)
        return Child(fs::path(argv[2]).string(), fs::path(argv[3]).string(), _wtoi(argv[4]));
    if (argc != 2 && argc != 3)
        return 2;
    g_build = fs::absolute(argv[1]);
    wchar_t self[MAX_PATH];
    GetModuleFileNameW(nullptr, self, MAX_PATH);
    g_self = self;
    return argc == 2 ? RunAll() : RunGroup(_wtoi(argv[2]));
}
