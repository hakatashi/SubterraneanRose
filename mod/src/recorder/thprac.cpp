#include "thprac.h"

#include <windows.h>
#include <psapi.h>
#include <string.h>

#include <algorithm>
#include <string_view>

namespace {
// The position of some bytes, or `size` if they are not there.
size_t Find(const uint8_t* data, size_t size, const void* what, size_t length) {
    const auto wanted = static_cast<const uint8_t*>(what);
    return std::search(data, data + size, wanted, wanted + length) - data;
}
}  // namespace

std::string ThpracVersionIn(const uint8_t* resource, size_t size) {
    // Every entry has its name, zeros until the next multiple of 4, and its value. Both end with a zero.
    constexpr wchar_t kName[] = L"ProductName", kValue[] = L"thprac";
    size_t at = Find(resource, size, kName, sizeof(kName));
    if (at == size)
        return {};
    at = (at + sizeof(kName) + 3) & ~size_t{3};
    if (at > size || size - at < sizeof(kValue) || memcmp(resource + at, kValue, sizeof(kValue)))
        return {};
    constexpr DWORD kSignature = VS_FFI_SIGNATURE;
    at = Find(resource, size, &kSignature, sizeof(kSignature));
    VS_FIXEDFILEINFO info;
    if (size - at < sizeof(info))
        return {};
    memcpy(&info, resource + at, sizeof(info));
    return std::to_string(HIWORD(info.dwFileVersionMS)) + "." + std::to_string(LOWORD(info.dwFileVersionMS)) + "." +
           std::to_string(HIWORD(info.dwFileVersionLS)) + "." + std::to_string(LOWORD(info.dwFileVersionLS));
}

// The name of the file is no help, because everybody can change it.
std::string ThpracVersion() {
    HMODULE modules[1024];
    DWORD bytes = 0;
    if (!EnumProcessModules(GetCurrentProcess(), modules, sizeof(modules), &bytes))
        return "-";
    const size_t count = std::min<size_t>(bytes / sizeof(HMODULE), 1024);
    std::string version;
    for (size_t i = 0; i < count && version.empty(); i++) {
        // It must not be unloaded meanwhile.
        HMODULE module;
        if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, reinterpret_cast<LPCWSTR>(modules[i]), &module))
            continue;
        // 16 is RT_VERSION, which mingw only has for narrow characters.
        if (const HRSRC found = FindResourceW(module, MAKEINTRESOURCEW(VS_VERSION_INFO), MAKEINTRESOURCEW(16)))
            if (const HGLOBAL loaded = LoadResource(module, found))
                version =
                    ThpracVersionIn(static_cast<const uint8_t*>(LockResource(loaded)), SizeofResource(module, found));
        FreeLibrary(module);
    }
    return version.empty() ? "-" : version;
}
