#include "rows.h"

#include <inttypes.h>
#include <stdarg.h>
#include <stdio.h>

#include <algorithm>

namespace {
constexpr int kSampleInterval = 10;   // Frames.
constexpr int kClockInterval = 1000;  // Milliseconds.

std::string Text(const Value& v) { return v ? std::to_string(*v) : "-"; }

std::string Text(const std::optional<float>& v) {
    if (!v)
        return "-";
    char buf[64];
    snprintf(buf, sizeof(buf), "%.3f", static_cast<double>(*v));
    return buf;
}

std::string Text(const std::optional<Location>& v) {
    return v ? std::to_string(v->file) + "\t" + std::to_string(v->offset) : "-\t-";
}

// In the order of Cheat.
constexpr const char* kCheatNames[kCheats] = {"invincible", "lives", "power", "time", "bomb"};

// Whether the log has to tell about it.
bool IsNotable(const std::optional<Cheats>& c) {
    return c && (c->thprac || std::any_of(c->on, c->on + kCheats, [](const Value& on) { return on != 0; }));
}

// For the rows "miss" and "bomb".
std::string Change(const char* name, const Value& before, const Value& now) {
    return std::string("\t") + name + "=" + (now == before ? "" : Text(before) + ">") + Text(now);
}
}  // namespace

void Rows::Row(const char* format, ...) {
    if (!began_) {
        began_ = true;
        Row("f\t%" PRId64 "\t%" PRId32 "\t%" PRId32, now_->tick, now_->stage, now_->stage_frame);
    }
    char buf[256];
    va_list args;
    va_start(args, format);
    vsnprintf(buf, sizeof(buf), format, args);
    va_end(args);
    *out_ += buf;
    *out_ += '\n';
}

void Rows::Changed(const char* name, const Value& now, const Value& before) {
    if (full_ || now != before)
        Row("%s\t%s", name, Text(now).c_str());
}

bool Rows::Judge(const Frame& f) {
    constexpr int kMissed = 2;  // The value of `player`, set only when a life is lost.
    const Frame& p = last_;
    if (first_)
        return false;
    const bool miss = f.player == kMissed && p.player != kMissed;
    // The game may start the next bomb in the frame in which the last one ends, but the time always starts again.
    const bool bomb = f.bombing.value_or(0) &&
                      (!p.bombing.value_or(0) || (f.bomb_time && p.bomb_time && *f.bomb_time < *p.bomb_time));
    const std::string player = Change("player", p.player, f.player), power = Change("power", p.power, f.power),
                      bombing = Change("bombing", p.bombing, f.bombing);
    if (miss)
        Row("miss%s%s%s%s", player.c_str(), Change("lives", p.lives, f.lives).c_str(), power.c_str(), bombing.c_str());
    if (bomb)
        Row("bomb%s%s%s%s", player.c_str(), bombing.c_str(), Change("time", p.bomb_time, f.bomb_time).c_str(),
            power.c_str());
    return miss || bomb;
}

void Rows::Sample(const Frame& f) {
    Row("sample\t%s\t%s\t%s\t%s\t%s\t%s\t%s", Text(f.score).c_str(), Text(f.piv).c_str(), Text(f.signal).c_str(),
        Text(f.graze).c_str(), Text(f.power).c_str(), Text(f.x).c_str(), Text(f.y).c_str());
    for (int i = 0; i < kBossSlots; i++) {
        const Boss& b = f.boss[i];
        if (!b.present)
            continue;
        Row("boss_hp\t%d\t%s", i, Text(b.hp).c_str());
        if (b.timed)
            Row("timer\t%d\t%s", i, Text(b.time_left).c_str());
    }
}

void Rows::Tool(const Cheats& now, const std::string& thprac_version) {
    std::string s = "version=" + (now.thprac ? thprac_version : "-");
    for (int i = 0; i < kCheats; i++)
        s += std::string("\t") + kCheatNames[i] + "=" + Text(now.on[i]);
    Row("tool\tthprac\t%s", s.c_str());
}

void Rows::Add(const Frame& f, std::string& out, const std::string& thprac_version) {
    now_ = &f;
    out_ = &out;
    began_ = false;
    lost_ |= f.dropped;
    if (!f.playing) {
        // The other values are gone, but the next screen tells how the stage ended.
        full_ = false;
        if (!first_ && f.mode != last_.mode) {
            Frame at = last_;
            at.tick = f.tick;
            now_ = &at;
            Changed("mode", f.mode, last_.mode);
            last_.mode = f.mode;
        }
        return;
    }

    const Frame& p = last_;
    const bool rewound = !first_ && f.stage == p.stage && f.stage_frame < p.stage_frame;
    const bool skipped = !first_ && f.stage == p.stage && f.stage_frame > p.stage_frame + 1;
    full_ = first_ || lost_ || rewound || f.stage != p.stage;
    if (first_) {
        Row("credit\t1\t%s", f.continues ? Text(f.continues).c_str() : "0");
        clock_start_ = f.clock;
    }
    if (rewound)
        Row("rewind\t%" PRId32, p.stage_frame);
    if (skipped || (lost_ && !first_))
        Row("gap\t%" PRId32, p.stage_frame);
    lost_ = false;

    // If thprac has gone, that is told once.
    if (f.cheats &&
        (full_ ? IsNotable(f.cheats) : f.cheats != p.cheats && (IsNotable(f.cheats) || IsNotable(p.cheats))))
        Tool(*f.cheats, thprac_version);
    for (int i = 0; i < kEclFiles; i++) {
        const EclFile& e = f.ecl[i];
        if (e == p.ecl[i] && !(full_ && e.loaded))
            continue;
        if (e.layout)
            Row("ecl\t%d\t%08" PRIx32, i, *e.layout);
        else
            Row("ecl\t%d\t-", i);
    }
    if (full_ || f.main != p.main)
        Row("main\t%s\t%s", Text(f.main).c_str(), Text(f.main_time).c_str());
    for (int i = 0; i < kBossSlots; i++) {
        const Boss &b = f.boss[i], &before = p.boss[i];
        const bool appeared = b.present && (full_ || !before.present);
        if (!b.present && before.present)
            Row("boss\t%d\t-", i);
        if (appeared || (b.present && b.at != before.at))
            Row("boss\t%d\t%s", i, Text(b.at).c_str());
        if (appeared || (b.present && b.timed_out != before.timed_out))
            Row("boss_timeout\t%d\t%s", i, Text(b.timed_out).c_str());
    }
    if (full_ || f.spell != p.spell || f.spell_flags != p.spell_flags)
        Row("spell\t%s\t%s", Text(f.spell).c_str(), Text(f.spell_flags).c_str());
    Changed("player", f.player, p.player);
    Changed("bombing", f.bombing, p.bombing);
    Changed("lives", f.lives, p.lives);
    Changed("life_pieces", f.life_pieces, p.life_pieces);
    Changed("continues", f.continues, p.continues);
    Changed("msg", f.msg, p.msg);
    Changed("flags", f.flags, p.flags);
    Changed("mode", f.mode, p.mode);
    if (full_ || f.menu != p.menu || f.menu_item != p.menu_item || f.menu_clear != p.menu_clear)
        Row("menu\t%s\t%s\t%s", Text(f.menu).c_str(), Text(f.menu_item).c_str(), Text(f.menu_clear).c_str());
    Changed("keys", f.keys, p.keys);

    const bool paused = f.menu.value_or(0) != 0, was_paused = p.menu.value_or(0) != 0;
    if (full_ || paused != was_paused || f.clock - clock_last_ >= kClockInterval) {
        Row("clock\t%" PRId64, f.clock - clock_start_);
        clock_last_ = f.clock;
    }
    const bool judged = Judge(f);
    // Compared by tens, so that a sample is not lost with a skipped frame.
    if (full_ || judged || f.stage_frame / kSampleInterval != p.stage_frame / kSampleInterval)
        Sample(f);

    last_ = f;
    first_ = false;
}
