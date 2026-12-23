// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "engine_api.h"

#include <mutex>
#include <type_traits>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

#if defined(_WIN32)
const char *const LIBRARY = "headshot_engine.dll";
#elif defined(__APPLE__)
const char *const LIBRARY = "libheadshot_engine.dylib";
#else
const char *const LIBRARY = "libheadshot_engine.so";
#endif

struct Loaded {
    HeadshotApi api{};
    bool ok = false;
    std::string why;
};

#ifdef _WIN32
std::wstring wide(const std::string &s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s.c_str(), -1, nullptr, 0);
    std::wstring w(n > 0 ? n : 1, L'\0');
    if (n > 0) MultiByteToWideChar(CP_UTF8, 0, s.c_str(), -1, &w[0], n);
    return w;
}
#endif

Loaded load(const std::string &folder) {
    Loaded loaded;
    std::string path = folder + "/" + LIBRARY;
#ifdef _WIN32
    HMODULE library = LoadLibraryExW(wide(path).c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!library) {
        loaded.why = path + " did not load (Windows error " + std::to_string(GetLastError()) + ")";
        return loaded;
    }
    auto find = [&](const char *name) { return reinterpret_cast<void *>(GetProcAddress(library, name)); };
#else
    void *library = dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (!library) {
        const char *e = dlerror();
        loaded.why = path + " did not load: " + (e ? e : "no reason given");
        return loaded;
    }
    auto find = [&](const char *name) { return dlsym(library, name); };
#endif
    bool all = true;
    auto take = [&](auto &field, const char *name) {
        void *f = find(name);
        if (!f && all) {
            all = false;
            loaded.why = path + " has no function " + name + ": it is not the library this addon was built for";
        }
        field = reinterpret_cast<std::remove_reference_t<decltype(field)>>(f);
    };
    HeadshotApi &a = loaded.api;
    take(a.abi_version, "headshot_engine_abi_version");
    take(a.version, "headshot_engine_version");
    take(a.now_ns, "headshot_engine_now_ns");
    take(a.last_error, "headshot_engine_last_error");
    take(a.session_new, "headshot_session_new");
    take(a.session_free, "headshot_session_free");
    take(a.session_poll, "headshot_session_poll");
    take(a.session_pose_at, "headshot_session_pose_at");
    take(a.session_next_event, "headshot_session_next_event");
    take(a.session_list_cameras, "headshot_session_list_cameras");
    take(a.session_camera_count, "headshot_session_camera_count");
    take(a.session_camera_at, "headshot_session_camera_at");
    take(a.session_camera, "headshot_session_camera");
    take(a.session_start, "headshot_session_start");
    take(a.session_stop, "headshot_session_stop");
    take(a.session_push_frame, "headshot_session_push_frame");
    take(a.session_recenter, "headshot_session_recenter");
    take(a.session_set_fov, "headshot_session_set_fov");
    take(a.session_set_smoothing, "headshot_session_set_smoothing");
    take(a.session_set_centre, "headshot_session_set_centre");
    take(a.session_kept, "headshot_session_kept");
    take(a.session_set_opentrack_port, "headshot_session_set_opentrack_port");
    take(a.session_set_opentrack_local_only, "headshot_session_set_opentrack_local_only");
    take(a.session_source, "headshot_session_source");
    take(a.session_set_response, "headshot_session_set_response");
    take(a.session_set_response_preset, "headshot_session_set_response_preset");
    take(a.session_set_opentrack_response, "headshot_session_set_opentrack_response");
    if (!all) return loaded;
    uint32_t abi = a.abi_version();
    if (abi != HEADSHOT_ENGINE_ABI_VERSION) {
        loaded.why = path + " has ABI version " + std::to_string(abi) + ", but this addon was built for " + std::to_string(HEADSHOT_ENGINE_ABI_VERSION);
        return loaded;
    }
    loaded.ok = true;
    return loaded;
}

}  // namespace

const HeadshotApi *headshot_api(const std::string &folder, std::string &why) {
    static std::once_flag once;
    static Loaded loaded;
    std::call_once(once, [&] { loaded = load(folder); });
    why = loaded.why;
    return loaded.ok ? &loaded.api : nullptr;
}

std::string headshot_last_error(const HeadshotApi *api) {
    char buf[2048];
    api->last_error(buf, sizeof buf);
    return buf;
}
