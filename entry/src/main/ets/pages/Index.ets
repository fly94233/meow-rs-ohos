import { common } from '@kit.AbilityKit';
import { fs } from '@kit.CoreFileKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import meow from 'libmeow.so';
import { getPhysicalNetwork } from '../vpnability/UnderlyingNetwork';

const TAG = 'MeowIndex';

// M1 主界面：代理模式。只负责「写配置 → 起引擎 → 看状态/日志」。
// 配置存在 filesDir/meow/config.yaml（UI 和 VPN 扩展共用同一个 filesDir）。
// 不要在这里贴订阅链接：配置只留在手机本地，不进仓库。
const API_ADDR = '127.0.0.1:9090';

@Entry
@Component
struct Index {
  @State statusText: string = '未运行';
  @State logText: string = '粘贴 Clash YAML，点击「启动代理」。\n';
  @State yamlText: string = '';
  @State running: boolean = false;
  @State apiSecret: string = '';

  private ctx: common.UIAbilityContext | null = null;

  aboutToAppear(): void {
    this.ctx = getContext(this) as common.UIAbilityContext;
  }

  private appendLog(line: string): void {
    this.logText += line + '\n';
  }

  private homeDir(): string {
    // filesDir 是应用内共享目录，VPN 扩展进程也能读到同一份 config.yaml。
    return (this.ctx?.filesDir ?? '') + '/meow';
  }

  private saveConfig(): boolean {
    const dir = this.homeDir();
    try {
      fs.mkdirSync(dir);
    } catch (e) {
      // 目录已存在也会抛，忽略。
    }
    try {
      fs.writeTextSync(dir + '/config.yaml', this.yamlText);
      return true;
    } catch (e) {
      this.appendLog('写 config.yaml 失败：' + JSON.stringify(e));
      return false;
    }
  }

  private async startProxy(): Promise<void> {
    if (!this.yamlText.trim()) {
      this.appendLog('配置为空：先粘贴 Clash YAML。');
      return;
    }
    if (meow.validateConfig(this.yamlText) !== 0) {
      this.appendLog('配置校验失败：' + (meow.getLastError() ?? ''));
      return;
    }
    if (!this.saveConfig()) {
      return;
    }
    const home = this.homeDir();
    if (meow.setHomeDir(home) !== 0) {
      this.appendLog('setHomeDir 失败：' + (meow.getLastError() ?? ''));
      return;
    }
    // 关键一步：先找物理出口网络，把 net_id 交给 Rust 装 protector。
    // 鸿蒙上没装 protector 时 startEngine 会返回 -6（fail-closed，PR #776）。
    // 物理网络必须是 NOT_VPN + INTERNET 的那条，不能拿 VPN 自己的网络。
    let netId = 0;
    try {
      const net = await getPhysicalNetwork();
      netId = net.netId;
      this.appendLog('物理网络 netId：' + netId);
    } catch (e) {
      this.appendLog('找不到物理出口网络：' + JSON.stringify(e));
      return;
    }
    const rc = meow.installProtector(netId);
    if (rc !== 0) {
      this.appendLog('installProtector 失败：' + (meow.getLastError() ?? ''));
      return;
    }
    const ret = meow.startEngine(API_ADDR, '', 'rule', false);
    if (ret === 0) {
      this.running = true;
      this.apiSecret = meow.getApiSecret() ?? '';
      this.statusText = '运行中（代理模式）';
      this.appendLog('引擎已启动，REST API：http://' + API_ADDR + '，secret 已生成。');
    } else {
      this.appendLog('启动失败（' + ret + '）：' + (meow.getLastError() ?? ''));
    }
  }

  private stopProxy(): void {
    const ret = meow.stopEngine();
    if (ret === 0 || ret === -4) {
      this.running = false;
      this.statusText = '未运行';
      this.appendLog('引擎已停止。');
    } else {
      this.appendLog('停止失败（' + ret + '）：' + (meow.getLastError() ?? ''));
    }
  }

  build() {
    Column({ space: 12 }) {
      Text('Meow for HarmonyOS')
        .fontSize(22)
        .fontWeight(FontWeight.Bold)

      Text('状态：' + this.statusText)
        .fontSize(16)

      Text('版本：' + meow.version())
        .fontSize(12)
        .fontColor(Color.Gray)

      Text('REST API：http://' + API_ADDR + (this.apiSecret ? '（secret 已生成）' : ''))
        .fontSize(12)
        .fontColor(Color.Gray)

      TextArea({ placeholder: '粘贴 Clash YAML 配置（只存手机本地）', text: this.yamlText })
        .height(220)
        .onChange((value: string) => {
          this.yamlText = value;
        })

      Row({ space: 12 }) {
        Button(this.running ? '运行中' : '启动代理')
          .enabled(!this.running)
          .onClick(() => {
            this.startProxy();
          })
        Button('停止')
          .enabled(this.running)
          .onClick(() => {
            this.stopProxy();
          })
      }

      // M2 才用：TUN 按钮现在是摆设，点了只提示。
      Button('启动 TUN（第二阶段，未接线）')
        .enabled(false)

      Text('日志')
        .fontSize(16)
        .fontWeight(FontWeight.Medium)
      TextArea({ placeholder: '日志', text: this.logText })
        .height(160)
        .enabled(false)
    }
    .padding(16)
    .width('100%')
    .height('100%')
    .alignItems(HorizontalAlign.Start)
  }
}
