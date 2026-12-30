#pragma once
#include <stdint.h>

#include <memory>
#include <string>

#include "game.h"
#include "rows.h"

// Turns the frames into one file for each run. Never used on the game thread, except when the process ends.
class Writer {
public:
    // `folder` must exist. `loader` is the JSON object for the header.
    Writer(const Game& game, std::wstring folder, std::string loader);

    void Add(const Frame& frame);
    // Hands the rows to Windows, if the last time was long enough ago. What Windows has is not lost if the game crashes.
    void Flush(bool now = false);
    // Ends the run, if there is one.
    void Finish();

private:
    void Begin(const Frame& frame);
    void Close();

    const Game& game_;
    const std::wstring folder_;
    const std::string loader_;

    bool active_ = false;     // In a run, even if its file could not be written.
    bool replay_ = false;
    void* file_ = nullptr;
    std::unique_ptr<Rows> rows_;
    std::string text_;
    uint64_t flushed_ = 0;
};
