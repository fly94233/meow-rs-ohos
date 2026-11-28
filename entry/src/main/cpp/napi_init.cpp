// NAPI bridge between ArkTS and the Rust meow core (libmeow_ohos_ffi.a).
//
// 形状照 shadowsocks-ohos 的 entry/src/main/cpp/napi_init.cpp：
// 每个 ArkTS 函数就是取参数、调一个 C 函数、把返回值包成 napi_value。
// C 函数的声明见 native/meow-ohos-ffi/src/lib.rs。

#include "napi/native_api.h"

#include <string>
#include <vector>

extern "C" {
int meow_init();
int meow_set_home_dir(const char *dir);
int meow_install_protector(int net_id);
int meow_start_engine(const char *api_addr, const char *secret, const char *mode,
                      bool builtin_dns);
int meow_stop_engine();
bool meow_is_running();
int meow_validate_config(const char *yaml);
const char *meow_get_last_error();
const char *meow_get_api_secret();
const char *meow_version();
int meow_start_tun_fd(int tun_fd, const char *tun_addr, const char *tun_dns);
int meow_stop_tun();
}

namespace {

std::string GetStringArg(napi_env env, napi_value value) {
    size_t length = 0;
    napi_get_value_string_utf8(env, value, nullptr, 0, &length);
    std::vector<char> buffer(length + 1, '\0');
    napi_get_value_string_utf8(env, value, buffer.data(), buffer.size(), &length);
    return std::string(buffer.data(), length);
}

bool GetBoolArg(napi_env env, napi_value value) {
    bool result = false;
    napi_get_value_bool(env, value, &result);
    return result;
}

napi_value IntResult(napi_env env, int code) {
    napi_value result;
    napi_create_int32(env, code, &result);
    return result;
}

napi_value Init(napi_env env, napi_callback_info info) {
    napi_value result;
    napi_create_int32(env, meow_init(), &result);
    return result;
}

napi_value SetHomeDir(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    std::string dir = GetStringArg(env, args[0]);
    return IntResult(env, meow_set_home_dir(dir.c_str()));
}

napi_value InstallProtector(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    int32_t net_id = 0;
    napi_get_value_int32(env, args[0], &net_id);
    return IntResult(env, meow_install_protector(net_id));
}

napi_value StartEngine(napi_env env, napi_callback_info info) {
    size_t argc = 4;
    napi_value args[4] = {nullptr, nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    std::string api_addr = GetStringArg(env, args[0]);
    std::string secret = GetStringArg(env, args[1]);
    std::string mode = GetStringArg(env, args[2]);
    bool builtin_dns = GetBoolArg(env, args[3]);
    return IntResult(
        env, meow_start_engine(api_addr.c_str(), secret.c_str(), mode.c_str(), builtin_dns));
}

napi_value StopEngine(napi_env env, napi_callback_info info) {
    return IntResult(env, meow_stop_engine());
}

napi_value IsRunning(napi_env env, napi_callback_info info) {
    napi_value result;
    napi_get_boolean(env, meow_is_running() != 0, &result);
    return result;
}

napi_value ValidateConfig(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    std::string yaml = GetStringArg(env, args[0]);
    return IntResult(env, meow_validate_config(yaml.c_str()));
}

napi_value GetLastError(napi_env env, napi_callback_info info) {
    const char *message = meow_get_last_error();
    napi_value result;
    if (message == nullptr) {
        napi_get_null(env, &result);
    } else {
        napi_create_string_utf8(env, message, NAPI_AUTO_LENGTH, &result);
    }
    return result;
}

napi_value GetApiSecret(napi_env env, napi_callback_info info) {
    const char *secret = meow_get_api_secret();
    napi_value result;
    if (secret == nullptr) {
        napi_get_null(env, &result);
    } else {
        napi_create_string_utf8(env, secret, NAPI_AUTO_LENGTH, &result);
    }
    return result;
}

napi_value Version(napi_env env, napi_callback_info info) {
    napi_value result;
    napi_create_string_utf8(env, meow_version(), NAPI_AUTO_LENGTH, &result);
    return result;
}

napi_value StartTunFd(napi_env env, napi_callback_info info) {
    size_t argc = 3;
    napi_value args[3] = {nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    int32_t tun_fd = -1;
    napi_get_value_int32(env, args[0], &tun_fd);
    std::string tun_addr = GetStringArg(env, args[1]);
    std::string tun_dns = GetStringArg(env, args[2]);
    return IntResult(env, meow_start_tun_fd(tun_fd, tun_addr.c_str(), tun_dns.c_str()));
}

napi_value StopTun(napi_env env, napi_callback_info info) {
    return IntResult(env, meow_stop_tun());
}

napi_value InitModule(napi_env env, napi_value exports) {
    napi_property_descriptor desc[] = {
        {"init", nullptr, Init, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"setHomeDir", nullptr, SetHomeDir, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"installProtector", nullptr, InstallProtector, nullptr, nullptr, nullptr, napi_default,
         nullptr},
        {"startEngine", nullptr, StartEngine, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"stopEngine", nullptr, StopEngine, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"isRunning", nullptr, IsRunning, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"validateConfig", nullptr, ValidateConfig, nullptr, nullptr, nullptr, napi_default,
         nullptr},
        {"getLastError", nullptr, GetLastError, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"getApiSecret", nullptr, GetApiSecret, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"version", nullptr, Version, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"startTunFd", nullptr, StartTunFd, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"stopTun", nullptr, StopTun, nullptr, nullptr, nullptr, napi_default, nullptr},
    };
    napi_define_properties(env, exports, sizeof(desc) / sizeof(desc[0]), desc);
    return exports;
}

napi_module meowModule = {
    .nm_version = 1,
    .nm_flags = 0,
    .nm_filename = nullptr,
    .nm_register_func = InitModule,
    .nm_modname = "meow",
    .nm_priv = nullptr,
    .reserved = {nullptr},
};

}  // namespace

extern "C" __attribute__((constructor)) void RegisterMeowModule() {
    napi_module_register(&meowModule);
}
