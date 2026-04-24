use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListState, Paragraph, Wrap},
    Frame,
};

use crate::config::model::AppConfig;
use crate::i18n;
use crate::ui::theme::Theme;

/// 渲染左侧连接列表
pub fn render_connection_list(
    frame: &mut Frame,
    area: Rect,
    config: &AppConfig,
    list_state: &mut ListState,
    search_term: &str,
    active_tags: &[String],
    theme: &Theme,
) {
    let connections: Vec<_> = config
        .connections
        .iter()
        .filter(|c| {
            // 搜索过滤
            if !search_term.is_empty() {
                if !c.name.to_lowercase().contains(&search_term.to_lowercase())
                    && !c.host.to_lowercase().contains(&search_term.to_lowercase())
                {
                    return false;
                }
            }
            // 标签过滤（OR 语义）
            if !active_tags.is_empty() {
                let has_tag = active_tags.iter().any(|t| c.tags.contains(t));
                if !has_tag {
                    return false;
                }
            }
            true
        })
        .collect();

    let items: Vec<Line> = if connections.is_empty() {
        vec![Line::from(Span::styled(
            i18n::WELCOME_HINT,
            Style::default().fg(theme.dim),
        ))]
    } else {
        connections
            .iter()
            .map(|c| {
                let name = if c.proxy_jump.is_some() {
                    format!("⇒ {}", c.name)
                } else {
                    c.name.clone()
                };
                Line::from(Span::styled(name, Style::default().fg(theme.fg)))
            })
            .collect()
    };

    let title = if search_term.is_empty() && active_tags.is_empty() {
        i18n::TITLE_CONNECTIONS.to_string()
    } else {
        let mut parts = vec![];
        if !search_term.is_empty() {
            parts.push(format!("搜索: {}", search_term));
        }
        if !active_tags.is_empty() {
            parts.push(format!("标签: {}", active_tags.join("|")));
        }
        format!("{} [{}]", i18n::TITLE_CONNECTIONS, parts.join(" + "))
    };

    let list = List::new(items)
        .block(
            Block::bordered()
                .title(title)
                .border_style(Style::default().fg(theme.border)),
        )
        .highlight_style(
            Style::default()
                .bg(theme.highlight)
                .fg(theme.highlight_text)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol(">> ");

    frame.render_stateful_widget(list, area, list_state);
}

/// 渲染右侧详情面板
pub fn render_detail_panel(
    frame: &mut Frame,
    area: Rect,
    config: &AppConfig,
    selected_name: Option<&str>,
    theme: &Theme,
) {
    let content = if let Some(name) = selected_name {
        if let Some(conn) = config.find_connection(name) {
            let auth_label = match conn.auth_type {
                crate::config::model::AuthType::Password => i18n::AUTH_PASSWORD,
                crate::config::model::AuthType::Key => i18n::AUTH_KEY,
                crate::config::model::AuthType::EncryptedKey => i18n::AUTH_ENCRYPTED_KEY,
                crate::config::model::AuthType::SshAgent => i18n::AUTH_SSH_AGENT,
            };

            let mut lines = vec![
                Line::from(Span::styled(
                    conn.name.clone(),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(vec![
                    Span::styled(
                        format!("{}: ", i18n::FORM_HOST),
                        Style::default().fg(theme.dim),
                    ),
                    Span::styled(conn.host.clone(), Style::default().fg(theme.fg)),
                ]),
                Line::from(vec![
                    Span::styled(
                        format!("{}: ", i18n::FORM_PORT),
                        Style::default().fg(theme.dim),
                    ),
                    Span::styled(conn.port.to_string(), Style::default().fg(theme.fg)),
                ]),
                Line::from(vec![
                    Span::styled(
                        format!("{}: ", i18n::FORM_USER),
                        Style::default().fg(theme.dim),
                    ),
                    Span::styled(conn.user.clone(), Style::default().fg(theme.fg)),
                ]),
                Line::from(vec![
                    Span::styled(
                        format!("{}: ", i18n::FORM_AUTH_TYPE),
                        Style::default().fg(theme.dim),
                    ),
                    Span::styled(auth_label.to_string(), Style::default().fg(theme.fg)),
                ]),
            ];

            if let Some(ref key_path) = conn.key_path {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{}: ", i18n::FORM_KEY_PATH),
                        Style::default().fg(theme.dim),
                    ),
                    Span::styled(key_path.clone(), Style::default().fg(theme.fg)),
                ]));
            }

            if let Some(ref jump) = conn.proxy_jump {
                lines.push(Line::from(""));
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{}: ", i18n::FORM_PROXY_JUMP),
                        Style::default().fg(theme.dim),
                    ),
                    Span::styled(jump.clone(), Style::default().fg(theme.warning)),
                ]));
            }

            if !conn.tags.is_empty() {
                lines.push(Line::from(""));
                let tag_spans: Vec<Span> = conn
                    .tags
                    .iter()
                    .flat_map(|t| {
                        vec![
                            Span::styled(
                                format!("[{}]", t),
                                Style::default().fg(theme.tag_fg).bg(theme.tag_bg),
                            ),
                            Span::raw(" "),
                        ]
                    })
                    .collect();
                lines.push(Line::from(tag_spans));
            }

            lines
        } else {
            vec![Line::from(Span::styled(
                "连接未找到",
                Style::default().fg(theme.dim),
            ))]
        }
    } else {
        vec![Line::from(Span::styled(
            i18n::WELCOME_TITLE,
            Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
        ))]
    };

    let paragraph = Paragraph::new(content)
        .block(
            Block::bordered()
                .title(i18n::TITLE_DETAIL)
                .border_style(Style::default().fg(theme.border)),
        )
        .wrap(Wrap { trim: true });

    frame.render_widget(paragraph, area);
}

/// 渲染底部快捷键提示栏
pub fn render_help_bar(frame: &mut Frame, area: Rect, theme: &Theme) {
    let help_text = format!(
        "{} | {} | {} | {} | {} | {} | {} | {}",
        i18n::KEYBIND_JK,
        i18n::KEYBIND_ENTER,
        i18n::KEYBIND_NEW,
        i18n::KEYBIND_EDIT,
        i18n::KEYBIND_DELETE,
        i18n::KEYBIND_SEARCH,
        i18n::KEYBIND_TAG,
        i18n::KEYBIND_QUIT,
    );

    let paragraph = Paragraph::new(help_text)
        .style(Style::default().fg(theme.dim).bg(theme.bg));

    frame.render_widget(paragraph, area);
}

/// 渲染空状态欢迎界面
pub fn render_welcome(frame: &mut Frame, area: Rect, theme: &Theme) {
    let content = vec![
        Line::from(""),
        Line::from(Span::styled(
            i18n::WELCOME_TITLE,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            i18n::WELCOME_HINT,
            Style::default().fg(theme.dim),
        )),
    ];

    let paragraph = Paragraph::new(content);
    frame.render_widget(paragraph, area);
}
