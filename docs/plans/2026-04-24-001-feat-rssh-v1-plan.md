---
title: "feat: rssh V1 — Rust TUI SSH 连接管理器"
type: feat
status: active
date: 2026-04-24
origin: docs/brainstorms/rssh-requirements.md
deepened: 2026-04-24
---

# feat: rssh V1 — Rust TUI SSH 连接管理器

## Overview

构建 rssh V1：一个 Rust 编写的终端 UI SSH 连接管理器。核心能力包括连接 CRUD、标签过滤、一键连接（系统终端）、凭据加密存储（OS keyring + AES 降级）、跳板机链支持、ssh config 导入/导出。本项目为 greenfield 开发，从零初始化 Rust 项目。

## Problem Frame

个人开发者日常需要频繁连接多台远程服务器，系统 `ssh` 命令依赖手动编辑 `~/.ssh/config`，无法直观管理、分组和快速切换。现有 GUI 工具偏重，纯 CLI 方式缺乏交互性，已有 TUI 替代方案功能有限。rssh 提供标签系统 + TUI 可视化管理 + 凭据加密存储 + 跳板机支持的一体化方案。（see origin: docs/brainstorms/rssh-requirements.md）

## Requirements Trace

- R1. 连接 CRUD：添加、编辑、删除 SSH 连接，字段含名称（唯一）、主机、端口、用户名、认证方式、标签、跳板机
- R2. 认证方式：密码（加密存储）、密钥文件、加密密钥（passphrase 每次输入）、ssh-agent
- R3. 跳板机/ProxyJump：引用其他连接名称，支持多级跳板链（A→B→C）
- R4. 一键连接：选中连接按 Enter，SSH 会话在系统终端运行，结束后返回 rssh
- R5. 凭据加密：OS keyring 优先，AES 文件降级；密码不明文存储；文件权限 0700/0600
- R6. 导入/导出：从 `~/.ssh/config` 导入，导出为 ssh config 格式
- R7. TUI 界面：双面板布局、搜索、标签过滤、键盘驱动、响应式、暗色/亮色主题
- R8. 国际化预留：V1 中文界面，代码中所有界面文本使用常量/枚举管理
- R9. 跨平台：Windows、Linux、macOS 编译运行

## Scope Boundaries

- 不做团队协作/共享连接配置
- 不做 SFTP/文件传输（后续可扩展）
- 不做端口转发管理（后续可扩展）
- 不代替终端模拟器或 tmux/screen
- 不与 `~/.ssh/config` 双向同步（独立 TOML 配置，提供单向导入）
- 不做内嵌多会话管理（V2 范畴）
- 不做 Alt+digit 会话切换（V2 范畴）

### Deferred to Separate Tasks

- V2 内嵌多会话终端模拟器：V2 版本
- V2 国际化（英文及其他语言）：V2 版本
- V2 端口转发管理：V2 版本
- 跨平台 CI/CD（cross-rs / GitHub Actions）：单独任务，V1 代码稳定后配置

## Context & Research

### Relevant Code and Patterns

- **Greenfield 项目**：仓库当前无任何代码，仅有需求文档和 .idea 目录
- 无现有模式可遵循，需从零建立项目结构和约定

### External References

- ratatui 0.30：Rust 标准 TUI 框架，推荐 Component Architecture 模式，内置 List/Paragraph/Block 等组件
- crossterm 0.29：终端后端，ratatui 默认集成，提供事件循环和 raw mode 管理
- tui-input 0.15：TUI 文本输入组件，适用于表单字段
- keyring 3.6：跨平台 OS keyring 访问（macOS Keychain / Linux Secret Service / Windows Credential Store）
- aes-gcm 0.10：AES-256-GCM 加密，配合 argon2 做密钥派生
- ssh2-config 0.7：SSH config 文件解析，支持 Host/HostName/Port/User/IdentityFile/ProxyJump
- clap 4：CLI 参数解析，derive API 推荐用于子命令分发
- toml 0.8 + serde 1：TOML 配置文件序列化/反序列化
- dirs 6：跨平台 home/config 目录解析

### Key Architecture Patterns (from Research)

- **Component Architecture**（ratatui 推荐）：每个 UI 组件（面板、表单、搜索栏）封装状态、事件处理、渲染，通过 FocusTarget 枚举管理焦点
- **Elm-style 可混入**：update/view 分离可融入 Component 模式
- **Terminal Guard**：Drop trait 实现，确保 panic 时恢复终端状态
- **Atomic Write**：写配置文件时先写临时文件再 rename，防止崩溃导致数据丢失
- **SSH 连接机制**：rssh 恢复终端状态 → spawn ssh + wait → 捕获退出码和错误 → 重新进入 TUI。比 exec 模式更优：rssh 保持运行、可分类错误并提供建议、会话结束后自动返回 TUI

## Key Technical Decisions

1. **TUI 架构采用 Component 模式**：FocusTarget 枚举管理焦点，各组件实现独立 handle_key/render。比纯 Elm 模式更适合多面板交互（see origin: 核心功能§7 TUI界面）
2. **SSH 连接采用"恢复终端 + fork+exec ssh + wait"方案**：rssh 恢复终端到正常状态，spawn ssh 子进程并 wait，会话结束后恢复 TUI。理由：exec ssh 方案在 Windows 上不可行（无 POSIX exec），且 exec 后 rssh 无法捕获退出码和错误信息，无法满足需求中的"连接失败时显示具体错误信息并提供建议操作"。fork+wait 方案虽然需要处理终端状态保存/恢复，但支持错误分类和自动返回 TUI。实现要点：spawn 前 disable_raw_mode + LeaveAlternateScreen + show_cursor，wait 后重新进入 TUI 状态。Windows 上使用 Command::spawn + wait（同 Unix），无平台差异
3. **循环 ProxyJump 在保存时检测阻止**：编辑连接保存时验证跳板链无循环，显示错误信息。比连接时检测用户体验更好，且实现成本可控（DFS 环检测）
4. **删除被引用的跳板机时警告但不阻止**：显示依赖该连接的其他连接列表，用户确认后允许删除。删除后自动运行引用验证，标记受影响的连接（dangling proxy_jump），并在详情面板显示警告
5. **连接重命名时 keyring 同步失败采用最佳努力策略**：先更新 TOML，再更新 keyring；若 keyring 更新失败，提示用户下次连接需重新输入密码。不回滚 TOML（避免半事务复杂性）
6. **配置文件和凭据文件均使用原子写入**：写入临时文件后 rename，防止崩溃导致文件损坏。Unix 上 fs::rename 自动覆盖目标；Windows 上需先删除目标文件再 rename（或使用 copy + delete tmp，配合 .bak 安全网）
7. **搜索与标签过滤采用 AND 语义**：搜索词 AND 选中标签。多标签之间为 OR（包含任一选中标签即匹配）。底部状态栏显示当前过滤条件
8. **Host key 验证委托给系统 ssh**：使用系统 `~/.ssh/known_hosts`，不自行管理。ssh 子进程原生处理首次确认和变更警告
9. **导入模式为批量导入+预览**：显示将导入的连接数和跳过的指令数，不做单条选择。简单且与需求描述一致
10. **导出写入新文件**：导出到 `~/.ssh/config.rssh-export`，不覆盖用户现有 config。密码认证连接导出时注释标注
11. **密码认证使用 SSH_ASKPASS 机制为主，sshpass 为 Unix 降级方案**：SSH_ASKPASS 是 ssh 内置机制，跨平台可用，密码通过环境变量/管道传递（不暴露在进程列表中）。sshpass `-p` 选项会将密码暴露在进程列表（ps aux / /proc/PID/cmdline），仅作为 Unix 上 SSH_ASKPASS 不可用时的降级方案。Windows 上密码认证仅支持 SSH_ASKPASS
12. **TOML 加载时检测重复名称**：启动时若发现重复连接名称，显示错误列出重复项，提供 TUI 界面让用户重命名或删除重复项（不强迫用户手动编辑 TOML）
13. **跳板机链中密码认证限制**：ProxyJump 链中的中间跳板机仅支持密钥认证（Key/EncryptedKey/SshAgent），不支持密码认证。密码认证仅用于最终目标连接。原因：ssh -J 的多级跳板中 sshpass/SSH_ASKPASS 只能为最终会话提供一个密码，中间跳板需要交互式输入会阻塞连接
14. **导入流程增加选择性导入**：解析 ssh config 后在 TUI 中显示主机列表（默认全选），用户可取消选择不需要的主机，仅导入选中的连接。避免大量无用连接的清理工作
15. **AES 凭据文件内部格式**：credentials.enc 存储一个 JSON 序列化的 HashMap<String, String>（connection_name → password），整体加密为一个 blob。rename 操作仅修改 HashMap 的 key 并重新加密；delete 操作移除 key 并重新加密。全量重写在 <100 条凭据场景下性能可接受

## Open Questions

### Resolved During Planning

- 循环 ProxyJump 处理方式：保存时检测阻止（决策 #3）
- 删除被引用连接的行为：警告但允许（决策 #4）
- 连接重命名 keyring 同步失败处理：最佳努力 + 提示（决策 #5）
- 搜索与标签过滤交互：AND 语义（决策 #7）
- Host key 验证：委托系统 ssh（决策 #8）
- 导入交互模式：批量+预览（决策 #9）
- 导出目标：新文件不覆盖（决策 #10）
- 配置文件写入安全：原子写入（决策 #6）
- 重复名称处理：启动时检测报错（决策 #12）
- SSH 连接机制：恢复终端 + fork+exec ssh + wait，会话结束后自动返回 TUI（决策 #2）
- sshpass -p 安全风险：改用 SSH_ASKPASS 为主，sshpass 仅 Unix 降级（决策 #11）
- Windows exec 不可行：改用 fork+wait 方案，跨平台一致（决策 #2）
- credentials.enc 原子写入：与 config.toml 一致使用原子写入（决策 #6）
- AES 凭据文件内部格式：JSON HashMap 整体加密（决策 #15）
- 多级跳板链密码认证限制：中间跳板仅支持密钥/agent 认证（决策 #13）
- 导入增加选择性：TUI 主机列表选择（决策 #14）
- 重复名称恢复：提供 TUI 界面解决而非拒绝启动（决策 #12）
- 多标签过滤语义：标签间 OR（决策 #7）
- 删除跳板机后引用验证：标记受影响连接（决策 #4）

### Deferred to Implementation

- 连接列表默认排序：实现时决定（按名称字母序最简单，满足成功标准）
- 主密码最低强度要求：实现时决定，建议最低 8 字符
- 密钥文件权限是否在连接时再次检查：实现时决定，建议仅保存时检查
- 响应式布局阈值：实现时根据实际体验调整（建议 < 80 列时折叠右侧面板）
- 表单验证时机（实时 vs 提交时）和错误提示位置（行内 vs 底部汇总）：实现时决定
- 搜索栏/标签过滤/表单之间的焦点转换规则：实现时根据交互体验调整
- 最小终端尺寸要求：实现时根据实际体验决定

## Output Structure

```
rssh/
├── Cargo.toml
├── src/
│   ├── main.rs              # CLI 入口，子命令分发
│   ├── app.rs               # App 状态、事件循环、模式管理
│   ├── ui/
│   │   ├── mod.rs           # UI 模块导出
│   │   ├── layout.rs        # 整体布局（双面板、搜索栏、状态栏）
│   │   ├── connection_list.rs  # 左侧连接列表组件
│   │   ├── detail_panel.rs  # 右侧详情面板组件
│   │   ├── edit_form.rs     # 连接编辑表单组件
│   │   ├── search_bar.rs    # 搜索栏组件
│   │   ├── tag_filter.rs    # 标签过滤组件
│   │   ├── help_bar.rs      # 底部快捷键提示
│   │   ├── theme.rs         # 暗/亮色主题定义
│   │   └── components.rs    # Component trait 和 FocusTarget
│   ├── config/
│   │   ├── mod.rs           # 配置模块导出
│   │   ├── model.rs         # Connection、Settings 数据结构 + serde
│   │   ├── loader.rs        # TOML 加载、保存、原子写入
│   │   └── validation.rs    # 字段验证、ProxyJump 环检测
│   ├── cred/
│   │   ├── mod.rs           # 凭据模块导出 + CredentialStore trait
│   │   ├── keyring_store.rs # OS keyring 实现
│   │   └── aes_store.rs     # AES-256-GCM 文件加密实现
│   ├── ssh/
│   │   ├── mod.rs           # SSH 模块导出
│   │   ├── connect.rs       # 构建命令、恢复终端、exec ssh
│   │   └── error.rs         # SSH 错误类型和建议消息
│   ├── import_export/
│   │   ├── mod.rs           # 导入导出模块导出
│   │   ├── import.rs        # ssh2-config 解析 + 转换
│   │   └── export.rs        # 导出为 ssh config 格式
│   └── i18n/
│       └── mod.rs           # 界面文本常量/枚举（V1 中文）
└── tests/
    ├── config_test.rs        # 配置加载/保存/验证集成测试
    ├── cred_test.rs          # 凭据存储集成测试
    ├── import_export_test.rs # 导入导出集成测试
    └── validation_test.rs    # ProxyJump 环检测等验证测试
```

## High-Level Technical Design

> *This illustrates the intended approach and is directional guidance for review, not implementation specification. The implementing agent should treat it as context, not code to reproduce.*

### 应用架构

```mermaid
graph TD
    CLI[clap CLI 入口] -->|无子命令| TUI[TUI 主循环]
    CLI -->|import| IMPORT[导入模块]
    CLI -->|export| EXPORT[导出模块]

    TUI --> APP[App 状态]
    APP --> FOCUS[FocusTarget 枚举]
    FOCUS -->|ConnectionList| LIST[连接列表组件]
    FOCUS -->|DetailPanel| DETAIL[详情面板组件]
    FOCUS -->|EditForm| FORM[编辑表单组件]
    FOCUS -->|SearchBar| SEARCH[搜索栏组件]
    FOCUS -->|TagFilter| TAG[标签过滤组件]

    APP --> CONFIG[配置层]
    APP --> CRED[凭据层]

    CONFIG --> TOML[TOML 文件 ~/.rssh/]
    CRED -->|优先| KEYRING[OS Keyring]
    CRED -->|降级| AES[AES 加密文件]

    LIST -->|Enter| CONNECT[SSH 连接]
    CONNECT --> SPAWN[spawn ssh + wait]
    SPAWN -->|退出码| ERROR[错误分类与建议]
```

### SSH 连接流程

```
用户按 Enter → App 选中连接 → 构造 ssh 命令参数
→ 恢复终端状态（disable_raw_mode, LeaveAlternateScreen, show_cursor）
→ spawn ssh 子进程 → wait 子进程结束
→ 捕获退出码 → 分类错误（认证失败/网络不可达/主机密钥变更等）
→ 重新进入 TUI 状态（enable_raw_mode, EnterAlternateScreen）
→ 若失败：显示错误信息和建议操作（重试/编辑/检查跳板机）
→ 若成功：返回连接列表
```

### 凭据存储策略

```
存储密码 → 尝试 keyring.set_password()
         → 成功 → 完成
         → 失败（keyring 不可用）→ 降级到 AES
              → 首次：提示设置主密码（argon2 派生密钥）
              → 加密后写入 ~/.rssh/credentials.enc

读取密码 → 尝试 keyring.get_password()
         → 成功 → 返回密码
         → 失败 → 尝试 AES 解密
              → 提示输入主密码
              → 解密 credentials.enc → 返回密码
```

### 数据流

```mermaid
graph LR
    CONFIG_TOML[config.toml] -->|加载| APP_STATE[App 状态]
    APP_STATE -->|搜索/过滤| FILTERED[过滤后列表]
    FILTERED -->|渲染| TUI_UI[TUI 界面]
    TUI_UI -->|用户操作| EVENTS[键盘事件]
    EVENTS -->|更新| APP_STATE
    APP_STATE -->|保存| CONFIG_TOML
    APP_STATE -->|删除连接| KEYRING[OS Keyring]
```

## Implementation Units

- [ ] **Unit 1: 项目初始化与核心数据模型**

**Goal:** 初始化 Rust 项目，定义核心数据结构（Connection、Settings、AuthType），实现 TOML 配置加载/保存/验证。

**Requirements:** R1, R5

**Dependencies:** None

**Files:**
- Create: `Cargo.toml`
- Create: `src/main.rs`
- Create: `src/config/mod.rs`
- Create: `src/config/model.rs`
- Create: `src/config/loader.rs`
- Create: `src/config/validation.rs`
- Create: `src/i18n/mod.rs`
- Test: `tests/config_test.rs`
- Test: `tests/validation_test.rs`

**Approach:**
- `cargo init` 创建项目骨架，添加核心依赖（serde, toml, dirs, clap）
- Connection 结构体包含：name, host, port, user, auth_type, key_path, tags, proxy_jump；derive Serialize/Deserialize
- AuthType 枚举：Password, Key, EncryptedKey, SshAgent
- Settings 结构体：language
- TOML 加载：读取 `~/.rssh/config.toml`，反序列化为 AppConfig；首次运行自动创建目录和默认文件
- TOML 保存：原子写入（写临时文件 + fs::rename）；设置文件权限 0600，目录权限 0700
- 验证：主机必填、端口 1-65535、用户名必填、名称全局唯一、key_path 存在性检查和权限检查
- ProxyJump 环检测：DFS 遍历 proxy_jump 引用链，检测循环
- 启动时检测重复名称并报错
- i18n 模块：V1 使用简单字符串常量（const），集中管理在 i18n/mod.rs 中。暂不引入 TextKey 枚举和函数映射——V2 添加多语言时再提取为 i18n 框架（机械重构，风险低）

**Patterns to follow:**
- Rust 惯用错误处理：thiserror 定义 AppError 枚举
- serde 默认值：port 默认 22
- 路径展开：`~` 替换为 home 目录

**Test scenarios:**
- Happy path: 加载有效 TOML 配置，所有字段正确反序列化
- Happy path: 保存配置后重新加载，数据一致
- Happy path: 首次运行自动创建 ~/.rssh/ 目录和默认 config.toml
- Happy path: 原子写入——保存期间进程中断不损坏现有文件
- Edge case: config.toml 不存在时创建默认配置
- Edge case: config.toml 包含重复连接名称——启动报错并列出重复项
- Edge case: 连接名称含特殊字符（中文、空格、emoji）
- Edge case: 端口边界值 1 和 65535
- Error path: 端口为 0 或 65536——验证失败
- Error path: 主机名为空——验证失败
- Error path: key_path 指向不存在的文件——验证失败
- Error path: key_path 文件权限 world-readable (0644)——验证失败
- Integration: ProxyJump 环检测——A→B→A 循环，检测到并报错
- Integration: ProxyJump 环检测——A→B→C→A 三级循环
- Integration: ProxyJump 环检测——合法链 A→B→C 无环
- Integration: ProxyJump 引用不存在的连接——验证失败

**Verification:**
- `cargo build` 编译成功
- `cargo test` 所有测试通过
- 手动验证：创建 ~/.rssh/config.toml 并用程序加载

---

- [ ] **Unit 2: CLI 入口与子命令**

**Goal:** 实现 clap CLI 解析，支持 `rssh`（启动 TUI）、`rssh import`、`rssh export` 子命令，连接 CLI 入口到配置层。

**Requirements:** R6

**Dependencies:** Unit 1

**Files:**
- Modify: `src/main.rs`
- Test: `tests/import_export_test.rs`（部分，CLI 解析相关）

**Approach:**
- clap derive API：Cli 结构体 + Commands 枚举
- 子命令：Import { config_path: Option<String> }, Export { output: Option<String> }
- 无子命令时启动 TUI（Unit 3 实现后连接）
- import 子命令调用 import 模块（Unit 7 实现）
- export 子命令调用 export 模块（Unit 7 实现）

**Patterns to follow:**
- clap derive 是 Rust CLI 社区标准

**Test scenarios:**
- Happy path: `rssh` 无参数——默认启动 TUI
- Happy path: `rssh import --config /path/to/config`——解析正确
- Happy path: `rssh export --output /path/to/output`——解析正确
- Edge case: `rssh import` 无参数——使用默认 ~/.ssh/config
- Edge case: `rssh --version` 和 `rssh --help`——正确输出

**Verification:**
- `cargo run -- --help` 输出正确帮助信息
- `cargo run -- import --help` 输出导入帮助

---

- [ ] **Unit 3: TUI 框架与主布局**

**Goal:** 实现 TUI 主循环、终端设置/恢复、双面板布局、FocusTarget 管理、快捷键提示栏、响应式布局。

**Requirements:** R7

**Dependencies:** Unit 1

**Files:**
- Create: `src/app.rs`
- Create: `src/ui/mod.rs`
- Create: `src/ui/layout.rs`
- Create: `src/ui/components.rs`
- Create: `src/ui/connection_list.rs`
- Create: `src/ui/detail_panel.rs`
- Create: `src/ui/help_bar.rs`
- Create: `src/ui/theme.rs`
- Modify: `src/main.rs`

**Approach:**
- App 结构体持有：配置数据、选中索引、搜索词、激活标签、当前焦点、当前模式（List/Detail/Edit/Search/TagFilter）
- Component trait：handle_key() → Action, render(frame, area)
- FocusTarget 枚举：ConnectionList, DetailPanel, EditForm, SearchBar, TagFilter
- 主布局：顶部搜索栏（3行）→ 中部左右双面板 → 底部快捷键提示栏（1行）
- 响应式：终端宽度 < 阈值时隐藏右侧面板，列表占满宽度
- TerminalGuard：Drop trait 确保恢复终端
- 主题：Theme 结构体定义暗色/亮色配色，App 持有当前主题
- 事件循环：crossterm::event::poll(250ms)，处理 Key/Resize 事件
- 空状态：无连接时显示欢迎信息和快捷键指南

**Patterns to follow:**
- ratatui Component Architecture 官方推荐模式
- TerminalGuard 模式确保 panic 安全

**Test scenarios:**
- Happy path: 启动 TUI，显示连接列表和详情面板
- Happy path: j/k 键上下移动选中项
- Happy path: 窗口 resize 时布局正确调整
- Happy path: 无连接时显示欢迎信息
- Edge case: 终端宽度极窄（< 40 列）——不崩溃，折叠为单面板
- Edge case: 终端高度极矮（< 10 行）——最小可用布局
- Integration: 切换暗色/亮色主题——颜色正确更新

**Verification:**
- `cargo run` 启动 TUI 界面，显示空状态欢迎信息
- 按 q 退出不破坏终端状态

---

- [ ] **Unit 4: 搜索、标签过滤与连接列表交互**

**Goal:** 实现搜索栏组件（`/` 触发）、标签过滤组件（`t` 触发）、连接列表的搜索+标签 AND 过滤、列表排序。

**Requirements:** R7

**Dependencies:** Unit 3

**Files:**
- Create: `src/ui/search_bar.rs`
- Create: `src/ui/tag_filter.rs`
- Modify: `src/ui/connection_list.rs`
- Modify: `src/app.rs`

**Approach:**
- 搜索栏：`/` 键进入搜索模式，使用 tui-input 处理输入，Esc 退出搜索并清除搜索词，Enter 确认搜索并回到列表
- 标签过滤：`t` 键显示标签列表弹窗，选择/取消选择标签，Esc 关闭。收集所有连接的标签作为可选列表
- AND 语义：过滤结果 = 匹配搜索词 AND 包含任一选中标签
- 状态栏显示当前过滤条件
- 列表默认按名称字母序排序
- 搜索按连接名称模糊匹配（contains，不区分大小写）

**Patterns to follow:**
- tui-input 处理文本输入是 ratatui 社区标准做法
- crossterm KeyEvent → tui-input InputRequest 转换

**Test scenarios:**
- Happy path: 输入搜索词，列表实时过滤
- Happy path: 选择标签过滤，列表仅显示匹配连接
- Happy path: 同时激活搜索和标签——AND 过滤生效
- Happy path: 清除搜索词（Esc）——恢复完整列表
- Happy path: 取消标签选择——恢复完整列表
- Edge case: 搜索无匹配——显示"无结果"提示
- Edge case: 标签列表为空（无连接）——标签过滤不可用
- Edge case: 搜索词包含特殊字符
- Integration: 搜索 + 标签过滤 + 候选列表 < 5 次按键找到目标（成功标准）

**Verification:**
- 启动 TUI，添加几条连接，搜索和标签过滤正常工作
- 按键次数验证：搜索定位目标连接 < 5 次按键

---

- [ ] **Unit 5: 连接编辑表单**

**Goal:** 实现连接编辑表单组件，支持新建（`n`）和编辑（`e`）连接，包含所有字段、认证方式切换、字段验证、删除确认。

**Requirements:** R1, R2

**Dependencies:** Unit 3

**Files:**
- Create: `src/ui/edit_form.rs`
- Modify: `src/app.rs`
- Modify: `src/config/validation.rs`
- Modify: `src/i18n/mod.rs`

**Approach:**
- EditForm 组件：字段列表 [名称, 主机, 端口, 用户名, 认证方式, 密钥路径, 标签, 跳板机]
- 每个字段使用 tui-input，Tab/BackTab 切换字段
- 认证方式字段使用选择器（循环切换 Password/Key/EncryptedKey/SshAgent）
- 切换 auth_type 时隐藏/显示相关子字段（key_path 仅 Key/EncryptedKey 时显示）
- Enter 提交：运行验证，通过则保存并返回列表，失败则显示错误信息
- Esc 取消编辑
- 标签字段：逗号分隔输入，解析为 Vec<String>
- 删除（`d`）：弹出确认对话框，确认后删除连接及关联 keyring 条目
- 所有界面文本使用 i18n 模块的常量引用
- 表单以 overlay/modal 形式覆盖在主界面之上

**Patterns to follow:**
- tui-input 表单字段处理
- Tab 字段切换是 TUI 表单标准交互

**Test scenarios:**
- Happy path: 新建连接——填写所有字段，保存成功
- Happy path: 编辑连接——修改字段，保存成功
- Happy path: 删除连接——确认后删除，列表更新
- Happy path: 切换 auth_type 从 Key 到 Password——key_path 字段隐藏
- Edge case: 名称为空——验证失败
- Edge case: 主机为空——验证失败
- Edge case: 端口输入非数字——验证失败
- Edge case: 端口超出范围——验证失败
- Edge case: 名称与已有连接重复——验证失败
- Edge case: key_path 不存在——验证失败
- Edge case: key_path 权限过于开放——验证失败
- Error path: 删除被引用的跳板机——显示警告列出依赖连接，确认后删除并标记受影响连接
- Error path: 编辑跳板机连接为密码认证——验证拒绝，提示中间跳板仅支持密钥/agent
- Integration: 新建连接 → 保存 → 列表显示 → 编辑 → 修改 → 保存 → 验证更新

**Verification:**
- 启动 TUI，按 n 创建连接，按 e 编辑，按 d 删除，全流程正常

---

- [ ] **Unit 6: 凭据加密存储**

**Goal:** 实现 CredentialStore trait、OS keyring 实现、AES-256-GCM 文件加密降级实现、主密码流程。

**Requirements:** R5

**Dependencies:** Unit 1

**Files:**
- Create: `src/cred/mod.rs`
- Create: `src/cred/keyring_store.rs`
- Create: `src/cred/aes_store.rs`
- Test: `tests/cred_test.rs`

**Approach:**
- CredentialStore trait：store(name, password), retrieve(name), delete(name), rename(old_name, new_name)
- KeyringStore：使用 keyring 3.x crate，service = "rssh"，username = connection_name。keyring 不可用时返回错误触发降级
- AesStore：AES-256-GCM 加密，argon2 从主密码派生密钥，加密文件 ~/.rssh/credentials.enc
  - 内部格式：JSON HashMap<String, String>（connection_name → password）整体加密为一个 blob
  - 文件格式：salt(16 bytes) + nonce(12 bytes) + ciphertext，base64 编码
  - 每次修改（store/delete/rename）均重新加密整个 HashMap 并原子写入
  - 主密码在内存中缓存（Zeroize 保护），rssh 退出时清除
- App 启动时：尝试 keyring，失败则切换到 AES 模式并提示输入/设置主密码
- 删除连接时同步删除 keyring 条目
- 重命名连接时尝试重命名 keyring 条目（最佳努力）
- 依赖添加：keyring 3, aes-gcm 0.10, argon2 0.5, base64 0.22, zeroize 1

**Patterns to follow:**
- keyring 3.x Entry API 是跨平台标准
- AES-256-GCM + Argon2 是凭据加密最佳实践
- Zeroize 保护内存中密钥

**Test scenarios:**
- Happy path: keyring 可用——存储、读取、删除密码
- Happy path: keyring 可用——重命名连接时 keyring 条目同步更新
- Happy path: AES 模式——设置主密码、存储、读取密码
- Happy path: AES 模式——重启后输入主密码解密
- Edge case: keyring 不可用——自动降级到 AES 模式
- Edge case: keyring 删除不存在的条目——返回错误但不崩溃
- Edge case: AES 主密码输入错误——解密失败，提示重新输入
- Edge case: credentials.enc 文件损坏——提示重置
- Error path: keyring 存储失败——降级到 AES 并提示
- Error path: keyring 重命名失败——最佳努力，提示用户重新输入密码
- Integration: 创建密码认证连接 → 密码存入 keyring → 删除连接 → keyring 条目清除

**Verification:**
- 创建密码认证连接，关闭 rssh，重新打开，一键连接能自动获取密码
- keyring 不可用时 AES 降级流程正常

---

- [ ] **Unit 7: SSH 连接与导入导出**

**Goal:** 实现 SSH 命令构建与执行、ssh config 导入、ssh config 导出。

**Requirements:** R3, R4, R6

**Dependencies:** Unit 1, Unit 6

**Files:**
- Create: `src/ssh/mod.rs`
- Create: `src/ssh/connect.rs`
- Create: `src/ssh/error.rs`
- Create: `src/import_export/mod.rs`
- Create: `src/import_export/import.rs`
- Create: `src/import_export/export.rs`
- Modify: `src/main.rs`
- Test: `tests/import_export_test.rs`

**Approach:**
- SSH 连接：
  - 构造 ssh 命令参数：`ssh -p {port} -l {user} [-i {key_path}] [-J {proxy_chain}] {host}`
  - ProxyJump 链解析：递归解析 proxy_jump 引用，构建 `-J user1@host1:port1,user2@host2:port2` 格式
  - 中间跳板机仅支持密钥/agent 认证（决策 #13）；密码认证仅用于最终目标连接
  - 密码认证：优先使用 SSH_ASKPASS 机制（创建临时脚本输出密码，设置 DISPLAY=:0 SSH_ASKPASS=脚本），sshpass 作为 Unix 降级方案
  - 连接执行：恢复终端（disable_raw_mode, LeaveAlternateScreen, show_cursor）→ spawn ssh 子进程 → wait → 捕获退出码 → 重新进入 TUI
  - 错误分类：根据 ssh 退出码分类错误（认证失败 255/5、网络不可达 255、主机密钥变更 255/6 等），每种错误提供中文建议消息
- 导入：
  - 使用 ssh2-config 解析 ~/.ssh/config
  - 转换支持字段：Host→name, HostName→host, Port→port, User→user, IdentityFile→key_path, ProxyJump→proxy_jump
  - 不支持字段跳过并收集，导入完成后提示
  - 名称冲突自动添加后缀（-2, -3...），冲突解决后更新所有 proxy_jump 引用指向新名称
  - 选择性导入：解析后在 TUI 中显示主机列表（默认全选），用户可取消选择，仅导入选中的连接
- 导出：
  - 遍历 rssh 连接，生成 ssh config 格式文本
  - 输出到 ~/.ssh/config.rssh-export（不覆盖现有文件）
  - 密码认证连接添加注释：# auth_type=password, cannot represent in ssh config
  - 标签添加注释：# tags: production, web

**Patterns to follow:**
- ssh2-config 解析是社区标准方案
- exec 替换进程比 fork+wait 更可靠

**Test scenarios:**
- Happy path: Key 认证连接——构造正确 ssh 命令（-i 参数）
- Happy path: ProxyJump 链——构造正确 -J 参数（user@host:port,...）
- Happy path: 多级跳板链 A→B→C——正确解析链路
- Happy path: 导入有效 ssh config——所有支持字段正确转换
- Happy path: 导出连接——生成有效 ssh config 格式
- Edge case: ssh config 含通配符 Host *——跳过并提示
- Edge case: ssh config 含 Match 块——跳过并提示
- Edge case: ssh config 含 Include 指令——跳过并提示
- Edge case: 导入名称冲突——自动添加后缀，proxy_jump 引用同步更新
- Edge case: ProxyJump 引用 config 中未定义的主机——正常导入但 proxy_jump 字段指向不存在连接
- Edge case: 导出密码认证连接——添加注释说明
- Edge case: 中间跳板机使用密码认证——编辑表单验证拒绝，提示仅支持密钥/agent
- Error path: ~/.ssh/config 不存在——提示文件不存在
- Error path: ssh config 解析失败——显示错误和行号
- Error path: ProxyJump 链中跳板机引用不存在的连接——连接时显示明确错误
- Integration: 导入 ssh config → 在 TUI 中看到导入的连接 → 编辑修改 → 导出 → 验证输出

**Verification:**
- `rssh import` 成功导入 ssh config，选择性导入流程正常
- TUI 中选中连接按 Enter 成功建立 SSH 会话，会话结束后自动返回 TUI
- SSH 连接失败时 rssh 显示分类错误和建议操作
- `rssh export` 输出有效 ssh config 文件

---

- [ ] **Unit 8: 集成与端到端验证**

**Goal:** 串联所有模块，修复集成问题，添加缺失的 i18n 文本，确保完整用户流程工作。

**Requirements:** R1-R9

**Dependencies:** Unit 2, Unit 3, Unit 4, Unit 5, Unit 6, Unit 7

**Files:**
- Modify: `src/app.rs`
- Modify: `src/main.rs`
- Modify: `src/i18n/mod.rs`
- Modify: Various files for integration fixes

**Approach:**
- 串联 App 事件循环与所有组件：搜索→过滤→选中→连接
- 串联编辑表单与配置层和凭据层：新建/编辑→验证→保存配置+存储凭据
- 串联删除与配置层和凭据层：删除→确认→移除配置+删除凭据
- 确保 i18n 模块覆盖所有界面文本
- 添加 .gitignore（Rust target/, .idea/, .DS_Store 等）
- 确保 50+ 连接不卡顿（性能基本验证）
- 确保全键盘操作可用

**Test scenarios:**
- Integration: 完整流程——首次启动 → 创建连接 → 搜索 → 连接 → 返回 → 编辑 → 删除
- Integration: 完整流程——导入 ssh config → 标签过滤 → 选中连接 → 连接
- Integration: 密码认证连接——创建 → 凭据存储 → 一键连接
- Integration: 跳板机连接——创建跳板机 → 创建目标连接引用跳板机 → 连接
- Integration: keyring 不可用——AES 降级 → 主密码 → 创建密码连接 → 连接

**Verification:**
- 50+ 连接列表滚动流畅，搜索响应快速
- 完整用户流程无崩溃
- 三个平台编译成功（至少 macOS 和 Linux 验证）

## System-Wide Impact

- **Interaction graph:** App 持有所有组件引用，通过 FocusTarget 分发事件；配置修改通过 App 传播到配置层和凭据层
- **Error propagation:** 表单验证错误行内显示；SSH 连接错误在 modal 中显示并附建议操作；关键错误（配置文件损坏）阻止启动并提供 TUI 修复界面
- **State lifecycle risks:** 原子写入保护配置文件；keyring 操作失败不回滚 TOML（最佳努力）；AES 主密码丢失需重置凭据存储
- **API surface parity:** N/A（V1 无 API 表面）
- **Integration coverage:** 端到端流程（创建→搜索→连接）是关键集成测试路径
- **Unchanged invariants:** 不修改用户 `~/.ssh/config`（导入只读，导出写新文件）；不修改 `~/.ssh/known_hosts`

## Risks & Dependencies

| Risk | Mitigation |
|------|------------|
| Windows TUI 渲染兼容性问题 | V1 先确保 macOS/Linux 可用，Windows 作为实验性支持；crossterm 跨平台抽象层处理大部分差异 |
| Linux 无桌面环境 keyring 不可用 | AES 降级路径已设计；启动时检测并自动切换 |
| sshpass -p 密码暴露在进程列表 | SSH_ASKPASS 为主，sshpass 仅 Unix 降级；sshpass 使用 -e（环境变量）而非 -p 传参 |
| sshpass 在 Windows 不可用 | Windows 仅支持 SSH_ASKPASS；文档说明密码认证平台限制 |
| Windows 上 fs::rename 不覆盖已存在文件 | 原子写入使用平台分支：Unix 直接 rename，Windows 先删除再 rename 或 copy+delete |
| 中间跳板机密码认证不可用 | 设计决策 #13 限制中间跳板仅支持密钥/agent；密码认证仅用于最终目标 |
| 多级跳板链密码认证场景 | 文档说明限制，编辑表单中跳板机仅允许密钥/agent 认证 |
| ssh config 导入不完整 | 明确列出跳过的指令，不静默丢弃信息 |
| 配置文件手动编辑导致数据不一致 | 重复名称检测提供 TUI 修复界面（非拒绝启动）；字段验证在加载时运行 |
| credentials.enc 部分写入损坏 | 与 config.toml 一致使用原子写入 |
| 导入名称冲突后 proxy_jump 引用断裂 | 冲突解决后自动更新所有 proxy_jump 引用 |

## Documentation / Operational Notes

- 首次使用提示：欢迎界面引导用户创建连接或导入 ssh config
- 依赖说明：密码认证使用 SSH_ASKPASS（ssh 内置）；Unix 上 sshpass 可作为降级方案
- 平台限制：中间跳板机仅支持密钥/agent 认证；Windows 密码认证仅支持 SSH_ASKPASS
- 配置文件位置：`~/.rssh/config.toml`
- 凭据存储位置：OS keyring 或 `~/.rssh/credentials.enc`
- 导出文件位置：`~/.ssh/config.rssh-export`

## Sources & References

- **Origin document:** [docs/brainstorms/rssh-requirements.md](docs/brainstorms/rssh-requirements.md)
- ratatui 0.30: https://docs.rs/ratatui/0.30.0/ratatui/
- keyring 3.6: https://docs.rs/keyring/3.6.3/keyring/
- aes-gcm 0.10: https://docs.rs/aes-gcm/0.10.3/aes_gcm/
- ssh2-config 0.7: https://docs.rs/ssh2-config/0.7.0/ssh2_config/
- clap 4: https://docs.rs/clap/4.6.1/clap/
