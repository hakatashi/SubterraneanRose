// Reads the values of th11 ver 1.00a, which is always loaded at 0x400000. See appendix A.3 of docs/design.md.
#include "ecl.h"
#include "game.h"
#include "memory.h"
#include "stage_clock.h"

namespace {
constexpr uintptr_t kScore = 0x4a56e4, kPower = 0x4a56e8, kPiv = 0x4a56f0, kSignal = 0x4a56f4, kCharacter = 0x4a5710,
                    kShot = 0x4a5714, kLives = 0x4a5718, kPieces = 0x4a571c, kDifficulty = 0x4a5720, kStage = 0x4a5728,
                    kFirstStage = 0x4a572c, kStageFrame = 0x4a5734, kContinues = 0x4a573c, kPowerMax = 0x4a5748,
                    kPowerUnit = 0x4a574c, kGraze = 0x4a5754, kFlags = 0x4a5758, kMode = 0x4c37d8, kKeys = 0x4c93c0;
constexpr uintptr_t kBomb = 0x4a8d64, kSpell = 0x4a8d6c, kEnemies = 0x4a8d7c, kGui = 0x4a8d84, kGameThread = 0x4a8e88,
                    kPauseMenu = 0x4a8eb0, kPlayer = 0x4a8eb4;
constexpr int kPracticeFlag = 0x10, kDemoFlag = 0x20;  // The demo is played when nobody touches the title screen.
// The next screen. 7 is a stage, 12 the next stage.
enum Mode { kTitleMode = 4, kRetryMode = 10, kReplayAgainMode = 11, kContinueMode = 14, kEndingMode = 15 };
constexpr int kMaxEnemies = 4096;

// thprac replaces these as long as it is there. The first one belongs to the practice menu, and is the same in all
// versions from 2.0.8.3 to 2.4.0.0-rc1. The second one is used since 2.1.1.1.
struct ThpracSite {
    uintptr_t at;
    uint8_t original;
};
constexpr ThpracSite kThpracSites[] = {{0x43d812, 0x75}, {0x456deb, 0xc3}};

// The code that thprac replaces while a cheat is on. These places are the same in the same versions, except that the
// last one of the time lock is only used since 2.2.2.8.
struct CheatSite {
    Cheat cheat;
    uintptr_t at;
    size_t size;
    uint8_t off[5], on[5];
};
constexpr CheatSite kCheatSites[] = {
    {kInvincible, 0x432aa4, 1, {0x04}, {0x01}},
    {kInvincible, 0x431205, 1, {0x7d}, {0xeb}},
    {kInvincible, 0x432ae7, 5, {0xe8, 0x14, 0x2f, 0x02, 0x00}, {0x83, 0xc4, 0x0c, 0x90, 0x90}},
    {kInfiniteLives, 0x4327ec, 1, {0x4a}, {0x90}},
    {kInfinitePower, 0x4311eb, 2, {0x8b, 0x15}, {0xeb, 0x0a}},
    {kInfinitePower, 0x431298, 2, {0xa1, 0x4c}, {0xeb, 0x09}},
    {kInfinitePower, 0x4312e0, 4, {0xa3, 0xe8, 0x56, 0x4a}, {0x0f, 0x1f, 0x44, 0x00}},
    {kTimeLock, 0x40c0dd, 1, {0x7c}, {0xeb}},
    {kTimeLock, 0x41278c, 1, {0x42}, {0x90}},
    {kTimeLock, 0x45d2a3, 1, {0xd9}, {0xcc}},
    {kAutoBomb, 0x431279, 1, {0xf6}, {0xc6}},
};

Memory g_memory;

struct LoadedEcl {
    uintptr_t base = 0;
    bool known = false;  // The file could be read.
    EclIndex index;
};
LoadedEcl g_ecl[kEclFiles];
bool g_playing;
StageClock g_clock;

// The files of the next stage may be loaded to the same address, so `again` reads them even if nothing seems new.
void ReadEclFiles(uintptr_t enemies, bool again, Frame& f) {
    const uintptr_t files = g_memory.Pointer(enemies + 0x64);
    for (int i = 0; i < kEclFiles; i++) {
        LoadedEcl& e = g_ecl[i];
        const uintptr_t base = files ? g_memory.Pointer(files + 0xc + 4 * i) : 0;
        if (base != e.base || again || !e.known) {
            e.base = base;
            e.known = base && ReadEcl(reinterpret_cast<const uint8_t*>(base), g_memory.Readable(base), e.index);
        }
        f.ecl[i].loaded = e.base != 0;
        if (e.known)
            f.ecl[i].layout = e.index.layout;
    }
}

std::optional<Location> Locate(uintptr_t instruction) {
    std::optional<Location> best;
    for (int i = 0; i < kEclFiles; i++) {
        const uintptr_t base = g_ecl[i].base;
        if (!g_ecl[i].known || instruction < base || instruction - base > 0x100000)
            continue;
        const uint32_t offset = instruction - base;
        if (!best || offset < best->offset)
            best = {i, offset};
    }
    return best;
}

Boss ReadBoss(uintptr_t enemy) {
    Boss b;
    b.present = true;
    b.at = Locate(g_memory.Pointer(enemy + 0xc));
    b.hp = g_memory.Get(enemy + 0x252c);
    if (const Value flags = g_memory.Get(enemy + 0x25bc))
        b.timed_out = *flags >> 20 & 1;
    // The game uses the first of these entries that has a health to reach and a time limit.
    for (int i = 0; i < 8; i++) {
        const Value hp = g_memory.Get(enemy + 0x25d0 + 0x10 * i), limit = g_memory.Get(enemy + 0x25d4 + 0x10 * i);
        if (hp.value_or(-1) < 0 || limit.value_or(0) < 1)
            continue;
        b.timed = true;
        if (const Value elapsed = g_memory.Get(enemy + 0x1194))
            b.time_left = *limit - *elapsed;
        break;
    }
    return b;
}

// The states of the pause menu, which is also used after the play. A choice is kept for about 12 frames while the menu
// closes. The next screen is only seen for one frame, so it is not used for this.
void ReadMenu(Frame& f) {
    const int state = f.menu.value_or(0), item = f.menu_item.value_or(-1);
    const bool clear = f.menu_clear.value_or(0) != 0;
    if (state == 2)
        f.screen = Screen::kReplayOver;
    if (state >= 0xc)
        f.screen = clear ? Screen::kClear : Screen::kGameOver;
    if (state == 4)  // Item 0 goes on, and 2 (saving the replay) becomes 1.
        f.choice = item == 1 ? Choice::kTitle : item == 3 ? Choice::kRetry : Choice::kNone;
    if (state == 0x13)  // After a clear of Extra, the first item starts again.
        f.choice = item == 0   ? (clear ? Choice::kRetry : Choice::kContinue)
                   : item == 3 ? Choice::kRetry
                               : Choice::kTitle;
    if (state == 0x1a)  // Practice mode.
        f.choice = item == 2 ? Choice::kRetry : Choice::kTitle;
}

// After a clear of Extra (stage 7), the game changes the number to 8, and leaves it so while its menu is open.
int32_t ReadStage(uintptr_t at) {
    const int32_t stage = g_memory.Get(at).value_or(0);
    return stage == 8 ? 7 : stage;
}

// The code of the game can always be read.
Cheats ReadCheats() {
    Cheats c;
    for (const ThpracSite& s : kThpracSites)
        c.thprac |= *reinterpret_cast<const volatile uint8_t*>(s.at) != s.original;
    for (Value& on : c.on)
        on = 0;
    for (const CheatSite& s : kCheatSites) {
        const auto code = reinterpret_cast<const void*>(s.at);
        Value& on = c.on[s.cheat];
        if (!memcmp(code, s.on, s.size))
            on = 1;
        else if (on != 1 && memcmp(code, s.off, s.size))
            on = std::nullopt;
    }
    return c;
}

void ReadEnemies(uintptr_t enemies, Frame& f) {
    for (int i = 0; i < kBossSlots; i++)
        if (const uintptr_t boss = g_memory.Pointer(enemies + 0x1c + 4 * i))
            f.boss[i] = ReadBoss(boss);
    // The stage is led by an invisible enemy, which runs one of the main procedures.
    uintptr_t node = g_memory.Pointer(enemies + 0x68);
    for (int n = 0; node && n < kMaxEnemies; n++, node = g_memory.Pointer(node + 4)) {
        const uintptr_t enemy = g_memory.Pointer(node);
        const std::optional<Location> at = enemy ? Locate(g_memory.Pointer(enemy + 0xc)) : std::nullopt;
        if (!at || !g_ecl[at->file].index.InMain(at->offset))
            continue;
        f.main = at;
        f.main_time = g_memory.Get<float>(enemy + 8);
        break;
    }
}
}  // namespace

void ReadTh11(Frame& f) {
    Memory& m = g_memory;
    m.NewFrame();
    f.mode = m.Get(kMode);
    f.title = f.mode == kTitleMode;
    f.ending = f.mode == kEndingMode;
    f.leaving = f.title || f.ending || f.mode == kRetryMode || f.mode == kReplayAgainMode || f.mode == kContinueMode;
    f.flags = m.Get(kFlags);
    f.stage = ReadStage(kStage);
    f.stage_frame = m.Get(kStageFrame).value_or(0);
    const uintptr_t game = m.Pointer(kGameThread), player = m.Pointer(kPlayer), enemies = m.Pointer(kEnemies);
    f.replay = game && m.Get(game + 0x74) == 1;
    const bool demo = f.replay && (f.flags.value_or(0) & kDemoFlag);
    const bool restarted = g_clock.Update(f.stage, f.stage_frame, game != 0);
    // While a stage is loaded, its frame is 0, and the values differ from run to run.
    f.playing = game && player && enemies && f.stage_frame > 0 && g_clock.settled() && !demo;
    const bool again = !g_playing || restarted || f.stage_frame <= 1;
    g_playing = f.playing;
    if (!f.playing)
        return;

    f.cheats = ReadCheats();
    f.practice = f.flags.value_or(0) & kPracticeFlag;
    f.first_stage = ReadStage(kFirstStage) == f.stage;
    f.difficulty = m.Get(kDifficulty);
    f.character = m.Get(kCharacter);
    f.shot = m.Get(kShot);
    f.power_unit = m.Get(kPowerUnit);
    f.power_max = m.Get(kPowerMax);
    ReadEclFiles(enemies, again, f);
    ReadEnemies(enemies, f);

    if (const uintptr_t spell = m.Pointer(kSpell)) {
        f.spell = m.Get(spell + 0x8dc);
        f.spell_flags = m.Get(spell + 0x8e0);
    }
    f.player = m.Get(player + 0x928);
    f.x = m.Get<float>(player + 0x87c);
    f.y = m.Get<float>(player + 0x880);
    if (const uintptr_t bomb = m.Pointer(kBomb)) {
        f.bombing = m.Get(bomb + 0x3c);
        f.bomb_time = m.Get(bomb + 0x18);
    }
    f.lives = m.Get(kLives);
    f.life_pieces = m.Get(kPieces);
    f.continues = m.Get(kContinues);
    f.keys = m.Get(kKeys);
    if (const uintptr_t gui = m.Pointer(kGui))
        if (const auto message = m.Get<uintptr_t>(gui + 0x4438))
            f.msg = *message != 0;
    if (const uintptr_t menu = m.Pointer(kPauseMenu)) {
        f.menu = m.Get(menu + 4);
        f.menu_item = m.Get(menu + 0x38);
        f.menu_clear = m.Get(menu + 0x1f4);
        ReadMenu(f);
    }
    f.score = m.Get(kScore);
    f.piv = m.Get(kPiv);
    f.signal = m.Get(kSignal);
    f.graze = m.Get(kGraze);
    f.power = m.Get(kPower);
}
