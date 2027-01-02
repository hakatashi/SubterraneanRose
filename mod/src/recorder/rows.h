#pragma once
#include <string>

#include "frame.h"

// The columns of the "sample" rows, for the header.
constexpr const char* kSampleColumns = R"(["score","piv","signal","graze","power","x","y"])";

// Finds what has changed from frame to frame, and writes it as rows of the event log (packages/event-format).
// Does not depend on Windows or on the game. One object is used for one run.
class Rows {
public:
    // Appends the rows of a frame. Nothing is appended if nothing has changed.
    // `thprac_version` is only used if thprac is there.
    void Add(const Frame& frame, std::string& out, const std::string& thprac_version = "-");

private:
    void Row(const char* format, ...) __attribute__((format(gnu_printf, 2, 3)));
    void Changed(const char* name, const Value& now, const Value& before);
    // Returns true if there was a miss or a bomb.
    bool Judge(const Frame& f);
    void Sample(const Frame& f);
    void Tool(const Cheats& now, const std::string& thprac_version);

    Frame last_;
    bool first_ = true;
    bool lost_ = false;  // Frames were dropped, and the log does not say so yet.
    bool full_ = false;  // Write all states, even if they have not changed.
    int64_t clock_start_ = 0, clock_last_ = 0;

    const Frame* now_ = nullptr;
    std::string* out_ = nullptr;
    bool began_ = false;  // The "f" row of this frame has been written.
};
