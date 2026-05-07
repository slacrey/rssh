use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Layout},
    Terminal,
};
use std::io;

use crate::config::loader::save_config;
use crate::config::model::{AppConfig, AuthType};
use crate::config::validation;
use crate::cred;
use crate::ui::components::{Action, AppMode, FocusTarget};
use crate::ui::edit_form::{EditForm, DeleteDialog};
use crate::ui::layout;
use crate::ui::theme::Theme;

pub struct App {
    pub config: AppConfig,
    pub mode: AppMode,
    pub focus: FocusTarget,
    pub selected_index: usize,
    pub search_term: String,
    pub active_tags: Vec<String>,
    pub dark_theme: bool,
    pub should_quit: bool,
    pub edit_form: Option<EditForm>,
    pub status_message: Option<String>,
    pub needs_clear: bool,
}

impl App {
    pub fn new(config: AppConfig) -> Self {
        App {
            config,
            mode: AppMode::Normal,
            focus: FocusTarget::ConnectionList,
            selected_index: 0,
            search_term: String::new(),
            active_tags: Vec::new(),
            dark_theme: true,
            should_quit: false,
            edit_form: None,
            status_message: None,
            needs_clear: false,
        }
    }

    pub fn theme(&self) -> Theme {
        if self.dark_theme {
            Theme::dark()
        } else {
            Theme::light()
        }
    }

    /// 获取当前选中连接的名称
    pub fn selected_connection(&self) -> Option<String> {
        let filtered = self.filtered_connections();
        filtered.get(self.selected_index).map(|c| c.name.clone())
    }

    /// 获取当前选中连接的引用
    fn selected_conn(&self) -> Option<&crate::config::model::Connection> {
        self.filtered_connections().get(self.selected_index).copied()
    }

    /// 过滤后的连接列表
    fn filtered_connections(&self) -> Vec<&crate::config::model::Connection> {
        self.config
            .connections
            .iter()
            .filter(|c| {
                if !self.search_term.is_empty()
                    && !c.name.to_lowercase().contains(&self.search_term.to_lowercase())
                    && !c.host.to_lowercase().contains(&self.search_term.to_lowercase())
                {
                    return false;
                }
                if !self.active_tags.is_empty() {
                    let has_tag = self.active_tags.iter().any(|t| c.tags.contains(t));
                    if !has_tag {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> Action {
        match self.mode {
            AppMode::Searching => self.handle_search_key(key),
            AppMode::Editing => self.handle_edit_key(key),
            AppMode::Deleting => self.handle_delete_key(key),
            _ => {
                // 在普通模式下，任何按键清除状态消息
                self.status_message = None;
                self.handle_normal_key(key)
            }
        }
    }

    fn handle_normal_key(&mut self, key: crossterm::event::KeyEvent) -> Action {
        match key.code {
            KeyCode::Char('q') => Action::Quit,
            KeyCode::Char('j') | KeyCode::Down => Action::SelectNext,
            KeyCode::Char('k') | KeyCode::Up => Action::SelectPrev,
            KeyCode::Enter => Action::Connect,
            KeyCode::Char('n') => Action::NewConnection,
            KeyCode::Char('e') => Action::EditConnection,
            KeyCode::Char('d') => Action::DeleteConnection,
            KeyCode::Char('/') => Action::StartSearch,
            KeyCode::Char('t') => Action::StartTagFilter,
            _ => Action::None,
        }
    }

    fn handle_search_key(&mut self, key: crossterm::event::KeyEvent) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.search_term.clear();
                self.mode = AppMode::Normal;
                Action::None
            }
            KeyCode::Enter => {
                self.mode = AppMode::Normal;
                Action::None
            }
            KeyCode::Backspace => {
                self.search_term.pop();
                Action::None
            }
            KeyCode::Char(c) => {
                self.search_term.push(c);
                Action::None
            }
            _ => Action::None,
        }
    }

    fn handle_edit_key(&mut self, key: crossterm::event::KeyEvent) -> Action {
        let form = match &mut self.edit_form {
            Some(f) => f,
            None => return Action::None,
        };

        match key.code {
            KeyCode::Esc => {
                self.edit_form = None;
                self.mode = AppMode::Normal;
                Action::Cancel
            }
            KeyCode::Enter => {
                // 如果当前是 auth_type 字段，切换认证方式；否则提交
                if form.active_field == crate::ui::edit_form::Field::AuthType {
                    form.cycle_auth();
                    Action::None
                } else {
                    // 提交表单
                    Action::Submit
                }
            }
            KeyCode::Tab => {
                form.next_field();
                Action::None
            }
            KeyCode::BackTab => {
                form.prev_field();
                Action::None
            }
            KeyCode::Char(' ') => {
                if form.active_field == crate::ui::edit_form::Field::AuthType {
                    form.cycle_auth();
                }
                Action::None
            }
            KeyCode::Backspace => {
                form.handle_backspace();
                Action::None
            }
            KeyCode::Char(c) => {
                form.handle_char(c);
                Action::None
            }
            _ => Action::None,
        }
    }

    fn handle_delete_key(&mut self, key: crossterm::event::KeyEvent) -> Action {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => Action::Submit,
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.mode = AppMode::Normal;
                Action::Cancel
            }
            _ => Action::None,
        }
    }

    fn update(&mut self, action: Action) {
        let filtered_count = self.filtered_connections().len();
        match action {
            Action::Quit => self.should_quit = true,
            Action::SelectNext => {
                if self.selected_index + 1 < filtered_count {
                    self.selected_index += 1;
                }
            }
            Action::SelectPrev => {
                if self.selected_index > 0 {
                    self.selected_index -= 1;
                }
            }
            Action::StartSearch => {
                self.mode = AppMode::Searching;
                self.search_term.clear();
            }
            Action::StartTagFilter => {
                let all_tags = self.config.all_tags();
                if all_tags.is_empty() {
                    return;
                }
                if self.active_tags.is_empty() {
                    self.active_tags.push(all_tags[0].clone());
                } else {
                    let last = self.active_tags.last().unwrap().clone();
                    if let Some(pos) = all_tags.iter().position(|t| t == &last) {
                        if pos + 1 < all_tags.len() {
                            self.active_tags.clear();
                            self.active_tags.push(all_tags[pos + 1].clone());
                        } else {
                            self.active_tags.clear();
                        }
                    }
                }
                self.selected_index = 0;
            }
            Action::NewConnection => {
                self.edit_form = Some(EditForm::new());
                self.mode = AppMode::Editing;
                self.focus = FocusTarget::EditForm;
            }
            Action::EditConnection => {
                if let Some(conn) = self.selected_conn() {
                    let mut form = EditForm::from_connection(conn);
                    // Load password from credential store if password auth
                    if conn.auth_type == AuthType::Password {
                        if let Ok(stored_password) = cred::retrieve_password(&conn.name) {
                            form.password = stored_password;
                        }
                    }
                    self.edit_form = Some(form);
                    self.mode = AppMode::Editing;
                    self.focus = FocusTarget::EditForm;
                }
            }
            Action::DeleteConnection => {
                if self.selected_connection().is_some() {
                    self.mode = AppMode::Deleting;
                }
            }
            Action::Connect => {
                self.connect_selected();
            }
            Action::Submit => {
                if self.mode == AppMode::Editing {
                    self.submit_edit_form();
                } else if self.mode == AppMode::Deleting {
                    self.confirm_delete();
                }
            }
            Action::Cancel => {
                self.mode = AppMode::Normal;
                self.focus = FocusTarget::ConnectionList;
                self.edit_form = None;
            }
            _ => {}
        }
    }

    fn submit_edit_form(&mut self) {
        let form = match &self.edit_form {
            Some(f) => f,
            None => return,
        };

        // 转换并验证
        let conn = match form.to_connection() {
            Some(c) => c,
            None => {
                if let Some(f) = &mut self.edit_form {
                    f.error_message = "表单数据无效".to_string();
                }
                return;
            }
        };

        // 字段验证
        let existing_names: Vec<&str> = if form.is_new {
            self.config.connections.iter().map(|c| c.name.as_str()).collect()
        } else {
            self.config.connections.iter()
                .filter(|c| c.name != form.name)
                .map(|c| c.name.as_str())
                .collect()
        };
        let errors = validation::validate_connection(&conn, &existing_names);
        if !errors.is_empty() {
            let msg = errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ");
            if let Some(f) = &mut self.edit_form {
                f.error_message = msg;
            }
            return;
        }

        // 密码认证时存储密码到凭据存储
        let password_to_store = form.password.clone();
        if conn.auth_type == AuthType::Password && !password_to_store.is_empty() {
            if let Err(e) = cred::store_password(&conn.name, &password_to_store) {
                if let Some(f) = &mut self.edit_form {
                    f.error_message = format!("密码保存失败: {e}");
                }
                return;
            }
        }

        // 编辑已有连接时，如果名称变更则重命名凭据
        if !form.is_new {
            let old_name = form.name.clone();
            let new_name = conn.name.clone();
            if old_name != new_name {
                let _ = cred::rename_password(&old_name, &new_name);
            }
        }

        // 保存
        if form.is_new {
            self.config.connections.push(conn);
        } else {
            let old_name = form.name.clone();
            if let Some(existing) = self.config.find_connection_mut(&old_name) {
                *existing = conn;
            }
        }

        // 保存配置文件
        if let Err(e) = save_config(&self.config) {
            if let Some(f) = &mut self.edit_form {
                f.error_message = format!("保存失败: {e}");
            }
            return;
        }

        // 排序连接列表（按名称字母序）
        self.config.connections.sort_by(|a, b| a.name.cmp(&b.name));

        self.edit_form = None;
        self.mode = AppMode::Normal;
        self.focus = FocusTarget::ConnectionList;
    }

    fn confirm_delete(&mut self) {
        let conn_name = match self.selected_connection() {
            Some(n) => n,
            None => {
                self.mode = AppMode::Normal;
                return;
            }
        };

        // 删除凭据存储中的密码
        let _ = cred::delete_password(&conn_name);

        self.config.connections.retain(|c| c.name != conn_name);

        // 保存配置文件
        let _ = save_config(&self.config);

        // 调整选中索引
        let count = self.config.connections.len();
        if self.selected_index >= count && count > 0 {
            self.selected_index = count - 1;
        }

        self.mode = AppMode::Normal;
        self.focus = FocusTarget::ConnectionList;
    }

    fn connect_selected(&mut self) {
        // 获取选中连接的克隆（避免借用问题）
        let conn = match self.selected_conn() {
            Some(c) => c.clone(),
            None => return,
        };

        self.mode = AppMode::Connecting;
        self.status_message = Some(crate::i18n::STATUS_CONNECTING.to_string());

        // 恢复终端
        if let Err(e) = crate::ssh::connect::restore_terminal() {
            self.status_message = Some(format!("恢复终端失败: {e}"));
            self.mode = AppMode::Normal;
            return;
        }

        // 执行 SSH 连接（PTY 模式，支持文件传输）
        let result = crate::ssh::connect::connect_ssh_pty(&conn, &self.config);

        // 重新进入 TUI
        if let Err(e) = crate::ssh::connect::enter_tui_mode() {
            // 严重错误：终端无法恢复，直接退出
            eprintln!("重新进入 TUI 失败: {e}");
            self.should_quit = true;
            return;
        }

        match result {
            crate::ssh::connect::ConnectResult::Success => {
                self.status_message = Some(crate::i18n::STATUS_DISCONNECTED.to_string());
            }
            crate::ssh::connect::ConnectResult::Failed(err) => {
                self.status_message = Some(format!("{}\n{}", err.message(), err.suggestion()));
            }
        }
        self.mode = AppMode::Normal;
        self.needs_clear = true;
    }

    pub fn run(&mut self) -> io::Result<()> {
        // 设置终端
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        crossterm::execute!(stdout, EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;

        // 终端恢复守卫
        struct TerminalGuard;
        impl Drop for TerminalGuard {
            fn drop(&mut self) {
                let _ = disable_raw_mode();
                let _ = crossterm::execute!(io::stdout(), LeaveAlternateScreen);
            }
        }
        let _guard = TerminalGuard;

        // 主循环
        loop {
            // SSH 连接后清除屏幕
            if self.needs_clear {
                terminal.clear()?;
                self.needs_clear = false;
            }

            terminal.draw(|frame| self.draw(frame))?;

            if event::poll(std::time::Duration::from_millis(250))? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Press {
                        let action = self.handle_key(key);
                        self.update(action);
                    }
                }
            }

            if self.should_quit {
                break;
            }
        }

        Ok(())
    }

    fn draw(&self, frame: &mut ratatui::Frame) {
        let size = frame.area();
        let theme = self.theme();

        // 主布局：顶部搜索栏(3行) + 中部(双面板) + 底部快捷键(1行)
        let vertical = Layout::vertical([
            Constraint::Length(3), // 搜索栏
            Constraint::Min(10),  // 主内容
            Constraint::Length(1), // 快捷键栏
        ])
        .split(size);

        // 搜索栏
        let search_style = if self.mode == AppMode::Searching {
            ratatui::style::Style::default().fg(theme.border_focus)
        } else {
            ratatui::style::Style::default().fg(theme.border)
        };
        let search_text = if self.search_term.is_empty() && self.mode != AppMode::Searching {
            format!("{} (按 / 搜索)", crate::i18n::TITLE_SEARCH)
        } else {
            format!("{}: {}", crate::i18n::TITLE_SEARCH, self.search_term)
        };
        let search_widget = ratatui::widgets::Paragraph::new(search_text)
            .block(ratatui::widgets::Block::bordered().border_style(search_style));
        frame.render_widget(search_widget, vertical[0]);

        // 中部双面板
        let responsive_threshold = 80u16;
        let horizontal = if size.width < responsive_threshold {
            Layout::horizontal([Constraint::Percentage(100)])
                .split(vertical[1])
        } else {
            Layout::horizontal([
                Constraint::Percentage(40),
                Constraint::Percentage(60),
            ])
            .split(vertical[1])
        };

        // 连接列表
        let mut list_state = ratatui::widgets::ListState::default();
        list_state.select(Some(self.selected_index));
        layout::render_connection_list(
            frame,
            horizontal[0],
            &self.config,
            &mut list_state,
            &self.search_term,
            &self.active_tags,
            &theme,
        );

        // 详情面板（宽屏时）
        if size.width >= responsive_threshold && horizontal.len() > 1 {
            let selected = self.selected_connection();
            layout::render_detail_panel(
                frame,
                horizontal[1],
                &self.config,
                selected.as_deref(),
                &theme,
            );
        }

        // 快捷键栏（或状态消息）
        if let Some(ref msg) = self.status_message {
            let msg_text: &str = msg.as_ref();
            let msg_paragraph = ratatui::widgets::Paragraph::new(msg_text)
                .style(ratatui::style::Style::default().fg(theme.warning).bg(theme.bg));
            frame.render_widget(msg_paragraph, vertical[2]);
        } else {
            layout::render_help_bar(frame, vertical[2], &theme);
        }

        // 编辑表单 overlay
        if self.mode == AppMode::Editing {
            if let Some(form) = &self.edit_form {
                form.render(frame, size, &theme);
            }
        }

        // 删除确认对话框 overlay
        if self.mode == AppMode::Deleting {
            if let Some(conn_name) = self.selected_connection() {
                DeleteDialog::render(frame, size, &theme, &conn_name);
            }
        }
    }
}
