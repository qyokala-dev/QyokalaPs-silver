#include "bridge/Bridge.h"
#include <cwctype>
#include <stdexcept>

namespace bridge {
namespace {
std::wstring g_display_version;
constexpr std::size_t kMaxDisplayVersion = 64;
}

bool Equal(std::wstring_view a, std::wstring_view b) noexcept {
    if (a.size() != b.size()) return false;
    for (std::size_t i = 0; i < a.size(); ++i) if (std::towlower(a[i]) != std::towlower(b[i])) return false;
    return true;
}
void SetDisplayVersion(std::wstring_view value) noexcept {
    g_display_version = value.size() > kMaxDisplayVersion ? std::wstring{} : std::wstring(value);
}
const wchar_t* IniOverride(std::wstring_view file, std::wstring_view section, std::wstring_view key, std::int32_t directory) noexcept {
    // Login-screen build label: both Config/Version.ini (USPVersionConfigManager
    // "ClientVersion"/"Version") and StartUpDev/Version.ini (GetStartUpVersion,
    // DirectoryType.Content=1) report the base package version, which stays
    // 1.0.1.0 across content updates; the operator-supplied display version
    // supersedes it while the hot-update flow itself remains disabled. The
    // directory enum is intentionally not filtered here: the version readers
    // use Content(1), Configs(3) and possibly other engine config layers.
    if (!g_display_version.empty() && Equal(section, L"ClientVersion") && Equal(key, L"Version") &&
        file.size() >= 11 && Equal(file.substr(file.size() - 11), L"Version.ini"))
        return g_display_version.c_str();
    if (directory != 3) return nullptr;
    if (Equal(file, L"BaseVersion.ini") && Equal(section, L"ClientVersion") && (Equal(key, L"IsHotUpdate") || Equal(key, L"IsAuth"))) return L"False";
    if (Equal(file, L"WindowsLauncher.ini") && Equal(section, L"Control") && Equal(key, L"Enable")) return L"False";
    return nullptr;
}
Config ReadConfig(const std::filesystem::path& ini) {
    const auto port = GetPrivateProfileIntW(L"LocalServer", L"HttpPort", 31280, ini.c_str());
    if (port < 1 || port > 65535) throw std::runtime_error("Invalid local HTTP port");
    std::array<wchar_t, 257> display{};
    const auto display_length = GetPrivateProfileStringW(L"LocalServer", L"DisplayVersion", L"", display.data(), static_cast<DWORD>(display.size()), ini.c_str());
    if (display_length > kMaxDisplayVersion) throw std::runtime_error("DisplayVersion exceeds length bound");
    for (std::size_t i = 0; i < display_length; ++i)
        if (display[i] < 0x20 || display[i] == 0x7f) throw std::runtime_error("Invalid DisplayVersion content");
    Config result;
    result.http_port = static_cast<std::uint16_t>(port);
    result.endpoint = L"http://127.0.0.1:" + std::to_wstring(port) + L"/query_client_url";
    result.display_version = std::wstring(display.data(), display_length);
    SetDisplayVersion(result.display_version);
    return result;
}
}
