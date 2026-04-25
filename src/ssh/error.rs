#![allow(dead_code)]
use crate::i18n;

/// SSH 连接错误类型
#[derive(Debug)]
pub enum SshError {
    /// 认证失败
    AuthFailed,
    /// 网络不可达
    NetworkUnreachable,
    /// 主机密钥变更
    HostKeyChanged,
    /// 跳板机连接失败
    ProxyJumpFailed,
    /// 连接被拒绝
    ConnectionRefused,
    /// 超时
    Timeout,
    /// 未知错误
    Unknown(i32),
}

impl SshError {
    /// 根据 ssh 退出码分类错误
    pub fn from_exit_code(code: i32) -> Self {
        match code {
            0 => panic!("from_exit_code 不应传入成功退出码 0"),
            // ssh 退出码 255 通常表示连接错误，但需要根据 stderr 判断
            // 5 = 认证失败（部分 ssh 版本）
            5 => SshError::AuthFailed,
            // 255 可能是多种错误，简化处理
            255 => SshError::Unknown(255),
            _ => SshError::Unknown(code),
        }
    }

    /// 根据 ssh stderr 输出和退出码判断错误类型
    pub fn from_exit_code_and_stderr(code: i32, stderr: &str) -> Self {
        let stderr_lower = stderr.to_lowercase();
        if stderr_lower.contains("permission denied")
            || stderr_lower.contains("authentication failed")
            || stderr_lower.contains("permission denied (publickey)")
        {
            return SshError::AuthFailed;
        }
        if stderr_lower.contains("host key verification failed")
            || stderr_lower.contains("possible dns spoofing")
            || stderr_lower.contains("offending key")
        {
            return SshError::HostKeyChanged;
        }
        if stderr_lower.contains("connection refused") {
            return SshError::ConnectionRefused;
        }
        if stderr_lower.contains("timed out") || stderr_lower.contains("connection timed out") {
            return SshError::Timeout;
        }
        if stderr_lower.contains("no route to host")
            || stderr_lower.contains("network is unreachable")
            || stderr_lower.contains("could not resolve hostname")
        {
            return SshError::NetworkUnreachable;
        }
        if stderr_lower.contains("proxyjump") || stderr_lower.contains("proxy jump") || stderr_lower.contains("jump") {
            return SshError::ProxyJumpFailed;
        }
        SshError::from_exit_code(code)
    }

    /// 获取中文错误消息
    pub fn message(&self) -> &'static str {
        match self {
            SshError::AuthFailed => i18n::ERR_AUTH_FAILED,
            SshError::NetworkUnreachable => i18n::ERR_NETWORK_UNREACHABLE,
            SshError::HostKeyChanged => i18n::ERR_HOST_KEY_CHANGED,
            SshError::ProxyJumpFailed => i18n::ERR_PROXY_JUMP_FAILED,
            SshError::ConnectionRefused => i18n::ERR_NETWORK_UNREACHABLE,
            SshError::Timeout => i18n::ERR_NETWORK_UNREACHABLE,
            SshError::Unknown(_) => i18n::ERR_CONNECTION_FAILED,
        }
    }

    /// 获取建议操作
    pub fn suggestion(&self) -> &'static str {
        match self {
            SshError::AuthFailed => "请检查用户名、认证方式和密钥文件",
            SshError::NetworkUnreachable => "请检查主机地址和网络连接",
            SshError::HostKeyChanged => "运行 ssh-keygen -R <host> 移除旧密钥，或检查是否遭受中间人攻击",
            SshError::ProxyJumpFailed => "请检查跳板机配置和认证方式（跳板机仅支持密钥/ssh-agent）",
            SshError::ConnectionRefused => "请检查目标主机 SSH 服务是否运行，端口是否正确",
            SshError::Timeout => "请检查网络连接和防火墙设置",
            SshError::Unknown(_) => "请检查连接配置或手动尝试 ssh 命令",
        }
    }
}
