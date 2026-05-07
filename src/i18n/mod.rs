#![allow(dead_code)]
// rssh V1 界面文本常量（中文）
// V2 添加多语言时再提取为 i18n 框架

// 连接列表
pub const TITLE_CONNECTIONS: &str = "连接列表";
pub const TITLE_DETAIL: &str = "连接详情";
pub const TITLE_SEARCH: &str = "搜索";
pub const TITLE_TAG_FILTER: &str = "标签过滤";

// 空状态
pub const WELCOME_TITLE: &str = "欢迎使用 rssh";
pub const WELCOME_HINT: &str = "按 n 新建连接，按 / 搜索，按 q 退出";

// 快捷键提示
pub const KEYBIND_JK: &str = "j/k 上下";
pub const KEYBIND_ENTER: &str = "Enter 连接";
pub const KEYBIND_NEW: &str = "n 新建";
pub const KEYBIND_EDIT: &str = "e 编辑";
pub const KEYBIND_DELETE: &str = "d 删除";
pub const KEYBIND_SEARCH: &str = "/ 搜索";
pub const KEYBIND_TAG: &str = "t 标签";
pub const KEYBIND_QUIT: &str = "q 退出";

// 编辑表单
pub const FORM_NAME: &str = "名称";
pub const FORM_HOST: &str = "主机";
pub const FORM_PORT: &str = "端口";
pub const FORM_USER: &str = "用户名";
pub const FORM_AUTH_TYPE: &str = "认证方式";
pub const FORM_PASSWORD: &str = "密码";
pub const FORM_KEY_PATH: &str = "密钥路径";
pub const FORM_TAGS: &str = "标签（逗号分隔）";
pub const FORM_PROXY_JUMP: &str = "跳板机";
pub const FORM_SAVE: &str = "保存";
pub const FORM_CANCEL: &str = "取消";
pub const FORM_DELETE_CONFIRM: &str = "确认删除？";
pub const FORM_DELETE_YES: &str = "是";
pub const FORM_DELETE_NO: &str = "否";

// 认证方式
pub const AUTH_PASSWORD: &str = "密码";
pub const AUTH_KEY: &str = "密钥";
pub const AUTH_ENCRYPTED_KEY: &str = "加密密钥";
pub const AUTH_SSH_AGENT: &str = "ssh-agent";

// 错误消息
pub const ERR_CONNECTION_FAILED: &str = "连接失败";
pub const ERR_AUTH_FAILED: &str = "认证失败，请检查用户名和认证方式";
pub const ERR_NETWORK_UNREACHABLE: &str = "网络不可达，请检查主机地址和网络连接";
pub const ERR_HOST_KEY_CHANGED: &str = "主机密钥已变更，可能存在安全风险";
pub const ERR_PROXY_JUMP_FAILED: &str = "跳板机连接失败，请检查跳板机配置";
pub const ERR_CONFIG_CORRUPTED: &str = "配置文件损坏，请检查 ~/.rssh/config.toml";
pub const ERR_KEYRING_UNAVAILABLE: &str = "OS keyring 不可用，已切换到加密文件存储";

// 状态
pub const STATUS_SAVING: &str = "保存中...";
pub const STATUS_CONNECTING: &str = "正在连接...";
pub const STATUS_CONNECTED: &str = "已连接";
pub const STATUS_DISCONNECTED: &str = "连接已断开";

// SCP 传输对话框
pub const SCP_TITLE: &str = "=== SCP 文件传输 ===";
pub const SCP_HINT: &str = "Ctrl+S 触发 | 当前连接信息已自动填入";
pub const SCP_DIRECTION: &str = "方向 (u=上传, d=下载)";
pub const SCP_LOCAL_PATH: &str = "本地路径";
pub const SCP_REMOTE_PATH: &str = "远程路径";
pub const SCP_CONNECTING: &str = "正在传输...";
pub const SCP_DONE: &str = "传输完成，按 Enter 返回 SSH 会话";
pub const SCP_FAILED: &str = "传输失败，按 Enter 返回 SSH 会话";
pub const SCP_CANCELLED: &str = "已取消";
pub const SCP_PROMPT_DIR: &str = "方向 [u/d, 默认 u]: ";
pub const SCP_PROMPT_LOCAL: &str = "本地路径: ";
pub const SCP_PROMPT_REMOTE: &str = "远程路径: ";

// 导入导出
pub const IMPORT_TITLE: &str = "导入 SSH 配置";
pub const IMPORT_SUCCESS: &str = "导入成功";
pub const IMPORT_NO_CONFIG: &str = "未找到 ~/.ssh/config 文件";
pub const EXPORT_SUCCESS: &str = "导出成功";
pub const EXPORT_PATH: &str = "已导出到 ~/.ssh/config.rssh-export";
