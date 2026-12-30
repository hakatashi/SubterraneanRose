// Tests the parts of the recorder that do not need the game.
//   rows_test.exe                 run the tests
//   rows_test.exe <frames.bin>    print the rows of frames that were kept by the build for measurements
#include <fcntl.h>
#include <io.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>

#include <memory>
#include <string>
#include <vector>

#include "../src/recorder/ecl.h"
#include "../src/recorder/ring.h"
#include "../src/recorder/rows.h"
#include "../src/recorder/stage_clock.h"
#include "../src/recorder/writer.h"

namespace {
int g_failed = 0;

void Check(bool ok, const char* what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok)
        g_failed++;
}

void CheckRows(Rows& rows, const Frame& f, const char* expected, const char* what) {
    std::string out;
    rows.Add(f, out);
    Check(out == expected, what);
    if (out != expected)
        printf("---- expected\n%s---- got\n%s", expected, out.c_str());
}

// Goes on by some frames.
void Advance(Frame& f, int frames = 1) {
    f.tick += frames;
    f.stage_frame += frames;
    f.clock += 16 * frames;
}

Frame FirstFrame() {
    Frame f;
    f.tick = 600;
    f.clock = 5000;
    f.playing = true;
    f.stage = 1;
    f.stage_frame = 1;
    f.ecl[0] = {true, 0x6bc4608d};
    f.ecl[1] = {true, 0x052a4afc};
    f.main = {0, 68240};
    f.main_time = 1;
    f.spell = f.spell_flags = f.bombing = f.life_pieces = f.continues = f.keys = f.msg = f.flags = 0;
    f.player = 1;
    f.lives = 2;
    f.mode = 7;
    f.menu = f.menu_item = f.menu_clear = 0;
    f.score = f.signal = f.graze = f.power = 0;
    f.piv = 5000000;
    f.x = 0;
    f.y = 400;
    return f;
}

#define STATES(main, player, lives)                                                                                  \
    "ecl\t0\t6bc4608d\necl\t1\t052a4afc\nmain\t" main "\nspell\t0\t0\nplayer\t" player "\nbombing\t0\nlives\t" lives \
    "\nlife_pieces\t0\ncontinues\t0\nmsg\t0\nflags\t0\nmode\t7\nmenu\t0\t0\t0\nkeys\t0\n"

void TestRows() {
    Rows rows;
    Frame f = FirstFrame();
    CheckRows(rows, f,
              "f\t600\t1\t1\ncredit\t1\t0\n" STATES("0\t68240\t1.000", "1",
                                                    "2") "clock\t0\nsample\t0\t5000000\t0\t0\t0\t0.000\t400.000\n",
              "the first frame has all states");
    Advance(f);
    CheckRows(rows, f, "", "nothing has changed");
    Advance(f);
    f.keys = 65;
    f.score = 5;
    f.main_time = 3;
    CheckRows(rows, f, "f\t602\t1\t3\nkeys\t65\n", "only changes are written, and the score waits for the sample");
    for (int i = 4; i < 10; i++) {
        Advance(f);
        CheckRows(rows, f, "", "between samples");
    }
    Advance(f);
    f.x = -3.53125f;
    CheckRows(rows, f, "f\t609\t1\t10\nsample\t5\t5000000\t0\t0\t0\t-3.531\t400.000\n", "a sample every 10 frames");
    Advance(f);
    f.main = {1, 100};
    f.main_time = -20;
    f.lives = {};
    CheckRows(rows, f, "f\t610\t1\t11\nmain\t1\t100\t-20.000\nlives\t-\n", "a value that cannot be read");
}

void TestBoss() {
    Rows rows;
    Frame f = FirstFrame();
    std::string ignored;
    rows.Add(f, ignored);
    Advance(f);
    f.boss[0].present = true;
    CheckRows(rows, f, "f\t601\t1\t2\nboss\t0\t-\t-\nboss_timeout\t0\t-\n",
              "a boss that cannot be read is not an empty slot");
    Advance(f);
    f.boss[0] = {true, Location{0, 28848}, 5200, 0, true, 2380};
    CheckRows(rows, f, "f\t602\t1\t3\nboss\t0\t0\t28848\nboss_timeout\t0\t0\n", "a boss starts an attack");
    Advance(f, 1);
    f.boss[0].hp = 5100;
    f.boss[0].time_left = 2379;
    CheckRows(rows, f, "", "health and time wait for the sample");
    f.stage_frame = 9;
    rows.Add(f, ignored);
    Advance(f);
    CheckRows(rows, f, "f\t604\t1\t10\nsample\t0\t5000000\t0\t0\t0\t0.000\t400.000\nboss_hp\t0\t5100\ntimer\t0\t2379\n",
              "a sample with a boss");
    Advance(f);
    f.boss[0].timed_out = 1;
    f.boss[0].at = {0, 30000};
    CheckRows(rows, f, "f\t605\t1\t11\nboss\t0\t0\t30000\nboss_timeout\t0\t1\n", "the time of an attack was over");
    f.stage_frame = 19;
    f.boss[0].timed = false;
    rows.Add(f, ignored);
    Advance(f);
    CheckRows(rows, f, "f\t606\t1\t20\nsample\t0\t5000000\t0\t0\t0\t0.000\t400.000\nboss_hp\t0\t5100\n",
              "no time limit");
    Advance(f);
    f.boss[0] = {};
    CheckRows(rows, f, "f\t607\t1\t21\nboss\t0\t-\n", "the boss is gone");
}

void TestTime() {
    const char* const sample = "sample\t0\t5000000\t0\t0\t0\t0.000\t400.000\n";
    const std::string states = STATES("0\t68240\t1.000", "1", "2");
    std::string ignored;
    {
        Rows rows;
        Frame f = FirstFrame();
        rows.Add(f, ignored);
        f.tick++;
        f.clock += 500;
        f.menu = 1;
        CheckRows(rows, f, "f\t601\t1\t1\nmenu\t1\t0\t0\nclock\t500\n", "the start of a pause");
        f.tick += 60;
        f.clock += 1000;
        CheckRows(rows, f, "f\t661\t1\t1\nclock\t1500\n", "the clock goes on during a pause");
        f.tick++;
        f.clock += 10;
        f.menu = 0;
        CheckRows(rows, f, "f\t662\t1\t1\nmenu\t0\t0\t0\nclock\t1510\n", "the end of a pause");
    }
    {
        Rows rows;
        Frame f = FirstFrame();
        f.stage_frame = 9;
        rows.Add(f, ignored);
        Advance(f, 3);
        CheckRows(rows, f, (std::string("f\t603\t1\t12\ngap\t9\n") + sample).c_str(), "a sample is not lost in a gap");
        Advance(f, 100);
        f.dropped = true;
        CheckRows(rows, f, ("f\t703\t1\t112\ngap\t12\n" + states + "clock\t1648\n" + sample).c_str(),
                  "all states after frames were dropped");
        f.dropped = false;
        f.tick++;
        f.stage_frame = 1;
        CheckRows(rows, f, ("f\t704\t1\t1\nrewind\t112\n" + states + "clock\t1648\n" + sample).c_str(),
                  "the stage starts again");
        f.playing = false;
        f.stage_frame = 0;
        f.tick++;
        CheckRows(rows, f, "", "nothing while a stage is loaded");
        f.tick++;
        f.mode = 12;
        CheckRows(rows, f, "f\t706\t1\t1\nmode\t12\n", "the next screen is known while the stage is gone");
        f.playing = true;
        f.mode = 7;
        f.stage = 2;
        f.stage_frame = 1;
        f.tick++;
        CheckRows(rows, f, ("f\t707\t2\t1\n" + states + "clock\t1648\n" + sample).c_str(),
                  "the next stage has all states");
    }
}

void TestDropped() {
    const std::string rest =
        STATES("0\t68240\t1.000", "1", "2") "clock\t0\nsample\t0\t5000000\t0\t0\t0\t0.000\t400.000\n";
    std::string ignored;
    Frame f = FirstFrame();
    f.stage_frame = 500;
    Rows rows;
    rows.Add(f, ignored);
    f.dropped = true;
    f.stage_frame = 1;
    CheckRows(rows, f, ("f\t600\t1\t1\nrewind\t500\ngap\t500\n" + rest).c_str(),
              "a loss is written even if the stage starts again");
    f.playing = false;
    CheckRows(rows, f, "", "frames were dropped, and a stage is loaded");
    f.dropped = false;
    f.playing = true;
    f.stage = 2;
    CheckRows(rows, f, ("f\t600\t2\t1\ngap\t1\n" + rest).c_str(), "the loss is written with the next stage");
    f.stage_frame++;
    CheckRows(rows, f, "", "but only once");
}

void TestStageClock() {
    StageClock c;
    c.Update(0, 0, false, false);
    c.Update(1, 1, true, false);
    c.Update(1, 0, true, false);
    c.Update(1, 1, true, false);
    Check(c.settled() && !c.Update(1, 2, true, false) && c.settled(), "a stage goes on");
    c.Update(2, 2, true, false);
    Check(!c.settled(), "the number of the stage is ahead");
    c.Update(2, 0, true, false);
    c.Update(2, 1, true, false);
    Check(c.settled(), "the next stage has started");
    Check(c.Update(3, 5000, true, true) && c.settled(), "in the middle of another stage after frames were dropped");
}

void Put(std::vector<uint8_t>& to, size_t at, uint32_t value, int size) {
    if (to.size() < at + size)
        to.resize(at + size);
    memcpy(&to[at], &value, size);
}

void TestEcl() {
    // Three procedures. The first and the last lead the stage.
    std::vector<uint8_t> b = {'S', 'C', 'P', 'T'};
    Put(b, 6, 4, 2);   // Size of the list of included files,
    Put(b, 8, 36, 4);  // and where it is.
    Put(b, 16, 3, 4);
    for (const int at : {80, 112, 144})
        Put(b, b.size() < 40 ? 40 : b.size(), at, 4);
    for (const char* const name : {"Main", "Other", "mainB"})
        b.insert(b.end(), name, name + strlen(name) + 1);
    const size_t list = b.size();
    for (const int at : {80, 112, 144}) {
        Put(b, at + 4, 16, 4);       // Size of the header of the procedure.
        Put(b, at + 16 + 4, 1, 2);   // One instruction, which ends it,
        Put(b, at + 16 + 6, 16, 2);  // and its size.
        Put(b, at + 28, 0, 4);
    }
    EclIndex e;
    Check(ReadEcl(b.data(), b.size(), e) && e.count == 2, "read an ECL file");
    Check(!e.InMain(95) && e.InMain(96) && e.InMain(111) && !e.InMain(130) && e.InMain(160) && !e.InMain(176),
          "the procedures that lead the stage");
    const uint32_t layout = e.layout;
    b[100]++;
    Check(ReadEcl(b.data(), b.size(), e) && e.layout == layout, "the layout does not depend on the instructions");
    b[45]++;
    Check(ReadEcl(b.data(), b.size(), e) && e.layout != layout, "but on the list");
    b[45]--;
    bool safe = true;
    for (size_t size = 0; size < list; size++)
        safe &= !ReadEcl(std::vector<uint8_t>(b.begin(), b.begin() + size).data(), size, e);
    Check(safe, "a list that is cut is refused");
    b[0] = 'X';
    Check(!ReadEcl(b.data(), b.size(), e), "another file is refused");
}

DWORD WINAPI FillRing(void* ring) {
    for (int i = 0; i < 100000;)
        if (int* const next = static_cast<Ring<int, 8>*>(ring)->Next()) {
            *next = i++;
            static_cast<Ring<int, 8>*>(ring)->Push();
        }
    return 0;
}

void TestRing() {
    static Ring<int, 8> ring;
    int added = 0;
    while (int* const next = ring.Next()) {
        *next = added++;
        ring.Push();
    }
    Check(added == 8 && *ring.Front() == 0, "the ring refuses items when it is full");
    while (ring.Front())
        ring.Pop();
    const HANDLE t = CreateThread(nullptr, 0, FillRing, &ring, 0, nullptr);
    bool ok = true;
    for (int i = 0; i < 100000;)
        if (const int* const item = ring.Front()) {
            ok &= *item == i++;
            ring.Pop();
        }
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    Check(ok && !ring.Front(), "all items arrive in order on another thread");
}

// The contents of the files in the folder, which are deleted.
std::vector<std::string> TakeFiles(const std::wstring& folder) {
    std::vector<std::string> files;
    WIN32_FIND_DATAW found;
    const HANDLE find = FindFirstFileW((folder + L"\\*.log").c_str(), &found);
    if (find == INVALID_HANDLE_VALUE)
        return files;
    do {
        const std::wstring path = folder + L"\\" + found.cFileName;
        std::string text;
        if (FILE* const file = _wfopen(path.c_str(), L"rb")) {
            char buf[4096];
            while (const size_t n = fread(buf, 1, sizeof(buf), file))
                text.append(buf, n);
            fclose(file);
        }
        files.push_back(text);
        DeleteFileW(path.c_str());
    } while (FindNextFileW(find, &found));
    FindClose(find);
    return files;
}

// What happens to the frames that are left when the process ends.
void TestProcessExit() {
    wchar_t temp[MAX_PATH];
    GetTempPathW(MAX_PATH, temp);
    const std::wstring folder = temp + (L"throse_rows_test_" + std::to_wstring(GetCurrentProcessId()));
    if (!CreateDirectoryW(folder.c_str(), nullptr))
        return Check(false, "make a folder");
    static const uint8_t code = 0;
    Game game{};
    game.id = "th11";
    game.vpatch = L"none.dll";
    game.thprac_hook = reinterpret_cast<uintptr_t>(&code);
    const auto ends = [](const std::string& s) { return s.size() > 12 && s.substr(s.size() - 12) == "end\tunknown\n"; };
    const Frame first = FirstFrame();
    {
        Writer writer(game, folder, "{}");
        writer.Add(first, false);
        writer.Finish();
        Check(TakeFiles(folder).empty(), "no run begins while the process ends");
    }
    Writer writer(game, folder, "{}");
    writer.Add(first);
    Frame f = first;
    Advance(f);
    f.lives = 1;
    writer.Add(f, false);
    Frame title = f;
    title.playing = false;
    title.title = true;
    writer.Add(title, false);
    writer.Add(first, false);
    writer.Finish();
    const std::vector<std::string> files = TakeFiles(folder);
    Check(files.size() == 1 && files[0].find("\nlives\t1\n") != std::string::npos && ends(files[0]),
          "the current run is completed, and the next one does not begin");
    RemoveDirectoryW(folder.c_str());
}

int Print(const wchar_t* path) {
    FILE* const file = _wfopen(path, L"rb");
    if (!file)
        return 1;
    _setmode(_fileno(stdout), _O_BINARY);
    Rows rows;
    Frame f;
    std::string out;
    while (fread(&f, sizeof(f), 1, file) == 1) {
        rows.Add(f, out);
        fwrite(out.data(), 1, out.size(), stdout);
        out.clear();
    }
    fclose(file);
    return 0;
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc == 2)
        return Print(argv[1]);
    TestRows();
    TestBoss();
    TestTime();
    TestDropped();
    TestStageClock();
    TestEcl();
    TestRing();
    TestProcessExit();
    return g_failed ? 1 : 0;
}
