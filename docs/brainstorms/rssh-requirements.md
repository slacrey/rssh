# rssh - Rust TUI SSH 连接管理器

**状态**: 草稿
**日期**: 2026-04-23
**范围**: 标准

## 问题

个人开发者在日常工作中需要频繁连接多台远程服务器。系统自带的 `ssh` 命令依赖手动编辑 `~/.ssh/config`，无法直观管理、分组和快速切换连接。现有 GUI 工具（如 Termius、Royal TSX）偏重，而纯 CLI 方式缺乏交互性。

已有 TUI/CLI 替代方案（如 sshs、assh、fzf-based ssh 选择器）各有局限：assh 重度重写 ssh config 且久未维护，sshs 功能较简单，fzf 方案缺乏结构化配置管理。rssh 的差异化在于：标签系统 + TUI 可视化管理 + 凭据加密存储 + 跳板机支持的一体化方案。

## 目标用户

个人开发者 / 运维人员，日常管理少量到中等数量（5-50 台）的 SSH 连接。

## 目标

- 用可视化搜索和标签发现替代对主机名和 config 语法的记忆
- 一键连接，减少重复输入
- 在终端内完成所有操作，无需离开工作环境

## 非目标

- 团队协作 / 共享连接配置
- SFTP / 文件传输（后续可扩展）
- 端口转发管理（后续可扩展）
- 代替完整终端模拟器或终端多路复用器（tmux/screen）
- 与 `~/.ssh/config` 双向同步（rssh 使用独立配置，提供单向导入）

## 核心功能

### 1. 连接管理（增删改查）

- 在 TUI 界面中添加、编辑、删除 SSH 连接
- 每个连接包含：名称（必须唯一）、主机、端口（默认 22）、用户名、认证方式、标签、跳板机
- 连接名称作为唯一标识，用于 keyring 关联和显示
- 连接列表支持按名称搜索、按标签过滤
- 标签系统：一个连接可有多个标签，支持标签筛选
- 编辑连接时为表单界面，字段验证规则：主机必填、端口 1-65535、用户名必填、密钥路径必须存在

### 2. 认证方式

- **用户名 + 密码**：密码加密存储，连接时自动填充或提示输入
- **密钥文件**：指定密钥文件路径（如 `~/.ssh/id_rsa`），使用前验证文件权限（不能为 world-readable）
- **加密密钥**：支持带 passphrase 的密钥，连接时提示输入（使用安全输入，禁用终端回显）
- **ssh-agent**：支持使用 ssh-agent 代理的密钥；若 ssh-agent 不可用或密钥未加载，显示明确错误提示并建议检查 ssh-agent 状态
- **多种密钥类型**：Ed25519、RSA、ECDSA（DSA 已在 OpenSSH 8.8+ 弃用，不予支持）

### 3. 跳板机 / ProxyJump

- 每个连接可选指定跳板机（引用另一个连接的名称）
- 支持多级跳板链（A -> B -> C）
- 连接时自动通过跳板链建立连接
- 导入 `~/.ssh/config` 时识别 ProxyJump 指令

### 4. 一键连接

- 在连接列表中选中目标连接，按 Enter 即可建立 SSH 会话
- 自动使用配置的认证方式
- 连接后：rssh 在后台等待，SSH 会话交由系统终端处理；会话结束后返回 rssh
- 连接失败时显示具体错误信息（认证失败、网络不可达、主机密钥变更等），并提供建议操作（如重试、编辑连接、检查跳板机）
- 主机密钥验证：首次连接提示确认指纹，密钥变更时警告

### 5. 凭据加密

- 密码不以明文存储在配置文件中
- 配置目录权限设为 0700，配置文件权限设为 0600
- **方案 A（优先）**：使用 OS keyring（macOS Keychain / Linux Secret Service / Windows Credential Manager）
  - keyring 存储键格式：`rssh:{connection_name}`，连接重命名时同步更新 keyring 条目
- **方案 B（降级）**：AES 加密存储在 `~/.rssh/credentials.enc`，首次使用时设置主密码
  - 每次启动 rssh 时提示输入主密码（若 keyring 不可用）
  - 主密码用于解密凭据文件，缓存在内存中直到 rssh 退出
  - 忘记主密码：需重置凭据存储（删除 credentials.enc 并重新输入所有密码）
- 密钥文件的 passphrase 不持久化，每次连接时输入

### 6. 国际化（i18n）

- V1 仅提供中文界面
- 代码中所有界面文本使用常量/枚举管理，预留 i18n 扩展结构
- 后续版本可添加英文和其他语言支持

## 数据存储

### 配置文件格式：TOML

存储路径：`~/.rssh/config.toml`

rssh 使用独立配置，与 `~/.ssh/config` 不双向同步。选择独立 TOML 的原因：支持标签等 ssh config 不支持的扩展属性；凭据存储需要独立关联机制；避免修改用户已有的 ssh config 造成影响。

示例结构：

```toml
[settings]
language = "zh"

[[connections]]
name = "production-web"
host = "192.168.1.100"
port = 22
user = "deploy"
auth_type = "key"
key_path = "~/.ssh/id_ed25519"
tags = ["production", "web"]
proxy_jump = "bastion"

[[connections]]
name = "bastion"
host = "bastion.example.com"
port = 22
user = "ops"
auth_type = "key"
key_path = "~/.ssh/id_ed25519"
tags = ["infra"]

[[connections]]
name = "staging-db"
host = "staging.example.com"
port = 22
user = "admin"
auth_type = "password"
tags = ["staging", "database"]
```

- 密码不在 TOML 文件中存储，通过 keyring 或加密方式关联（keyring 键：`rssh:{connection_name}`）
- 密钥文件路径支持 `~` 展开为 home 目录
- 连接名称必须全局唯一

### 数据迁移

- 提供 `rssh import` 命令从 `~/.ssh/config` 导入已有连接
- 导入时识别并转换：Host、HostName、Port、User、IdentityFile、ProxyJump
- 不支持的指令（Include、Match、通配符 Host、LocalForward/RemoteForward、SendEnv 等）在导入时跳过并提示用户
- 导入连接名称冲突时自动添加后缀（如 `my-server-2`）
- 提供 `rssh export` 命令将 rssh 连接导出为 `~/.ssh/config` 格式（方便回退）

## 跨平台

- 目标平台：Windows、Linux、macOS
- 使用 cross-rs 或 GitHub Actions 进行交叉编译
- 平台差异处理：
  - keyring 在三个平台上的不同后端；keyring 不可用时自动降级到 AES 方案并提示用户
  - 终端兼容性（Windows Terminal / macOS Terminal / Linux 各种终端）
  - 路径分隔符

## 用户界面（TUI）

- **布局**：左侧连接列表面板 + 右侧详情/预览面板
- **顶部**：搜索栏 + 标签过滤
- **底部**：快捷键提示栏
- **键盘驱动**：全程键盘操作，无需鼠标
- **配色**：支持暗色/亮色主题
- **响应式**：终端窗口过小时折叠右侧面板为全屏列表模式
- **空状态**：首次使用（无连接）时显示欢迎信息和快捷键指南

## 关键快捷键

| 快捷键 | 功能 |
|--------|------|
| `j/k` 或 `↑/↓` | 上下移动 |
| `Enter` | 连接/确认 |
| `n` | 新建连接 |
| `e` | 编辑连接 |
| `d` | 删除连接（需确认） |
| `/` | 搜索 |
| `t` | 标签过滤 |
| `q` | 退出 |

- 会话切换功能（Alt+1-9）推迟到 V2 内嵌多会话版本
- Alt+digit 键绑定在不同终端编码不一致，V1 暂不使用

## 成功标准

- 在三个平台上编译运行
- 能管理 50+ 连接不卡顿
- 给定 50 个连接且目标不在首位时，从启动到建立连接 < 5 次按键（使用搜索）
- 密码不以明文存储
- 支持从 `~/.ssh/config` 导入
- 跳板机连接正常工作

## 已知风险

- Windows 上 TUI 渲染可能存在兼容性问题（需实际测试）
- OS keyring 在无桌面环境的 Linux 服务器上不可用（需要降级方案，已设计 AES 降级路径）
- 独立 TOML 配置与 `~/.ssh/config` 不互操作，用户需在 rssh 中管理连接（已提供导出功能缓解）

## 版本规划

- **V1**：连接管理 + 一键连接（系统终端）+ 标签 + 凭据加密 + 跳板机 + 导入/导出
- **V2**：内嵌多会话管理（TUI 内终端模拟器）+ 国际化 + 端口转发
