#!/bin/sh
# 打一个 unsigned .hap（Shawn 用 hokit 自己签名安装，不走华为商店）。
#
# 流程：先编 Rust 核心（native/build-ohos.sh），再用 hvigor 打包。
# HAP 打包要 DevEco Studio，只能在本地做，不进 CI。
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT_DIR"

# 1. Rust 核心
"$ROOT_DIR/native/build-ohos.sh"

# 2. 找 hvigorw
if [ -n "${HVIGORW:-}" ]; then
  HVIGORW_BIN=$(command -v "$HVIGORW" || true)
elif [ -x "$ROOT_DIR/hvigorw" ]; then
  HVIGORW_BIN="$ROOT_DIR/hvigorw"
elif [ -n "${DEVECO_STUDIO_HOME:-}" ] && [ -x "$DEVECO_STUDIO_HOME/tools/hvigor/bin/hvigorw" ]; then
  HVIGORW_BIN="$DEVECO_STUDIO_HOME/tools/hvigor/bin/hvigorw"
else
  HVIGORW_BIN=$(command -v hvigorw || true)
fi
if [ ! -x "${HVIGORW_BIN:-}" ]; then
  echo "找不到 hvigorw：请装 DevEco Studio，或设 DEVECO_STUDIO_HOME / HVIGORW。" >&2
  exit 127
fi

# 3. ohpm 依赖（有 ohpm 才跑，没有就跳过、让 hvigor 自己报错）
if command -v ohpm >/dev/null 2>&1; then
  ohpm install --all
else
  echo "警告：没找到 ohpm，跳过依赖安装。" >&2
fi

# 4. 打包（unsigned）
HAP_PATH="$ROOT_DIR/entry/build/default/outputs/default/entry-default-unsigned.hap"
rm -f "$HAP_PATH"
"$HVIGORW_BIN" assembleHap --mode module -p module=entry@default -p buildMode=release --no-daemon

if [ ! -f "$HAP_PATH" ]; then
  echo "hvigor 没产出 .hap：$HAP_PATH" >&2
  exit 1
fi
echo "OK: $HAP_PATH"
echo "下一步：用 hokit 签名并安装到手机。"
