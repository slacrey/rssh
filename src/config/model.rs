use serde::{Deserialize, Serialize};

/// 认证方式
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthType {
    Password,
    Key,
    EncryptedKey,
    SshAgent,
}

impl Default for AuthType {
    fn default() -> Self {
        AuthType::Key
    }
}

/// SSH 连接配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    /// 连接名称（全局唯一标识）
    pub name: String,
    /// 主机名或 IP 地址
    pub host: String,
    /// 端口号，默认 22
    #[serde(default = "default_port")]
    pub port: u16,
    /// 用户名
    pub user: String,
    /// 认证方式
    #[serde(default)]
    pub auth_type: AuthType,
    /// 密钥文件路径（Key/EncryptedKey 时使用）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
    /// 标签列表
    #[serde(default)]
    pub tags: Vec<String>,
    /// 跳板机（引用另一个连接的名称）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_jump: Option<String>,
}

fn default_port() -> u16 {
    22
}

/// 应用设置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_language() -> String {
    "zh".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: default_language(),
        }
    }
}

/// 完整应用配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub connections: Vec<Connection>,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            settings: Settings::default(),
            connections: Vec::new(),
        }
    }
}

impl AppConfig {
    /// 根据名称查找连接
    pub fn find_connection(&self, name: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.name == name)
    }

    /// 根据名称查找连接的可变引用
    pub fn find_connection_mut(&mut self, name: &str) -> Option<&mut Connection> {
        self.connections.iter_mut().find(|c| c.name == name)
    }

    /// 收集所有标签
    pub fn all_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self
            .connections
            .iter()
            .flat_map(|c| c.tags.clone())
            .collect();
        tags.sort();
        tags.dedup();
        tags
    }

    /// 检测重复的连接名称
    pub fn duplicate_names(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut duplicates = std::collections::HashSet::new();
        for c in &self.connections {
            if !seen.insert(&c.name) {
                duplicates.insert(c.name.clone());
            }
        }
        let mut result: Vec<String> = duplicates.into_iter().collect();
        result.sort();
        result
    }
}
