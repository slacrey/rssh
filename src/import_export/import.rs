use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::config::model::{AppConfig, AuthType, Connection};

/// 导入结果
pub struct ImportResult {
    /// 导入的连接数
    pub imported: usize,
    /// 跳过的条目数（通配符、Match 等）
    pub skipped: usize,
    /// 跳过的指令（不支持的字段）
    pub unsupported_directives: Vec<String>,
    /// 导入的连接列表
    pub connections: Vec<Connection>,
}

/// 解析 ssh config 文件并转换为 rssh 连接
pub fn import_ssh_config(path: &Path, existing_config: &AppConfig) -> Result<ImportResult, String> {
    let content = fs::read_to_string(path)
        .map_err(|e| format!("读取文件失败: {e}"))?;

    let existing_names: HashSet<&str> = existing_config
        .connections
        .iter()
        .map(|c| c.name.as_str())
        .collect();

    let raw_hosts = parse_ssh_config(&content);
    let mut connections = Vec::new();
    let mut skipped = 0;
    let mut unsupported_directives = Vec::new();
    let mut name_counter: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for host in raw_hosts {
        // 跳过通配符和模式匹配的 Host
        if host.name.contains('*') || host.name.contains('?') {
            skipped += 1;
            continue;
        }

        // 收集不支持的指令
        for directive in &host.unsupported {
            let msg = format!("Host {}: 不支持指令 {directive}", host.name);
            if !unsupported_directives.contains(&msg) {
                unsupported_directives.push(msg);
            }
        }

        // 跳过没有 HostName 的条目（可能是 Match 块或通配符相关）
        if host.host_name.is_empty() {
            skipped += 1;
            continue;
        }

        // 确定认证方式
        let (auth_type, key_path) = if let Some(kp) = host.identity_file {
            (AuthType::Key, Some(kp))
        } else {
            (AuthType::SshAgent, None)
        };

        // 处理名称冲突
        let mut name = host.name.clone();
        if existing_names.contains(name.as_str()) || connections.iter().any(|c: &Connection| c.name == name) {
            let counter = name_counter.entry(name.clone()).or_insert(1);
            loop {
                let new_name = format!("{name}-{counter}");
                *counter += 1;
                if !existing_names.contains(new_name.as_str())
                    && !connections.iter().any(|c| c.name == new_name)
                {
                    name = new_name;
                    break;
                }
            }
        }

        let conn = Connection {
            name,
            host: host.host_name,
            port: host.port.unwrap_or(22),
            user: host.user.unwrap_or_else(|| "root".to_string()),
            auth_type,
            key_path,
            tags: vec!["imported".to_string()],
            proxy_jump: host.proxy_jump,
        };

        connections.push(conn);
    }

    let imported = connections.len();

    Ok(ImportResult {
        imported,
        skipped,
        unsupported_directives,
        connections,
    })
}

/// 解析后的 ssh config Host 块
struct SshHost {
    name: String,
    host_name: String,
    port: Option<u16>,
    user: Option<String>,
    identity_file: Option<String>,
    proxy_jump: Option<String>,
    unsupported: Vec<String>,
}

/// 简单解析 ssh config 文件
/// 支持字段：Host, HostName, Port, User, IdentityFile, ProxyJump
/// 不支持：Match, Include, 通配符 Host（跳过）
fn parse_ssh_config(content: &str) -> Vec<SshHost> {
    let mut hosts = Vec::new();
    let mut current: Option<SshHost> = None;

    for line in content.lines() {
        let line = line.trim();

        // 跳过空行和注释
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // 解析键值对
        let (key, value) = match split_config_line(line) {
            Some(pair) => pair,
            None => continue,
        };

        let key_lower = key.to_lowercase();

        match key_lower.as_str() {
            "host" => {
                // 保存前一个 Host 块
                if let Some(h) = current.take() {
                    hosts.push(h);
                }
                current = Some(SshHost {
                    name: value.to_string(),
                    host_name: String::new(),
                    port: None,
                    user: None,
                    identity_file: None,
                    proxy_jump: None,
                    unsupported: Vec::new(),
                });
            }
            "hostname" => {
                if let Some(ref mut h) = current {
                    h.host_name = value.to_string();
                }
            }
            "port" => {
                if let Some(ref mut h) = current {
                    h.port = value.parse().ok();
                }
            }
            "user" => {
                if let Some(ref mut h) = current {
                    h.user = Some(value.to_string());
                }
            }
            "identityfile" => {
                if let Some(ref mut h) = current {
                    // 展开 ~
                    let expanded = if let Some(stripped) = value.strip_prefix("~/") {
                        if let Some(home) = dirs::home_dir() {
                            format!("{}/{}", home.display(), stripped)
                        } else {
                            value.to_string()
                        }
                    } else {
                        value.to_string()
                    };
                    h.identity_file = Some(expanded);
                }
            }
            "proxyjump" => {
                if let Some(ref mut h) = current {
                    h.proxy_jump = Some(value.to_string());
                }
            }
            "match" | "include" => {
                if let Some(ref mut h) = current {
                    h.unsupported.push(key.clone());
                }
            }
            _ => {
                // 其他指令记录但不处理
                // 不添加到 unsupported（ssh config 有大量合法指令）
            }
        }
    }

    // 保存最后一个 Host 块
    if let Some(h) = current.take() {
        hosts.push(h);
    }

    hosts
}

/// 分割 ssh config 行为 (key, value)
fn split_config_line(line: &str) -> Option<(String, String)> {
    // ssh config 使用空格或 = 分隔
    let separator = if line.contains('=') { '=' } else { ' ' };

    let mut parts = line.splitn(2, separator);
    let key = parts.next()?.trim().to_string();
    let value = parts.next()?.trim().to_string();

    if key.is_empty() || value.is_empty() {
        return None;
    }

    Some((key, value))
}
