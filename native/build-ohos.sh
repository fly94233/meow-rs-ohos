#!/bin/sh
# 交叉编译 meow-ohos-ffi 到 aarch64-unknown-linux-ohos。
# 照 shadowsocks-ohos 的 native/build-ohos.sh：plain cargo + OHOS SDK clang，
# 不用 cargo-ohos。产物进 entry/libs/arm64-v8a/libmeow_ohos_ffi.a，
# 再由 entry/src/main/cpp/CMakeLists.txt 链进 libmeow.so。
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT_DIR"

if [ -z "${OHOS_NDK_HOME:-}" ] || [ ! -d "$OHOS_NDK_HOME/llvm/bin" ]; then
  echo "OHOS_NDK_HOME 没设对：请把它指到 HarmonyOS SDK 的 native 目录，" >&2
  echo "例如：export OHOS_NDK_HOME=\$HOME/Library/Huawei/DevEcoStudio/sdk/default/openharmony/native" >&2
  echo "（DevEco Studio 自带 SDK 时一般在 <DevEco 目录>/sdk/default/openharmony/native）" >&2
  exit 1
fi

rustup target add aarch64-unknown-linux-ohos

# OHOS SDK 自带的 clang 包装器（名字按 OpenHarmony SDK 的约定）。
export CC_aarch64_unknown_linux_ohos="$OHOS_NDK_HOME/llvm/bin/aarch64-unknown-linux-ohos-clang"
export AR_aarch64_unknown_linux_ohos="$OHOS_NDK_HOME/llvm/bin/llvm-ar"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER="$CC_aarch64_unknown_linux_ohos"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_AR="$AR_aarch64_unknown_linux_ohos"

# .cargo/config.toml 里的 BORING_BSSL_RUST_CPPLIB_* 在仓库根目录下才生效，
# 所以上面已经 cd 到仓库根目录再编。
cargo build --manifest-path native/meow-ohos-ffi/Cargo.toml \
  --target aarch64-unknown-linux-ohos --release

mkdir -p entry/libs/arm64-v8a
cp native/meow-ohos-ffi/target/aarch64-unknown-linux-ohos/release/libmeow_ohos_ffi.a \
  entry/libs/arm64-v8a/libmeow_ohos_ffi.a

echo "OK: entry/libs/arm64-v8a/libmeow_ohos_ffi.a"
