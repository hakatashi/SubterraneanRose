#include "writer.h"

#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>

#include "../shared/version.h"
#include "thprac.h"

namespace {
constexpr uint64_t kFlushInterval = 1000;  // Milliseconds.

// UUIDv7: the time in milliseconds, then random bits. Empty if there are no random numbers.
std::string NewRunId() {
    FILETIME t;
    GetSystemTimeAsFileTime(&t);
    const uint64_t since1601 = static_cast<uint64_t>(t.dwHighDateTime) << 32 | t.dwLowDateTime;
    const uint64_t ms = since1601 / 10000 - 11644473600000;
    uint8_t b[16];
    if (BCryptGenRandom(nullptr, b, sizeof(b), BCRYPT_USE_SYSTEM_PREFERRED_RNG) < 0)
        return {};
    for (int i = 0; i < 6; i++)
        b[i] = static_cast<uint8_t>(ms >> (40 - 8 * i));
    b[6] = (b[6] & 0x0f) | 0x70;
    b[8] = (b[8] & 0x3f) | 0x80;
    std::string id;
    for (int i = 0; i < 16; i++) {
        char hex[4];
        snprintf(hex, sizeof(hex), "%02x", b[i]);
        id += (i == 4 || i == 6 || i == 8 || i == 10) ? std::string("-") + hex : hex;
    }
    return id;
}

// The local time with its offset, as in ISO 8601.
std::string Now() {
    SYSTEMTIME utc, local;
    FILETIME a, b;
    GetSystemTime(&utc);
    if (!SystemTimeToTzSpecificLocalTime(nullptr, &utc, &local))
        local = utc;
    SystemTimeToFileTime(&utc, &a);
    SystemTimeToFileTime(&local, &b);
    const auto ticks = [](const FILETIME& t) { return static_cast<int64_t>(t.dwHighDateTime) << 32 | t.dwLowDateTime; };
    const int minutes = static_cast<int>((ticks(b) - ticks(a)) / 600000000);
    char buf[64];
    snprintf(buf, sizeof(buf), "%04d-%02d-%02dT%02d:%02d:%02d%c%02d:%02d", local.wYear, local.wMonth, local.wDay,
             local.wHour, local.wMinute, local.wSecond, minutes < 0 ? '-' : '+', abs(minutes) / 60, abs(minutes) % 60);
    return buf;
}

std::string Hex(const uint8_t (&bytes)[32]) {
    std::string s;
    for (const uint8_t b : bytes) {
        char hex[4];
        snprintf(hex, sizeof(hex), "%02x", b);
        s += hex;
    }
    return s;
}

// Only tools that are known. The names of other DLLs are nobody's business.
std::string Tools(const Game& game, const Frame& f) {
    std::string s;
    const auto add = [&](const char* name) { s += (s.empty() ? "\"" : ",\"") + std::string(name) + "\""; };
    if (GetModuleHandleW(L"thcrap.dll"))
        add("thcrap");
    if (f.cheats && f.cheats->thprac)
        add("thprac");
    if (GetModuleHandleW(game.vpatch))
        add("vpatch");
    return s;
}

// The file gets its name only when it is complete.
bool WriteWhole(const std::wstring& path, const std::vector<uint8_t>& data) {
    const std::wstring temporary = path + L".tmp";
    const HANDLE file =
        CreateFileW(temporary.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE)
        return false;
    DWORD written = 0;
    bool ok = WriteFile(file, data.data(), data.size(), &written, nullptr) && written == data.size();
    CloseHandle(file);
    ok = ok && MoveFileExW(temporary.c_str(), path.c_str(), MOVEFILE_REPLACE_EXISTING);
    if (!ok)
        DeleteFileW(temporary.c_str());
    return ok;
}

std::string Json(const Value& v) { return v ? std::to_string(*v) : "null"; }
}  // namespace

Writer::Writer(const Game& game, std::wstring folder, std::string loader)
    : game_(game), folder_(std::move(folder)), loader_(std::move(loader)) {}

void Writer::Begin(const Frame& f) {
    active_ = true;
    replay_ = f.replay;
    run_.Begin(f);
    id_.clear();
    // The game counts continues only after the first stage. If the choice was not seen, the count still tells it.
    const bool halfway = continued_ ? !f.first_stage : f.continues.value_or(0) > 0;
    const std::string previous = std::move(previous_);
    ForgetContinue();
    const std::string id = NewRunId();
    if (id.empty())
        return;
    const std::wstring path = folder_ + L"\\" + std::wstring(id.begin(), id.end()) + L".log";
    // Others may read the file, but as long as they cannot open it for writing, it is not finished.
    const HANDLE file =
        CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE)
        return;
    file_ = file;
    id_ = id;
    rows_ = std::make_unique<Rows>();
    text_ = "throse-log\t1\t{\"run\":\"" + id + "\"," + (previous.empty() ? "" : "\"previous\":\"" + previous + "\",") +
            "\"kind\":\"" +
            (f.replay ? "replay"
             // The menu of thprac takes the place of that of the game, so all practice comes from there.
             : f.practice ? (f.cheats && f.cheats->thprac ? "thprac" : "practice")
             : halfway    ? "continued"
                          : "full") +
            "\",\"game\":\"" + game_.id + "\",\"exe\":\"" + Hex(game_.sha256) +
            "\",\"mod\":\"" THROSE_VERSION "\",\"loader\":" + loader_ + ",\"tools\":[" + Tools(game_, f) +
            (f.cheats ? "],\"detects\":[\"thprac\"" : "") + "],\"started\":\"" + Now() +
            "\",\"difficulty\":" + Json(f.difficulty) + ",\"character\":" + Json(f.character) +
            ",\"shot\":" + Json(f.shot) + ",\"initial\":{" + (f.lives ? "\"lives\":" + Json(f.lives) : "") + "}" +
            (f.power_unit && f.power_max
                 ? ",\"power\":{\"unit\":" + Json(f.power_unit) + ",\"max\":" + Json(f.power_max) + "}"
                 : "") +
            ",\"score_unit\":" + std::to_string(game_.score_unit) + ",\"sample\":" + kSampleColumns + "}\n";
}

void Writer::Add(const Frame& f, bool may_begin, const ReplayCopy* replay) {
    // Other runs may have come and gone in the lost frames, so nothing is known about the one before this.
    if (f.missed_end) {
        Finish("unknown");
        ForgetContinue();
    }
    if (active_ && f.playing && (f.replay != replay_ || run_.Left(f)))
        Finish("unknown");
    if (!active_ && f.playing && may_begin)
        Begin(f);
    // Before the log may end, because whoever sees a finished log has to find the complete replay.
    if (replay)
        SaveReplay(*replay);
    if (file_ && may_begin && !looked_ && f.playing && f.cheats && f.cheats->thprac) {
        looked_ = true;
        thprac_version_ = ThpracVersion();
    }
    if (file_)
        rows_->Add(f, text_, thprac_version_);
    if (active_) {
        std::string text;
        const bool over = run_.Add(f, text);
        if (file_)
            text_ += text;
        if (over)
            Finish("unknown");
    }
    if (f.title)
        ForgetContinue();
}

void Writer::Flush(bool now) {
    if (!file_ || text_.empty())
        return;
    const uint64_t time = GetTickCount64();
    if (!now && time - flushed_ < kFlushInterval)
        return;
    flushed_ = time;
    DWORD written = 0;
    const bool ok = WriteFile(file_, text_.data(), text_.size(), &written, nullptr) && written == text_.size();
    text_.clear();
    // Rows after a hole would be misleading, so the file ends here, as after a crash.
    if (!ok)
        Close();
}

void Writer::Finish(const char* reason) {
    if (!active_)
        return;
    if (file_) {
        run_.End(reason, text_);
        Flush(true);
        Close();
    }
    active_ = false;
    continued_ = run_.continued();
    if (continued_)
        previous_ = id_;
}

void Writer::SaveReplay(const ReplayCopy& copy) {
    if (id_.empty() || replay_)
        return;
    // This takes some time. If the game is closed meanwhile, the log has no end, and only loses the last few frames.
    Flush(true);
    const std::wstring path = folder_ + L"\\" + std::wstring(id_.begin(), id_.end());
    const std::wstring partial = path + L".partial.rpy";
    const std::vector<uint8_t> file = game_.make_replay_file(copy);
    if (WriteWhole(copy.finished ? path + L".rpy" : partial, file) && copy.finished)
        DeleteFileW(partial.c_str());
}

void Writer::ForgetContinue() {
    continued_ = false;
    previous_.clear();
}

void Writer::Close() {
    if (file_)
        CloseHandle(file_);
    file_ = nullptr;
    rows_.reset();
    text_.clear();
}
