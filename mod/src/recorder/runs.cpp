#include "runs.h"

namespace {
constexpr int kSettled = 120;  // th11 starts the frames of a stage again after 30.
}

void RunTracker::Begin(const Frame& f) {
    *this = {};
    stage_ = f.stage;
    stage_frame_ = f.stage_frame;
    settling_ = true;
}

bool RunTracker::Left(const Frame& f) const {
    if (!f.playing)
        return false;
    // The stage stands still while a menu is open.
    if (choice_ != Choice::kNone && (f.stage != stage_ || f.stage_frame != stage_frame_))
        return true;
    if (f.stage != stage_)
        return f.stage < stage_ || reason_;
    return f.stage_frame < stage_frame_ && (reason_ || !settling_ || stage_frame_ > kSettled);
}

bool RunTracker::Add(const Frame& f, std::string& out) {
    if (f.ending)
        EndCredit("clear", out);
    if (!f.playing)
        return choice_ != Choice::kNone || f.ending || f.title;

    if (f.stage != stage_)
        settling_ = true;
    else if (f.stage_frame < stage_frame_ || f.stage_frame > kSettled)
        settling_ = false;
    stage_ = f.stage;
    stage_frame_ = f.stage_frame;

    // The menu comes half a second after the last miss, but nothing can change the result any more.
    if (f.screen == Screen::kGameOver || f.lives.value_or(0) < 0)
        EndCredit("gameover", out);
    else if (f.screen == Screen::kClear)
        EndCredit("clear", out);
    else if (f.screen == Screen::kReplayOver)
        EndCredit("unknown", out);
    if (f.choice != Choice::kNone && choice_ == Choice::kNone) {
        choice_ = f.choice;
        EndCredit(choice_ == Choice::kRetry ? "retry" : choice_ == Choice::kTitle ? "title" : "unknown", out);
        out += choice_ == Choice::kRetry   ? "choice\tretry\n"
               : choice_ == Choice::kTitle ? "choice\ttitle\n"
                                           : "choice\tcontinue\n";
    }
    return false;
}

void RunTracker::EndCredit(const char* reason, std::string& out) {
    if (reason_)
        return;
    reason_ = reason;
    out += std::string("credit_end\t1\t") + reason + "\n";
}

void RunTracker::End(const char* reason, std::string& out) {
    EndCredit(reason, out);
    out += std::string("end\t") + reason_ + "\n";
}
