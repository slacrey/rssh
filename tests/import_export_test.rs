use rssh::config::model::{AppConfig, AuthType, Connection};
use rssh::import_export::export;
use rssh::import_export::import;

fn make_test_config() -> AppConfig {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "web-server".to_string(),
        host: "192.168.1.10".to_string(),
        port: 22,
        user: "admin".to_string(),
        auth_type: AuthType::Key,
        key_path: Some("~/.ssh/id_rsa".to_string()),
        tags: vec!["production".to_string()],
        proxy_jump: None,
    });
    config.connections.push(Connection {
        name: "db-server".to_string(),
        host: "10.0.0.5".to_string(),
        port: 2222,
        user: "dbadmin".to_string(),
        auth_type: AuthType::SshAgent,
        key_path: None,
        tags: vec!["production".to_string(), "database".to_string()],
        proxy_jump: Some("web-server".to_string()),
    });
    config.connections.push(Connection {
        name: "dev-box".to_string(),
        host: "dev.example.com".to_string(),
        port: 22,
        user: "developer".to_string(),
        auth_type: AuthType::Password,
        key_path: None,
        tags: vec!["development".to_string()],
        proxy_jump: None,
    });
    config
}

#[test]
fn test_export_ssh_config() {
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("config.rssh-export");
    let config = make_test_config();

    export::export_ssh_config(&config, &output_path).unwrap();

    let content = std::fs::read_to_string(&output_path).unwrap();
    assert!(content.contains("Host web-server"));
    assert!(content.contains("HostName 192.168.1.10"));
    assert!(content.contains("User admin"));
    assert!(content.contains("IdentityFile"));

    // db-server has non-default port
    assert!(content.contains("Port 2222"));
    assert!(content.contains("ProxyJump web-server"));

    // password auth connection gets a comment
    assert!(content.contains("auth_type=password"));
}

#[test]
fn test_import_basic_ssh_config() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config");
    std::fs::write(&config_path, r#"
Host my-server
    HostName 192.168.1.100
    User root
    Port 22
    IdentityFile ~/.ssh/id_rsa

Host another
    HostName 10.0.0.1
    User admin
    Port 2222
"#).unwrap();

    let existing = AppConfig::default();
    let result = import::import_ssh_config(&config_path, &existing).unwrap();

    assert_eq!(result.imported, 2);
    assert_eq!(result.skipped, 0);

    let my_server = result.connections.iter().find(|c| c.name == "my-server").unwrap();
    assert_eq!(my_server.host, "192.168.1.100");
    assert_eq!(my_server.user, "root");
    assert_eq!(my_server.port, 22);
    assert!(my_server.key_path.is_some());
    assert!(my_server.tags.contains(&"imported".to_string()));

    let another = result.connections.iter().find(|c| c.name == "another").unwrap();
    assert_eq!(another.host, "10.0.0.1");
    assert_eq!(another.port, 2222);
}

#[test]
fn test_import_skip_wildcard_host() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config");
    std::fs::write(&config_path, r#"
Host *
    ServerAliveInterval 60

Host real-server
    HostName 1.2.3.4
    User root
"#).unwrap();

    let existing = AppConfig::default();
    let result = import::import_ssh_config(&config_path, &existing).unwrap();

    assert_eq!(result.imported, 1);
    assert_eq!(result.skipped, 1);
    assert_eq!(result.connections[0].name, "real-server");
}

#[test]
fn test_import_proxy_jump() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config");
    std::fs::write(&config_path, r#"
Host jump-host
    HostName jump.example.com
    User jumper
    IdentityFile ~/.ssh/jump_key

Host target
    HostName 10.0.0.1
    User admin
    ProxyJump jump-host
"#).unwrap();

    let existing = AppConfig::default();
    let result = import::import_ssh_config(&config_path, &existing).unwrap();

    assert_eq!(result.imported, 2);
    let target = result.connections.iter().find(|c| c.name == "target").unwrap();
    assert_eq!(target.proxy_jump, Some("jump-host".to_string()));
}

#[test]
fn test_import_name_conflict_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config");
    std::fs::write(&config_path, r#"
Host existing
    HostName 1.2.3.4
    User root
"#).unwrap();

    let mut existing = AppConfig::default();
    existing.connections.push(Connection {
        name: "existing".to_string(),
        host: "5.6.7.8".to_string(),
        port: 22,
        user: "admin".to_string(),
        auth_type: AuthType::SshAgent,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    });

    let result = import::import_ssh_config(&config_path, &existing).unwrap();
    assert_eq!(result.imported, 1);
    // Should have a different name due to conflict
    assert_ne!(result.connections[0].name, "existing");
    assert!(result.connections[0].name.starts_with("existing-"));
}

#[test]
fn test_export_import_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("config.rssh-export");

    let config = make_test_config();
    export::export_ssh_config(&config, &output_path).unwrap();

    let imported = import::import_ssh_config(&output_path, &AppConfig::default()).unwrap();
    assert_eq!(imported.imported, 3);

    // Verify basic fields preserved (key connections)
    let web = imported.connections.iter().find(|c| c.name == "web-server").unwrap();
    assert_eq!(web.host, "192.168.1.10");
    assert_eq!(web.user, "admin");
}
