// Reads the values of th11 ver 1.00a, which is always loaded at 0x400000. See appendix A.3 of docs/design.md.
#include "ecl.h"
#include "game.h"
#include "memory.h"

namespace {
constexpr uintptr_t kScore = 0x4a56e4, kPower = 0x4a56e8, kPiv = 0x4a56f0, kSignal = 0x4a56f4, kCharacter = 0x4a5710,
                    kShot = 0x4a5714, kLives = 0x4a5718, kPieces = 0x4a571c, kDifficulty = 0x4a5720, kStage = 0x4a5728,
                    kStageFrame = 0x4a5734, kContinues = 0x4a573c, kPowerMax = 0x4a5748, kPowerUnit = 0x4a574c,
                    kGraze = 0x4a5754, kFlags = 0x4a5758, kMode = 0x4c37d8, kKeys = 0x4c93c0;
constexpr uintptr_t kBomb = 0x4a8d64, kSpell = 0x4a8d6c, kEnemies = 0x4a8d7c, kGui = 0x4a8d84, kGameThread = 0x4a8e88,
                    kPauseMenu = 0x4a8eb0, kPlayer = 0x4a8eb4;
constexpr int kPracticeFlag = 0x10, kDemoFlag = 0x20;  // The demo is played when nobody touches the title screen.
constexpr int kTitleMode = 4;
constexpr int kMaxEnemies = 4096;

Memory g_memory;

struct LoadedEcl {
    uintptr_t base = 0;
    EclIndex index;
};
LoadedEcl g_ecl[kEclFiles];
bool g_playing;
int32_t g_stage, g_stage_frame;  // g_stage is the stage that g_stage_frame belongs to.

// The files of the next stage may be loaded to the same address, so `again` reads them even if nothing seems new.
void ReadEclFiles(uintptr_t enemies, bool again, Frame& f) {
    const uintptr_t files = g_memory.Pointer(enemies + 0x64);
    for (int i = 0; i < kEclFiles; i++) {
        LoadedEcl& e = g_ecl[i];
        const uintptr_t base = files ? g_memory.Pointer(files + 0xc + 4 * i) : 0;
        if (base != e.base || again) {
            e.base = base && ReadEcl(reinterpret_cast<const uint8_t*>(base), g_memory.Readable(base), e.index) ? base : 0;
        }
        f.ecl[i].loaded = e.base != 0;
        if (e.base) f.ecl[i].layout = e.index.layout;
    }
}

std::optional<Location> Locate(uintptr_t instruction) {
    std::optional<Location> best;
    for (int i = 0; i < kEclFiles; i++) {
        const uintptr_t base = g_ecl[i].base;
        if (!base || instruction < base || instruction - base > 0x100000) continue;
        const uint32_t offset = instruction - base;
        if (!best || offset < best->offset) best = {i, offset};
    }
    return best;
}

Boss ReadBoss(uintptr_t enemy) {
    Boss b;
    b.present = true;
    b.at = Locate(g_memory.Pointer(enemy + 0xc));
    b.hp = g_memory.Get(enemy + 0x252c);
    if (const Value flags = g_memory.Get(enemy + 0x25bc)) b.timed_out = *flags >> 20 & 1;
    // The game uses the first of these entries that has a health to reach and a time limit.
    for (int i = 0; i < 8; i++) {
        const Value hp = g_memory.Get(enemy + 0x25d0 + 0x10 * i), limit = g_memory.Get(enemy + 0x25d4 + 0x10 * i);
        if (hp.value_or(-1) < 0 || limit.value_or(0) < 1) continue;
        b.timed = true;
        if (const Value elapsed = g_memory.Get(enemy + 0x1194)) b.time_left = *limit - *elapsed;
        break;
    }
    return b;
}

void ReadEnemies(uintptr_t enemies, Frame& f) {
    for (int i = 0; i < kBossSlots; i++)
        if (const uintptr_t boss = g_memory.Pointer(enemies + 0x1c + 4 * i)) f.boss[i] = ReadBoss(boss);
    // The stage is led by an invisible enemy, which runs one of the main procedures.
    uintptr_t node = g_memory.Pointer(enemies + 0x68);
    for (int n = 0; node && n < kMaxEnemies; n++, node = g_memory.Pointer(node + 4)) {
        const uintptr_t enemy = g_memory.Pointer(node);
        const std::optional<Location> at = enemy ? Locate(g_memory.Pointer(enemy + 0xc)) : std::nullopt;
        if (!at || !g_ecl[at->file].index.InMain(at->offset)) continue;
        f.main = at;
        f.main_time = g_memory.Get<float>(enemy + 8).value_or(0);
        break;
    }
}
}  // namespace

void ReadTh11(Frame& f) {
    Memory& m = g_memory;
    m.NewFrame();
    f.mode = m.Get(kMode);
    f.title = f.mode == kTitleMode;
    f.flags = m.Get(kFlags);
    f.stage = m.Get(kStage).value_or(0);
    f.stage_frame = m.Get(kStageFrame).value_or(0);
    const uintptr_t game = m.Pointer(kGameThread), player = m.Pointer(kPlayer), enemies = m.Pointer(kEnemies);
    f.replay = game && m.Get(game + 0x74) == 1;
    const bool demo = f.replay && (f.flags.value_or(0) & kDemoFlag);
    // At the end of a stage, the game goes to the next number a few frames before it leaves the old stage.
    // The number of the frame starts again only with the new one.
    const bool restarted = !game || f.stage_frame <= 0 || f.stage_frame < g_stage_frame;
    if (restarted) g_stage = f.stage;
    g_stage_frame = f.stage_frame;
    // While a stage is loaded, its frame is 0, and the values differ from run to run.
    f.playing = game && player && enemies && f.stage_frame > 0 && f.stage == g_stage && !demo;
    const bool again = !g_playing || restarted || f.stage_frame <= 1;
    g_playing = f.playing;
    if (!f.playing) return;

    f.practice = f.flags.value_or(0) & kPracticeFlag;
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
    if (const uintptr_t bomb = m.Pointer(kBomb)) f.bombing = m.Get(bomb + 0x3c);
    f.lives = m.Get(kLives);
    f.life_pieces = m.Get(kPieces);
    f.continues = m.Get(kContinues);
    f.keys = m.Get(kKeys);
    if (const uintptr_t gui = m.Pointer(kGui))
        if (const auto message = m.Get<uintptr_t>(gui + 0x4438)) f.msg = *message != 0;
    if (const uintptr_t menu = m.Pointer(kPauseMenu)) {
        f.menu = m.Get(menu + 4);
        f.menu_item = m.Get(menu + 0x38);
        f.menu_clear = m.Get(menu + 0x1f4);
    }
    f.score = m.Get(kScore);
    f.piv = m.Get(kPiv);
    f.signal = m.Get(kSignal);
    f.graze = m.Get(kGraze);
    f.power = m.Get(kPower);
}
