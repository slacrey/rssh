use rssh::config::loader;
use rssh::config::model::{AppConfig, AuthType, Connection, Settings};
use std::fs;

fn create_test_config() -> AppConfig {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "test-server".to_string(),
        host: "192.168.1.100".to_string(),
        port: 22,
        user: "deploy".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec!["production".to_string(), "web".to_string()],
        proxy_jump: None,
    });
    config.connections.push(Connection {
        name: "bastion".to_string(),
        host: "bastion.example.com".to_string(),
        port: 22,
        user: "ops".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec!["infra".to_string()],
        proxy_jump: None,
    });
    config
}

#[test]
fn test_config_roundtrip() {
    let config = create_test_config();
    let content = toml::to_string_pretty(&config).unwrap();
    let parsed: AppConfig = toml::from_str(&content).unwrap();

    assert_eq!(parsed.connections.len(), 2);
    assert_eq!(parsed.connections[0].name, "test-server");
    assert_eq!(parsed.connections[0].host, "192.168.1.100");
    assert_eq!(parsed.connections[0].port, 22);
    assert_eq!(parsed.connections[0].user, "deploy");
    assert_eq!(parsed.connections[0].auth_type, AuthType::Key);
    assert_eq!(parsed.connections[0].tags, vec!["production", "web"]);
    assert_eq!(parsed.connections[1].name, "bastion");
}

#[test]
fn test_default_config() {
    let config = AppConfig::default();
    assert!(config.connections.is_empty());
    assert_eq!(config.settings.language, "zh");
}

#[test]
fn test_default_port() {
    let content = r#"
[settings]
language = "zh"

[[connections]]
name = "test"
host = "example.com"
user = "root"
auth_type = "key"
"#;
    let config: AppConfig = toml::from_str(content).unwrap();
    assert_eq!(config.connections[0].port, 22);
}

#[test]
fn test_find_connection() {
    let config = create_test_config();
    assert!(config.find_connection("test-server").is_some());
    assert!(config.find_connection("nonexistent").is_none());
}

#[test]
fn test_all_tags() {
    let config = create_test_config();
    let tags = config.all_tags();
    assert_eq!(tags, vec!["infra", "production", "web"]);
}

#[test]
fn test_duplicate_names() {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "dup".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    });
    config.connections.push(Connection {
        name: "dup".to_string(),
        host: "b.com".to_string(),
        port: 22,
        user: "v".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    });
    let dupes = config.duplicate_names();
    assert_eq!(dupes, vec!["dup"]);
}

#[test]
fn test_port_boundary() {
    let content = r#"
[[connections]]
name = "min-port"
host = "a.com"
port = 1
user = "u"
auth_type = "key"
"#;
    let config: AppConfig = toml::from_str(content).unwrap();
    assert_eq!(config.connections[0].port, 1);

    let content = r#"
[[connections]]
name = "max-port"
host = "a.com"
port = 65535
user = "u"
auth_type = "key"
"#;
    let config: AppConfig = toml::from_str(content).unwrap();
    assert_eq!(config.connections[0].port, 65535);
}

#[test]
fn test_special_characters_in_name() {
    let content = r#"
[[connections]]
name = "中文服务器"
host = "a.com"
port = 22
user = "u"
auth_type = "key"
"#;
    let config: AppConfig = toml::from_str(content).unwrap();
    assert_eq!(config.connections[0].name, "中文服务器");
}

#[test]
fn test_password_auth_type() {
    let content = r#"
[[connections]]
name = "pwd-server"
host = "a.com"
port = 22
user = "u"
auth_type = "password"
"#;
    let config: AppConfig = toml::from_str(content).unwrap();
    assert_eq!(config.connections[0].auth_type, AuthType::Password);
}

#[test]
fn test_proxy_jump_reference() {
    let content = r#"
[[connections]]
name = "bastion"
host = "bastion.com"
port = 22
user = "ops"
auth_type = "key"

[[connections]]
name = "target"
host = "target.com"
port = 22
user = "deploy"
auth_type = "key"
proxy_jump = "bastion"
"#;
    let config: AppConfig = toml::from_str(content).unwrap();
    assert_eq!(config.connections[1].proxy_jump, Some("bastion".to_string()));
}

#[test]
fn test_atomic_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.toml");

    loader::atomic_write(&path, b"hello world").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "hello world");

    // Overwrite
    loader::atomic_write(&path, b"updated").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "updated");
}

#[test]
fn test_expand_tilde() {
    use rssh::config::validation::expand_tilde;
    let home = dirs::home_dir().unwrap();
    let expanded = expand_tilde("~/test");
    assert_eq!(expanded, format!("{}/test", home.display()));

    let expanded = expand_tilde("~");
    assert_eq!(expanded, home.display().to_string());

    // Non-tilde paths pass through
    let expanded = expand_tilde("/absolute/path");
    assert_eq!(expanded, "/absolute/path");
}
