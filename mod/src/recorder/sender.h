#pragma once
#include <string>

// Starts `throse-sender.exe` in the folder, which sends the logs until this process has ended. Returns at once.
// If it cannot be started, the logs stay on the PC, and the next start sends them.
void StartSender(const std::wstring& folder);
