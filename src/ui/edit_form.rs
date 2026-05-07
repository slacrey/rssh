use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};

use crate::config::model::{AuthType, Connection};
use crate::i18n;
use crate::ui::theme::Theme;

/// 编辑表单字段索引
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Host,
    Port,
    User,
    AuthType,
    Password,
    KeyPath,
    Tags,
    ProxyJump,
}

const ALL_FIELDS: [Field; 9] = [
    Field::Name,
    Field::Host,
    Field::Port,
    Field::User,
    Field::AuthType,
    Field::Password,
    Field::KeyPath,
    Field::Tags,
    Field::ProxyJump,
];

impl Field {
    fn next(self) -> Self {
        let idx = ALL_FIELDS.iter().position(|&f| f == self).unwrap();
        let next_idx = (idx + 1) % ALL_FIELDS.len();
        ALL_FIELDS[next_idx]
    }

    fn prev(self) -> Self {
        let idx = ALL_FIELDS.iter().position(|&f| f == self).unwrap();
        let prev_idx = if idx == 0 { ALL_FIELDS.len() - 1 } else { idx - 1 };
        ALL_FIELDS[prev_idx]
    }
}

/// 连接编辑表单状态
pub struct EditForm {
    pub is_new: bool,
    pub active_field: Field,
    pub name: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub auth_type: AuthType,
    pub password: String,
    pub key_path: String,
    pub tags: String,
    pub proxy_jump: String,
    pub error_message: String,
}

impl Default for EditForm {
    fn default() -> Self {
        Self::new()
    }
}

impl EditForm {
    /// 新建连接的表单
    pub fn new() -> Self {
        EditForm {
            is_new: true,
            active_field: Field::Name,
            name: String::new(),
            host: String::new(),
            port: "22".to_string(),
            user: String::new(),
            auth_type: AuthType::Key,
            password: String::new(),
            key_path: String::new(),
            tags: String::new(),
            proxy_jump: String::new(),
            error_message: String::new(),
        }
    }

    /// 编辑已有连接的表单
    pub fn from_connection(conn: &Connection) -> Self {
        EditForm {
            is_new: false,
            active_field: Field::Name,
            name: conn.name.clone(),
            host: conn.host.clone(),
            port: conn.port.to_string(),
            user: conn.user.clone(),
            auth_type: conn.auth_type.clone(),
            password: String::new(), // loaded separately from credential store
            key_path: conn.key_path.clone().unwrap_or_default(),
            tags: conn.tags.join(","),
            proxy_jump: conn.proxy_jump.clone().unwrap_or_default(),
            error_message: String::new(),
        }
    }

    /// 当前字段是否可见（key_path 仅在 Key/EncryptedKey 时显示，password 仅在 Password 时显示）
    fn is_field_visible(&self, field: Field) -> bool {
        match field {
            Field::KeyPath => matches!(self.auth_type, AuthType::Key | AuthType::EncryptedKey),
            Field::Password => matches!(self.auth_type, AuthType::Password),
            _ => true,
        }
    }

    /// 跳到下一个可见字段
    pub fn next_field(&mut self) {
        let mut f = self.active_field.next();
        let mut attempts = 0;
        while !self.is_field_visible(f) && attempts < ALL_FIELDS.len() {
            f = f.next();
            attempts += 1;
        }
        self.active_field = f;
    }

    /// 跳到上一个可见字段
    pub fn prev_field(&mut self) {
        let mut f = self.active_field.prev();
        let mut attempts = 0;
        while !self.is_field_visible(f) && attempts < ALL_FIELDS.len() {
            f = f.prev();
            attempts += 1;
        }
        self.active_field = f;
    }

    /// 处理当前字段的字符输入
    pub fn handle_char(&mut self, c: char) {
        if self.active_field == Field::AuthType {
            // 认证方式字段不接收字符输入，通过 cycle_auth 切换
            return;
        }
        match self.active_field {
            Field::Name => self.name.push(c),
            Field::Host => self.host.push(c),
            Field::Port => {
                if c.is_ascii_digit() {
                    self.port.push(c);
                }
            }
            Field::User => self.user.push(c),
            Field::Password => self.password.push(c),
            Field::KeyPath => self.key_path.push(c),
            Field::Tags => self.tags.push(c),
            Field::ProxyJump => self.proxy_jump.push(c),
            Field::AuthType => {}
        }
    }

    /// 删除当前字段末尾字符
    pub fn handle_backspace(&mut self) {
        match self.active_field {
            Field::Name => { self.name.pop(); }
            Field::Host => { self.host.pop(); }
            Field::Port => { self.port.pop(); }
            Field::User => { self.user.pop(); }
            Field::Password => { self.password.pop(); }
            Field::KeyPath => { self.key_path.pop(); }
            Field::Tags => { self.tags.pop(); }
            Field::ProxyJump => { self.proxy_jump.pop(); }
            Field::AuthType => {}
        }
    }

    /// 循环切换认证方式
    pub fn cycle_auth(&mut self) {
        self.auth_type = match self.auth_type {
            AuthType::Password => AuthType::Key,
            AuthType::Key => AuthType::EncryptedKey,
            AuthType::EncryptedKey => AuthType::SshAgent,
            AuthType::SshAgent => AuthType::Password,
        };
    }

    /// 将表单数据转换为 Connection（不包含密码，密码需单独存储到凭据存储）
    pub fn to_connection(&self) -> Option<Connection> {
        let port: u16 = self.port.parse().ok()?;
        let tags: Vec<String> = if self.tags.is_empty() {
            vec![]
        } else {
            self.tags.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
        };
        let key_path = if matches!(self.auth_type, AuthType::Key | AuthType::EncryptedKey) && !self.key_path.is_empty() {
            Some(self.key_path.clone())
        } else {
            None
        };
        let proxy_jump = if self.proxy_jump.is_empty() {
            None
        } else {
            Some(self.proxy_jump.clone())
        };
        Some(Connection {
            name: self.name.clone(),
            host: self.host.clone(),
            port,
            user: self.user.clone(),
            auth_type: self.auth_type.clone(),
            key_path,
            tags,
            proxy_jump,
        })
    }

    /// 渲染编辑表单（modal overlay）
    pub fn render(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        // 清除表单区域
        frame.render_widget(Clear, area);

        // 计算表单大小（居中 overlay）
        let form_width = 60.min(area.width);
        let form_height = 19.min(area.height);
        let x = (area.width.saturating_sub(form_width)) / 2;
        let y = (area.height.saturating_sub(form_height)) / 2;
        let form_area = Rect::new(x, y, form_width, form_height);

        let title = if self.is_new {
            format!("{} - {}", i18n::KEYBIND_NEW, i18n::FORM_NAME)
        } else {
            format!("{} - {}", i18n::KEYBIND_EDIT, self.name)
        };

        let outer_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_focus))
            .title(format!(" {title} "))
            .style(Style::default().bg(theme.bg));

        let inner = outer_block.inner(form_area);
        frame.render_widget(outer_block, form_area);

        // 内部布局：字段列表 + 错误信息 + 底部操作提示
        let vertical = Layout::vertical([
            Constraint::Min(1),   // 字段区域
            Constraint::Length(1), // 空行
            Constraint::Length(1), // 错误信息或空
            Constraint::Length(1), // 操作提示
        ])
        .split(inner);

        // 字段区域
        let fields_area = vertical[0];
        let field_heights: Vec<u16> = ALL_FIELDS.iter()
            .map(|f| if self.is_field_visible(*f) { 1u16 } else { 0u16 })
            .collect();
        let _visible_count = field_heights.iter().sum::<u16>() as usize;

        let constraints: Vec<Constraint> = field_heights.iter()
            .map(|&h| Constraint::Length(h))
            .collect();
        let field_layout = Layout::vertical(constraints).split(fields_area);

        for (i, field) in ALL_FIELDS.iter().enumerate() {
            if !self.is_field_visible(*field) {
                continue;
            }
            let is_active = *field == self.active_field;

            let (label, value): (&str, String) = match field {
                Field::Name => (i18n::FORM_NAME, self.name.clone()),
                Field::Host => (i18n::FORM_HOST, self.host.clone()),
                Field::Port => (i18n::FORM_PORT, self.port.clone()),
                Field::User => (i18n::FORM_USER, self.user.clone()),
                Field::AuthType => {
                    let auth_label = match self.auth_type {
                        AuthType::Password => i18n::AUTH_PASSWORD,
                        AuthType::Key => i18n::AUTH_KEY,
                        AuthType::EncryptedKey => i18n::AUTH_ENCRYPTED_KEY,
                        AuthType::SshAgent => i18n::AUTH_SSH_AGENT,
                    };
                    (i18n::FORM_AUTH_TYPE, auth_label.to_string())
                }
                Field::Password => {
                    let masked = if self.password.is_empty() && !self.is_new {
                        "（已保存，留空保留原密码）".to_string()
                    } else {
                        "*".repeat(self.password.len())
                    };
                    (i18n::FORM_PASSWORD, masked)
                }
                Field::KeyPath => (i18n::FORM_KEY_PATH, self.key_path.clone()),
                Field::Tags => (i18n::FORM_TAGS, self.tags.clone()),
                Field::ProxyJump => (i18n::FORM_PROXY_JUMP, self.proxy_jump.clone()),
            };

            let cursor = if is_active { "▸ " } else { "  " };
            let label_style = if is_active {
                Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.dim)
            };
            let value_style = if is_active {
                Style::default().fg(theme.highlight_text).bg(theme.highlight)
            } else {
                Style::default().fg(theme.fg)
            };

            let line = Line::from(vec![
                Span::styled(cursor.to_string(), label_style),
                Span::styled(format!("{label:>8}: "), label_style),
                Span::styled(value, value_style),
            ]);
            let paragraph = Paragraph::new(line);
            if i < field_layout.len() {
                frame.render_widget(paragraph, field_layout[i]);
            }
        }

        // 错误信息
        if !self.error_message.is_empty() {
            let error = Paragraph::new(Span::styled(
                &self.error_message,
                Style::default().fg(theme.error),
            ));
            frame.render_widget(error, vertical[2]);
        }

        // 操作提示
        let help = format!("Tab 下一个 | Shift+Tab 上一个 | {} 保存 | {} 取消", i18n::FORM_SAVE, i18n::FORM_CANCEL);
        let help_paragraph = Paragraph::new(Span::styled(help, Style::default().fg(theme.dim)));
        frame.render_widget(help_paragraph, vertical[3]);
    }
}

/// 删除确认对话框
pub struct DeleteDialog;

impl DeleteDialog {
    pub fn render(frame: &mut Frame, area: Rect, theme: &Theme, conn_name: &str) {
        frame.render_widget(Clear, area);

        let dialog_width = 40.min(area.width);
        let dialog_height = 5.min(area.height);
        let x = (area.width.saturating_sub(dialog_width)) / 2;
        let y = (area.height.saturating_sub(dialog_height)) / 2;
        let dialog_area = Rect::new(x, y, dialog_width, dialog_height);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.warning))
            .title(format!(" {} ", i18n::FORM_DELETE_CONFIRM))
            .style(Style::default().bg(theme.bg));

        let inner = block.inner(dialog_area);
        frame.render_widget(block, dialog_area);

        let vertical = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
        ]).split(inner);

        let msg = Paragraph::new(Span::styled(
            format!("{}: {conn_name}?", i18n::FORM_DELETE_CONFIRM),
            Style::default().fg(theme.warning),
        ));
        frame.render_widget(msg, vertical[0]);

        let choices = Paragraph::new(Span::styled(
            format!("y={} / n={}", i18n::FORM_DELETE_YES, i18n::FORM_DELETE_NO),
            Style::default().fg(theme.dim),
        ));
        frame.render_widget(choices, vertical[1]);
    }
}
