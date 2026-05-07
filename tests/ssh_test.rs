use rssh::config::model::{AppConfig, AuthType, Connection};
use rssh::ssh::connect::{self, ScpDirection};

fn make_test_config() -> AppConfig {
    let mut config = AppConfig::default();
    config.connections.push(Connection {
        name: "simple".to_string(),
        host: "192.168.1.10".to_string(),
        port: 22,
        user: "root".to_string(),
        auth_type: AuthType::SshAgent,
        key_path: None,
        tags: vec![],
        proxy_jump: None,
    });
    config.connections.push(Connection {
        name: "with-key".to_string(),
        host: "10.0.0.1".to_string(),
        port: 2222,
        user: "admin".to_string(),
        auth_type: AuthType::Key,
        key_path: Some("~/.ssh/id_rsa".to_string()),
        tags: vec![],
        proxy_jump: None,
    });
    config.connections.push(Connection {
        name: "via-jump".to_string(),
        host: "10.0.0.2".to_string(),
        port: 22,
        user: "deploy".to_string(),
        auth_type: AuthType::SshAgent,
        key_path: None,
        tags: vec![],
        proxy_jump: Some("simple".to_string()),
    });
    config
}

#[test]
fn test_build_ssh_args_simple() {
    let config = make_test_config();
    let conn = config.find_connection("simple").unwrap();
    let args = connect::build_ssh_args(conn, &config);

    assert!(args.contains(&"-l".to_string()));
    assert!(args.contains(&"root".to_string()));
    assert!(args.contains(&"192.168.1.10".to_string()));
    // Default port 22 should not add -p
    assert!(!args.contains(&"-p".to_string()));
    // No key path
    assert!(!args.contains(&"-i".to_string()));
}

#[test]
fn test_build_ssh_args_with_key() {
    let config = make_test_config();
    let conn = config.find_connection("with-key").unwrap();
    let args = connect::build_ssh_args(conn, &config);

    assert!(args.contains(&"-p".to_string()));
    assert!(args.contains(&"2222".to_string()));
    assert!(args.contains(&"-i".to_string()));
    assert!(args.contains(&"~/.ssh/id_rsa".to_string()));
    assert!(args.contains(&"-l".to_string()));
    assert!(args.contains(&"admin".to_string()));
}

#[test]
fn test_build_ssh_args_with_proxy_jump() {
    let config = make_test_config();
    let conn = config.find_connection("via-jump").unwrap();
    let args = connect::build_ssh_args(conn, &config);

    assert!(args.contains(&"-J".to_string()));
    assert!(args.iter().any(|a| a.contains("root@192.168.1.10:22")));
}

#[test]
fn test_ssh_error_classification() {
    use rssh::ssh::error::SshError;

    // Auth failed from stderr
    let err = SshError::from_exit_code_and_stderr(255, "Permission denied (publickey).");
    assert!(matches!(err, SshError::AuthFailed));

    // Host key changed
    let err = SshError::from_exit_code_and_stderr(255, "Host key verification failed.");
    assert!(matches!(err, SshError::HostKeyChanged));

    // Network unreachable
    let err = SshError::from_exit_code_and_stderr(255, "ssh: Could not resolve hostname");
    assert!(matches!(err, SshError::NetworkUnreachable));

    // Connection refused
    let err = SshError::from_exit_code_and_stderr(255, "Connection refused");
    assert!(matches!(err, SshError::ConnectionRefused));

    // Unknown
    let err = SshError::from_exit_code_and_stderr(1, "some unknown error");
    assert!(matches!(err, SshError::Unknown(1)));
}

#[test]
fn test_build_scp_args_upload() {
    let config = make_test_config();
    let conn = config.find_connection("with-key").unwrap();
    let args = connect::build_scp_args(conn, &config, ScpDirection::Upload, "./local.txt", "/tmp/remote.txt");

    // Should have -P for port, -i for key, local path, then user@host:remote
    assert!(args.contains(&"-P".to_string()));
    assert!(args.contains(&"2222".to_string()));
    assert!(args.contains(&"-i".to_string()));
    assert!(args.contains(&"./local.txt".to_string()));
    assert!(args.iter().any(|a| a == "admin@10.0.0.1:/tmp/remote.txt"));
}

#[test]
fn test_build_scp_args_download() {
    let config = make_test_config();
    let conn = config.find_connection("simple").unwrap();
    let args = connect::build_scp_args(conn, &config, ScpDirection::Download, "./downloads", "/var/log/app.log");

    // For simple connection: no -P (port 22), no -i, remote path first, then local
    assert!(!args.contains(&"-P".to_string()));
    assert!(!args.contains(&"-i".to_string()));
    assert!(args.iter().any(|a| a == "root@192.168.1.10:/var/log/app.log"));
    assert!(args.contains(&"./downloads".to_string()));
}

#[test]
fn test_build_scp_args_with_proxy_jump() {
    let config = make_test_config();
    let conn = config.find_connection("via-jump").unwrap();
    let args = connect::build_scp_args(conn, &config, ScpDirection::Upload, "file.txt", "~/");

    assert!(args.contains(&"-J".to_string()));
    assert!(args.iter().any(|a| a.contains("root@192.168.1.10:22")));
}
