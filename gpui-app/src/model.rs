use crate::i18n::Lang;
use crate::ui::Palette;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Workspace,
    Log,
    Properties,
    Update,
    Commit,
    Stash,
    Blame,
    Settings,
    Checkout,
}

impl Page {
    pub fn toolbar_pages() -> [Page; 7] {
        [
            Page::Workspace,
            Page::Log,
            Page::Properties,
            Page::Update,
            Page::Commit,
            Page::Stash,
            Page::Blame,
        ]
    }

    pub fn title(self, lang: Lang) -> &'static str {
        match self {
            Page::Workspace => lang.pick("工作区", "Workspace"),
            Page::Log => lang.pick("日志", "Log"),
            Page::Properties => lang.pick("属性", "Properties"),
            Page::Update => lang.pick("更新", "Update"),
            Page::Commit => lang.pick("提交", "Commit"),
            Page::Stash => lang.pick("暂存", "Stash"),
            Page::Blame => lang.pick("追溯", "Blame"),
            Page::Settings => lang.pick("设置", "Settings"),
            Page::Checkout => lang.pick("检出", "Checkout"),
        }
    }

    pub fn icon(self) -> gpui_kit::component::IconName {
        use gpui_kit::component::IconName;
        match self {
            Page::Workspace => IconName::FolderOpen,
            Page::Log => IconName::FileText,
            Page::Properties => IconName::Inspector,
            Page::Update => IconName::ArrowDown,
            Page::Commit => IconName::ArrowUp,
            Page::Stash => IconName::Inbox,
            Page::Blame => IconName::User,
            Page::Settings => IconName::Settings,
            Page::Checkout => IconName::FolderClosed,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatusFilter {
    All,
    Modified,
    Added,
    Conflicted,
    Missing,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct StashEntry {
    pub id: String,
    pub file: String,
    pub message: String,
    pub created: String,
    pub applied: bool,
}

pub fn is_changed(status: &svn_core::SvnStatus) -> bool {
    !matches!(status.status_code.as_str(), "normal" | "none" | "")
        || matches!(status.prop_status.as_str(), "modified" | "conflicted")
}

/// A node can be committed when it already has a scheduled change. Unversioned
/// and conflicted nodes must be added/resolved first.
pub fn is_committable(status: &svn_core::SvnStatus) -> bool {
    matches!(
        status.status_code.as_str(),
        "modified" | "added" | "deleted" | "replaced"
    ) || status.prop_status == "modified"
}

pub fn is_conflicted(status: &svn_core::SvnStatus) -> bool {
    status.status_code == "conflicted"
        || status.prop_status == "conflicted"
        || status.tree_conflicted
        || status.text_conflicted
}

pub fn changed_count(files: &[svn_core::SvnStatus]) -> usize {
    files.iter().filter(|file| is_changed(file)).count()
}

pub fn unversioned_count(files: &[svn_core::SvnStatus]) -> usize {
    files
        .iter()
        .filter(|file| file.status_code == "unversioned")
        .count()
}

pub fn conflicted_count(files: &[svn_core::SvnStatus]) -> usize {
    let mut paths: Vec<&str> = files
        .iter()
        .filter(|file| is_conflicted(file))
        .map(|file| file.path.as_str())
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths.len()
}

pub fn missing_count(files: &[svn_core::SvnStatus]) -> usize {
    files
        .iter()
        .filter(|file| file.status_code == "missing")
        .count()
}

pub fn filter_files<'a>(
    files: &'a [svn_core::SvnStatus],
    filter: StatusFilter,
    query: &str,
) -> Vec<&'a svn_core::SvnStatus> {
    let needle = query.trim().to_lowercase();
    files
        .iter()
        .filter(|file| match filter {
            StatusFilter::All => true,
            StatusFilter::Modified => {
                matches!(
                    file.status_code.as_str(),
                    "modified" | "added" | "deleted" | "replaced"
                ) || file.prop_status == "modified"
            }
            StatusFilter::Added => file.status_code == "unversioned",
            StatusFilter::Conflicted => is_conflicted(file),
            StatusFilter::Missing => file.status_code == "missing",
        })
        .filter(|file| needle.is_empty() || file.path.to_lowercase().contains(&needle))
        .collect()
}

pub fn status_label(code: &str, lang: Lang) -> &'static str {
    match code {
        "modified" => lang.pick("修改", "M"),
        "added" => lang.pick("新增", "A"),
        "deleted" => lang.pick("删除", "D"),
        "replaced" => lang.pick("替换", "R"),
        "unversioned" => lang.pick("未纳管", "?"),
        "missing" => lang.pick("缺失", "!"),
        "conflicted" => lang.pick("冲突", "C"),
        "ignored" => lang.pick("忽略", "I"),
        "external" => lang.pick("外部", "X"),
        "incomplete" => lang.pick("不完整", "~"),
        "obstructed" => lang.pick("阻塞", "B"),
        "normal" => lang.pick("正常", " "),
        _ => lang.pick("其他", "?"),
    }
}

pub fn status_colors(code: &str, p: &Palette) -> (gpui_kit::Rgba, gpui_kit::Rgba) {
    match code {
        "modified" => (p.status_modified_bg, p.status_modified_fg),
        "added" | "unversioned" => (p.status_added_bg, p.status_added_fg),
        "deleted" | "missing" | "conflicted" => (p.status_error_bg, p.status_error_fg),
        "replaced" => (p.status_unversioned_bg, p.status_unversioned_fg),
        "normal" | "" | "none" => (p.surface_container, p.muted),
        _ => (p.surface_container_high, p.on_surface_variant),
    }
}

pub fn workspace_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_string())
}

pub fn format_log_date(raw: &str) -> String {
    // SVN emits ISO-8601 with sub-second precision, e.g. 2024-05-01T12:30:00.000000Z
    raw.replace('T', " ")
        .replace('Z', "")
        .chars()
        .take(19)
        .collect()
}
