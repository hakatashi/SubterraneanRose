// Plays the game automatically. Only for tests; never distributed.
// It replaces the keyboard and the clock of the game, takes away the gamepad, and follows the steps in the environment
// variable THROSE_SCENARIO (separated by spaces). They are described in docs/procedures/scenarios-on-wine.md.
//   THROSE_SCENARIO_OUT    folder for driver.log (the steps) and trace.log (the values of the game)
//   THROSE_SCENARIO_SPEED  how many times faster than real time the game runs
//   THROSE_SCENARIO_DRAW   1 to draw the screen, which is much slower without a GPU
//
// It also writes to the memory of the game: the seed of the random numbers, so that every run is the same,
// the unlocked stages of the practice mode and Extra, and what thprac changes in the code (steps "god", "mortal",
// "cheat" and "uncheat").
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>

#include <algorithm>
#include <string>
#include <utility>
#include <vector>

#include "../src/recorder/stage_clock.h"

namespace {
// th11 ver 1.00a, which is always loaded at 0x400000. See appendix A.3 of docs/design.md.
constexpr DWORD kTimeDateStamp = 0x489526fa;
constexpr uintptr_t kScore = 0x4a56e4, kPower = 0x4a56e8, kCharacter = 0x4a5710, kShot = 0x4a5714, kLives = 0x4a5718,
                    kPieces = 0x4a571c, kDifficulty = 0x4a5720, kStage = 0x4a5728, kFrame = 0x4a5734,
                    kContinues = 0x4a573c, kGraze = 0x4a5754, kNextMode = 0x4c37d8, kRandom = 0x4c2f00,
                    kDevice = 0x4c3288, kActive = 0x4c3d94, kFlags = 0x4c3810;
constexpr uintptr_t kGame = 0x4a8e88, kPauseMenu = 0x4a8eb0, kPlayer = 0x4a8eb4, kReplay = 0x4a8eb8,
                    kScoreFile = 0x4a8ebc, kTitleMenu = 0x4a8ecc, kBomb = 0x4a8d64;
constexpr uint16_t kSeed = 0x1234;
constexpr uint32_t kUseDirectInput = 0x400, kUseDirectInputPad = 0x800;  // In kFlags.

template <typename T = int32_t>
T Get(uintptr_t at) {
    return *reinterpret_cast<const volatile T*>(at);
}
uintptr_t Ptr(uintptr_t at) { return Get<uintptr_t>(at); }

struct Step {
    std::string name, text;
    std::vector<std::string> args;
    int Number(size_t i) const { return i < args.size() ? atoi(args[i].c_str()) : 0; }
    bool Is(const char* arg) const { return !args.empty() && args[0] == arg; }
};
std::vector<Step> g_steps;
size_t g_at;
FILE *g_log, *g_trace;
int g_tick;                        // How many times the game has read the keyboard.
int g_key, g_keyUntil, g_nextKey;  // A key is held for some ticks, and the next one has to wait.
bool g_chosen;                     // The step has made its choice, and waits for the menu to close.
bool g_saved;
int g_wait;
int g_shot;  // 0 to 2 are the shots of Reimu, 3 to 5 those of Marisa.
StageClock g_clock;

decltype(&GetKeyboardState) g_getKeyboardState;
decltype(&QueryPerformanceCounter) g_queryPerformanceCounter;
decltype(&GetTickCount) g_timeGetTime;
LONGLONG g_counterStart;
DWORD g_timeStart;
double g_speed = 1;
bool g_draw;

void Say(const char* what, const std::string& step) {
    fprintf(g_log, "%d\t%s\t%s\n", g_tick, what, step.c_str());
    fflush(g_log);
}

// The loader hides a recorder that could not be loaded, and other tools may fail without a message, so the test has to
// know what was really there.
void SayModules() {
    const std::pair<const char*, const wchar_t*> modules[] = {
        {"recorder", L"throse.dll"}, {"thcrap", L"thcrap.dll"}, {"thprac", L"thprac.exe"}};
    for (const auto& [name, file] : modules)
        Say(name, GetModuleHandleW(file) ? "loaded" : "missing");
}

void Next() {
    Say("done", g_steps[g_at].text);
    g_at++;
    g_chosen = g_saved = false;
    g_wait = 0;
}

void Press(int key) {
    if (g_tick < g_nextKey)
        return;
    g_key = key;
    g_keyUntil = g_tick + 3;
    g_nextKey = g_tick + 14;
}

// Moves the cursor of a menu, and presses Z when it is at the right place.
bool Choose(int cursor, int wanted, int forward = VK_DOWN) {
    if (cursor != wanted) {
        Press(forward);
        return false;
    }
    if (g_tick < g_nextKey)
        return false;
    Press('Z');
    return true;
}

enum TitleScreen {
    kTitle = 1,
    kDifficultyScreen = 5,
    kCharacterScreen,
    kShotScreen,
    kStageScreen,
    kReplayScreen = 11,
    kNameScreen = 14,
    kSaveScreen
};

// Through the ending and the screens after it, until the title takes input.
void DriveToTitle(const Step& step) {
    const uintptr_t menu = Ptr(kTitleMenu);
    if (!menu) {
        Press('Z');
        return;
    }
    const int screen = Get(menu + 0x1c), phase = Get(menu + 0x20);
    if (screen == kSaveScreen && phase == 3) {  // The name of the replay.
        Press('Z');
        g_saved = true;
    }
    if (phase != 2)
        return;  // Still moving.
    if (screen == kTitle)
        Next();
    if (screen == kNameScreen)
        Press('Z');  // Fills the name, after which the cursor is at the end.
    if (screen == kSaveScreen)
        Press(step.Is("save") && !g_saved ? 'Z' : 'X');
}

// Extra is open after a clear with any shot. The title looks at this only when it opens, and then makes a list of the
// items that the cursor skips. On a PC the driver begins after that, so the list is emptied too. Nothing else is in it.
void UnlockExtra(uintptr_t menu) {
    for (int shot = 0; shot < 6; shot++)
        *reinterpret_cast<volatile uint8_t*>(Ptr(kScoreFile) + 0x2ddf0 + shot) |= 0x10;
    *reinterpret_cast<volatile int32_t*>(menu + 0xf8) = 0;
}

// From the title to the start of a stage. The screens keep their last cursor, so it is always read.
void DriveTitle(const Step& step) {
    const uintptr_t menu = Ptr(kTitleMenu);
    if (!menu)
        return;
    const int screen = Get(menu + 0x1c), phase = Get(menu + 0x20), cursor = Get(menu + 0x24);
    if (screen == kReplayScreen && phase == 4) {  // Which stage of the replay.
        Press('Z');
        return;
    }
    if (phase != 2)
        return;  // Still moving.
    const bool practice = step.name == "practice";
    if (screen == kTitle && step.name == "extra")
        UnlockExtra(menu);
    if (screen == kTitle)
        Choose(cursor, step.name == "extra" ? 1 : practice ? 2 : step.name == "replay" ? 3 : 0);
    if (screen == kDifficultyScreen && step.name == "extra")
        Press('Z');  // There is nothing to choose.
    else if (screen == kDifficultyScreen)
        Choose(cursor, 1);
    if (screen == kCharacterScreen)
        Choose(cursor, g_shot / 3, VK_RIGHT);
    if (screen == kShotScreen)
        Choose(cursor, g_shot % 3);
    if (screen == kReplayScreen)
        Choose(cursor, 0);
    if (screen == kStageScreen) {
        const int stage = step.Number(0) - 1;
        const int shot = Get(kShot) + Get(kCharacter) * 3;
        *reinterpret_cast<uint8_t*>(Ptr(kScoreFile) + 0x5b1 + shot * 0x68d4 + (stage + Get(kDifficulty) * 6) * 8) = 1;
        Choose(cursor, stage);
    }
}

void WriteSeed() { *reinterpret_cast<volatile uint16_t*>(kRandom) = kSeed; }

// The menus that end a run. `state` is the state of the pause menu.
void DriveMenu(const Step& step, int state, int cursor) {
    // The game may replace the replay that it records between two reads of the keyboard. Then the check in
    // OnGetKeyboardState never sees that there is none, so the seed is written before that too.
    if (g_chosen && (step.Is("continue") || step.Is("retry")))
        WriteSeed();
    if (step.name == "pause" && (state == 5 || state == 7)) {  // "Are you sure?"
        Choose(cursor, 0);
        return;
    }
    if (g_chosen) {
        if (!state || !Ptr(kGame))
            Next();
        return;
    }
    const bool save = step.Is("save");
    if (step.name == "pause") {
        if (!state)
            Press(VK_ESCAPE);
        if (state == 3)
            g_chosen = Choose(cursor, step.Is("title") ? 1 : save ? 2 : step.Is("retry") ? 3 : 0) && !save;
        if (state == 9)
            Press(g_saved ? 'X' : 'Z');  // The list of replays, after which the game goes to the title.
        if (state == 10) {               // The name.
            Press('Z');
            g_saved = true;
        }
        if (state == 4 && g_saved)
            g_chosen = true;
        return;
    }
    // Messages and questions that come before the menu.
    if (state == 0xc || state == 0x12 || state == 0x14 || state == 0x19)
        Press('Z');
    const bool clear = step.name == "clear";
    if (state == (clear ? 0x16 : 0xe)) {
        if (save && g_saved) {
            Next();
            return;
        }
        const int item = clear ? (step.Is("title") ? 0
                                  : save           ? 1
                                                   : 2)
                               : (step.Is("continue") ? 0
                                  : step.Is("title")  ? 1
                                  : save              ? 2
                                                      : 3);
        if (Choose(cursor, item))
            g_chosen = !save;
    }
    if (state == (clear ? 0x17 : 0x10))
        Press(g_saved ? 'X' : 'Z');        // The list of replays.
    if (state == (clear ? 0x18 : 0x11)) {  // The name.
        Press('Z');
        g_saved = true;
    }
}

BOOL CALLBACK CloseOne(HWND window, LPARAM) {
    PostMessageW(window, WM_CLOSE, 0, 0);
    return TRUE;
}

// The cheats of thprac, and what replaces the code while they are on. The last change for "time" is left out, because
// it needs a handler for exceptions. The names are those of the event log.
struct Patch {
    std::string cheat;
    uintptr_t at;
    std::vector<uint8_t> on, original;
};
Patch g_patches[] = {
    {"invincible", 0x432aa4, {0x01}, {}},
    {"invincible", 0x431205, {0xeb}, {}},
    {"invincible", 0x432ae7, {0x83, 0xc4, 0x0c, 0x90, 0x90}, {}},
    {"lives", 0x4327ec, {0x90}, {}},
    {"power", 0x4311eb, {0xeb, 0x0a}, {}},
    {"power", 0x431298, {0xeb, 0x09}, {}},
    {"power", 0x4312e0, {0x0f, 0x1f, 0x44, 0x00}, {}},
    {"time", 0x40c0dd, {0xeb}, {}},
    {"time", 0x41278c, {0x90}, {}},
    {"bomb", 0x431279, {0xc6}, {}},
};

void Write(uintptr_t at, const std::vector<uint8_t>& bytes) {
    void* const p = reinterpret_cast<void*>(at);
    DWORD old;
    VirtualProtect(p, bytes.size(), PAGE_EXECUTE_READWRITE, &old);
    memcpy(p, bytes.data(), bytes.size());
    VirtualProtect(p, bytes.size(), old, &old);
}

// Holds the key until `wanted` bombs have been used. Without a pause, the next one follows as early as possible.
void DriveBomb(int wanted) {
    static int count, state, time;
    const uintptr_t bomb = Ptr(kBomb);
    if (!bomb)
        return;
    if (g_wait == 1)
        count = state = time = 0;
    const int now = Get(bomb + 0x3c), elapsed = Get(bomb + 0x18);
    if (now && (!state || elapsed < time))
        count++;
    state = now;
    time = elapsed;
    if (count >= wanted) {
        Next();
        return;
    }
    g_key = 'X';
    g_keyUntil = g_tick + 1;
}

// What the C runtime of a game may do after a crash: the process seems to end in the normal way.
LONG CALLBACK ExitAfterCrash(EXCEPTION_POINTERS*) { ExitProcess(3); }

void Drive() {
    if (g_at >= g_steps.size())
        return;
    const Step& step = g_steps[g_at];
    if (!g_wait++)
        Say("start", step.text);
    const bool hits = step.name == "god" || step.name == "mortal";
    if (hits || step.name == "cheat" || step.name == "uncheat") {
        const bool on = step.name == "god" || step.name == "cheat";
        for (Patch& p : g_patches) {
            if (!(hits ? p.cheat == "invincible" : step.Is(p.cheat.c_str())))
                continue;
            const auto code = reinterpret_cast<const uint8_t*>(p.at);
            if (p.original.empty())
                p.original.assign(code, code + p.on.size());
            Write(p.at, on ? p.on : p.original);
        }
        Next();
        return;
    }
    if (step.name == "shot") {
        g_shot = step.Number(0);
        Next();
        return;
    }
    if (step.name == "snapshot") {  // The game writes its own picture to the folder "snapshot".
        if (g_tick < g_nextKey)
            return;
        Press('P');
        Next();
        return;
    }
    if (step.name == "close" || step.name == "kill" || step.name == "crash") {
        if (g_wait < 120)
            return;
        SayModules();
        Next();
        if (step.name == "kill")
            TerminateProcess(GetCurrentProcess(), 9);
        if (step.name == "crash") {
            AddVectoredExceptionHandler(0, ExitAfterCrash);
            RaiseException(EXCEPTION_ACCESS_VIOLATION, 0, 0, nullptr);
        }
        EnumThreadWindows(GetCurrentThreadId(), CloseOne, 0);
        return;
    }
    const uintptr_t menu = Ptr(kPauseMenu);
    const int state = menu ? Get(menu + 4) : 0;
    const bool playing = Ptr(kGame) && Ptr(kPlayer) && Get(kFrame) > 0;
    if (step.name == "start" || step.name == "extra" || step.name == "practice" || step.name == "replay") {
        if (playing)
            Next();
        else
            DriveTitle(step);
    } else if (step.name == "until") {
        // At the end of a stage, the number of the stage goes ahead of that of the frame.
        if (playing && g_clock.settled() && Get(kStage) == step.Number(0) && Get(kFrame) >= step.Number(1))
            Next();
    } else if (step.name == "bomb") {
        if (playing)
            DriveBomb(step.Number(0));
    } else if (step.name == "title") {
        DriveToTitle(step);
    } else if (step.name == "ending") {
        if (Get(kNextMode) == 15)
            Next();
    } else if (step.name == "replay-end") {
        if (playing && state)
            Next();
    } else {
        DriveMenu(step, state, menu ? Get(menu + 0x38) : 0);
    }
}

// Makes the functions of the device that draw do nothing. Present is still called for every frame,
// because the recorder depends on it.
HRESULT WINAPI SkipClear(void*, DWORD, const void*, DWORD, DWORD, float, DWORD) { return 0; }
HRESULT WINAPI SkipDraw(void*, DWORD, UINT, UINT) { return 0; }
HRESULT WINAPI SkipDrawIndexed(void*, DWORD, INT, UINT, UINT, UINT, UINT) { return 0; }
HRESULT WINAPI SkipDrawUp(void*, DWORD, UINT, const void*, UINT) { return 0; }
HRESULT WINAPI SkipDrawIndexedUp(void*, DWORD, UINT, UINT, UINT, const void*, DWORD, const void*, UINT) { return 0; }

void SkipDrawing() {
    static bool done;
    const uintptr_t device = Ptr(kDevice);
    if (done || !device)
        return;
    done = true;
    void** const table = *reinterpret_cast<void***>(device);
    const std::pair<int, void*> skipped[] = {{43, reinterpret_cast<void*>(&SkipClear)},
                                             {81, reinterpret_cast<void*>(&SkipDraw)},
                                             {82, reinterpret_cast<void*>(&SkipDrawIndexed)},
                                             {83, reinterpret_cast<void*>(&SkipDrawUp)},
                                             {84, reinterpret_cast<void*>(&SkipDrawIndexedUp)}};
    for (const auto& [index, function] : skipped) {
        DWORD protect;
        VirtualProtect(&table[index], sizeof(void*), PAGE_EXECUTE_READWRITE, &protect);
        table[index] = function;
        VirtualProtect(&table[index], sizeof(void*), protect, &protect);
    }
}

// Writes the values in the format of the event log, so that the same tool can compare both.
void Trace() {
    static int stage, frame, last[5];
    static bool first = true;
    const uintptr_t player = Ptr(kPlayer), bomb = Ptr(kBomb);
    const int s = Get(kStage), f = Get(kFrame);
    if (!Ptr(kGame) || !player || !bomb || f <= 0 || (s == stage && f == frame))
        return;
    const bool restart = first || s != stage || f < frame;
    const int now[5] = {Get(player + 0x928), Get(bomb + 0x3c), Get(kLives), Get(kPieces), Get(kContinues)};
    static const char* const kNames[5] = {"player", "bombing", "lives", "life_pieces", "continues"};
    const bool sample = restart || f % 10 == 0;
    if (sample || memcmp(now, last, sizeof(now))) {
        fprintf(g_trace, "f\t%d\t%d\t%d\n", g_tick, s, f);
        for (int i = 0; i < 5; i++)
            if (restart || now[i] != last[i])
                fprintf(g_trace, "%s\t%d\n", kNames[i], now[i]);
        if (sample)
            fprintf(g_trace, "sample\t%d\t%d\t%d\t%.3f\t%.3f\t%u\n", Get(kScore), Get(kGraze), Get(kPower),
                    Get<float>(player + 0x87c), Get<float>(player + 0x880), Get<uint16_t>(kRandom));
        fflush(g_trace);
    }
    first = false;
    stage = s;
    frame = f;
    memcpy(last, now, sizeof(now));
}

BOOL WINAPI OnGetKeyboardState(PBYTE keys) {
    g_getKeyboardState(keys);
    memset(keys, 0, 256);
    g_tick++;
    // Until the game has stored the seed in the replay that it records.
    if (!Ptr(kReplay))
        WriteSeed();
    if (!g_draw)
        SkipDrawing();
    Trace();
    g_clock.Update(Get(kStage), Get(kFrame), Ptr(kGame) != 0);
    Drive();
    if (g_tick < g_keyUntil)
        keys[g_key] = 0x80;
    // Shoot all the time, and release the key now and then to go through the dialogues.
    const uintptr_t menu = Ptr(kPauseMenu);
    if (Ptr(kGame) && menu && !Get(menu + 4) && g_tick >= g_keyUntil && Get(kFrame) % 200 < 197)
        keys['Z'] = 0x80;
    return TRUE;
}

// The game reads the keyboard only while its window is active, and may use DirectInput for it. The driver needs neither
// the focus nor the settings of the user. The clock is read for every frame, so this is called often enough.
void KeepReadingKeyboard() {
    *reinterpret_cast<volatile int32_t*>(kActive) = 1;
    *reinterpret_cast<volatile uint32_t*>(kFlags) = Get<uint32_t>(kFlags) & ~(kUseDirectInput | kUseDirectInputPad);
}

// A person at the PC may use a gamepad, which the game reads even in the background.
MMRESULT WINAPI OnJoyGetPosEx(UINT, LPJOYINFOEX) { return JOYERR_UNPLUGGED; }

BOOL WINAPI OnQueryPerformanceCounter(LARGE_INTEGER* out) {
    KeepReadingKeyboard();
    const BOOL ok = g_queryPerformanceCounter(out);
    out->QuadPart =
        g_counterStart + static_cast<LONGLONG>(static_cast<double>(out->QuadPart - g_counterStart) * g_speed);
    return ok;
}

DWORD WINAPI OnTimeGetTime() {
    KeepReadingKeyboard();
    return g_timeStart + static_cast<DWORD>((g_timeGetTime() - g_timeStart) * g_speed);
}

// Finds an imported function of the game.
template <typename F>
F* Find(const char* name) {
    const auto base = reinterpret_cast<uint8_t*>(GetModuleHandleW(nullptr));
    const auto nt = reinterpret_cast<IMAGE_NT_HEADERS*>(base + reinterpret_cast<IMAGE_DOS_HEADER*>(base)->e_lfanew);
    const DWORD table = nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress;
    for (auto dll = reinterpret_cast<IMAGE_IMPORT_DESCRIPTOR*>(base + table); dll->Name; dll++) {
        auto names = reinterpret_cast<IMAGE_THUNK_DATA*>(base + dll->OriginalFirstThunk);
        auto functions = reinterpret_cast<IMAGE_THUNK_DATA*>(base + dll->FirstThunk);
        for (; names->u1.AddressOfData; names++, functions++) {
            if (IMAGE_SNAP_BY_ORDINAL(names->u1.Ordinal))
                continue;
            const auto entry = reinterpret_cast<IMAGE_IMPORT_BY_NAME*>(base + names->u1.AddressOfData);
            if (strcmp(reinterpret_cast<const char*>(entry->Name), name))
                continue;
            return reinterpret_cast<F*>(&functions->u1.Function);
        }
    }
    return nullptr;
}

template <typename F>
void Replace(F* entry, F with) {
    DWORD protect;
    VirtualProtect(entry, sizeof(*entry), PAGE_READWRITE, &protect);
    *entry = with;
    VirtualProtect(entry, sizeof(*entry), protect, &protect);
}

std::string Variable(const char* name) {
    char buffer[1024];
    const DWORD n = GetEnvironmentVariableA(name, buffer, sizeof(buffer));
    return n < sizeof(buffer) ? std::string(buffer, n) : std::string();
}

std::vector<std::string> Split(const std::string& text, char by) {
    std::vector<std::string> parts;
    for (size_t from = 0; from <= text.size();) {
        const size_t to = std::min(text.find(by, from), text.size());
        if (to > from)
            parts.push_back(text.substr(from, to - from));
        from = to + 1;
    }
    return parts;
}

bool IsSupported() {
    const auto base = reinterpret_cast<uint8_t*>(GetModuleHandleW(nullptr));
    const auto nt = reinterpret_cast<IMAGE_NT_HEADERS*>(base + reinterpret_cast<IMAGE_DOS_HEADER*>(base)->e_lfanew);
    return nt->FileHeader.TimeDateStamp == kTimeDateStamp;
}

bool Start() {
    const std::string out = Variable("THROSE_SCENARIO_OUT"), speed = Variable("THROSE_SCENARIO_SPEED");
    for (const std::string& text : Split(Variable("THROSE_SCENARIO"), ' ')) {
        std::vector<std::string> parts = Split(text, ':');
        if (parts.empty())
            return false;
        const std::string name = parts[0];
        parts.erase(parts.begin());
        g_steps.push_back({name, text, parts});
    }
    if (!IsSupported() || g_steps.empty())
        return false;
    g_log = fopen((out + "\\driver.log").c_str(), "wb");
    g_trace = fopen((out + "\\trace.log").c_str(), "wb");
    if (!g_log || !g_trace)
        return false;
    fputs(
        "throse-log\t1\t{\"mod\":\"scenario-driver\",\"game\":\"th11\","
        "\"sample\":[\"score\",\"graze\",\"power\",\"x\",\"y\",\"random\"]}\n",
        g_trace);

    g_draw = Variable("THROSE_SCENARIO_DRAW") == "1";
    if (!speed.empty())
        g_speed = atof(speed.c_str());
    if (g_speed <= 0)
        return false;
    const auto counter = Find<decltype(g_queryPerformanceCounter)>("QueryPerformanceCounter");
    const auto time = Find<decltype(g_timeGetTime)>("timeGetTime");
    const auto keyboard = Find<decltype(g_getKeyboardState)>("GetKeyboardState");
    const auto pad = Find<decltype(&joyGetPosEx)>("joyGetPosEx");
    if (!counter || !time || !keyboard || !pad)
        return false;
    // The game may be running already, so everything that the new functions use has to be ready before they are.
    // Other tools may have replaced a function too. Theirs is called then.
    g_queryPerformanceCounter = *counter;
    g_timeGetTime = *time;
    g_getKeyboardState = *keyboard;
    LARGE_INTEGER now;
    g_queryPerformanceCounter(&now);
    g_counterStart = now.QuadPart;
    g_timeStart = g_timeGetTime();
    Replace(counter, &OnQueryPerformanceCounter);
    Replace(time, &OnTimeGetTime);
    Replace(keyboard, &OnGetKeyboardState);
    Replace(pad, &OnJoyGetPosEx);
    return true;
}
}  // namespace

// Returning FALSE makes the launcher report the failure and stop the game.
BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID) {
    if (reason != DLL_PROCESS_ATTACH)
        return TRUE;
    DisableThreadLibraryCalls(inst);
    return Start();
}
