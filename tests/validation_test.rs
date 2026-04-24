use rssh::config::model::{AppConfig, AuthType, Connection};
use rssh::config::validation::{
    detect_proxy_jump_cycle, validate_config, validate_connection, validate_proxy_jump_refs,
    ValidationError,
};

fn make_connection(name: &str, host: &str, user: &str) -> Connection {
    Connection {
        name: name.to_string(),
        host: host.to_string(),
        port: 22,
        user: user.to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    }
}

#[test]
fn test_validate_empty_host() {
    let conn = Connection {
        name: "test".to_string(),
        host: "".to_string(),
        port: 22,
        user: "root".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    };
    let errors = validate_connection(&conn, &[]);
    assert!(errors.contains(&ValidationError::HostRequired));
}

#[test]
fn test_validate_empty_user() {
    let conn = Connection {
        name: "test".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    };
    let errors = validate_connection(&conn, &[]);
    assert!(errors.contains(&ValidationError::UserRequired));
}

#[test]
fn test_validate_empty_name() {
    let conn = Connection {
        name: "".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "root".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    };
    let errors = validate_connection(&conn, &[]);
    assert!(errors.contains(&ValidationError::NameRequired));
}

#[test]
fn test_validate_duplicate_name() {
    let conn = make_connection("test", "a.com", "root");
    let errors = validate_connection(&conn, &["test"]);
    assert!(errors.contains(&ValidationError::DuplicateName("test".to_string())));
}

#[test]
fn test_proxy_jump_cycle_simple() {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "A".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("B".to_string()),
    });
    config.connections.push(Connection {
        name: "B".to_string(),
        host: "b.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("A".to_string()),
    });
    let errors = detect_proxy_jump_cycle(&config);
    assert!(!errors.is_empty());
}

#[test]
fn test_proxy_jump_cycle_three_level() {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "A".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("B".to_string()),
    });
    config.connections.push(Connection {
        name: "B".to_string(),
        host: "b.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("C".to_string()),
    });
    config.connections.push(Connection {
        name: "C".to_string(),
        host: "c.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("A".to_string()),
    });
    let errors = detect_proxy_jump_cycle(&config);
    assert!(!errors.is_empty());
}

#[test]
fn test_proxy_jump_no_cycle() {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "A".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("B".to_string()),
    });
    config.connections.push(Connection {
        name: "B".to_string(),
        host: "b.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("C".to_string()),
    });
    config.connections.push(Connection {
        name: "C".to_string(),
        host: "c.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    });
    let errors = detect_proxy_jump_cycle(&config);
    assert!(errors.is_empty());
}

#[test]
fn test_proxy_jump_not_found() {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "A".to_string(),
        host: "a.com".to_string(),
        port: 22,
        user: "u".to_string(),
        auth_type: AuthType::Key,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("nonexistent".to_string()),
    });
    let errors = validate_proxy_jump_refs(&config);
    assert!(errors.contains(&ValidationError::ProxyJumpNotFound(
        "A".to_string(),
        "nonexistent".to_string()
    )));
}

#[test]
fn test_valid_config_no_errors() {
    let mut config = AppConfig::default();
    config.connections.push(make_connection("web", "web.com", "deploy"));
    config.connections.push(make_connection("db", "db.com", "admin"));
    let errors = validate_config(&config);
    assert!(errors.is_empty());
}
