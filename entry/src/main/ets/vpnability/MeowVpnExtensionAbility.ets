import { fs } from '@kit.CoreFileKit';
import { vpnExtension, VpnConnection, VpnExtensionAbility } from '@kit.NetworkKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import meow from 'libmeow.so';
import { getPhysicalNetwork } from './UnderlyingNetwork';

const TAG = 'MeowVpn';

// ============================================================
// M2（第二阶段）才用的 VPN 扩展，M1 不接 UI、不启动。
// 流程照 FlClash-ohos 的 VpnExtAbility / shadowsocks-ohos 的
// SsVpnExtensionAbility：
//   createVpnConnection → VpnConfig → create() 拿 fd
//   → protectProcessNet()（API 22+，本机 API 26 可用）
//   → NAPI startTunFd(fd) → 停时 stopTun() + connection.destroy()
// ============================================================
//
// TUN 参数（和 meow-android / FlClash-ohos 完全一致）：
//   地址：172.19.0.1/30，fdfe:dcba:9876::1/126
//   DNS：172.19.0.2，fdfe:dcba:9876::2
//   MTU：9000；路由：0.0.0.0/0 与 ::/0
//
// 注意：
// - protectProcessNet() 是进程级的：它标记之后这个扩展进程建的所有 socket
//   都不走 TUN，核心的出站连接靠它 + Rust 侧的 OH_NetConn 绑定双重防回环。
// - 配置从 filesDir/meow/config.yaml 读（主界面「启动代理」时写的那份）。
// - UI 侧拉起本 Ability 的调用（系统 VPN 授权流程）要按 DevEco 7.0 的 SDK
//   再确认，v0.1 先不写。

const TUN_IPV4 = '172.19.0.1';
const TUN_IPV6 = 'fdfe:dcba:9876::1';
const TUN_DNS = '172.19.0.2';
const TUN_DNS6 = 'fdfe:dcba:9876::2';

export default class MeowVpnExtensionAbility extends VpnExtensionAbility {
  private connection: VpnConnection | null = null;
  private tunFd: number = -1;

  async onCreate(): Promise<void> {
    hilog.info(0x0000, TAG, 'MeowVpnExtensionAbility onCreate（M2，未在 M1 接线）');
    try {
      this.connection = vpnExtension.createVpnConnection(this.context);

      const config: vpnExtension.VpnConfig = {
        addresses: [
          { address: TUN_IPV4, family: 1, prefixLength: 30 },
          { address: TUN_IPV6, family: 2, prefixLength: 126 }
        ],
        routes: [
          { interface: 'vpn-tun', destination: '0.0.0.0', prefixLength: 0, isDefaultRoute: true },
          { interface: 'vpn-tun', destination: '::', prefixLength: 0, isDefaultRoute: true }
        ],
        dnsAddresses: [TUN_DNS, TUN_DNS6],
        mtu: 9000,
        isIPv4Accepted: true,
        isIPv6Accepted: true
      };

      this.tunFd = await this.connection.create(config);
      hilog.info(0x0000, TAG, 'TUN fd 已创建：%{public}d', this.tunFd);

      // 进程级防回环：API 22+ 才有，本机 API 26 可用。
      if (typeof this.connection.protectProcessNet === 'function') {
        await this.connection.protectProcessNet();
        hilog.info(0x0000, TAG, 'protectProcessNet() 已调用');
      } else {
        hilog.warn(0x0000, TAG, 'protectProcessNet 不可用（API < 22），出站可能绕进 TUN');
      }

      // 配置：主界面写的那份。读不到就直接报错退出，不静默跑空配置。
      const configPath = this.context.filesDir + '/meow/config.yaml';
      let yaml = '';
      try {
        yaml = fs.readTextSync(configPath);
      } catch (e) {
        hilog.error(0x0000, TAG, '读不到 %{public}s：%{public}s', configPath, JSON.stringify(e));
        await this.destroy();
        return;
      }

      // 这个扩展进程也要装 protector（和主界面进程是两个进程，各装各的），
      // 不然这个进程里核心的出站连接会被 fail-closed 拦住。
      // 物理网络必须是 NOT_VPN + INTERNET 的那条，不能拿 VPN 自己的网络。
      try {
        const net = await getPhysicalNetwork();
        if (meow.installProtector(net.netId) !== 0) {
          hilog.error(0x0000, TAG, 'installProtector 失败：%{public}s', meow.getLastError() ?? '');
          await this.destroy();
          return;
        }
      } catch (e) {
        hilog.error(0x0000, TAG, '找不到物理出口网络：%{public}s', JSON.stringify(e));
        await this.destroy();
        return;
      }

      // 引擎在这个扩展进程里自己起一份（主界面进程里那份是另一个实例；
      // M2 启用 TUN 前，主界面要先停掉自己的引擎，否则两份引擎抢 9090 端口。
      // 这是 M2 接线时要定的流程，v0.1 先把扩展进程内的顺序写对）。
      if (meow.validateConfig(yaml) !== 0) {
        hilog.error(0x0000, TAG, '配置校验失败：%{public}s', meow.getLastError() ?? '');
        await this.destroy();
        return;
      }
      if (meow.setHomeDir(this.context.filesDir + '/meow') !== 0) {
        hilog.error(0x0000, TAG, 'setHomeDir 失败：%{public}s', meow.getLastError() ?? '');
        await this.destroy();
        return;
      }
      const engineRet = meow.startEngine('127.0.0.1:9090', '', 'rule', false);
      if (engineRet !== 0) {
        hilog.error(0x0000, TAG, '引擎启动失败（%{public}d）：%{public}s', engineRet, meow.getLastError() ?? '');
        await this.destroy();
        return;
      }

      // TODO(M2)：meow_start_tun_fd 的 tun2socks 接线完成前，这里返回 -5，
      // 到时再把 startTunFd 的返回值和 lastError 记到 hilog。
      const ret = meow.startTunFd(this.tunFd, TUN_IPV4 + '/30', TUN_DNS);
      if (ret !== 0) {
        hilog.error(0x0000, TAG, 'startTunFd 失败（%{public}d）：%{public}s', ret, meow.getLastError() ?? '');
        await this.destroy();
        return;
      }
      hilog.info(0x0000, TAG, 'TUN 已接管，代理开始工作');
    } catch (e) {
      hilog.error(0x0000, TAG, 'VPN 启动失败：%{public}s', JSON.stringify(e));
      await this.destroy();
    }
  }

  async onDestroy(): Promise<void> {
    hilog.info(0x0000, TAG, 'MeowVpnExtensionAbility onDestroy');
    await this.destroy();
  }

  private async destroy(): Promise<void> {
    try {
      meow.stopTun();
    } catch (e) {
      hilog.warn(0x0000, TAG, 'stopTun 失败：%{public}s', JSON.stringify(e));
    }
    this.tunFd = -1;
    if (this.connection) {
      try {
        this.connection.destroy();
      } catch (e) {
        hilog.warn(0x0000, TAG, 'connection.destroy 失败：%{public}s', JSON.stringify(e));
      }
      this.connection = null;
    }
  }
}
