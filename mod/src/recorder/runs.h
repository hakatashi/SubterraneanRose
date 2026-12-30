#pragma once
#include <string>

#include "frame.h"

// Finds where a run ends and why. Does not depend on Windows or on the addresses of a game.
// A run ends when an item of a menu was chosen AND the game has left the stage. Neither is enough: the item is known
// some frames before, and the same stage is loaded again for more than one reason.
// This is for games that start the stage again after a continue, so a run always has one credit.
class RunTracker {
public:
    void Begin(const Frame& f);

    // Whether this frame can only belong to another run.
    bool Left(const Frame& f) const;
    // Appends the rows "credit_end" and "choice". Call it after the other rows of the frame have been written.
    // Returns true if the run is over with this frame.
    bool Add(const Frame& f, std::string& out);
    // Appends the last rows. `reason` is used if nothing better is known.
    void End(const char* reason, std::string& out);

    // The player goes on with a new run, at the start of the same stage.
    bool continued() const { return choice_ == Choice::kContinue; }

private:
    void EndCredit(const char* reason, std::string& out);

    const char* reason_ = nullptr;  // Why the credit has ended.
    Choice choice_ = Choice::kNone;
    int32_t stage_ = 0, stage_frame_ = 0;
    bool settling_ = false;  // The frames of a new stage may start again once.
};
