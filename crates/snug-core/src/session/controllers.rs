//! UU 控制端分类与 UIA 表格解析。
//!
//! 从控制端名称和界面元素树提取信号；连接时序与会话生命周期由父模块管理。

// ---- UU 信号（UUSignals.cs） ----

/// 控制端设备类型（对应 C# `ControllerKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerKind {
    Phone,
    Tablet,
    Desktop,
    Unknown,
}

/// 按设备名猜设备类型（对应 C# `ControllerClassifier`）。
pub fn classify(device_name: &str) -> ControllerKind {
    if device_name.trim().is_empty() {
        return ControllerKind::Unknown;
    }
    let lower = device_name.to_lowercase();
    if lower.contains("ipad")
        || lower.contains("pad")
        || lower.contains("tablet")
        || lower.contains("平板")
    {
        return ControllerKind::Tablet;
    }
    if lower.contains("iphone")
        || lower.contains("phone")
        || lower.contains("android")
        || lower.contains("手机")
        || lower.contains("xiaomi")
        || lower.contains("huawei")
        || lower.contains("oppo")
        || lower.contains("vivo")
        || lower.contains("redmi")
        || lower.contains("oneplus")
        || lower.contains("pixel")
        || lower.contains("samsung")
    {
        return ControllerKind::Phone;
    }
    if lower.contains("mac")
        || lower.contains("windows")
        || lower.contains("pc")
        || lower.contains("desktop")
        || lower.contains("laptop")
        || lower.contains("电脑")
        || lower.contains("win")
    {
        return ControllerKind::Desktop;
    }
    ControllerKind::Unknown
}

/// 这次远程要不要开手机屏：没有任何控制端时默认开；有非桌面端就开（对应 C# `WantsPhoneScreen`）。
pub fn wants_phone_screen(controllers: &[String]) -> bool {
    controllers.is_empty()
        || controllers
            .iter()
            .any(|name| classify(name) != ControllerKind::Desktop)
}

/// 控制端列表（对应 C# `ControllerTable`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerTable {
    active_rows: usize,
    pub names: Vec<String>,
    /// 界面能不能读到这张表；`false` 表示"读不到"（而不是"没有控制端"）。
    pub readable: bool,
}

impl ControllerTable {
    /// 读不到（C# `Unreadable`）。
    pub fn unreadable() -> Self {
        Self {
            active_rows: 0,
            names: Vec::new(),
            readable: false,
        }
    }

    /// 已读到“本机被控中”控制表，但没有远程控制端（C# `Unrecognized`）。
    pub fn unrecognized() -> Self {
        Self {
            active_rows: 0,
            names: Vec::new(),
            readable: true,
        }
    }

    pub fn from_names(names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let names: Vec<String> = names.into_iter().map(Into::into).collect();
        Self {
            active_rows: names.len(),
            names,
            readable: true,
        }
    }

    pub fn single_named_controller(&self) -> Option<&str> {
        match self.names.as_slice() {
            [name] if self.readable && self.active_rows == 1 => Some(name),
            _ => None,
        }
    }
}

impl std::fmt::Display for ControllerTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.readable {
            return f.write_str("不可读");
        }
        if self.names.is_empty() {
            return f.write_str("[]");
        }
        write!(f, "[{}]", self.names.join(", "))
    }
}

// ---- UU 界面元素与"本机被控中"表格解析（ControllerTable.cs） ----

/// UIA 读出来的一棵元素树（对应 C# `UuElement`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UuElement {
    Text { text: String },
    Table { children: Vec<UuElement> },
    Row { children: Vec<UuElement> },
    Other { children: Vec<UuElement> },
}

impl UuElement {
    pub fn text_node(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn table_node(children: Vec<UuElement>) -> Self {
        Self::Table { children }
    }

    pub fn row_node(children: Vec<UuElement>) -> Self {
        Self::Row { children }
    }

    pub fn other_node(children: Vec<UuElement>) -> Self {
        Self::Other { children }
    }

    fn children(&self) -> &[UuElement] {
        match self {
            Self::Text { .. } => &[],
            Self::Table { children } | Self::Row { children } | Self::Other { children } => {
                children
            }
        }
    }

    /// 自己是一行就把自己算上，再递归子节点（对应 C# `Rows`）。
    fn rows(&self) -> Vec<&UuElement> {
        let mut result = Vec::new();
        if matches!(self, Self::Row { .. }) {
            result.push(self);
        }
        for child in self.children() {
            result.extend(child.rows());
        }
        result
    }

    /// 所有非空文本节点（对应 C# `Texts`）。
    fn texts(&self) -> Vec<&str> {
        let mut result = Vec::new();
        if let Self::Text { text } = self
            && !text.is_empty()
        {
            result.push(text.as_str());
        }
        for child in self.children() {
            result.extend(child.texts());
        }
        result
    }
}

/// "本机被控中"页面的标题文字。
pub const PAGE_TITLE: &str = "本机被控中";
/// 行里必须出现这个标记才算远程控制行。
pub const CONTROL_MARK: &str = "远程控制";
/// 时长列的前缀。
pub const DURATION_PREFIX: &str = "连接时长";

/// 从 UIA 树里解析控制端（对应 C# `ControllerTableParser`）。
///
/// 只认"本机被控中"标题下面直接挂着的那张表，且行里必须出现"远程控制"，
/// 避免设置页的文字被当成控制端。
pub struct ControllerTableParser;

impl ControllerTableParser {
    pub fn parse_windows(windows: &[UuElement]) -> ControllerTable {
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut found_controlled_table = false;
        for window in windows {
            for table in local_tables(window) {
                found_controlled_table = true;
                for row in table.rows() {
                    rows.push(row.texts().into_iter().map(str::to_string).collect());
                }
            }
        }
        if found_controlled_table {
            Self::parse_rows(rows)
        } else {
            // A readable settings window says nothing about a hidden controlled page.
            ControllerTable::unreadable()
        }
    }

    pub fn parse_rows(rows: impl IntoIterator<Item = Vec<String>>) -> ControllerTable {
        let mut names: Vec<String> = Vec::new();
        let mut active_rows = 0;
        for texts in rows {
            if !texts.iter().any(|text| text == CONTROL_MARK) {
                continue;
            }
            active_rows += 1;
            // 控制端名字：第一个非空、不是"远程控制"、也不是"连接时长 …"的文本。
            let Some(name) = texts.iter().find(|text| {
                !text.trim().is_empty()
                    && *text != CONTROL_MARK
                    && !text.starts_with(DURATION_PREFIX)
            }) else {
                continue;
            };
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        if !names.is_empty() {
            ControllerTable {
                active_rows,
                names,
                readable: true,
            }
        } else if active_rows > 0 {
            // A marked remote row with a missing name cannot establish that everyone left.
            ControllerTable::unreadable()
        } else {
            ControllerTable::unrecognized()
        }
    }
}

fn local_tables(element: &UuElement) -> Vec<&UuElement> {
    let mut result = Vec::new();
    let has_header = element
        .children()
        .iter()
        .any(|child| matches!(child, UuElement::Text { text } if text == PAGE_TITLE));
    if has_header {
        for child in element.children() {
            if matches!(child, UuElement::Table { .. }) {
                result.push(child);
            }
        }
    }
    for child in element.children() {
        result.extend(local_tables(child));
    }
    result
}
