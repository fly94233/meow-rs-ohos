# meow-ohos

一个精简的 HarmonyOS 代理客户端：**只跑 meow-rs 一个核心**，原生 ArkTS 界面。

> ⚠️ **v0.1 骨架，未验证编译。** 本仓库现在只有工程结构、ArkTS 壳、NAPI 桥和 Rust FFI 的 C ABI 定义。
> 构建本机的 VM 没有 Rust 工具链，也没有 DevEco Studio，所以这里的 Rust 代码**没有编过**。
> 不要把这个版本当成能用的客户端。

## 路线（已定）

- **ArkTS 原生**，不走 Flutter、不抄 Paws 全套（Paws 带 Mihomo + sing-box + NSH 界面，太重，且构建只支持 macOS）。
- **M1（第一阶段）：代理模式先行。** meow 引擎 + SOCKS / mixed 监听 + `127.0.0.1:9090` REST API，不建 TUN。
  别的 App 想走代理，要自己把代理指向本 App 的监听端口。
- **M2（第二阶段）：TUN。** `VpnExtensionAbility` 拿 TUN fd 交给 meow 的 lwip tun2socks，
  `entry/src/main/ets/vpnability/MeowVpnExtensionAbility.ets` 已经按 M2 的流程写好，M1 不接 UI。

目标手机：HarmonyOS 7.0.0.111 SP12，**API 26**。`protectProcessNet()`（API 22+）可用，
`VpnExtensionAbility`（API 11+）可用。

## 模板与参考来源

| 部分 | 来源 | 用法 |
| --- | --- | --- |
| ArkTS 壳 + NAPI + `build-ohos.sh` | [shadowsocks/shadowsocks-ohos](https://github.com/shadowsocks/shadowsocks-ohos) @ `62df865` | 结构照抄，只把 sslocal 换成 meow |
| meow 鸿蒙绑定（protector + bootstrap 解析） | [richerfu/Paws](https://github.com/richerfu/Paws) `crates/paws_core/src/network_binding.rs` | 只抄这一份 embedder 契约，不抄整个项目 |
| TUN 地址 / VpnExtensionAbility 流程 | [tljk/FlClash-ohos](https://github.com/tljk/FlClash-ohos) `v0.8.99-ohos` 分支 | 地址、MTU、protect 回调形状 |
| meow 上游鸿蒙支持 | [meow-rs/meow-rs PR #776](https://github.com/meow-rs/meow-rs/pull/776)（2026-11-09 已合并） | `SocketProtector` trait、fail-closed 机制 |
| Android 版 FFI（反面参考） | [meow-rs/meow-android](https://github.com/meow-rs/meow-android) | 它的 FFI 全是 JNI，本项目改写成 plain C ABI |

## 仓库结构

```
AppScope/app.json5                     应用包名 com.fly94233.meowohos，API 26
build-profile.json5 / hvigorfile.ts / oh-package.json5
entry/                                 唯一 HAP 模块
  src/main/module.json5                EntryAbility + MeowVpnExtensionAbility(type: vpn)
  src/main/ets/entryability/EntryAbility.ets
  src/main/ets/pages/Index.ets         M1 主界面：启动/停止、状态、日志
  src/main/ets/vpnability/MeowVpnExtensionAbility.ets   M2，M1 不接线
  src/main/cpp/napi_init.cpp           NAPI 桥（照 shadowsocks-ohos 的形状）
  src/main/cpp/CMakeLists.txt
  src/main/cpp/types/libmeow/Index.d.ts
native/
  meow-ohos-ffi/                       Rust FFI crate，plain C ABI，无 JNI
    Cargo.toml                         meow-rs pin rev 8e4e948…
    src/lib.rs                         生命周期 + protector 安装 + TODO 标注
  build-ohos.sh                        交叉编译到 aarch64-unknown-linux-ohos
scripts/package-hap.sh                 出 unsigned .hap
.github/workflows/check.yml           CI：只做 host 端 cargo check + fmt，不出 .hap
```

## 关键约定（别改错）

- meow-rs pin：`rev = 8e4e948464656380f46f3a98cb168fc35d7708db`（和 Paws 同一个 rev，包含 PR #776 的内容），
  features：`anytls` + `boring-tls` + `simple-obfs`。
- `.cargo/config.toml` 里必须有 `BORING_BSSL_RUST_CPPLIB_aarch64_unknown_linux_ohos = "c++"`，
  因为 boring-sys 默认按 libstdc++ 处理未知 Unix target，而鸿蒙 NDK 用的是 libc++。
- **鸿蒙上 fail-closed**：PR #776 之后，meow 在 ohos 上如果没装 protector，拨号直接失败，
  不会无保护拨号。所以 M1 启动引擎之前，**必须先调 `meow_install_protector(net_id)`**，
  net_id 是物理网络的 ID，由 ArkTS 侧传入（获取方式见 `entry/src/main/ets/vpnability/UnderlyingNetwork.ets`，照 Paws 抄来）。
- TUN 地址（和 meow-android / FlClash-ohos 完全一致）：
  IPv4 `172.19.0.1/30`、DNS `172.19.0.2`、IPv6 `fdfe:dcba:9876::1/126`、MTU 9000、路由 `0.0.0.0/0` 与 `::/0`。
- REST API：`127.0.0.1:9090`，Bearer secret 每次启动重新生成，ArkTS 用 `getApiSecret()` 取。

## 构建（需要一台装了 DevEco Studio 的机器，本 VM 不行）

前置：DevEco Studio（HarmonyOS SDK，API 26）、Rust 1.90+、`hvigorw` / `hdc`。

```sh
# 1. 交叉编译 Rust 核心，产物进 entry/libs/arm64-v8a/libmeow_ohos_ffi.a
./native/build-ohos.sh

# 2. 打 unsigned .hap
./scripts/package-hap.sh
# 产物：entry/build/default/outputs/default/entry-default-unsigned.hap
```

HAP 打包不在 CI 里做（要 DevEco，账号/地域受限，不可分发）。

## 安装

用 hokit 给 unsigned .hap 签名并安装到手机上，不走华为商店。
首次启动后，在主界面粘贴一份 Clash YAML 配置再点「启动代理」。

## 安全红线

- **仓库里没有任何订阅链接、token、密码或配置文件。**
  不要把自己的订阅 YAML、EDT 配置提交进来；测试配置只留在手机本地。
- 调试日志、诊断导出在发出来之前先脱敏。

## 已知未完成（v0.1）

1. `native/meow-ohos-ffi/src/lib.rs` 里 `boot_engine()` 的上游调用还是 TODO：
   meow 引擎真正的启动链（`meow_config` 读配置 → `Tunnel` → `ApiServer`）要对照
   pin 住的那个 rev 的源码逐个核对签名再写，文件里已把意图写成注释，没编造签名。
2. M2 的 `meow_start_tun_fd()` 里 tun2socks 的接线还是 TODO（要把 meow-android 的
   `tun2socks::start(fd)` 那套逻辑移植进来）。
3. 物理网络 net_id 的来源已确认（Paws 的 `UnderlyingNetwork.ets`，已照抄进来）：
   `connection.getDefaultNet()` 优先，条件 NOT_VPN + INTERNET。但真机行为还没验：
   手机上已有别的 VPN 连着时、Wi-Fi/流量切换时，`getPhysicalNetwork()` 能不能
   稳定拿到对的 net_id，要装机实测。
4. `entry/src/main/resources/base/media/app_icon.png` 已补一张 216×216 占位图标（本地，简单爪印 + meow 字样，推仓库时如 push 工具不支持二进制需另行提交；想换更好看的图标随时换）。
5. `oh-package.json5` 里的 `@ohos/hvigor-ohos-plugin` 版本要按所装 DevEco Studio 的版本改。
