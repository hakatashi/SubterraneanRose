#include "sender.h"

#include <windows.h>

#include <memory>

namespace {
// Has its own thread, because other tools change what CreateProcess does, and it may take long.
DWORD WINAPI Start(void* p) {
    const std::unique_ptr<std::wstring> folder(static_cast<std::wstring*>(p));
    const std::wstring exe = *folder + L"\\throse-sender.exe";
    std::wstring command = L"\"" + exe + L"\" --watch " + std::to_wstring(GetCurrentProcessId());
    STARTUPINFOW si = {};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi;
    // No console window over the game, and no handles of the game. Its folder is not the current one, because that
    // folder could then not be deleted.
    if (CreateProcessW(exe.c_str(), command.data(), nullptr, nullptr, FALSE,
                       CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS, nullptr, folder->c_str(), &si, &pi)) {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    return 0;
}
}  // namespace

void StartSender(const std::wstring& folder) {
    auto copy = std::make_unique<std::wstring>(folder);
    if (const HANDLE t = CreateThread(nullptr, 0, Start, copy.get(), 0, nullptr)) {
        copy.release();
        CloseHandle(t);
    }
}
