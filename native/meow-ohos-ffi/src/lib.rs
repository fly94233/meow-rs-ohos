//! meow-ohos-ffi — HarmonyOS 上 meow-rs 的 plain C ABI 封装。
//!
//! v0.1 骨架，**没有验证过编译**：写这份代码的 VM 上没有 Rust 工具链，
//! 也没有 HarmonyOS SDK。不要把这份文件当成能编过的代码。
//!
//! 设计要点：
//! - meow-android 的 FFI 全是 JNI（`Java_io_github_madeye_meow_core_MeowCore_*`），
//!   鸿蒙用不上，所以这里是全新的 plain `extern "C"` 接口，NAPI 桥直接调它。
//! - 生命周期照 meow-android 的内部函数抄概念：`start_engine` / `stop_engine` /
//!   `tun2socks::start(fd)` / `engine::strip_and_inject`，但实现要对照
//!   pin 住的 meow-rs rev 重新核对——签名不确定的地方都标了 `TODO(v0.1)`，没编造。
//! - protector 安装照 Paws 的 `crates/paws_core/src/network_binding.rs` 抄：
//!   Rust 里直调 `OH_NetConn_BindSocket`（`libnet_connection`），不是调 NAPI 回调。
//! - 鸿蒙上 fail-closed（PR #776）：没装 protector 就拨不了号，所以 M1 启动引擎前
//!   必须先调 `meow_install_protector(net_id)`，否则 `meow_start_engine` 返回 -6。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};

/// 成功。
pub const MEOW_OK: c_int = 0;
/// 参数非法（空指针、fd < 0、net_id <= 0 等）。
pub const MEOW_EINVAL: c_int = -1;
/// 配置解析失败。
pub const MEOW_EBADCONFIG: c_int = -2;
/// 引擎已经在运行。
pub const MEOW_EALREADY: c_int = -3;
/// 引擎没有运行。
pub const MEOW_ENOTRUNNING: c_int = -4;
/// 运行时错误（引擎启动失败、TUN 接线未完成等），看 `meow_get_last_error()`。
pub const MEOW_ERUNTIME: c_int = -5;
/// 鸿蒙上 protector 没装（fail-closed），先调 `meow_install_protector()`。
pub const MEOW_ENOPROTECT: c_int = -6;

// ---------------------------------------------------------------------------
// 全局状态
// ---------------------------------------------------------------------------

/// 最近一次错误的文本。指针在下一次错误写入前有效，调用方不要 free，不要长期持有。
static LAST_ERROR: Mutex<CString> = Mutex::new(CString::new("").unwrap());

/// ArkTS 传进来的 home 目录（配置文件、Geo 数据都放这里）。
static HOME_DIR: Mutex<String> = Mutex::new(String::new());

/// 本次启动的 REST API secret，每次启动重新生成。
static API_SECRET: Mutex<Option<CString>> = Mutex::new(None);

/// 引擎是否在运行。
static RUNNING: AtomicBool = AtomicBool::new(false);

/// 本进程唯一的 tokio runtime。
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

/// 启动时读到的 Clash YAML 原文（`{home}/config.yaml`）。
static ENGINE_CONFIG: Mutex<Option<String>> = Mutex::new(None);

/// M2：dup 之后、归核心所有的 TUN fd。-1 表示没有。
static TUN_FD: AtomicI32 = AtomicI32::new(-1);

/// 版本字符串。
static VERSION: OnceLock<CString> = OnceLock::new();

fn set_last_error(msg: &str) {
    if let Ok(mut slot) = LAST_ERROR.lock() {
        *slot = CString::new(msg).unwrap_or_else(|_| CString::new("invalid error message").unwrap());
    }
}

fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr).to_str().ok().map(|s| s.to_owned()) }
}

fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to build tokio runtime")
    });
    Ok(RUNTIME.get().unwrap())
}

/// 生成 16 字节随机 secret（hex 编码）。优先读 /dev/urandom，失败就退回时间+pid。
fn make_secret() -> String {
    if let Ok(bytes) = std::fs::read("/dev/urandom") {
        if bytes.len() >= 16 {
            return bytes[..16].iter().map(|b| format!("{b:02x}")).collect();
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}{:x}", now, std::process::id())
}

// ---------------------------------------------------------------------------
// 鸿蒙物理网络绑定（照 Paws 的 network_binding.rs 改编，tracing 换成 log）
// ---------------------------------------------------------------------------
//
// 机制：protector 不调 ArkTS 的 VpnConnection.protect()，而是 Rust 里直调
// OH_NetConn_BindSocket，把出站 socket 绑到 ArkTS 传进来的物理网络 net_id 上；
// 启动 DNS 也不走 libc getaddrinfo（它的 socket 没法保护，会绕进 TUN），
// 而是走 OH_NetConn_GetAddrInfo 在同一个物理网上解析。
// 两者都是一次性安装（Once），装之前拨号会被 meow 拒绝（fail-closed）。

#[cfg(target_env = "ohos")]
mod ohos_binding {
    use std::ffi::CString;
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::os::fd::RawFd;
    use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
    use std::sync::{Arc, Once, OnceLock};

    #[repr(C)]
    struct NetHandle {
        net_id: i32,
    }

    #[link(name = "net_connection")]
    unsafe extern "C" {
        fn OH_NetConn_BindSocket(fd: i32, handle: *mut NetHandle) -> i32;
        fn OH_NetConn_GetAddrInfo(
            host: *mut libc::c_char,
            serv: *mut libc::c_char,
            hint: *mut libc::addrinfo,
            res: *mut *mut libc::addrinfo,
            net_id: i32,
        ) -> i32;
        fn OH_NetConn_FreeDnsResult(res: *mut libc::addrinfo) -> i32;
    }

    static NET_ID: AtomicI32 = AtomicI32::new(0);
    static BINDS: AtomicU64 = AtomicU64::new(0);
    static FAILURES: AtomicU64 = AtomicU64::new(0);
    static INSTALL: Once = Once::new();
    static DNS_WORKERS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();

    struct Protector;

    impl meow_common::SocketProtector for Protector {
        fn protect(&self, fd: RawFd) -> io::Result<()> {
            let net_id = NET_ID.load(Ordering::Acquire);
            if net_id <= 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "physical network unavailable",
                ));
            }
            let result = unsafe { OH_NetConn_BindSocket(fd, &mut NetHandle { net_id }) };
            BINDS.fetch_add(1, Ordering::Relaxed);
            if result != 0 {
                FAILURES.fetch_add(1, Ordering::Relaxed);
                log::warn!(
                    "outbound socket binding refused; connect blocked (fd={fd} net_id={net_id} result={result})"
                );
                return Err(io::Error::other(format!(
                    "Harmony socket bind failed: {result}"
                )));
            }
            log::debug!("outbound socket bound before connect (fd={fd} net_id={net_id})");
            Ok(())
        }
    }

    struct Bootstrap;

    #[async_trait::async_trait]
    impl meow_common::HostResolver for Bootstrap {
        async fn resolve(&self, host: &str) -> io::Result<IpAddr> {
            self.resolve_all(host)
                .await?
                .into_iter()
                .next()
                .ok_or_else(|| io::Error::other("empty physical DNS result"))
        }

        async fn resolve_all(&self, host: &str) -> io::Result<Vec<IpAddr>> {
            let host = CString::new(host).map_err(|_| io::Error::other("invalid DNS hostname"))?;
            let net_id = NET_ID.load(Ordering::Acquire);
            if net_id <= 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "physical DNS network unavailable",
                ));
            }
            tokio::time::timeout(std::time::Duration::from_secs(8), async move {
                let permit = DNS_WORKERS
                    .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(4)))
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|_| io::Error::other("physical DNS workers unavailable"))?;
                tokio::task::spawn_blocking(move || {
                    // 哪怕调用方超时，也要等 OS 调用返回才释放名额。
                    let _permit = permit;
                    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
                    hints.ai_family = libc::AF_UNSPEC;
                    hints.ai_socktype = libc::SOCK_STREAM;
                    let mut result = std::ptr::null_mut();
                    let rc = unsafe {
                        OH_NetConn_GetAddrInfo(
                            host.as_ptr() as *mut _,
                            std::ptr::null_mut(),
                            &mut hints,
                            &mut result,
                            net_id,
                        )
                    };
                    if rc != 0 {
                        return Err(io::Error::other(format!("physical DNS failed: {rc}")));
                    }
                    let mut addresses = Vec::new();
                    let mut cursor = result;
                    // 链表归系统所有，上限 32 条，用完要 FreeDnsResult。
                    while !cursor.is_null() && addresses.len() < 32 {
                        let info = unsafe { &*cursor };
                        if !info.ai_addr.is_null() {
                            if info.ai_family == libc::AF_INET {
                                let address =
                                    unsafe { &*(info.ai_addr as *const libc::sockaddr_in) };
                                addresses.push(IpAddr::V4(Ipv4Addr::from(
                                    address.sin_addr.s_addr.to_ne_bytes(),
                                )));
                            } else if info.ai_family == libc::AF_INET6 {
                                let address =
                                    unsafe { &*(info.ai_addr as *const libc::sockaddr_in6) };
                                addresses
                                    .push(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)));
                            }
                        }
                        cursor = info.ai_next;
                    }
                    if !result.is_null() {
                        unsafe { OH_NetConn_FreeDnsResult(result) };
                    }
                    addresses.dedup();
                    if addresses.is_empty() {
                        return Err(io::Error::other("physical DNS returned no addresses"));
                    }
                    Ok(addresses)
                })
                .await
                .map_err(|_| io::Error::other("physical DNS worker failed"))?
            })
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "physical DNS timed out"))?
        }
    }

    /// 一次性安装 protector + bootstrap 解析器。必须在任何一次拨号之前调。
    pub fn install(net_id: i32) -> io::Result<()> {
        if net_id <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "physical network ID must be positive",
            ));
        }
        NET_ID.store(net_id, Ordering::Release);
        INSTALL.call_once(|| {
            meow_common::set_socket_protector(Arc::new(Protector));
            meow_common::socket_protect::set_bootstrap_host_resolver(Arc::new(Bootstrap));
        });
        Ok(())
    }

    pub fn installed() -> bool {
        NET_ID.load(Ordering::Acquire) > 0
    }
}

#[cfg(not(target_env = "ohos"))]
mod ohos_binding {
    pub fn install(_net_id: i32) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "physical network binding is only available on target_env = \"ohos\"",
        ))
    }

    pub fn installed() -> bool {
        false
    }
}

// ---------------------------------------------------------------------------
// NAPI 回调（M2 备用钩子）
// ---------------------------------------------------------------------------
//
// 主路径是上面那个 OH_NetConn 绑定，不走这里。这两个回调是给 M2 的 TUN 栈
// 预留的：如果将来发现有 socket 必须走 VpnConnection.protect(fd) 才能出去，
// 再把这里存下来的回调接到 tun2socks 的 protect 路径上。v0.1 只存、不调。

/// protect 回调：参数是 fd，返回 0 成功、非 0 失败。ctx 是 ArkTS 传进来的上下文指针。
pub type MeowProtectFn =
    Option<unsafe extern "C" fn(fd: c_int, ctx: *mut c_void) -> c_int>;

/// 归属查询回调：返回拥有这条连接的 UID，查不到返回 -1。M2 的按进程名分流要用它。
pub type MeowOwnerFn = Option<
    unsafe extern "C" fn(
        protocol: c_int,
        src: *const c_char,
        src_port: c_int,
        dst: *const c_char,
        dst_port: c_int,
        ctx: *mut c_void,
    ) -> c_int,
>;

static PROTECT_CB: Mutex<(MeowProtectFn, *mut c_void)> = Mutex::new((None, std::ptr::null_mut()));
static OWNER_CB: Mutex<(MeowOwnerFn, *mut c_void)> = Mutex::new((None, std::ptr::null_mut()));

/// M2 内部用：调一次存下来的 protect 回调。v0.1 还没有调用方。
#[allow(dead_code)]
fn call_protect_callback(fd: c_int) -> std::io::Result<()> {
    let (cb, ctx) = match PROTECT_CB.lock() {
        Ok(guard) => *guard,
        Err(_) => (None, std::ptr::null_mut()),
    };
    match cb {
        Some(f) => {
            let rc = unsafe { f(fd, ctx) };
            if rc == 0 {
                Ok(())
            } else {
                Err(std::io::Error::other(format!(
                    "NAPI protect callback failed: {rc}"
                )))
            }
        }
        // 没注册回调就不保护——调用方自己要保证这条路不会绕进 TUN。
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// 引擎启动（TODO：上游调用待核对）
// ---------------------------------------------------------------------------

/// TODO(v0.1)：把 meow 引擎真正跑起来。
///
/// meow-android 的 `start_engine_async` 走的是这个流程，供对照着抄——
/// 但下面列的每一个调用都要先对照 pin 住的 rev（8e4e948…）的 meow-config /
/// meow-tunnel / meow-api 源码核对签名，确认了再写成真代码，现在不要凭印象写：
///
/// 1. `meow_config::load_config_from_str(&yaml)` 读配置；
/// 2. `Tunnel::new_with_slot(...)` 建隧道，再 `set_dialer_registry` /
///    `set_mode` / `set_connection_notes` / `set_tcp_idle_timeout` /
///    `update_routing` / `spawn_background_tasks` / `reconcile_health_checks`；
/// 3. `meow_dns::Resolver` + `ResolverHostHook` 接 fake-IP 解析；
/// 4. `ApiServer::new(...).run()` 把 REST API 挂到 `api_addr`，secret 鉴权；
/// 5. 配置清洗照 meow-android 的 `engine::strip_and_inject`：去掉
///    `port / socks-port / mixed-port / tproxy-port / listeners / sniffer`，
///    DNS 固定到 fake-IP 段。
/// 6. 内置 DNS 备选：`119.29.29.29`、`223.5.5.5`（照 meow-android 的
///    `BUILTIN_NAMESERVERS`，builtin_dns 为真时用）。
fn boot_engine(api_addr: &str, secret: &str, mode: &str, builtin_dns: bool) -> Result<(), String> {
    let _ = (api_addr, secret, mode, builtin_dns);
    Err("v0.1 scaffold: 引擎启动链还没接线（见 boot_engine 的 TODO 注释）".to_string())
}

// ---------------------------------------------------------------------------
// C ABI
// ---------------------------------------------------------------------------

/// 初始化。v0.1 里只清掉上一次错误，返回 0。
#[no_mangle]
pub extern "C" fn meow_init() -> c_int {
    set_last_error("");
    MEOW_OK
}

/// 设置 home 目录（配置文件、Geo 数据都放这里）。ArkTS 传 `filesDir + "/meow"`。
/// 启动引擎前必须调一次。返回 0 或 MEOW_EINVAL。
#[no_mangle]
pub extern "C" fn meow_set_home_dir(dir: *const c_char) -> c_int {
    match cstr_to_string(dir) {
        Some(d) if !d.is_empty() => {
            if let Ok(mut slot) = HOME_DIR.lock() {
                *slot = d;
            }
            MEOW_OK
        }
        _ => {
            set_last_error("home dir 为空");
            MEOW_EINVAL
        }
    }
}

/// 安装 socket protector + bootstrap 解析器（Paws 的一次性安装）。
/// `net_id` 是物理网络的 ID，由 ArkTS 侧 `getPhysicalNetwork()`（见
/// `entry/src/main/ets/vpnability/UnderlyingNetwork.ets`，照 Paws 原样抄）
/// 拿：默认网络优先，不行就扫全部网络，条件是 NOT_VPN + INTERNET。
/// 必须在任何一次拨号之前调，M1 启动引擎前也要调——鸿蒙上没装 protector
/// 拨号直接失败（fail-closed，PR #776）。返回 0 或 MEOW_ENOPROTECT。
#[no_mangle]
pub extern "C" fn meow_install_protector(net_id: c_int) -> c_int {
    match ohos_binding::install(net_id) {
        Ok(()) => MEOW_OK,
        Err(e) => {
            set_last_error(&format!("安装 socket protector 失败：{e}"));
            MEOW_ENOPROTECT
        }
    }
}

/// 启动引擎（M1：代理模式，不建 TUN）。
/// `api_addr` 为空默认 `"127.0.0.1:9090"`；`secret` 为空自动生成（用
/// `meow_get_api_secret()` 取）；`mode` 为空默认 `"rule"`（rule / global / direct）。
/// 配置从 `{home}/config.yaml` 读（ArkTS 先写好）。返回 0 或负错误码。
#[no_mangle]
pub extern "C" fn meow_start_engine(
    api_addr: *const c_char,
    secret: *const c_char,
    mode: *const c_char,
    builtin_dns: bool,
) -> c_int {
    let api_addr = cstr_to_string(api_addr).unwrap_or_default();
    let api_addr = if api_addr.is_empty() {
        "127.0.0.1:9090".to_string()
    } else {
        api_addr
    };
    let mode = cstr_to_string(mode).unwrap_or_default();
    let mode = if mode.is_empty() { "rule".to_string() } else { mode };

    let secret = match cstr_to_string(secret) {
        Some(s) if !s.is_empty() => s,
        _ => make_secret(),
    };
    if let Ok(mut slot) = API_SECRET.lock() {
        *slot = Some(CString::new(secret.clone()).unwrap_or_else(|_| CString::new("").unwrap()));
    }

    // 鸿蒙上 fail-closed：没装 protector，拨号一定失败，不如在这里就拦住。
    #[cfg(target_env = "ohos")]
    {
        if !ohos_binding::installed() {
            set_last_error("socket protector 还没装：先调 meow_install_protector(net_id)，否则鸿蒙上所有拨号都会失败");
            return MEOW_ENOPROTECT;
        }
    }

    if RUNNING.load(Ordering::Acquire) {
        set_last_error("引擎已经在运行");
        return MEOW_EALREADY;
    }

    let home = HOME_DIR.lock().map(|g| g.clone()).unwrap_or_default();
    if home.is_empty() {
        set_last_error("先调 meow_set_home_dir");
        return MEOW_EINVAL;
    }
    let config_path = format!("{home}/config.yaml");
    let yaml = match std::fs::read_to_string(&config_path) {
        Ok(y) => y,
        Err(e) => {
            set_last_error(&format!("读不到配置文件 {config_path}：{e}"));
            return MEOW_EBADCONFIG;
        }
    };
    if serde_yaml::from_str::<serde_yaml::Value>(&yaml).is_err() {
        set_last_error("config.yaml 不是合法 YAML");
        return MEOW_EBADCONFIG;
    }
    if let Ok(mut slot) = ENGINE_CONFIG.lock() {
        *slot = Some(yaml);
    }

    if let Err(e) = runtime() {
        set_last_error(&format!("建 tokio runtime 失败：{e}"));
        return MEOW_ERUNTIME;
    }

    match boot_engine(&api_addr, &secret, &mode, builtin_dns) {
        Ok(()) => {
            RUNNING.store(true, Ordering::Release);
            MEOW_OK
        }
        Err(e) => {
            set_last_error(&e);
            MEOW_ERUNTIME
        }
    }
}

/// 停止引擎。先停 TUN（如果有），再停引擎本体。返回 0 或 MEOW_ENOTRUNNING。
#[no_mangle]
pub extern "C" fn meow_stop_engine() -> c_int {
    meow_stop_tun();
    if !RUNNING.load(Ordering::Acquire) {
        return MEOW_ENOTRUNNING;
    }
    RUNNING.store(false, Ordering::Release);
    if let Ok(mut slot) = ENGINE_CONFIG.lock() {
        *slot = None;
    }
    // TODO(v0.1)：这里要调引擎真正的停机（meow-android 的 stop_engine 还会
    // 停 tun2socks、清 protector/owner、停后台任务），等 boot_engine 接线时一起补。
    MEOW_OK
}

/// 引擎是否在运行。
#[no_mangle]
pub extern "C" fn meow_is_running() -> bool {
    RUNNING.load(Ordering::Acquire)
}

/// 校验一段 Clash YAML：只做语法检查，返回 0 合法、MEOW_EBADCONFIG 不合法。
/// TODO(v0.1)：改成调 `meow_config::load_config_from_str` 做完整校验，
/// 签名要对照 pin 住的 rev 的 meow-config 源码确认。
#[no_mangle]
pub extern "C" fn meow_validate_config(yaml: *const c_char) -> c_int {
    match cstr_to_string(yaml) {
        Some(y) => match serde_yaml::from_str::<serde_yaml::Value>(&y) {
            Ok(_) => MEOW_OK,
            Err(e) => {
                set_last_error(&format!("配置 YAML 不合法：{e}"));
                MEOW_EBADCONFIG
            }
        },
        None => {
            set_last_error("配置为空");
            MEOW_EINVAL
        }
    }
}

/// 最近一次错误的文本。指针在下一次错误写入前有效，调用方不要 free。
#[no_mangle]
pub extern "C" fn meow_get_last_error() -> *const c_char {
    match LAST_ERROR.lock() {
        Ok(slot) => slot.as_ptr(),
        Err(_) => std::ptr::null(),
    }
}

/// 本次启动的 REST API secret（`Authorization: Bearer <secret>`）。
/// 启动前调会先生成一个。指针在下一次启动前有效，调用方不要 free。
#[no_mangle]
pub extern "C" fn meow_get_api_secret() -> *const c_char {
    let mut slot = match API_SECRET.lock() {
        Ok(s) => s,
        Err(_) => return std::ptr::null(),
    };
    if slot.is_none() {
        *slot = Some(CString::new(make_secret()).unwrap_or_else(|_| CString::new("").unwrap()));
    }
    slot.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null())
}

/// 版本字符串，例如 `meow-ohos 0.1.0 (meow-rs rev 8e4e948…)`。
#[no_mangle]
pub extern "C" fn meow_version() -> *const c_char {
    VERSION
        .get_or_init(|| {
            CString::new("meow-ohos 0.1.0 (meow-rs rev 8e4e948464656380f46f3a98cb168fc35d7708db)")
                .unwrap()
        })
        .as_ptr()
}

/// 注册 protect 回调（M2 备用，见上面那节注释）。v0.1 只存、不调。
#[no_mangle]
pub extern "C" fn meow_set_protect_callback(cb: MeowProtectFn, ctx: *mut c_void) {
    if let Ok(mut slot) = PROTECT_CB.lock() {
        *slot = (cb, ctx);
    }
}

/// 注册归属查询回调（M2 备用，按进程名分流要用）。v0.1 只存、不调。
#[no_mangle]
pub extern "C" fn meow_set_owner_callback(cb: MeowOwnerFn, ctx: *mut c_void) {
    if let Ok(mut slot) = OWNER_CB.lock() {
        *slot = (cb, ctx);
    }
}

/// 启动 TUN（M2）。`tun_fd` 是 VpnConnection.create() 给的 fd，
/// `tun_addr` 如 `"172.19.0.1/30"`，`tun_dns` 如 `"172.19.0.2"`。
/// TODO(v0.1/M2)：把 meow-android 的 `tun2socks::start(fd)` 移植进来——
/// fd 先 `libc::dup` 一份归核心所有（参考 shadowsocks-ohos 的做法：
/// 共用一个 fd 的话，另一边 close 可能误关一个无关描述符），再交给
/// meow-lwip 起栈。现在直接返回 MEOW_ERUNTIME。
#[no_mangle]
pub extern "C" fn meow_start_tun_fd(
    tun_fd: c_int,
    tun_addr: *const c_char,
    tun_dns: *const c_char,
) -> c_int {
    if tun_fd < 0 {
        set_last_error("TUN fd 非法");
        return MEOW_EINVAL;
    }
    let _ = cstr_to_string(tun_addr);
    let _ = cstr_to_string(tun_dns);
    set_last_error("M2 还没接线：tun2socks::start(fd) 移植待完成，见 meow_start_tun_fd 的 TODO 注释");
    MEOW_ERUNTIME
}

/// 停 TUN，关掉 dup 出来的 fd（如果有）。返回 0。
#[no_mangle]
pub extern "C" fn meow_stop_tun() -> c_int {
    let fd = TUN_FD.swap(-1, Ordering::AcqRel);
    if fd >= 0 {
        unsafe {
            libc::close(fd);
        }
    }
    MEOW_OK
}
