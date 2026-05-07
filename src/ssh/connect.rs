use std::io::{self, Read};
use std::process::{Command, Stdio};

use crate::config::model::{AppConfig, AuthType, Connection};
use crate::ssh::error::SshError;

/// SSH 连接结果
pub enum ConnectResult {
    /// 正常退出
    Success,
    /// 连接失败
    Failed(SshError),
}

/// 构建 ssh 命令参数
pub fn build_ssh_args(conn: &Connection, config: &AppConfig) -> Vec<String> {
    let mut args = Vec::new();

    // 端口
    if conn.port != 22 {
        args.push("-p".to_string());
        args.push(conn.port.to_string());
    }

    // 用户名
    args.push("-l".to_string());
    args.push(conn.user.clone());

    // 密码认证时，限制只使用密码类认证方式，避免 SSH 先尝试密钥认证
    // keyboard-interactive 也需要支持，很多服务器用此方式提示输入密码
    if conn.auth_type == AuthType::Password {
        args.push("-o".to_string());
        args.push("PreferredAuthentications=keyboard-interactive,password".to_string());
        args.push("-o".to_string());
        args.push("PubkeyAuthentication=no".to_string());
    }

    // 密钥文件
    if matches!(conn.auth_type, AuthType::Key | AuthType::EncryptedKey) {
        if let Some(ref key_path) = conn.key_path {
            args.push("-i".to_string());
            args.push(key_path.clone());
        }
    }

    // ProxyJump
    if let Some(ref proxy_name) = conn.proxy_jump {
        if let Some(proxy_chain) = resolve_proxy_jump(proxy_name, config) {
            args.push("-J".to_string());
            args.push(proxy_chain);
        }
    }

    // 主机
    args.push(conn.host.clone());

    args
}

/// SCP 传输方向
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScpDirection {
    /// 上传：本地 -> 远程
    Upload,
    /// 下载：远程 -> 本地
    Download,
}

/// 构建 scp 命令参数
pub fn build_scp_args(conn: &Connection, config: &AppConfig, direction: ScpDirection, local_path: &str, remote_path: &str) -> Vec<String> {
    let mut args = Vec::new();

    // 端口
    if conn.port != 22 {
        args.push("-P".to_string());
        args.push(conn.port.to_string());
    }

    // 密码认证时，限制只使用密码类认证方式
    if conn.auth_type == AuthType::Password {
        args.push("-o".to_string());
        args.push("PreferredAuthentications=keyboard-interactive,password".to_string());
        args.push("-o".to_string());
        args.push("PubkeyAuthentication=no".to_string());
    }

    // 密钥文件
    if matches!(conn.auth_type, AuthType::Key | AuthType::EncryptedKey) {
        if let Some(ref key_path) = conn.key_path {
            args.push("-i".to_string());
            args.push(key_path.clone());
        }
    }

    // ProxyJump
    if let Some(ref proxy_name) = conn.proxy_jump {
        if let Some(proxy_chain) = resolve_proxy_jump(proxy_name, config) {
            args.push("-J".to_string());
            args.push(proxy_chain);
        }
    }

    // 路径参数：方向决定顺序
    match direction {
        ScpDirection::Upload => {
            args.push(local_path.to_string());
            args.push(format!("{}@{}:{}", conn.user, conn.host, remote_path));
        }
        ScpDirection::Download => {
            args.push(format!("{}@{}:{}", conn.user, conn.host, remote_path));
            args.push(local_path.to_string());
        }
    }

    args
}

/// 递归解析 ProxyJump 链，构建 -J 参数值：user1@host1:port1,user2@host2:port2
pub(crate) fn resolve_proxy_jump(start_name: &str, config: &AppConfig) -> Option<String> {
    let mut chain = Vec::new();
    let mut current = start_name.to_string();
    let mut visited = std::collections::HashSet::new();

    while let Some(conn) = config.find_connection(&current) {
        if !visited.insert(current.clone()) {
            // 检测到循环，停止
            break;
        }
        chain.push(format!("{}@{}:{}", conn.user, conn.host, conn.port));

        match &conn.proxy_jump {
            Some(next) => current = next.clone(),
            None => break,
        }
    }

    if chain.is_empty() {
        None
    } else {
        // 逆序：跳板链需要从第一跳到最后一跳
        chain.reverse();
        Some(chain.join(","))
    }
}

/// 恢复终端到正常状态
pub fn restore_terminal() -> io::Result<()> {
    crossterm::terminal::disable_raw_mode()?;
    crossterm::execute!(
        io::stdout(),
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::cursor::Show
    )?;
    Ok(())
}

/// 重新进入 TUI 终端模式
pub fn enter_tui_mode() -> io::Result<()> {
    crossterm::terminal::enable_raw_mode()?;
    crossterm::execute!(
        io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::cursor::Hide
    )?;
    Ok(())
}

/// 执行 SSH 连接（Stdio::inherit 模式，不支持自动密码填充）
pub fn connect_ssh(conn: &Connection, config: &AppConfig) -> ConnectResult {
    let args = build_ssh_args(conn, config);

    match Command::new("ssh")
        .args(&args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(mut child) => {
            // 收集 stderr
            let mut stderr_output = Vec::new();
            if let Some(ref mut stderr) = child.stderr {
                let _ = stderr.read_to_end(&mut stderr_output);
            }

            match child.wait() {
                Ok(status) => {
                    if status.success() {
                        ConnectResult::Success
                    } else {
                        let code = status.code().unwrap_or(-1);
                        let stderr_str = String::from_utf8_lossy(&stderr_output);
                        ConnectResult::Failed(SshError::from_exit_code_and_stderr(code, &stderr_str))
                    }
                }
                Err(_) => ConnectResult::Failed(SshError::Unknown(-1)),
            }
        }
        Err(e) => {
            if e.kind() == io::ErrorKind::NotFound {
                ConnectResult::Failed(SshError::Unknown(127)) // ssh not found
            } else {
                ConnectResult::Failed(SshError::Unknown(-1))
            }
        }
    }
}

/// 执行 SSH 连接，使用 PTY 模式（支持 trz/tsz 文件传输和自动密码填充）。
/// 如果 PTY 创建失败，回退到 Stdio::inherit 模式。
pub fn connect_ssh_pty(conn: &Connection, config: &AppConfig) -> ConnectResult {
    match crate::ssh::pty::PtySession::new(conn, config) {
        Ok(pty) => {
            // 终端已恢复到正常模式（在 connect_selected 中），设置 raw mode
            if crossterm::terminal::enable_raw_mode().is_err() {
                // 无法设置 raw mode，回退到 Stdio::inherit
                return connect_ssh(conn, config);
            }

            // Retrieve password for auto-fill if password auth
            let password = if conn.auth_type == AuthType::Password {
                crate::cred::retrieve_password(&conn.name).ok()
            } else {
                None
            };

            let result = crate::ssh::relay::run_relay(pty, password, conn.clone(), config.clone());

            match result {
                crate::ssh::relay::RelayResult::Success => ConnectResult::Success,
                crate::ssh::relay::RelayResult::Failed(_) => {
                    ConnectResult::Failed(SshError::Unknown(-1))
                }
                crate::ssh::relay::RelayResult::Terminated => ConnectResult::Success,
            }
        }
        Err(_) => {
            // PTY 创建失败，回退到 Stdio::inherit 模式（不支持文件传输）
            connect_ssh(conn, config)
        }
    }
}
