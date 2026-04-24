use ratatui::layout::Rect;

/// 组件行为结果
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    None,
    Quit,
    SelectNext,
    SelectPrev,
    Connect,
    NewConnection,
    EditConnection,
    DeleteConnection,
    StartSearch,
    StartTagFilter,
    Cancel,
    Submit,
}

/// 焦点目标
#[derive(Debug, Clone, PartialEq)]
pub enum FocusTarget {
    ConnectionList,
    DetailPanel,
    EditForm,
    SearchBar,
    TagFilter,
}

/// 应用模式
#[derive(Debug, Clone, PartialEq)]
pub enum AppMode {
    Normal,
    Searching,
    TagFiltering,
    Editing,
    Deleting,
    Connecting,
}
