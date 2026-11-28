// 由 entry/src/main/cpp/napi_init.cpp 导出的接口。
// 保持和 napi_init.cpp 里的 napi_property_descriptor 一致，改一边要改另一边。
//
// 返回值约定：返回 number 的函数，0 成功，负数是错误码，
// 详见 native/meow-ohos-ffi/src/lib.rs 里的 MEOW_* 常量。

export const init: () => number;

// 设置 home 目录（配置文件、Geo 数据都放这里）。启动引擎前必须调一次。
export const setHomeDir: (dir: string) => number;

// 安装 socket protector + bootstrap 解析器。
// netId 是物理网络的 ID（entry/src/main/ets/vpnability/UnderlyingNetwork.ets
// 的 getPhysicalNetwork() 给）。启动引擎前必须调，否则鸿蒙上拨号直接失败。
export const installProtector: (netId: number) => number;

// 启动引擎（M1：代理模式，不建 TUN）。
// apiAddr 为空默认 "127.0.0.1:9090"；secret 为空自动生成（用 getApiSecret() 取）；
// mode 为空默认 "rule"（rule / global / direct）。
export const startEngine: (apiAddr: string, secret: string, mode: string, builtinDns: boolean) => number;

// 停止引擎（先停 TUN 再停引擎本体）。
export const stopEngine: () => number;

// 引擎是否在运行。
export const isRunning: () => boolean;

// 校验一段 Clash YAML：0 合法，负数不合法。
export const validateConfig: (yaml: string) => number;

// 最近一次错误的文本；没有错误时返回 null。
export const getLastError: () => string | null;

// 本次启动的 REST API secret（Authorization: Bearer <secret>）。
export const getApiSecret: () => string | null;

// 版本字符串。
export const version: () => string;

// 启动 TUN（M2）。tunFd 是 VpnConnection.create() 给的 fd，
// tunAddr 如 "172.19.0.1/30"，tunDns 如 "172.19.0.2"。
export const startTunFd: (tunFd: number, tunAddr: string, tunDns: string) => number;

// 停 TUN。
export const stopTun: () => number;
