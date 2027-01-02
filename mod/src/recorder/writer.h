#pragma once
#include <stdint.h>

#include <memory>
#include <string>

#include "game.h"
#include "replay.h"
#include "rows.h"
#include "runs.h"

// Turns the frames into one file for each run. Never used on the game thread, except when the process ends.
class Writer {
public:
    // `folder` must exist. `loader` is the JSON object for the header.
    Writer(const Game& game, std::wstring folder, std::string loader);

    // With `may_begin` false, frames of a new run are ignored. For the end of the process, where making a file and
    // its random ID could call DLLs that have already been shut down.
    // `replay` is the copy that was made in this frame, if there is one.
    void Add(const Frame& frame, bool may_begin = true, const ReplayCopy* replay = nullptr);
    // Hands the rows to Windows, if the last time was long enough ago. What Windows has is not lost if the game
    // crashes.
    void Flush(bool now = false);
    // Ends the run, if there is one. `reason` is used if nothing better is known.
    void Finish(const char* reason);

private:
    void Begin(const Frame& frame);
    // Writes the replay of the current run, or of the one that has just ended.
    void SaveReplay(const ReplayCopy& copy);
    void Close();
    void ForgetContinue();

    const Game& game_;
    const std::wstring folder_;
    const std::string loader_;

    bool active_ = false;  // In a run, even if its file could not be written.
    bool replay_ = false;
    RunTracker run_;
    std::string id_;        // Of the current or the last run. Empty if it has no file.
    std::string previous_;  // Of the run that the player has continued, until the next one begins.
    bool continued_ = false;
    bool looked_ = false;  // For the version of thprac. Once is enough, because thprac stays until the end.
    std::string thprac_version_ = "-";
    void* file_ = nullptr;
    std::unique_ptr<Rows> rows_;
    std::string text_;
    uint64_t flushed_ = 0;
};
