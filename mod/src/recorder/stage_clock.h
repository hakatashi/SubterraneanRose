#pragma once
#include <stdint.h>

// Tells whether the number of the stage and the number of the frame belong together.
// At the end of a stage, th11 goes to the next number a few frames before it leaves the old stage.
// The number of the frame starts again only with the new one.
class StageClock {
public:
    // Has to see every frame. `loaded` is false outside of a stage.
    // Returns true if this can be another stage than before.
    bool Update(int32_t stage, int32_t frame, bool loaded) {
        const bool restarted = !loaded || frame <= 0 || frame < frame_;
        if (restarted)
            stage_ = stage;
        frame_ = frame;
        settled_ = stage == stage_;
        return restarted;
    }
    bool settled() const { return settled_; }

private:
    int32_t stage_ = 0, frame_ = 0;
    bool settled_ = false;
};
