// Tests the parts of the recorder that do not need the game.
//   rows_test.exe                 run the tests
//   rows_test.exe <frames.bin>    print the rows of frames that were kept by the build for measurements
#include <fcntl.h>
#include <io.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>

#include <algorithm>
#include <memory>
#include <string>
#include <vector>

#include "../src/recorder/ecl.h"
#include "../src/recorder/replay.h"
#include "../src/recorder/ring.h"
#include "../src/recorder/rows.h"
#include "../src/recorder/runs.h"
#include "../src/recorder/sender.h"
#include "../src/recorder/stage_clock.h"
#include "../src/recorder/thprac.h"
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

Cheats NoCheats() {
    Cheats c;
    std::fill(c.on, c.on + kCheats, 0);
    return c;
}

void TestCheats() {
    const char* const off = "invincible=0\tlives=0\tpower=0\ttime=0\tbomb=0\n";
    Rows rows;
    Frame f = FirstFrame();
    f.cheats = NoCheats();
    std::string out;
    rows.Add(f, out);
    Check(out.find("tool") == std::string::npos, "no row without thprac");
    Advance(f);
    f.cheats->thprac = true;
    CheckRows(rows, f, (std::string("f\t601\t1\t2\ntool\tthprac\tversion=-\t") + off).c_str(), "thprac comes later");
    Advance(f);
    CheckRows(rows, f, "", "no change of the cheats");
    f.cheats->on[kInvincible] = 1;
    f.cheats->on[kTimeLock] = {};
    out.clear();
    rows.Add(f, out, "2.3.1.1");
    Check(out == "f\t602\t1\t3\ntool\tthprac\tversion=2.3.1.1\tinvincible=1\tlives=0\tpower=0\ttime=-\tbomb=0\n",
          "a cheat is on, and another one is not known");
    Advance(f);
    f.cheats->on[kInvincible] = f.cheats->on[kTimeLock] = 0;
    f.cheats->thprac = false;
    CheckRows(rows, f, (std::string("f\t603\t1\t4\ntool\tthprac\tversion=-\t") + off).c_str(), "the end is told");
    f.stage = 2;
    out.clear();
    rows.Add(f, out);
    Check(out.find("tool") == std::string::npos, "nothing in a new stage without thprac");
    f.stage = 3;
    f.cheats->on[kAutoBomb] = 1;
    out.clear();
    rows.Add(f, out);
    f.stage = 4;
    rows.Add(f, out);
    Check(out.find("bomb=1") != out.rfind("bomb=1"), "a cheat is told again in every stage, even without thprac");
}

void TestThpracVersion() {
    // The parts of a version resource that are used, at the places where the compiler of Windows puts them.
    const auto resource = [](std::wstring_view product) {
        std::vector<uint8_t> r(40);
        VS_FIXEDFILEINFO info{};
        info.dwSignature = VS_FFI_SIGNATURE;
        info.dwFileVersionMS = 2 << 16 | 3;
        info.dwFileVersionLS = 1 << 16 | 12;
        const auto add = [&](const void* p, size_t n) {
            r.insert(r.end(), static_cast<const uint8_t*>(p), static_cast<const uint8_t*>(p) + n);
        };
        add(&info, sizeof(info));
        r.resize(r.size() + 6);
        add(L"ProductName", 24);
        r.resize((r.size() + 3) & ~size_t{3});
        add(product.data(), 2 * product.size());
        r.resize(r.size() + 2);
        return r;
    };
    const std::vector<uint8_t> thprac = resource(L"thprac"), other = resource(L"thprac2");
    Check(ThpracVersionIn(thprac.data(), thprac.size()) == "2.3.1.12", "the version of thprac");
    Check(ThpracVersionIn(other.data(), other.size()).empty(), "the version of something else");
    bool safe = true;
    for (size_t n = 0; n < thprac.size(); n++) {
        const std::vector<uint8_t> cut(thprac.begin(), thprac.begin() + n);
        safe &= ThpracVersionIn(cut.data(), n).empty();
    }
    Check(safe, "a resource that ends too early");
    Check(ThpracVersion() == "-", "thprac is not in this process");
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
    c.Update(0, 0, false);
    c.Update(1, 1, true);
    c.Update(1, 0, true);
    c.Update(1, 1, true);
    Check(c.settled() && !c.Update(1, 2, true) && c.settled(), "a stage goes on");
    c.Update(2, 2, true);
    Check(!c.settled(), "the number of the stage is ahead");
    c.Update(2, 0, true);
    c.Update(2, 1, true);
    Check(c.settled(), "the next stage has started");
}

void TestMissAndBomb() {
    const std::string sample = "sample\t0\t5000000\t0\t0\t80\t0.000\t400.000\n";
    std::string ignored;
    Rows rows;
    Frame f = FirstFrame();
    f.power = 80;
    f.bomb_time = 0;
    f.stage_frame = 11;
    rows.Add(f, ignored);
    Advance(f);
    f.player = 4;
    CheckRows(rows, f, "f\t601\t1\t12\nplayer\t4\n", "a hit is not a miss yet");
    Advance(f);
    f.player = 2;
    f.lives = 1;
    CheckRows(
        rows, f,
        ("f\t602\t1\t13\nplayer\t2\nlives\t1\nmiss\tplayer=4>2\tlives=2>1\tpower=80\tbombing=0\n" + sample).c_str(),
        "a miss, with a sample");
    Advance(f);
    CheckRows(rows, f, "", "a miss is written once");
    Advance(f);
    f.player = 1;
    f.bombing = 1;
    f.bomb_time = 1;
    f.power = 60;
    const std::string sample60 = "sample\t0\t5000000\t0\t0\t60\t0.000\t400.000\n";
    CheckRows(
        rows, f,
        ("f\t604\t1\t15\nplayer\t1\nbombing\t1\nbomb\tplayer=2>1\tbombing=0>1\ttime=0>1\tpower=80>60\n" + sample60)
            .c_str(),
        "a bomb");
    Advance(f);
    f.bomb_time = 2;
    CheckRows(rows, f, "", "a bomb is written once");
    Advance(f);
    f.bomb_time = 1;
    CheckRows(rows, f, ("f\t606\t1\t17\nbomb\tplayer=1\tbombing=1\ttime=2>1\tpower=60\n" + sample60).c_str(),
              "the next bomb follows without a break");
}

void Menu(Frame& f, Screen screen, Choice choice = Choice::kNone) {
    f.tick++;
    f.menu = f.menu.value_or(0) + 1;
    f.screen = screen;
    f.choice = choice;
}

// The rows of the tracker for a whole run. The first frame has already been given to Begin.
void TestRuns() {
    const auto track = [](std::vector<Frame> frames, bool expected_over, const char* expected, const char* what) {
        RunTracker run;
        run.Begin(frames[0]);
        std::string out;
        bool over = false, left = false;
        for (const Frame& f : frames) {
            left |= run.Left(f);
            if (left || over)
                break;
            over = run.Add(f, out);
        }
        run.End("unknown", out);
        Check((over || left) == expected_over && out == expected, what);
        if (out != expected)
            printf("---- expected\n%s---- got\n%s", expected, out.c_str());
    };
    Frame first = FirstFrame(), late = first;
    late.stage_frame = 900;
    Frame loading = late;
    loading.playing = false;
    Frame title = loading;
    title.title = true;
    Frame next = first;
    next.stage = 2;

    Frame retry = late, to_title = late;
    Menu(retry, Screen::kNone, Choice::kRetry);
    Menu(to_title, Screen::kNone, Choice::kTitle);
    track({first, late, retry, retry, loading}, true, "credit_end\t1\tretry\nchoice\tretry\nend\tretry\n", "a retry");
    track({first, late, retry, first}, true, "credit_end\t1\tretry\nchoice\tretry\nend\tretry\n",
          "a retry of which the loading was not seen");
    track({first, late, to_title, title}, true, "credit_end\t1\ttitle\nchoice\ttitle\nend\ttitle\n", "to the title");
    track({first, late, title}, true, "credit_end\t1\tunknown\nend\tunknown\n", "to the title without a menu");
    track({first, late, first}, true, "credit_end\t1\tunknown\nend\tunknown\n", "a restart without a menu");

    Frame dead = late, over = late;
    dead.lives = -1;
    over.lives = -1;
    Menu(over, Screen::kGameOver);
    Frame go_on = over, give_up = over;
    Menu(go_on, Screen::kGameOver, Choice::kContinue);
    Menu(give_up, Screen::kGameOver, Choice::kTitle);
    track({first, late, dead, over, go_on, loading}, true, "credit_end\t1\tgameover\nchoice\tcontinue\nend\tgameover\n",
          "a continue");
    track({first, late, dead, over, give_up, title}, true, "credit_end\t1\tgameover\nchoice\ttitle\nend\tgameover\n",
          "a game over");
    track({first, late, dead}, false, "credit_end\t1\tgameover\nend\tgameover\n",
          "a game over is known before the menu");

    Frame clear = late, ending = loading;
    Menu(clear, Screen::kClear);
    Frame again = clear;
    Menu(again, Screen::kClear, Choice::kRetry);
    ending.ending = true;
    track({first, late, clear, again, loading}, true, "credit_end\t1\tclear\nchoice\tretry\nend\tclear\n",
          "a clear in practice mode");
    track({first, late, ending}, true, "credit_end\t1\tclear\nend\tclear\n", "the ending");

    Frame settled = next, twice = next;
    settled.stage_frame = 30;
    twice.stage_frame = 500;
    track({first, late, loading, next, settled, loading, next, twice}, false, "credit_end\t1\tunknown\nend\tunknown\n",
          "the frames of the next stage may start again");
    track({first, late, next, settled, next, settled, next}, true, "credit_end\t1\tunknown\nend\tunknown\n",
          "but only once");
    track({next, twice, first}, true, "credit_end\t1\tunknown\nend\tunknown\n", "an earlier stage is another run");
    track({first, late, clear, next}, true, "credit_end\t1\tclear\nend\tclear\n", "nothing follows a clear");
    Frame replay = late;
    Menu(replay, Screen::kReplayOver);
    track({first, late, replay}, false, "credit_end\t1\tunknown\nend\tunknown\n", "the end of a replay");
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

// What the game does when it reads a replay.
std::vector<uint8_t> Decrypt(const std::vector<uint8_t>& data, uint8_t key, uint8_t step, size_t block) {
    std::vector<uint8_t> out = data;
    size_t left = data.size(), at = 0;
    if (left % block < block / 4)
        left -= left % block;
    if (left)
        left -= data.size() & 1;
    for (size_t end = 0; left; left -= block) {
        block = std::min(block, left);
        end += block;
        for (size_t i = 1; i <= block; i += 2, key += step)
            out[end - i] = data[at++] ^ key;
        for (size_t i = 2; i <= block; i += 2, key += step)
            out[end - i] = data[at++] ^ key;
    }
    return out;
}

std::vector<uint8_t> Decompress(const std::vector<uint8_t>& data) {
    std::vector<uint8_t> out, window(0x2000);
    size_t bit = 0, head = 1;
    const auto take = [&](int bits) {
        unsigned value = 0;
        for (; bits && bit < data.size() * 8; bits--, bit++)
            value = value << 1 | (data[bit / 8] >> (7 - bit % 8) & 1);
        return value;
    };
    const auto put = [&](uint8_t byte) {
        out.push_back(byte);
        window[head] = byte;
        head = (head + 1) % window.size();
    };
    while (bit < data.size() * 8) {
        if (take(1)) {
            put(static_cast<uint8_t>(take(8)));
            continue;
        }
        const unsigned from = take(13);
        if (!from)
            break;
        const unsigned length = take(4) + 3;
        for (unsigned i = 0; i < length; i++)
            put(window[(from + i) % window.size()]);
    }
    return out;
}

void TestReplayFormat() {
    // The input hardly ever changes, as in a real replay. 0x2000 bytes later, the window starts again.
    unsigned random = 1;
    std::vector<uint8_t> data;
    while (data.size() < 100000) {
        random = random * 1103515245 + 12345;
        data.insert(data.end(), 6 * (random >> 16 & 63), static_cast<uint8_t>(random >> 24));
        data.push_back(static_cast<uint8_t>(random >> 20));
    }
    bool ok = true;
    for (const size_t size :
         {size_t{0}, size_t{1}, size_t{2}, size_t{3}, size_t{0x1fff}, size_t{0x2001}, data.size()}) {
        ok &= Decompress(CompressReplay(data.data(), size)) ==
              std::vector<uint8_t>(data.begin(), data.begin() + static_cast<ptrdiff_t>(size));
    }
    Check(ok, "a replay can be decompressed");
    Check(CompressReplay(data.data(), data.size()).size() < data.size() / 4, "a replay becomes smaller");
    ok = true;
    for (size_t size = 0; size < 300; size++) {
        const std::vector<uint8_t> plain(data.begin() + 500, data.begin() + 500 + size);
        for (const size_t block : {0x40, 0x800}) {
            std::vector<uint8_t> secret = plain;
            EncryptReplay(secret, 0x3d, 0x7a, block, size);
            ok &= Decrypt(secret, 0x3d, 0x7a, block) == plain;
        }
    }
    Check(ok, "a replay can be decrypted");
    std::vector<uint8_t> text = {1, 2, 3, 4};
    AddReplayText(text, 1, "abcd");
    Check(std::string(text.begin() + 4, text.end()) == std::string("USER\x14\0\0\0\1\0\0\0abcd\0\0\0\0", 20),
          "a text of a replay");
}

void TestReplaySchedule() {
    ReplaySchedule schedule;
    Frame f = FirstFrame();
    f.stage_frame = 0;
    // How many frames pass until something is wanted.
    const auto wait = [&](ReplayWanted wanted) {
        for (int i = 1; i <= 2000; i++) {
            Advance(f);
            const ReplayWanted now = schedule.Add(f);
            if (now != ReplayWanted::kNothing)
                return now == wanted ? i : -1;
        }
        return 0;
    };
    Check(wait(ReplayWanted::kPartial) == 600, "the first partial replay");
    Advance(f);
    Check(schedule.Add(f) == ReplayWanted::kPartial, "asked again until it could be copied");
    schedule.Done(ReplayWanted::kPartial);
    bool quiet = true;
    for (int i = 0; i < 2000; i++)
        quiet &= schedule.Add(f) == ReplayWanted::kNothing;
    Check(quiet && wait(ReplayWanted::kPartial) == 600, "nothing is copied while the game is paused");

    f.screen = Screen::kGameOver;
    Check(schedule.Add(f) == ReplayWanted::kFinished && schedule.Add(f) == ReplayWanted::kFinished, "game over");
    schedule.Done(ReplayWanted::kFinished);
    quiet = schedule.Add(f) == ReplayWanted::kNothing;
    f.choice = Choice::kContinue;
    quiet &= schedule.Add(f) == ReplayWanted::kNothing;
    f.playing = false;
    quiet &= schedule.Add(f) == ReplayWanted::kNothing;
    Check(quiet, "the end is copied once");
    f = FirstFrame();
    f.stage_frame = 0;
    Check(wait(ReplayWanted::kPartial) == 600, "the next run");
    f.choice = Choice::kTitle;
    Check(schedule.Add(f) == ReplayWanted::kFinished, "left from the pause menu");
    schedule.Done(ReplayWanted::kFinished);
    f = FirstFrame();
    schedule.Add(f);
    f.playing = false;
    f.ending = true;
    Check(schedule.Add(f) == ReplayWanted::kFinished, "the ending");
    f = FirstFrame();
    f.replay = true;
    Check(wait(ReplayWanted::kPartial) == 0, "a playback is not saved");
    f.screen = Screen::kGameOver;
    Check(schedule.Add(f) == ReplayWanted::kNothing, "the end of a playback is not saved");
}

// The contents of the files in the folder, which are deleted.
std::vector<std::string> TakeFiles(const std::wstring& folder, const wchar_t* pattern = L"*.log") {
    std::vector<std::string> files;
    WIN32_FIND_DATAW found;
    const HANDLE find = FindFirstFileW((folder + L"\\" + pattern).c_str(), &found);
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

std::string HeaderValue(const std::string& log, const char* key) {
    const std::string start = std::string("\"") + key + "\":\"";
    const size_t at = log.find(start), from = at + start.size();
    return at == std::string::npos ? "" : log.substr(from, log.find('"', from) - from);
}

bool EndsWith(const std::string& s, const std::string& end) {
    return s.size() >= end.size() && s.substr(s.size() - end.size()) == end;
}

// `open` tells if the recorder still writes to it.
std::string ReadLog(const std::wstring& path, bool& open) {
    const HANDLE test = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    open = test == INVALID_HANDLE_VALUE;
    if (!open)
        CloseHandle(test);
    const HANDLE file =
        CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, 0, nullptr);
    if (file == INVALID_HANDLE_VALUE)
        return {};
    std::string text(1 << 16, '\0');
    DWORD size = 0;
    ReadFile(file, text.data(), text.size(), &size, nullptr);
    CloseHandle(file);
    text.resize(size);
    return text;
}

// How the frames are divided into files.
void TestWriter() {
    wchar_t temp[MAX_PATH];
    GetTempPathW(MAX_PATH, temp);
    const std::wstring folder = temp + (L"throse_rows_test_" + std::to_wstring(GetCurrentProcessId()));
    if (!CreateDirectoryW(folder.c_str(), nullptr))
        return Check(false, "make a folder");
    Game game{};
    game.id = "th11";
    game.vpatch = L"none.dll";
    Frame first = FirstFrame();
    first.first_stage = true;
    Frame f = first;
    Advance(f);
    f.lives = 1;
    Frame title = f;
    title.playing = false;
    title.title = true;
    {
        Writer writer(game, folder, "{}");
        writer.Add(first, false);
        writer.Finish("exit");
        Check(TakeFiles(folder).empty(), "no run begins while the process ends");
    }
    {
        Writer writer(game, folder, "{}");
        writer.Add(first);
        writer.Add(f, false);
        writer.Add(title, false);
        writer.Add(first, false);
        writer.Finish("exit");
        const std::vector<std::string> files = TakeFiles(folder);
        Check(files.size() == 1 && files[0].find("\nlives\t1\n") != std::string::npos &&
                  EndsWith(files[0], "end\tunknown\n"),
              "the current run is completed, and the next one does not begin");
    }
    {
        Writer writer(game, folder, "{}");
        writer.Add(first);
        writer.Add(f);
        writer.Finish("exit");
        writer.Finish("exit");
        const std::vector<std::string> files = TakeFiles(folder);
        Check(files.size() == 1 && EndsWith(files[0], "\ncredit_end\t1\texit\nend\texit\n"), "the game is closed");
    }
    // The files have IDs that begin with the time, so a short wait puts them in order.
    const auto play_and_continue = [&](Writer& writer, Frame at) {
        writer.Add(at);
        at.stage_frame = 900;
        at.lives = -1;
        Menu(at, Screen::kGameOver, Choice::kContinue);
        writer.Add(at);
        Sleep(20);
    };
    {
        Writer writer(game, folder, "{}");
        writer.Add(first);
        Sleep(20);
        Frame replay = f;
        replay.replay = true;
        writer.Add(replay);
        writer.Finish("exit");
        const std::vector<std::string> files = TakeFiles(folder);
        Check(files.size() == 2 && HeaderValue(files[1], "kind") == "replay", "a replay is another run");
    }
    {
        Writer writer(game, folder, "{}");
        Frame at = f;
        for (const bool thprac : {false, true})
            for (const bool practice : {false, true}) {
                at.cheats = NoCheats();
                at.cheats->thprac = thprac;
                at.practice = practice;
                writer.Add(at);
                writer.Add(title);
                Sleep(20);
            }
        const std::vector<std::string> files = TakeFiles(folder);
        Check(files.size() == 4 && HeaderValue(files[0], "kind") == "full" &&
                  HeaderValue(files[1], "kind") == "practice" && HeaderValue(files[2], "kind") == "full" &&
                  HeaderValue(files[3], "kind") == "thprac",
              "practice with thprac is another kind");
        Check(files.size() == 4 && files[1].find("\"tools\":[],\"detects\":[\"thprac\"],") != std::string::npos &&
                  files[3].find("\"tools\":[\"thprac\"],\"detects\":[\"thprac\"],") != std::string::npos,
              "the header tells about thprac");
    }
    Frame second = first;
    second.stage = 2;
    second.first_stage = false;
    Frame loading = first;
    loading.playing = false;
    {
        Writer writer(game, folder, "{}");
        play_and_continue(writer, first);
        writer.Add(loading);
        play_and_continue(writer, first);
        writer.Add(title);
        play_and_continue(writer, second);
        play_and_continue(writer, second);
        writer.Finish("exit");
        const std::vector<std::string> files = TakeFiles(folder);
        Check(files.size() == 4, "a continue begins a new file");
        if (files.size() == 4) {
            Check(HeaderValue(files[1], "previous") == HeaderValue(files[0], "run") &&
                      HeaderValue(files[1], "kind") == "full" &&
                      EndsWith(files[0], "choice\tcontinue\nend\tgameover\n"),
                  "after a continue in the first stage");
            Check(HeaderValue(files[2], "previous").empty(), "nothing was continued after the title");
            Check(HeaderValue(files[3], "previous") == HeaderValue(files[2], "run") &&
                      HeaderValue(files[3], "kind") == "continued",
                  "after a continue in a later stage");
        }
    }
    {
        Writer writer(game, folder, "{}");
        writer.Add(first);
        Sleep(20);
        Frame later = second;
        later.stage_frame = 700;
        later.continues = 1;
        later.dropped = later.missed_end = true;
        writer.Add(later);
        writer.Finish("exit");
        const std::vector<std::string> files = TakeFiles(folder);
        Check(files.size() == 2 && EndsWith(files[0], "end\tunknown\n") && HeaderValue(files[1], "previous").empty() &&
                  HeaderValue(files[1], "kind") == "continued",
              "a run ended while frames were lost");
        Writer other(game, folder, "{}");
        other.Add(first);
        later.missed_end = false;
        other.Add(later);
        other.Finish("exit");
        Check(TakeFiles(folder).size() == 1, "frames were lost, but the run went on");
    }
    {
        static ReplayCopy copy;
        copy.finished = false;
        copy.body[0] = 'a';
        static std::wstring log;
        static std::string seen;
        static bool open;
        game.make_replay_file = [](const ReplayCopy& c) {
            seen = ReadLog(log, open);
            return std::vector<uint8_t>{c.body[0]};
        };
        Writer writer(game, folder, "{}");
        writer.Add(first, true, &copy);
        copy.body[0] = 'b';
        writer.Add(f, true, &copy);
        using Files = std::vector<std::string>;
        // Read without deleting them, because the writer is going to.
        WIN32_FIND_DATAW found;
        const HANDLE find = FindFirstFileW((folder + L"\\*.rpy").c_str(), &found);
        const std::wstring name = find == INVALID_HANDLE_VALUE ? L"" : found.cFileName;
        Check(name.size() == 36 + 12 && name.ends_with(L".partial.rpy") && !FindNextFileW(find, &found),
              "a partial replay replaces the one before");
        FindClose(find);
        log = folder + L"\\" + name.substr(0, 36) + L".log";
        copy.finished = true;
        copy.body[0] = 'c';
        writer.Add(title, true, &copy);
        Check(open && EndsWith(ReadLog(log, open), "end\tunknown\n") && !open,
              "the log is not finished before the complete replay");
        Check(seen.find("\nlives\t1\n") != std::string::npos, "all rows are written before the replay is made");
        writer.Add(title, true, &copy);
        Check(TakeFiles(folder, L"*.partial.rpy").empty() && TakeFiles(folder, L"*.rpy") == Files{"c"},
              "the complete replay replaces the partial one, also after the end of the run");
        Frame replay = first;
        replay.replay = true;
        writer.Add(replay, true, &copy);
        writer.Finish("exit");
        TakeFiles(folder);
        Check(TakeFiles(folder, L"*.rpy*").empty(), "no replay of a playback, and no temporary file");
    }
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

// This program again, as the sender: writes what it was given into its current folder.
int PlaySender(const wchar_t* game) {
    FILE* const f = _wfopen(L"new.txt", L"wb");
    if (!f)
        return 1;
    fprintf(f, "%ls %d", game, GetConsoleWindow() != nullptr);
    fclose(f);
    return !MoveFileW(L"new.txt", L"started.txt");
}

void TestSender() {
    wchar_t temp[MAX_PATH], self[MAX_PATH];
    GetTempPathW(MAX_PATH, temp);
    GetModuleFileNameW(nullptr, self, MAX_PATH);
    // With a space, which would split the command line without quotes.
    const std::wstring folder = std::wstring(temp) + L"throse sender " + std::to_wstring(GetCurrentProcessId());
    CreateDirectoryW(folder.c_str(), nullptr);
    const std::wstring exe = folder + L"\\throse-sender.exe", result = folder + L"\\started.txt";

    StartSender(folder);
    Sleep(200);
    Check(true, "sender: a missing file does no harm");

    CopyFileW(self, exe.c_str(), FALSE);
    StartSender(folder);
    FILE* f = nullptr;
    for (int i = 0; i < 100 && !(f = _wfopen(result.c_str(), L"rb")); i++)
        Sleep(100);
    char got[64] = {};
    if (f) {
        fread(got, 1, sizeof(got) - 1, f);
        fclose(f);
    }
    Check(got == std::to_string(GetCurrentProcessId()) + " 0", "sender: gets the process ID, and has no window");

    DeleteFileW(result.c_str());
    // The process may still be ending.
    for (int i = 0; i < 50 && !DeleteFileW(exe.c_str()); i++)
        Sleep(100);
    RemoveDirectoryW(folder.c_str());
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc == 3 && !wcscmp(argv[1], L"--watch"))
        return PlaySender(argv[2]);
    if (argc == 2)
        return Print(argv[1]);
    TestRows();
    TestCheats();
    TestThpracVersion();
    TestBoss();
    TestTime();
    TestDropped();
    TestStageClock();
    TestEcl();
    TestRing();
    TestReplayFormat();
    TestReplaySchedule();
    TestMissAndBomb();
    TestRuns();
    TestWriter();
    TestSender();
    return g_failed ? 1 : 0;
}
