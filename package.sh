#!/usr/bin/env bash
#
# rssh 打包脚本
# 用法:
#   ./package.sh              # 打包当前平台
#   ./package.sh --cross      # 交叉编译多平台（需要 cross 或交叉编译工具链）
#   ./package.sh --target <triple>  # 打包指定目标平台
#   ./package.sh --homebrew   # 生成 Homebrew formula
#   ./package.sh --deb        # 生成 .deb 包（需要先编译 Linux 目标）
#   ./package.sh --all        # 全部打包
#
set -eo pipefail

# ===== 配置 =====
PROJECT_NAME="rssh"
VERSION=$(grep '^version =' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "$SCRIPT_DIR"

DIST_DIR="${SCRIPT_DIR}/dist"
BUILD_DIR="${SCRIPT_DIR}/target/release"

# 支持的目标平台: "target_triple package_suffix"
TARGET_LIST=(
    "x86_64-unknown-linux-gnu linux-x86_64"
    "aarch64-unknown-linux-gnu linux-aarch64"
    "x86_64-apple-darwin macos-x86_64"
    "aarch64-apple-darwin macos-aarch64"
    "x86_64-pc-windows-msvc windows-x86_64"
)

# 查找目标平台别名
target_name_for() {
    local target="$1"
    for entry in "${TARGET_LIST[@]}"; do
        local triple name
        read -r triple name <<< "$entry"
        if [ "$triple" = "$target" ]; then
            echo "$name"
            return
        fi
    done
    echo "$target"
}

# ===== 颜色输出 =====
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

info()  { echo -e "${BLUE}[INFO]${NC} $*"; }
ok()    { echo -e "${GREEN}[OK]${NC} $*"; }
warn()  { echo -e "${YELLOW}[WARN]${NC} $*"; }
err()   { echo -e "${RED}[ERROR]${NC} $*" >&2; }

# ===== 函数 =====

check_prerequisites() {
    info "检查编译环境..."
    if ! command -v cargo &>/dev/null; then
        err "未找到 cargo，请先安装 Rust: https://rustup.rs"
        exit 1
    fi
    ok "cargo $(cargo --version | awk '{print $2}')"
}

build_for_target() {
    local target="$1"
    local tname
    tname=$(target_name_for "$target")

    info "编译 ${PROJECT_NAME} v${VERSION} -> ${tname} (${target})"

    # 安装目标
    if ! rustup target list --installed 2>/dev/null | grep -q "$target"; then
        info "安装 Rust 目标: ${target}"
        rustup target add "$target" 2>/dev/null || {
            warn "无法安装目标 ${target}，尝试继续编译..."
        }
    fi

    # 选择编译命令（按目标平台优先级选择工具）
    local build_cmd
    if [[ "$target" == *windows-msvc ]]; then
        # Windows MSVC 目标：使用 cargo-xwin（自动下载 MSVC CRT + lld 链接）
        if ! command -v cargo-xwin &>/dev/null; then
            err "Windows 交叉编译需要 cargo-xwin"
            err "安装: cargo install cargo-xwin"
            return 1
        fi
        info "检测到 cargo-xwin，使用 xwin 交叉编译 Windows 目标"
        build_cmd="cargo xwin build --release --target ${target}"
    elif [[ "$target" == *linux-gnu* ]] && command -v cargo-zigbuild &>/dev/null; then
        # Linux GNU 目标：使用 cargo-zigbuild（不需要 Docker，zig 做链接器）
        info "检测到 cargo-zigbuild，使用 zigbuild 交叉编译 Linux 目标"
        build_cmd="cargo zigbuild --release --target ${target}"
    elif [[ "$target" == *linux-gnu* ]] && command -v cross &>/dev/null; then
        # Linux GNU 目标备选：使用 cross（需要 Docker）
        info "检测到 cross，使用交叉编译"
        build_cmd="cross build --release --target ${target}"
    else
        # 默认：本机编译（macOS 等同架构目标）
        build_cmd="cargo build --release --target ${target}"
    fi

    if $build_cmd; then
        ok "编译成功: ${target}"
    else
        err "编译失败: ${target}"
        return 1
    fi
}

package_for_target() {
    local target="$1"
    local tname
    tname=$(target_name_for "$target")
    local pkg_dir="${DIST_DIR}/${PROJECT_NAME}-${VERSION}-${tname}"

    info "打包 ${tname}..."

    rm -rf "$pkg_dir"
    mkdir -p "$pkg_dir"

    local bin_ext=""
    if [[ "$target" == *windows* ]]; then
        bin_ext=".exe"
    fi

    local bin_path="${SCRIPT_DIR}/target/${target}/release/${PROJECT_NAME}${bin_ext}"
    if [ ! -f "$bin_path" ]; then
        err "二进制文件不存在: ${bin_path}"
        return 1
    fi

    # 复制二进制
    cp "$bin_path" "$pkg_dir/"
    ok "复制二进制: $(du -h "$bin_path" | awk '{print $1}')"

    # 复制文档
    if [ -f "${SCRIPT_DIR}/README.md" ]; then
        cp "${SCRIPT_DIR}/README.md" "$pkg_dir/"
    fi
    if [ -d "${SCRIPT_DIR}/docs" ]; then
        mkdir -p "$pkg_dir/docs"
        cp -r "${SCRIPT_DIR}/docs/"* "$pkg_dir/docs/" 2>/dev/null || true
    fi

    # 生成 SHA256 校验和
    local checksum_file="${pkg_dir}/${PROJECT_NAME}-${VERSION}-${tname}.sha256"
    if command -v shasum &>/dev/null; then
        (cd "$pkg_dir" && shasum -a 256 "${PROJECT_NAME}${bin_ext}" > "$checksum_file")
    elif command -v sha256sum &>/dev/null; then
        (cd "$pkg_dir" && sha256sum "${PROJECT_NAME}${bin_ext}" > "$checksum_file")
    fi
    ok "生成校验和"

    # 打包压缩
    local archive
    if [[ "$target" == *windows* ]]; then
        archive="${DIST_DIR}/${PROJECT_NAME}-${VERSION}-${tname}.zip"
        (cd "$DIST_DIR" && zip -r -q "$(basename "$archive")" "$(basename "$pkg_dir")")
    else
        archive="${DIST_DIR}/${PROJECT_NAME}-${VERSION}-${tname}.tar.gz"
        tar -czf "$archive" -C "$DIST_DIR" "$(basename "$pkg_dir")"
    fi

    ok "打包完成: ${archive} ($(du -h "$archive" | awk '{print $1}'))"

    # 清理临时目录
    rm -rf "$pkg_dir"
}

build_current_platform() {
    check_prerequisites

    local target
    target="$(rustc -vV | grep 'host:' | awk '{print $2}')"
    local tname
    tname=$(target_name_for "$target")

    info "当前平台: ${tname} (${target})"

    if cargo build --release --target "$target"; then
        ok "编译成功"
    else
        err "编译失败"
        exit 1
    fi

    # 本地打包
    rm -rf "$DIST_DIR"
    mkdir -p "$DIST_DIR"

    package_for_target "$target"

    echo ""
    ok "打包完成！"
    echo "  二进制: target/${target}/release/${PROJECT_NAME}"
    echo "  打包:   ${DIST_DIR}/"
}

build_all_cross() {
    check_prerequisites

    if ! command -v cross &>/dev/null; then
        warn "未安装 cross，部分目标可能无法编译"
        warn "安装: cargo install cross --git https://github.com/cross-rs/cross"
    fi

    rm -rf "$DIST_DIR"
    mkdir -p "$DIST_DIR"

    local failed=()
    local succeeded=()

    for entry in "${TARGET_LIST[@]}"; do
        local target name
        read -r target name <<< "$entry"
        echo ""
        if build_for_target "$target"; then
            if package_for_target "$target"; then
                succeeded+=("$target")
            else
                failed+=("$target (打包失败)")
            fi
        else
            failed+=("$target (编译失败)")
        fi
    done

    # 汇总
    echo ""
    echo "======================================"
    info "打包汇总 ${PROJECT_NAME} v${VERSION}"
    echo "======================================"
    if [ ${#succeeded[@]} -gt 0 ]; then
        ok "成功: ${succeeded[*]}"
    fi
    if [ ${#failed[@]} -gt 0 ]; then
        err "失败: ${failed[*]}"
    fi
    echo ""
    info "输出目录: ${DIST_DIR}/"
    ls -lh "${DIST_DIR}/"*.tar.gz "${DIST_DIR}/"*.zip 2>/dev/null || true
}

build_single_target() {
    local target="$1"
    check_prerequisites

    rm -rf "$DIST_DIR"
    mkdir -p "$DIST_DIR"

    build_for_target "$target" || exit 1
    package_for_target "$target" || exit 1

    echo ""
    ok "打包完成: ${DIST_DIR}/"
}

generate_homebrew() {
    local formula_file="${DIST_DIR}/${PROJECT_NAME}.rb"
    info "生成 Homebrew formula..."

    mkdir -p "$DIST_DIR"

    cat > "$formula_file" <<EOF
class Rssh < Formula
  desc "Rust TUI SSH connection manager"
  homepage "https://github.com/linfeng/rssh"
  url "https://github.com/linfeng/rssh/archive/refs/tags/v${VERSION}.tar.gz"
  sha256 "PLACEHOLDER"
  license "MIT"

  depends_on "rust" => :build

  def install
    system "cargo", "build", "--release"
    bin.install "target/release/rssh"
  end

  test do
    assert_match "rssh", shell_output("\#{bin}/rssh --version")
  end
end
EOF

    ok "Homebrew formula: ${formula_file}"
}

generate_deb() {
    local target="x86_64-unknown-linux-gnu"
    local bin_path="${SCRIPT_DIR}/target/${target}/release/${PROJECT_NAME}"

    if [ ! -f "$bin_path" ]; then
        err "请先编译: ./package.sh --target ${target}"
        return 1
    fi

    local deb_dir="${DIST_DIR}/deb"
    local deb_pkg_dir="${deb_dir}/${PROJECT_NAME}_${VERSION}_amd64"

    info "生成 .deb 包..."

    rm -rf "$deb_dir"
    mkdir -p "${deb_pkg_dir}/DEBIAN"
    mkdir -p "${deb_pkg_dir}/usr/bin"
    mkdir -p "${deb_pkg_dir}/usr/share/doc/${PROJECT_NAME}"

    cat > "${deb_pkg_dir}/DEBIAN/control" <<EOF
Package: ${PROJECT_NAME}
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Depends: libc6 (>= 2.27)
Maintainer: linfeng
Description: Rust TUI SSH connection manager
 A terminal UI SSH connection manager with tag filtering,
 encrypted credential storage, and jump host support.
EOF

    cp "$bin_path" "${deb_pkg_dir}/usr/bin/"
    strip "${deb_pkg_dir}/usr/bin/${PROJECT_NAME}" 2>/dev/null || true

    if command -v dpkg-deb &>/dev/null; then
        dpkg-deb --build "$deb_pkg_dir"
        local deb_file="${deb_dir}/${PROJECT_NAME}_${VERSION}_amd64.deb"
        ok ".deb 包: ${deb_file} ($(du -h "$deb_file" | awk '{print $1}'))"
    else
        warn "dpkg-deb 不可用，跳过 .deb 生成"
        warn "目录已准备好: ${deb_pkg_dir}"
    fi
}

show_help() {
    echo "用法: $0 [选项]"
    echo ""
    echo "选项:"
    echo "  (无)            打包当前平台"
    echo "  --cross         交叉编译所有平台"
    echo "  --target <t>    打包指定目标平台"
    echo "  --homebrew      生成 Homebrew formula"
    echo "  --deb           生成 .deb 包 (需要先编译 Linux 目标)"
    echo "  --all           全部打包 + 生成安装包"
    echo "  --help          显示帮助"
    echo ""
    echo "支持的目标平台:"
    for entry in "${TARGET_LIST[@]}"; do
        local target name
        read -r target name <<< "$entry"
        echo "  $target  ($name)"
    done
}

# ===== 主入口 =====
echo ""
echo "  ${PROJECT_NAME} v${VERSION} 打包工具"
echo "  ================================"
echo ""

case "${1:-}" in
    --cross)
        build_all_cross
        ;;
    --target)
        if [ -z "${2:-}" ]; then
            err "请指定目标平台，例如: --target x86_64-unknown-linux-gnu"
            echo ""
            show_help
            exit 1
        fi
        build_single_target "$2"
        ;;
    --homebrew)
        generate_homebrew
        ;;
    --deb)
        generate_deb
        ;;
    --all)
        build_all_cross
        generate_homebrew
        generate_deb
        ;;
    --help|-h)
        show_help
        ;;
    *)
        build_current_platform
        ;;
esac
