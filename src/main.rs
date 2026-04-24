mod app;
mod config;
mod i18n;
mod import_export;
mod ssh;
mod transfer;
mod ui;

use clap::{Parser, Subcommand};
use config::loader;

#[derive(Parser)]
#[command(name = "rssh")]
#[command(version, about = "rssh - Rust TUI SSH 连接管理器", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// 从 ~/.ssh/config 导入连接
    Import {
        /// SSH config 文件路径（默认 ~/.ssh/config）
        #[arg(short, long)]
        config: Option<String>,
    },
    /// 导出连接为 ssh config 格式
    Export {
        /// 输出文件路径（默认 ~/.ssh/config.rssh-export）
        #[arg(short, long)]
        output: Option<String>,
    },
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Import { config }) => {
            let config_path = config.map(|p| std::path::PathBuf::from(&p))
                .or_else(|| dirs::home_dir().map(|h| h.join(".ssh/config")))
                .unwrap_or_else(|| std::path::PathBuf::from(".ssh/config"));

            if !config_path.exists() {
                eprintln!("{}", i18n::IMPORT_NO_CONFIG);
                std::process::exit(1);
            }

            // 加载现有配置
            let app_config = loader::load_config().unwrap_or_default();

            match import_export::import::import_ssh_config(&config_path, &app_config) {
                Ok(result) => {
                    println!("{}", i18n::IMPORT_TITLE);
                    println!("导入: {} 条连接", result.imported);
                    if result.skipped > 0 {
                        println!("跳过: {} 条（通配符/Match/无主机名）", result.skipped);
                    }
                    if !result.unsupported_directives.is_empty() {
                        println!("\n不支持的字段:");
                        for msg in &result.unsupported_directives {
                            println!("  - {}", msg);
                        }
                    }

                    // 合并并保存
                    let mut merged = app_config;
                    merged.connections.extend(result.connections);
                    merged.connections.sort_by(|a, b| a.name.cmp(&b.name));

                    if let Err(e) = loader::save_config(&merged) {
                        eprintln!("保存配置失败: {}", e);
                        std::process::exit(1);
                    }

                    println!("\n{}", i18n::IMPORT_SUCCESS);
                }
                Err(e) => {
                    eprintln!("导入失败: {}", e);
                    std::process::exit(1);
                }
            }
        }
        Some(Commands::Export { output }) => {
            let output_path = output.map(|p| std::path::PathBuf::from(&p))
                .or_else(|| dirs::home_dir().map(|h| h.join(".ssh/config.rssh-export")))
                .unwrap_or_else(|| std::path::PathBuf::from("config.rssh-export"));

            let app_config = loader::load_config().unwrap_or_default();

            if app_config.connections.is_empty() {
                eprintln!("没有可导出的连接");
                std::process::exit(1);
            }

            match import_export::export::export_ssh_config(&app_config, &output_path) {
                Ok(()) => {
                    println!("{}", i18n::EXPORT_SUCCESS);
                    println!("{}: {}", i18n::EXPORT_PATH, output_path.display());
                }
                Err(e) => {
                    eprintln!("导出失败: {}", e);
                    std::process::exit(1);
                }
            }
        }
        None => {
            // 启动 TUI
            match loader::load_config() {
                Ok(config) => {
                    let mut app = app::App::new(config);
                    if let Err(e) = app.run() {
                        eprintln!("TUI 运行错误: {}", e);
                        std::process::exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("加载配置失败: {}", e);
                    std::process::exit(1);
                }
            }
        }
    }
}
