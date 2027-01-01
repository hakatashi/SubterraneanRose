#include "game.h"

#include <windows.h>
#include <bcrypt.h>
#include <string.h>

namespace {
constexpr Game kGames[] = {
    // th11 ver 1.00a
    {"th11",
     {0x29, 0x78, 0xb1, 0x7f, 0x61, 0x84, 0xd1, 0x00, 0xd2, 0x49, 0xd4, 0x31, 0x13, 0x48, 0xdd, 0x30,
      0xc5, 0xc3, 0x2e, 0xc7, 0x5c, 0x01, 0x4b, 0x66, 0x7a, 0x52, 0x5b, 0x79, 0x7d, 0x3d, 0x88, 0x13},
     0x4c3288,
     10,
     L"vpatch_th11.dll",
     0x456deb,
     0xc3,
     ReadTh11,
     CopyTh11Replay,
     MakeTh11ReplayFile},
};

bool HashFile(const wchar_t* path, uint8_t (&out)[32]) {
    const HANDLE f =
        CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, 0, nullptr);
    if (f == INVALID_HANDLE_VALUE)
        return false;
    BCRYPT_ALG_HANDLE alg = nullptr;
    BCRYPT_HASH_HANDLE hash = nullptr;
    bool ok = BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, nullptr, 0) >= 0 &&
              BCryptCreateHash(alg, &hash, nullptr, 0, nullptr, 0, 0) >= 0;
    uint8_t buf[16384];
    DWORD n = 0;
    while (ok && (ok = ReadFile(f, buf, sizeof(buf), &n, nullptr)) && n)
        ok = BCryptHashData(hash, buf, n, 0) >= 0;
    ok = ok && BCryptFinishHash(hash, out, sizeof(out), 0) >= 0;
    if (hash)
        BCryptDestroyHash(hash);
    if (alg)
        BCryptCloseAlgorithmProvider(alg, 0);
    CloseHandle(f);
    return ok;
}
}  // namespace

const Game* IdentifyGame() {
    wchar_t path[MAX_PATH];
    const DWORD n = GetModuleFileNameW(nullptr, path, MAX_PATH);
    uint8_t hash[32];
    if (!n || n >= MAX_PATH || !HashFile(path, hash))
        return nullptr;
    for (const Game& g : kGames)
        if (!memcmp(g.sha256, hash, sizeof(hash)))
            return &g;
    return nullptr;
}
