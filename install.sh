#!/usr/bin/env bash
set -euo pipefail

# 刻律 Lithica `lith` CLI 一键安装脚本（macOS / Linux）
# 默认优先从国内直连镜像（https://lithica.kawaro.space/lith）下载，失败自动回退 GitHub Releases（KawaroX/lith）。

MIRROR_URL="${LITH_MIRROR_URL:-https://lithica.kawaro.space/lith}"
REPO="${LITH_REPO:-KawaroX/lith}"
SOURCE="${LITH_SOURCE:-auto}"
VERSION="${LITH_VERSION:-latest}"
INSTALL_DIR="${LITH_INSTALL_DIR:-$HOME/.local/bin}"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS/$ARCH" in
  Darwin/arm64|Darwin/aarch64) TARGET="aarch64-apple-darwin" ;;
  Darwin/x86_64)               TARGET="x86_64-apple-darwin" ;;
  Linux/x86_64|Linux/amd64)    TARGET="x86_64-unknown-linux-musl" ;;
  *)
    echo "暂不支持的平台：$OS/$ARCH" >&2
    exit 1
    ;;
esac

ARCHIVE="lith-${TARGET}.tar.gz"
if [[ "$VERSION" == "latest" ]]; then
  GH_BASE="https://github.com/${REPO}/releases/latest/download"
else
  GH_BASE="https://github.com/${REPO}/releases/download/${VERSION}"
fi

URLS=()
if [[ "$SOURCE" == "github" ]]; then
  URLS=("$GH_BASE")
elif [[ "$SOURCE" == "mirror" ]]; then
  URLS=("${MIRROR_URL%/}")
else
  if [[ "$VERSION" == "latest" ]]; then
    URLS=("${MIRROR_URL%/}" "$GH_BASE")
  else
    URLS=("$GH_BASE" "${MIRROR_URL%/}")
  fi
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

DOWNLOADED=0
for BASE_URL in "${URLS[@]}"; do
  echo "正在下载 ${BASE_URL}/${ARCHIVE} ..."
  if curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "${TMP_DIR}/${ARCHIVE}"; then
    DOWNLOADED=1
    break
  fi
  echo "从 ${BASE_URL} 下载失败，尝试备用源..." >&2
done

if [[ "$DOWNLOADED" -ne 1 ]]; then
  echo "下载失败，请检查网络或稍后重试。" >&2
  exit 1
fi

mkdir -p "$INSTALL_DIR"
tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$TMP_DIR"
install -m 0755 "${TMP_DIR}/lith" "${INSTALL_DIR}/lith"

echo "安装完成：${INSTALL_DIR}/lith"
if ! echo ":${PATH}:" | grep -q ":${INSTALL_DIR}:"; then
  echo "提示：请将 ${INSTALL_DIR} 加入 PATH，例如："
  echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
fi
echo "运行 \`lith auth status\`（北航/北师大校园网免登录；校外运行 \`lith auth login\`）开始使用。"
