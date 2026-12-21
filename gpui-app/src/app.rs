use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::date_picker::{DatePickerEvent, DatePickerState};
use gpui_kit::component::diff::{
    DiffConflictResolution, DiffEvent, DiffFile, DiffMode, DiffParseOptions, DiffState,
};
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::component::{
    button::Button, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, Theme,
    ThemeMode,
};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use crate::config::Config;
use crate::conflict::{has_conflict_markers, ConflictSide, ConflictState, TextStrategy};
use crate::connection::{ConnectionKind, ConnectionPrompt, RetryAction};
use crate::i18n::Lang;
use crate::model::{
    self, changed_count, conflicted_count, missing_count, unversioned_count, Page, StashEntry,
    StatusFilter,
};
use crate::remote::{ancestor_paths, path_under_root, RemoteBrowse, ROOT};
use crate::svn_bridge;
use crate::ui::{palette, Palette};
use crate::views;

/// 顶栏高度，同时是 macOS 红绿灯垂直居中的依据（见 `main.rs` 的 `traffic_light_position`）。
pub const TOOLBAR_HEIGHT: Pixels = px(56.);

/// 品牌区与窗口按钮之间的额外间距：TitleBar 的左留白按按钮尺寸取整（macOS 红绿灯占到 77pt），
/// 直接接着排 logo 会贴得太紧，故在品牌框内左侧再留出一段。
const BRAND_LEADING_GAP: f32 = 12.;

gpui_kit::actions!(
    gpuisvn,
    [
        PrevConflictBlock,
        NextConflictBlock,
        ToggleConflictEditor,
        ApplyConflict
    ]
);

// 系统菜单项对应的 action，只在 macOS 菜单栏里使用（见 `menu.rs`）。
#[cfg(target_os = "macos")]
gpui_kit::actions!(
    gpuisvn,
    [
        OpenSettings,
        QuitApp,
        HideApp,
        HideOtherApps,
        MinimizeWindow,
        ZoomWindow,
        ToggleFullScreen
    ]
);

/// 主题偏好对应的窗口外观：`auto` 返回 `None`，让系统继续控制浅色/深色。
pub fn theme_appearance_preference(theme: &str) -> Option<WindowAppearance> {
    match theme.to_ascii_lowercase().as_str() {
        "light" => Some(WindowAppearance::Light),
        "dark" => Some(WindowAppearance::Dark),
        _ => None,
    }
}

/// 把持久化的主题偏好解析为实际主题，`auto` 时采用当前系统外观。
pub fn resolve_theme_mode(theme: &str, appearance: WindowAppearance) -> ThemeMode {
    match theme.to_ascii_lowercase().as_str() {
        "light" => ThemeMode::Light,
        "dark" => ThemeMode::Dark,
        _ => ThemeMode::from(appearance),
    }
}

pub struct AppView {
    pub cfg: Config,
    pub page: Page,

    pub current_path: Option<String>,
    pub info: Option<svn_core::SvnInfo>,
    pub statuses: Vec<svn_core::SvnStatus>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,

    pub filter: StatusFilter,
    pub selected_file: Option<String>,
    pub diff: Option<svn_core::svn::DiffDisplay>,
    /// 选中文件的预览类型："text" / "directory" / "image" / "binary"，随 diff 一起更新。
    pub preview_kind: Option<&'static str>,
    /// 图片预览的已解码字节，直接构造 gpui 图片资源渲染。
    pub preview_image: Option<Arc<Image>>,
    /// 本地文件是否存在、可用系统方式打开。
    pub preview_can_open: bool,
    pub diff_scroll: UniformListScrollHandle,
    /// 回退虚拟列表的横向滚动句柄（Diff 组件自带横向滚动）。
    pub diff_h_scroll: ScrollHandle,
    /// 工作区/提交/属性三个文件列表的滚动条句柄（uniform_list 不自绘滚动条）。
    pub workspace_scroll: UniformListScrollHandle,
    pub commit_scroll: UniformListScrollHandle,
    pub prop_scroll: UniformListScrollHandle,
    pub diff_loading: bool,
    /// 正在计算的 diff 对应哪个文件，代次校验用：晚到的旧结果不得覆盖新选择。
    pub diff_request: Option<String>,
    /// 仍在运行的 `svn diff` 的中止句柄，切换文件/点取消时可立即终止。
    pub diff_task: Option<tokio::task::AbortHandle>,
    /// Diff 组件视图状态；`None` 表示回退旧虚拟列表。
    pub diff_state: Option<Entity<DiffState>>,
    /// Diff 视图的模式：`false` 行内，`true` 并排。
    pub diff_split: bool,
    pub conflict: ConflictState,
    pub conflict_editor: Entity<TextareaState>,
    pub conflict_scroll: ScrollHandle,
    /// 文本冲突的 Diff 视图（组件内逐块解决）；`None` 用旧块卡片。
    pub conflict_diff_state: Option<Entity<DiffState>>,
    pub prompt: Option<ConnectionPrompt>,
    pub pending_retry: Option<RetryAction>,
    /// 撤销前影响范围确认浮层（对应旧版 RevertImpactTree）。
    pub revert_review: Option<RevertReview>,
    /// 工作区批量多选的选中集合。
    pub selected_files: HashSet<String>,
    /// 破坏性批量操作（删除未纳管）的统一确认浮层。
    pub confirm: Option<PendingConfirm>,
    /// 属性页文件操作（还原/取消加入/移动/重定位）的输入浮层。
    pub file_op: Option<FileOpDialog>,
    /// 分支/标签创建浮层（svn copy + 可选切换）。
    pub branch_dialog: Option<BranchDialog>,
    /// SVN→Git 迁移向导浮层（六步：来源 → 作者 → 布局 → 预检 → 进度 → 结果）。
    pub migrate_wizard: Option<crate::migrate::Wizard>,
    /// 迁移任务的协作式停止标志：置位后驱动层在当前批次边界收尾并出报告。
    migrate_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// svn switch 切换分支浮层。
    pub switch_dialog: Option<SwitchDialog>,
    /// 合并浮层（预览 → 应用到工作副本）。
    pub merge_dialog: Option<MergeDialog>,
    /// 标准布局分支选择浮层，点选后回填 Switch/Merge 的 URL 输入框。
    pub branch_picker: Option<BranchPicker>,
    /// 侧边栏分组名与工作副本显示名的输入浮层。
    pub name_prompt: Option<NamePrompt>,
    /// 正在运行的可取消任务（检出/更新/提交）。
    pub task: Option<RunningTask>,
    /// 检出失败的结果态，留在检出页内联展示，不随顶部横幅消失。
    pub checkout_error: Option<String>,
    /// 侧边栏搜索：匹配显示名与工作副本完整路径。
    pub sidebar_search: Entity<InputState>,
    pub auth_username: Entity<InputState>,
    pub auth_password: Entity<InputState>,
    pub file_search: Entity<InputState>,

    pub commit_message: Entity<TextareaState>,
    pub commit_selected: HashSet<String>,
    /// 提交树中展开的目录；勾选集合仍是文件级，折叠不影响计数。
    pub commit_expanded: HashSet<String>,
    pub commit_search: Entity<InputState>,

    pub logs: Vec<svn_core::SvnLogEntry>,
    /// 日志各批次出现过的提交说明（去重、最新优先），供提交页复用。
    pub recent_messages: Vec<String>,
    pub log_loading: bool,
    pub log_keyword: Entity<InputState>,
    pub log_author: Entity<InputState>,
    pub log_date_from: Entity<DatePickerState>,
    pub log_date_to: Entity<DatePickerState>,
    pub log_selected: Option<usize>,
    /// Index of the page currently on screen. Every page is read on demand.
    pub log_page: usize,
    /// Revision cursor each page starts from; the index is the page number.
    pub log_page_anchors: Vec<Option<u64>>,
    /// True while the repository may still hold revisions after the current page.
    pub log_has_more: bool,
    /// Rows read per page; chosen by the user, see [`LOG_PAGE_SIZES`].
    pub log_rows_per_page: usize,
    /// Scroll position of the commit list, so long pages can be scrolled.
    pub log_scroll: ScrollHandle,
    /// Widths of the commit list / detail split, driven by its drag handle.
    pub log_split: Entity<ResizableState>,
    /// Cleared until the split has been given its default one-third width once.
    pub log_split_ready: Rc<Cell<bool>>,
    /// Text diff of the changed path picked inside the selected revision.
    pub log_diff: Option<svn_core::svn::DiffDisplay>,
    pub log_diff_loading: bool,
    pub log_diff_error: Option<String>,
    /// Revision and repository path of the preview in flight, so a late reply
    /// for a path the user already left does not overwrite the newer one.
    pub log_diff_request: Option<(u64, String)>,
    /// 日志面板中仍在运行的 diff 的中止句柄。
    pub log_diff_task: Option<tokio::task::AbortHandle>,
    pub log_diff_scroll: UniformListScrollHandle,
    /// 日志页回退虚拟列表的横向滚动句柄。
    pub log_diff_h_scroll: ScrollHandle,
    /// 日志 diff 的 Diff 组件视图状态；`None` 表示回退旧虚拟列表。
    pub log_diff_state: Option<Entity<DiffState>>,
    /// 日志 Diff 视图的模式：`false` 行内，`true` 并排。
    pub log_diff_split: bool,
    /// 日志页变更路径若为图片，这里存解码后的图片资源，与更新页一致。
    pub log_diff_image: Option<Arc<Image>>,
    /// 日志页选中路径是二进制（或目录）：不做文本差异，只给提示。
    pub log_diff_binary: bool,
    /// Heights of the revision detail / diff split inside the right pane.
    pub log_detail_split: Entity<ResizableState>,
    /// Cleared until the detail split has been given its default height once.
    pub log_detail_split_ready: Rc<Cell<bool>>,

    pub incoming: Option<svn_core::svn::IncomingState>,
    pub update_result: Option<svn_core::svn::UpdateResult>,
    pub update_loading: bool,
    /// 待更新版本列表的滚动条句柄（uniform_list 不自绘滚动条）。
    pub update_incoming_scroll: UniformListScrollHandle,
    /// 待更新列表里选中的版本下标，选中后右栏列出它的变更路径。
    pub incoming_selected: Option<usize>,
    /// 右栏上方清单当前显示「待更新版本的路径」还是「更新结果」。
    pub update_files_tab: UpdateFilesTab,
    /// 更新页选中的一条差异（版本路径或更新结果文件）。
    pub update_diff: Option<svn_core::svn::DiffDisplay>,
    pub update_diff_loading: bool,
    pub update_diff_error: Option<String>,
    /// 更新页变更文件是图片时的预览。
    pub update_diff_image: Option<Arc<Image>>,
    /// 更新页差异目标是二进制文件，不做文本比对。
    pub update_diff_binary: bool,
    /// 当前差异的目标，兼任列表高亮与迟到结果的代次校验。
    pub update_diff_request: Option<UpdateDiffRequest>,
    /// 更新页仍在运行的 `svn diff` 的中止句柄。
    pub update_diff_task: Option<tokio::task::AbortHandle>,
    pub update_diff_scroll: UniformListScrollHandle,
    /// 更新页回退虚拟列表的横向滚动句柄。
    pub update_diff_h_scroll: ScrollHandle,
    /// 更新页 diff 的 Diff 组件视图状态；`None` 表示回退旧虚拟列表。
    pub update_diff_state: Option<Entity<DiffState>>,
    /// 更新页 Diff 视图的模式：`false` 行内，`true` 并排。
    pub update_diff_split: bool,
    /// Heights of the changed-files / diff split inside the right pane.
    pub update_detail_split: Entity<ResizableState>,
    /// Cleared until the update split has been given its default height once.
    pub update_detail_split_ready: Rc<Cell<bool>>,

    pub checkout_url: Entity<InputState>,
    pub checkout_path: Entity<InputState>,
    /// 检出前的远端仓库浏览浮层。
    pub remote_browse: Option<RemoteBrowse>,
    /// 浏览会话代次，用于丢弃上一次浮层的迟到响应。
    pub remote_browse_generation: usize,
    /// 浏览浮层的回填目标（检出或 Switch）。
    pub remote_browse_target: RemoteBrowseTarget,
    /// 打开浏览时的种子地址，供失败重试重新解析仓库根。
    pub remote_browse_seed: String,

    pub settings_svn_path: Entity<InputState>,
    pub settings_filter_rules: Entity<TextareaState>,
    pub settings_proxy_host: Entity<InputState>,
    pub settings_proxy_port: Entity<InputState>,
    pub settings_proxy_username: Entity<InputState>,
    pub settings_proxy_password: Entity<InputState>,
    pub settings_proxy_exceptions: Entity<InputState>,
    pub settings_editor_command: Entity<InputState>,
    pub settings_diff_tool_path: Entity<InputState>,
    /// 手动代理密码只缓存在内存，磁盘上由系统机密存储保管。
    pub(crate) proxy_password: String,
    /// 最近一次读取到的系统代理，仅用于设置页展示。
    pub proxy_detected: Option<svn_core::svn::SystemProxy>,
    pub runtime: Option<svn_core::svn::SvnRuntimeInfo>,
    /// 启动探测成功后需要恢复上次工作副本，仅消费一次。
    pub startup_restore_pending: bool,
    pub svn_setup_needed: bool,
    pub svn_setup_error: Option<String>,

    pub prop_search: Entity<InputState>,
    pub prop_name_input: Entity<InputState>,
    pub prop_value_input: Entity<TextareaState>,
    pub prop_results: Vec<svn_core::svn::WorkspaceChild>,
    pub prop_selected: Option<svn_core::svn::PropertyDetails>,
    pub prop_selected_file: Option<String>,

    pub blame_file: Entity<InputState>,
    pub blame_lines: Vec<svn_core::svn::BlameLine>,
    pub blame_loading: bool,

    pub stashes: Vec<StashEntry>,
    pub unversioned_stashes: Vec<crate::stash::UnversionedStash>,
    /// 应用更新检查状态机（GitHub Releases，对应旧版 useUpdateCheck）。
    pub update_state: crate::update::UpdateState,
    /// 检查到的新版本号（去掉 v 前缀）。
    pub update_latest: Option<String>,
    /// 新版本发布页地址，检查成功后指向具体 Release。
    pub update_release_url: String,
}

impl AppView {
    pub fn new(cfg: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Refill the session credential table from the OS secret store before
        // the first refresh so saved HTTP(S) logins do not prompt again.
        if let Err(error) = svn_core::svn::keychain::init(&crate::config::app_data_dir()) {
            eprintln!("[gpuisvn] credential store unavailable: {error}");
        }
        // 语言相关的占位符统一由 sync_placeholders 写入，切换语言时才会跟着刷新。
        let placeholder_search = cx.new(|cx| InputState::new(window, cx));
        let commit_message = cx.new(|cx| TextareaState::new(window, cx));
        let conflict_editor = cx.new(|cx| TextareaState::new(window, cx));
        let auth_username = cx.new(|cx| InputState::new(window, cx));
        let auth_password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let commit_search = cx.new(|cx| InputState::new(window, cx));
        let log_keyword = cx.new(|cx| InputState::new(window, cx));
        let log_author = cx.new(|cx| InputState::new(window, cx));
        let log_date_from = cx.new(|cx| DatePickerState::new(window, cx).date_format("%Y-%m-%d"));
        let log_date_to = cx.new(|cx| DatePickerState::new(window, cx).date_format("%Y-%m-%d"));
        // Open the log page on the past month instead of the whole history.
        let (default_from, default_to) = default_log_date_range();
        log_date_from.update(cx, |state, cx| state.set_date(default_from, window, cx));
        log_date_to.update(cx, |state, cx| state.set_date(default_to, window, cx));
        let checkout_url =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/svn/repo"));
        let checkout_path =
            cx.new(|cx| InputState::new(window, cx).placeholder("/Users/you/Projects/checkout"));
        let settings_svn_path = cx.new(|cx| InputState::new(window, cx));
        let settings_filter_rules = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(".gitignore\n*.log\n**/node_modules")
        });
        let settings_proxy_host = cx.new(|cx| InputState::new(window, cx).placeholder("127.0.0.1"));
        let settings_proxy_port = cx.new(|cx| InputState::new(window, cx).placeholder("8080"));
        let settings_proxy_username = cx.new(|cx| InputState::new(window, cx));
        let settings_proxy_password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let settings_proxy_exceptions = cx.new(|cx| {
            InputState::new(window, cx).placeholder("localhost,127.0.0.1,*.corp.example")
        });
        let settings_editor_command =
            cx.new(|cx| InputState::new(window, cx).placeholder("code --reuse-window"));
        let settings_diff_tool_path = cx.new(|cx| InputState::new(window, cx));
        let prop_search = cx.new(|cx| InputState::new(window, cx));
        let prop_name_input = cx.new(|cx| InputState::new(window, cx));
        let prop_value_input = cx.new(|cx| TextareaState::new(window, cx));
        let blame_file = cx.new(|cx| InputState::new(window, cx));
        let sidebar_search = cx.new(|cx| InputState::new(window, cx));

        settings_svn_path.update(cx, |state, cx| {
            state.set_value(cfg.svn_executable.clone(), window, cx);
        });
        settings_filter_rules.update(cx, |state, cx| {
            state.set_value(cfg.filter_rules.clone(), window, cx);
        });
        settings_proxy_host.update(cx, |state, cx| {
            state.set_value(cfg.proxy_host.clone(), window, cx);
        });
        settings_proxy_port.update(cx, |state, cx| {
            state.set_value(cfg.proxy_port.clone(), window, cx);
        });
        settings_proxy_username.update(cx, |state, cx| {
            state.set_value(cfg.proxy_username.clone(), window, cx);
        });
        settings_proxy_exceptions.update(cx, |state, cx| {
            state.set_value(cfg.proxy_exceptions.clone(), window, cx);
        });
        settings_editor_command.update(cx, |state, cx| {
            state.set_value(cfg.editor_command.clone(), window, cx);
        });
        settings_diff_tool_path.update(cx, |state, cx| {
            state.set_value(cfg.diff_tool_path.clone(), window, cx);
        });
        let proxy_password = load_proxy_password(&cfg);

        let mut this = Self {
            page: Page::Workspace,
            current_path: cfg.last_workspace.clone(),
            info: None,
            statuses: Vec::new(),
            loading: false,
            busy: false,
            error: None,
            notice: None,
            filter: StatusFilter::All,
            selected_file: None,
            diff: None,
            preview_kind: None,
            preview_image: None,
            preview_can_open: false,
            diff_scroll: UniformListScrollHandle::new(),
            diff_h_scroll: ScrollHandle::new(),
            workspace_scroll: UniformListScrollHandle::new(),
            commit_scroll: UniformListScrollHandle::new(),
            prop_scroll: UniformListScrollHandle::new(),
            diff_loading: false,
            diff_request: None,
            diff_task: None,
            diff_state: None,
            diff_split: false,
            conflict: ConflictState::default(),
            conflict_editor,
            conflict_scroll: ScrollHandle::new(),
            conflict_diff_state: None,
            prompt: None,
            pending_retry: None,
            revert_review: None,
            selected_files: HashSet::new(),
            confirm: None,
            file_op: None,
            branch_dialog: None,
            migrate_wizard: None,
            migrate_cancel: None,
            switch_dialog: None,
            merge_dialog: None,
            branch_picker: None,
            name_prompt: None,
            task: None,
            checkout_error: None,
            sidebar_search,
            auth_username,
            auth_password,
            file_search: placeholder_search,
            commit_message,
            commit_selected: HashSet::new(),
            commit_expanded: HashSet::new(),
            commit_search,
            logs: Vec::new(),
            recent_messages: Vec::new(),
            log_loading: false,
            log_keyword,
            log_author,
            log_date_from,
            log_date_to,
            log_selected: None,
            log_page: 0,
            log_page_anchors: vec![None],
            log_has_more: true,
            log_rows_per_page: normalize_log_page_size(cfg.log_page_size),
            log_scroll: ScrollHandle::new(),
            log_split: cx.new(|_| ResizableState::default()),
            log_split_ready: Rc::new(Cell::new(false)),
            log_diff: None,
            log_diff_loading: false,
            log_diff_error: None,
            log_diff_request: None,
            log_diff_task: None,
            log_diff_scroll: UniformListScrollHandle::new(),
            log_diff_h_scroll: ScrollHandle::new(),
            log_diff_state: None,
            log_diff_split: false,
            log_diff_image: None,
            log_diff_binary: false,
            log_detail_split: cx.new(|_| ResizableState::default()),
            log_detail_split_ready: Rc::new(Cell::new(false)),
            incoming: None,
            update_result: None,
            update_loading: false,
            update_incoming_scroll: UniformListScrollHandle::new(),
            incoming_selected: None,
            update_files_tab: UpdateFilesTab::Incoming,
            update_diff: None,
            update_diff_loading: false,
            update_diff_error: None,
            update_diff_request: None,
            update_diff_task: None,
            update_diff_scroll: UniformListScrollHandle::new(),
            update_diff_h_scroll: ScrollHandle::new(),
            update_diff_state: None,
            update_diff_split: false,
            update_diff_image: None,
            update_diff_binary: false,
            update_detail_split: cx.new(|_| ResizableState::default()),
            update_detail_split_ready: Rc::new(Cell::new(false)),
            checkout_url,
            checkout_path,
            remote_browse: None,
            remote_browse_generation: 0,
            remote_browse_target: RemoteBrowseTarget::default(),
            remote_browse_seed: String::new(),
            settings_svn_path,
            settings_filter_rules,
            settings_proxy_host,
            settings_proxy_port,
            settings_proxy_username,
            settings_proxy_password,
            settings_proxy_exceptions,
            settings_editor_command,
            settings_diff_tool_path,
            proxy_password,
            proxy_detected: None,
            runtime: None,
            startup_restore_pending: false,
            svn_setup_needed: false,
            svn_setup_error: None,
            prop_search,
            prop_name_input,
            prop_value_input,
            prop_results: Vec::new(),
            prop_selected: None,
            prop_selected_file: None,
            blame_file,
            blame_lines: Vec::new(),
            blame_loading: false,
            stashes: crate::stash::load_stashes(),
            unversioned_stashes: crate::stash::load_unversioned_stashes(),
            update_state: crate::update::UpdateState::Idle,
            update_latest: None,
            update_release_url: crate::update::RELEASES_PAGE.to_string(),
            cfg,
        };
        this.sync_placeholders(window, cx);

        // 用持久化配置与系统机密存储中的密码初始化代理，随后所有 SVN
        // 网络命令都会带上对应参数。
        let _ = this.apply_proxy_settings();
        if this.cfg.proxy_mode == "auto" {
            this.refresh_proxy_detection(cx);
        }

        cx.subscribe(&this.commit_message, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        // 侧边栏搜索按输入即时过滤，不等回车。
        cx.subscribe(&this.sidebar_search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.subscribe(&this.conflict_editor, |this, _, _: &InputEvent, cx| {
            if this.conflict.free_edit {
                cx.notify();
            }
        })
        .detach();
        // Enter inside a log filter runs the query.
        for input in [this.log_keyword.clone(), this.log_author.clone()] {
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.load_logs(cx);
                }
            })
            .detach();
        }
        // Picking a day in either date picker re-runs the query.
        for picker in [this.log_date_from.clone(), this.log_date_to.clone()] {
            cx.subscribe(&picker, |this, _, event: &DatePickerEvent, cx| {
                if matches!(event, DatePickerEvent::Change(_)) {
                    this.load_logs(cx);
                }
            })
            .detach();
        }

        // Dragging the log divider resizes the list; redraw as its widths change.
        cx.observe(&this.log_split, |_, _, cx| cx.notify()).detach();
        cx.observe(&this.log_detail_split, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&this.update_detail_split, |_, _, cx| cx.notify())
            .detach();

        // 跟随系统时，操作系统切换浅色/深色后自动同步主题。
        cx.observe_window_appearance(window, |this, window, cx| {
            if !this.cfg.theme.eq_ignore_ascii_case("auto") {
                return;
            }
            Theme::change(ThemeMode::from(window.appearance()), None, cx);
            cx.notify();
        })
        .detach();

        let exceptions = this.cfg.security_exceptions.clone();
        for exception in exceptions {
            let _ = svn_core::svn::configure_server_security(
                &exception.server,
                exception.legacy_tls,
                exception.trust_certificate,
                &crate::config::app_data_dir(),
            );
        }

        // Probe the SVN runtime first; the workspace restore is deferred to
        // apply_svn_executable so commands never race the bare "svn" default.
        this.startup_restore_pending = this.current_path.is_some();
        this.apply_svn_executable(None, cx);
        // 启动后台检查一次 GitHub 更新；离线或限流不打扰，仅设置页可见失败。
        this.check_for_updates(window, cx);

        // Development-only smoke test hooks; inert unless GPUISVN_DEBUG is set.
        if std::env::var_os("GPUISVN_DEBUG").is_some() {
            if let Ok(page) = std::env::var("GPUISVN_DEBUG_PAGE") {
                let page = match page.as_str() {
                    "log" => Page::Log,
                    "properties" => Page::Properties,
                    "update" => Page::Update,
                    "commit" => Page::Commit,
                    "stash" => Page::Stash,
                    "blame" => Page::Blame,
                    "settings" => Page::Settings,
                    "checkout" => Page::Checkout,
                    _ => Page::Workspace,
                };
                this.set_page(page, cx);
            }
        }

        if std::env::var_os("GPUISVN_DEBUG_SETUP").is_some() {
            this.svn_setup_needed = true;
            this.svn_setup_error = Some("模拟：未找到 SVN 可执行文件".into());
        }

        // 截图用：直接灌入假目录树，跳过真实的 svn list。
        if let Ok(root) = std::env::var("GPUISVN_DEBUG_BROWSE") {
            let entry = |name: &str, directory: bool| svn_core::svn::RemoteEntry {
                name: name.to_string(),
                directory,
                revision: 128,
            };
            this.remote_browse_generation += 1;
            let mut browse = RemoteBrowse::begin(this.remote_browse_generation);
            browse.loading.clear();
            browse.root = root;
            browse.selected = Some("trunk".to_string());
            browse.expanded.insert("trunk".to_string());
            browse.entries.insert(
                crate::remote::ROOT.to_string(),
                vec![
                    entry("branches", true),
                    entry("tags", true),
                    entry("trunk", true),
                    entry("README.txt", false),
                ],
            );
            browse.entries.insert(
                "trunk".to_string(),
                vec![entry("app", true), entry("build.xml", false)],
            );
            browse.entries.insert(
                "trunk/app".to_string(),
                vec![entry("pom.xml", false), entry("src", true)],
            );
            this.remote_browse = Some(browse);
        }

        if let Ok(kind) = std::env::var("GPUISVN_DEBUG_PROMPT") {
            let kind = match kind.as_str() {
                "tls" => ConnectionKind::Tls,
                "cert" => ConnectionKind::Certificate,
                _ => ConnectionKind::Auth,
            };
            this.prompt = Some(ConnectionPrompt {
                kind,
                server: "https://example.com/svn/repo".into(),
                suggested_username: "alice".into(),
                legacy_tls: true,
                trust_certificate: true,
                remember: true,
                error: None,
            });
        }

        this
    }

    pub fn lang(&self) -> Lang {
        Lang::from_code(&self.cfg.language)
    }

    /// Mirrors the app language into gpui-component, so shared widgets such as
    /// the date picker calendar render Chinese month and weekday names.
    pub fn sync_component_locale(&self) {
        gpui_kit::component::set_locale(self.lang().pick("zh-CN", "en"));
    }

    pub fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        // 检出进行中不切走，避免目标目录被中途替换后打开错的工作副本。
        if matches!(
            self.task.as_ref().map(|task| task.kind),
            Some(TaskKind::Checkout)
        ) {
            return;
        }
        self.page = page;
        match page {
            Page::Log if self.logs.is_empty() => self.load_logs(cx),
            Page::Update if self.incoming.is_none() => self.load_incoming(cx),
            Page::Settings if self.cfg.proxy_mode == "auto" => self.refresh_proxy_detection(cx),
            _ => {}
        }
        cx.notify();
    }

    pub fn pick_and_open(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            if let Some(folder) = svn_bridge::pick_folder().await {
                let _ = this.update(cx, |this, cx| this.open_workspace(folder, cx));
            }
        })
        .detach();
    }

    pub fn open_workspace(&mut self, path: String, cx: &mut Context<Self>) {
        self.current_path = Some(path.clone());
        self.cfg.remember_workspace(&path);
        self.statuses.clear();
        self.info = None;
        self.selected_file = None;
        self.abort_diff_task();
        self.diff = None;
        self.reset_preview();
        self.diff_loading = false;
        self.clear_log_diff();
        self.conflict.reset();
        self.commit_selected.clear();
        self.logs.clear();
        self.recent_messages.clear();
        self.reset_update_state();
        self.error = None;
        self.notice = None;
        self.refresh_workspace(cx);
    }

    /// Reveals a project folder in the system file manager.
    pub fn reveal_project(&mut self, path: String, cx: &mut Context<Self>) {
        svn_bridge::open_in("path", &path);
        cx.notify();
    }

    /// Copies a project path to the clipboard.
    pub fn copy_project_path(&mut self, path: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(path));
        self.notice = Some(self.lang().pick("路径已复制", "Path copied").into());
        cx.notify();
    }

    /// 按工作副本相对路径查找状态条目（属性页启用条件用）。
    pub fn status_for_path(&self, file: &str) -> Option<&svn_core::SvnStatus> {
        self.statuses.iter().find(|status| status.path == file)
    }

    /// 在系统文件管理器中显示工作副本内的目标（对应旧版 revealWorkspaceFile）。
    pub fn reveal_file(&mut self, file: String, _cx: &mut Context<Self>) {
        let Some(full) = self
            .current_path
            .as_deref()
            .and_then(|workspace| workspace_join(workspace, &file))
        else {
            return;
        };
        svn_bridge::reveal_in_manager(&full.to_string_lossy());
    }

    /// 复制工作副本内目标的相对或绝对路径。
    pub fn copy_file_path(&mut self, file: String, absolute: bool, cx: &mut Context<Self>) {
        let value = if absolute {
            self.current_path
                .as_deref()
                .and_then(|workspace| workspace_join(workspace, &file))
                .map(|full| full.to_string_lossy().into_owned())
                .unwrap_or(file)
        } else {
            file
        };
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.notice = Some(self.lang().pick("路径已复制", "Path copied").into());
        cx.notify();
    }

    /// 检查 GitHub Releases 是否有新版本；启动自动一次，设置页可手动重试。
    pub fn check_for_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_state == crate::update::UpdateState::Checking {
            return;
        }
        self.update_state = crate::update::UpdateState::Checking;
        cx.notify();
        // 仓库尚未发布 Release 时，可用环境变量模拟"发现新版本"以验收提示 UI。
        if std::env::var("GPUISVN_DEBUG_UPDATE").is_ok() {
            self.update_state = crate::update::UpdateState::Available;
            self.update_latest = Some("9.9.9".into());
            cx.notify();
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = svn_bridge::run(async { crate::update::fetch_latest_release() }).await;
            let _ = this.update_in(cx, |this, _window, cx| {
                match result {
                    Ok(Some(info)) => {
                        this.update_state = crate::update::UpdateState::Available;
                        this.update_latest = Some(info.version);
                        this.update_release_url = info.url;
                    }
                    Ok(None) => this.update_state = crate::update::UpdateState::UpToDate,
                    Err(_) => this.update_state = crate::update::UpdateState::Failed,
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 打开发布页；检查成功后直接指向对应的 Release 页面。
    pub fn open_release_page(&mut self, _cx: &mut Context<Self>) {
        let url = self.update_release_url.clone();
        svn_bridge::open_url(&url);
    }

    /// 复制当前可执行文件路径，便于手动配置 PATH。
    pub fn copy_exe_path(&mut self, cx: &mut Context<Self>) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(
            exe.to_string_lossy().into_owned(),
        ));
        self.notice = Some(self.lang().pick("路径已复制", "Path copied").into());
        cx.notify();
    }

    /// 安装 gpuisvn 命令行入口：类 Unix 创建符号链接，Windows 便携版仅提示。
    pub fn install_cli_launcher(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.error = Some(
                self.lang()
                    .pick(
                        "Windows 为便携版：请把 GpuiSVN.exe 所在目录加入 PATH，或直接在解压目录运行。",
                        "Windows ships as a portable zip: add the folder containing GpuiSVN.exe to PATH, or run it from that folder.",
                    )
                    .to_string(),
            );
        }
        #[cfg(unix)]
        {
            let Ok(exe) = std::env::current_exe() else {
                self.error = Some(
                    self.lang()
                        .pick(
                            "无法定位当前可执行文件",
                            "Failed to locate the current executable",
                        )
                        .to_string(),
                );
                cx.notify();
                return;
            };
            match crate::update::install_cli_symlink(&exe) {
                Ok(link) => {
                    let link = link.display().to_string();
                    self.notice = Some(match self.lang() {
                        crate::i18n::Lang::ZhCn => {
                            format!("已安装 {link}，重开终端后可运行 gpuisvn")
                        }
                        crate::i18n::Lang::EnUs => {
                            format!("Installed {link}; run gpuisvn in a new terminal")
                        }
                    });
                }
                Err(error) => self.error = Some(error),
            }
        }
        cx.notify();
    }

    /// Removes a project from the sidebar list without touching the working copy.
    pub fn remove_project(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.cfg.recent_workspaces.retain(|item| item != path);
        self.cfg.forget_workspace(path);
        if self.current_path.as_deref() == Some(path) {
            let next = self.cfg.recent_workspaces.first().cloned();
            self.current_path = None;
            self.info = None;
            self.statuses.clear();
            self.selected_file = None;
            self.abort_diff_task();
            self.diff = None;
            self.reset_preview();
            self.diff_loading = false;
            self.clear_log_diff();
            self.commit_selected.clear();
            self.logs.clear();
            self.reset_update_state();
            self.conflict.reset();
            self.cfg.last_workspace = None;
            if let Some(next) = next {
                self.open_workspace(next, cx);
            }
        } else if self.cfg.last_workspace.as_deref() == Some(path) {
            self.cfg.last_workspace = self.current_path.clone();
        }
        self.cfg.save();
        self.notice = Some(self.lang().pick("已从列表移除", "Removed from list").into());
        cx.notify();
    }

    /// 同一分组内的上移/下移；没有分组时就是整个列表的顺序。
    pub fn move_project(&mut self, path: &str, offset: isize, cx: &mut Context<Self>) {
        let group = self.cfg.group_of(path).to_string();
        let siblings: Vec<usize> = self
            .cfg
            .recent_workspaces
            .iter()
            .enumerate()
            .filter(|(_, item)| self.cfg.group_of(item) == group)
            .map(|(index, _)| index)
            .collect();
        let Some(rank) = siblings.iter().position(|index| {
            self.cfg
                .recent_workspaces
                .get(*index)
                .map(|item| item == path)
                .unwrap_or(false)
        }) else {
            return;
        };
        let target = rank as isize + offset;
        if target < 0 || target >= siblings.len() as isize {
            return;
        }
        let Some(from) = self
            .cfg
            .recent_workspaces
            .iter()
            .position(|item| item == path)
        else {
            return;
        };
        let neighbor = self.cfg.recent_workspaces[siblings[target as usize]].clone();
        let moved = self.cfg.recent_workspaces.remove(from);
        let at = self
            .cfg
            .recent_workspaces
            .iter()
            .position(|item| *item == neighbor)
            .unwrap_or(self.cfg.recent_workspaces.len());
        let insert = if offset < 0 { at } else { at + 1 };
        self.cfg.recent_workspaces.insert(insert, moved);
        self.cfg.save();
        cx.notify();
    }

    /// 侧边栏拖拽落点：移到目标条目处，并随之归入同一分组。
    pub fn reorder_project(&mut self, source: &str, target: &str, cx: &mut Context<Self>) {
        if self.busy || source == target {
            return;
        }
        let Some(from) = self
            .cfg
            .recent_workspaces
            .iter()
            .position(|item| item == source)
        else {
            return;
        };
        let path = self.cfg.recent_workspaces.remove(from);
        let Some(to) = self
            .cfg
            .recent_workspaces
            .iter()
            .position(|item| item == target)
        else {
            self.cfg.recent_workspaces.insert(from, path);
            return;
        };
        self.cfg.recent_workspaces.insert(to, path);
        let group = self.cfg.group_of(target).to_string();
        self.cfg.assign_group(source, &group);
        self.cfg.save();
        cx.notify();
    }

    pub fn toggle_group(&mut self, name: String, cx: &mut Context<Self>) {
        let collapsed = self
            .cfg
            .sidebar_groups
            .iter()
            .find(|group| group.name == name)
            .map(|group| !group.collapsed)
            .unwrap_or(false);
        self.cfg.set_group_collapsed(&name, collapsed);
        self.cfg.save();
        cx.notify();
    }

    pub fn move_group(&mut self, name: String, offset: isize, cx: &mut Context<Self>) {
        self.cfg.move_group(&name, offset);
        self.cfg.save();
        cx.notify();
    }

    pub fn assign_group(&mut self, path: String, group: String, cx: &mut Context<Self>) {
        self.cfg.assign_group(&path, &group);
        self.cfg.save();
        self.notice = Some(self.lang().pick("已更新分组", "Group updated").to_string());
        cx.notify();
    }

    pub fn open_name_prompt(
        &mut self,
        target: NamePromptTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang();
        let (placeholder, prefill) = match &target {
            NamePromptTarget::NewGroup => (
                lang.pick("新分组名称", "New group name").to_string(),
                String::new(),
            ),
            NamePromptTarget::RenameGroup { name } => (
                lang.pick("分组名称", "Group name").to_string(),
                name.clone(),
            ),
            NamePromptTarget::DisplayName { path } => (
                lang.pick(
                    "显示名（留空恢复目录名）",
                    "Display name (empty restores the folder name)",
                )
                .to_string(),
                self.cfg
                    .workspace_names
                    .get(path)
                    .cloned()
                    .unwrap_or_default(),
            ),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_name_prompt(cx);
            }
        })
        .detach();
        if !prefill.is_empty() {
            input.update(cx, |state, cx| state.set_value(prefill, window, cx));
        }
        self.name_prompt = Some(NamePrompt {
            target,
            input,
            error: None,
        });
        cx.notify();
    }

    pub fn close_name_prompt(&mut self, cx: &mut Context<Self>) {
        self.name_prompt = None;
        cx.notify();
    }

    pub fn submit_name_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.name_prompt.clone() else {
            return;
        };
        let value = prompt.input.read(cx).value().trim().to_string();
        let lang = self.lang();
        let problem = match &prompt.target {
            NamePromptTarget::DisplayName { .. } => None,
            _ if value.is_empty() => {
                Some(lang.pick("名称不能为空", "A name is required").to_string())
            }
            NamePromptTarget::NewGroup
                if self.cfg.sidebar_groups.iter().any(|g| g.name == value) =>
            {
                Some(
                    lang.pick("已存在同名分组", "A group with this name already exists")
                        .to_string(),
                )
            }
            NamePromptTarget::RenameGroup { name }
                if name != &value && self.cfg.sidebar_groups.iter().any(|g| g.name == value) =>
            {
                Some(
                    lang.pick("已存在同名分组", "A group with this name already exists")
                        .to_string(),
                )
            }
            _ => None,
        };
        if let Some(error) = problem {
            if let Some(open) = self.name_prompt.as_mut() {
                open.error = Some(error);
            }
            cx.notify();
            return;
        }
        match &prompt.target {
            NamePromptTarget::NewGroup => {
                self.cfg.create_group(&value);
                self.notice = Some(lang.pick("已新建分组", "Group created").to_string());
            }
            NamePromptTarget::RenameGroup { name } => {
                if self.cfg.rename_group(name, &value) {
                    self.notice = Some(lang.pick("已重命名分组", "Group renamed").to_string());
                }
            }
            NamePromptTarget::DisplayName { path } => {
                self.cfg.set_display_name(path, &value);
                self.notice = Some(
                    lang.pick("已更新显示名", "Display name updated")
                        .to_string(),
                );
            }
        }
        self.name_prompt = None;
        self.cfg.save();
        cx.notify();
    }

    pub fn delete_group(&mut self, name: String, cx: &mut Context<Self>) {
        self.cfg.delete_group(&name);
        self.cfg.save();
        self.notice = Some(
            self.lang()
                .pick(
                    "分组已删除，工作副本移至未分组",
                    "Group removed; copies moved to Ungrouped",
                )
                .to_string(),
        );
        cx.notify();
    }

    pub fn refresh_current(&mut self, cx: &mut Context<Self>) {
        match self.page {
            Page::Log => self.load_logs(cx),
            Page::Update => self.load_incoming(cx),
            _ => self.refresh_workspace(cx),
        }
    }

    pub fn refresh_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let info = svn_bridge::run({
                let path = path.clone();
                async move { svn_core::svn::info(&path).await.map_err(|e| e.to_string()) }
            })
            .await;
            let status = svn_bridge::run({
                let path = path.clone();
                async move {
                    svn_core::svn::status(&path)
                        .await
                        .map_err(|e| e.to_string())
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match info {
                    Ok(info) => this.info = Some(info),
                    Err(error) => this.fail_with_retry(error, RetryAction::Refresh, cx),
                }
                match status {
                    Ok(list) => {
                        this.commit_selected
                            .retain(|path| list.iter().any(|file| &file.path == path));
                        this.selected_files
                            .retain(|path| list.iter().any(|file| &file.path == path));
                        if let Some(review) = this.revert_review.as_mut() {
                            // paths 与 groups 按下标配对，必须同步剔除。
                            let pairs: Vec<(String, Vec<svn_core::SvnStatus>)> = review
                                .paths
                                .drain(..)
                                .zip(review.groups.drain(..))
                                .filter(|(path, _)| list.iter().any(|file| &file.path == path))
                                .collect();
                            for (path, group) in pairs {
                                review.paths.push(path);
                                review.groups.push(group);
                            }
                        }
                        if std::env::var_os("GPUISVN_DEBUG").is_some() {
                            eprintln!("[gpuisvn] workspace loaded: {} file(s)", list.len());
                        }
                        this.statuses = list;
                        if this.selected_file.is_none() {
                            if let Ok(file) = std::env::var("GPUISVN_DEBUG_FILE") {
                                this.select_file(file, cx);
                            }
                        }
                        if let Ok(file) = std::env::var("GPUISVN_DEBUG_PROPERTY") {
                            this.select_property_file(file, cx);
                        }
                    }
                    Err(error) => this.fail_with_retry(error, RetryAction::Refresh, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn select_file(&mut self, path: String, cx: &mut Context<Self>) {
        if self.selected_file.as_deref() == Some(path.as_str()) {
            // 已取消或失败（diff 为空且不在加载）时，再点同一个文件应当重新读取。
            let already_showing = self.diff_loading
                || self.diff.is_some()
                || self.conflict.owner_file.as_deref() == Some(path.as_str());
            if already_showing {
                return;
            }
        }
        // 切走旧文件时立即中止仍在跑的 `svn diff`，不必等它跑完。
        self.abort_diff_task();
        self.selected_file = Some(path.clone());
        self.diff = None;
        self.reset_preview();
        self.diff_loading = false;
        self.diff_scroll
            .0
            .borrow_mut()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
        self.conflict.reset();
        let conflicted = self
            .statuses
            .iter()
            .any(|file| file.path == path && model::is_conflicted(file));
        if conflicted {
            self.load_conflict(path, cx);
            return;
        }
        self.diff_loading = true;
        self.diff_request = Some(path.clone());
        cx.notify();
        let Some(workspace) = self.current_path.clone() else {
            self.diff_loading = false;
            self.diff_request = None;
            return;
        };
        let expected = path.clone();
        let file_for_task = path.clone();
        let handle = svn_bridge::spawn(async move {
            // 与旧版前端一致走 file_preview：目录/图片/二进制先分类，
            // 文本差异由内部的 diff_for_display 流式计算并在本地校验后
            // 强制重试，中文被 SVN 标成二进制的文件仍能看到差异。
            svn_core::svn::file_preview(&workspace, &file_for_task, None, None)
                .await
                .map_err(|e| e.to_string())
        });
        self.diff_task = Some(handle.abort_handle());
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                // 用户已经切走或点了取消：晚到的结果（含被中止的）直接丢弃。
                if this.diff_request.as_deref() != Some(expected.as_str()) {
                    return;
                }
                this.diff_task = None;
                this.diff_request = None;
                this.diff_loading = false;
                match result {
                    Ok(Ok(preview)) => {
                        this.preview_kind = Some(preview.preview_kind);
                        this.preview_can_open = preview.can_open;
                        this.preview_image = preview.image_data.as_deref().and_then(|url| {
                            let (mime, bytes) = svn_core::svn::decode_image_data(url)?;
                            let format = ImageFormat::from_mime_type(mime)?;
                            Some(Arc::new(Image::from_bytes(format, bytes)))
                        });
                        this.diff = Some(preview.result);
                    }
                    Ok(Err(error)) => {
                        this.fail_with_retry(error, RetryAction::Diff(expected.clone()), cx)
                    }
                    // 被取消：状态已由取消方清理，不弹错误也不重置。
                    Err(_cancelled) => {}
                }
                this.sync_diff_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 中止正在计算的 diff 并清掉它的请求标记（不动界面显示）。
    fn abort_diff_task(&mut self) {
        if let Some(task) = self.diff_task.take() {
            task.abort();
        }
        self.diff_request = None;
    }

    /// 清空文件预览元数据，与 `diff = None` 配套使用。
    fn reset_preview(&mut self) {
        self.preview_kind = None;
        self.preview_image = None;
        self.preview_can_open = false;
    }

    /// 撤销/删除/解决成功后，若右栏正展示受影响文件（含目录下文件），
    /// 清空选中与 diff/预览/冲突状态，避免残留旧内容且挡住重复点击刷新。
    fn invalidate_selection_if_affected(&mut self, paths: &[String]) {
        let Some(selected) = self.selected_file.as_deref() else {
            return;
        };
        let hit = paths
            .iter()
            .any(|path| selected == path.as_str() || selected.starts_with(&format!("{path}/")));
        if !hit {
            return;
        }
        self.abort_diff_task();
        self.selected_file = None;
        self.diff = None;
        self.reset_preview();
        self.diff_loading = false;
        self.diff_state = None;
        self.conflict.reset();
        self.conflict_diff_state = None;
    }

    /// 把当前 diff 文本解析进 DiffState 视图；解析失败或超出体量护栏时清空
    /// 实体，渲染层自动回退到旧虚拟列表。
    fn sync_diff_views(&mut self, cx: &mut Context<Self>) {
        Self::sync_diff_view(
            &mut self.diff_state,
            self.diff.as_ref(),
            self.diff_split,
            cx,
        );
        Self::sync_diff_view(
            &mut self.log_diff_state,
            self.log_diff.as_ref(),
            self.log_diff_split,
            cx,
        );
    }

    pub(crate) fn sync_diff_view(
        slot: &mut Option<Entity<DiffState>>,
        display: Option<&svn_core::svn::DiffDisplay>,
        split: bool,
        cx: &mut Context<AppView>,
    ) {
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        let Some(text) = display
            .filter(|display| {
                !display.truncated
                    && display.diff.len() <= DIFF_VIEW_PARSE_MAX_BYTES
                    && !display.diff.trim().is_empty()
            })
            .map(|display| display.diff.as_str())
        else {
            *slot = None;
            return;
        };
        let text = strip_svn_property_sections(text);
        let Ok(files) = DiffFile::parse_with(&text, DiffParseOptions::new().truncated_hunks(true))
        else {
            *slot = None;
            return;
        };
        if files.is_empty() {
            *slot = None;
            return;
        }
        match slot.as_ref() {
            Some(state) => state.update(cx, |state, cx| {
                state.set_files(files, cx);
                state.set_mode(mode, cx);
            }),
            None => {
                *slot = Some(cx.new(|cx| DiffState::new(files, cx).with_mode(mode)));
            }
        }
    }

    /// 工作区 Diff 视图的行内 / 并排切换。
    pub fn set_diff_split(&mut self, split: bool, cx: &mut Context<Self>) {
        self.diff_split = split;
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        if let Some(state) = self.diff_state.clone() {
            state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        cx.notify();
    }

    /// 日志 Diff 视图的行内 / 并排切换。
    pub fn set_log_diff_split(&mut self, split: bool, cx: &mut Context<Self>) {
        self.log_diff_split = split;
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        if let Some(state) = self.log_diff_state.clone() {
            state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        cx.notify();
    }

    /// 用户手动取消工作区 diff：停止 `svn diff` 并清空加载状态。
    pub fn cancel_diff(&mut self, cx: &mut Context<Self>) {
        if !self.diff_loading {
            return;
        }
        self.abort_diff_task();
        self.diff_loading = false;
        cx.notify();
    }

    /// Returns one line of the working-copy diff for the virtual list.
    pub fn diff_line(&self, index: usize) -> Option<&str> {
        let diff = self.diff.as_ref()?;
        svn_core::diff_document::line_at(&diff.diff, &diff.line_offsets, index)
    }

    /// Returns one line of the selected revision's diff for the virtual list.
    pub fn log_diff_line(&self, index: usize) -> Option<&str> {
        let diff = self.log_diff.as_ref()?;
        svn_core::diff_document::line_at(&diff.diff, &diff.line_offsets, index)
    }

    pub fn load_conflict(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        self.conflict.begin(file.clone());
        self.conflict_diff_state = None;
        cx.notify();
        let task_file = file.clone();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::conflict_details(&workspace, &task_file)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if this.conflict.owner_file.as_deref() != Some(file.as_str()) {
                    return;
                }
                match result {
                    Ok(details) => {
                        if std::env::var_os("GPUISVN_DEBUG").is_some() {
                            eprintln!(
                                "[gpuisvn] conflict loaded: text={} property={} tree={}",
                                details.text, details.property, details.tree
                            );
                        }
                        this.conflict_scroll.set_offset(point(px(0.), px(0.)));
                        this.conflict.set_details(details);
                        this.sync_conflict_view(cx);
                    }
                    Err(error) => {
                        this.conflict.loading = false;
                        this.conflict.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply_conflict_resolution(&mut self, cx: &mut Context<Self>) {
        let (Some(workspace), Some(file)) = (self.current_path.clone(), self.selected_file.clone())
        else {
            return;
        };
        if !self.conflict_can_apply(cx) {
            self.conflict.error = Some(
                self.lang()
                    .pick("请先完成冲突复核", "Review the conflict first")
                    .into(),
            );
            cx.notify();
            return;
        }
        let text_override = if self.conflict.free_edit {
            Some(self.conflict_editor.read(cx).value().to_string())
        } else {
            None
        };
        let Some(resolution) = self.conflict.build_resolution(text_override) else {
            self.conflict.error = Some(
                self.lang()
                    .pick("冲突选择不完整", "The conflict resolution is incomplete")
                    .into(),
            );
            cx.notify();
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::apply_conflict(&workspace, &file, resolution)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(_) => {
                        this.notice = Some(
                            this.lang()
                                .pick("冲突已解决，结果等待提交", "Conflict resolved")
                                .into(),
                        );
                        this.conflict.reset();
                        this.conflict_diff_state = None;
                        this.diff = None;
                        this.selected_file = None;
                        this.refresh_workspace(cx);
                    }
                    Err(error) => {
                        this.conflict.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn choose_conflict_block(
        &mut self,
        index: usize,
        side: ConflictSide,
        cx: &mut Context<Self>,
    ) {
        if let Some(slot) = self.conflict.choices.get_mut(index) {
            *slot = Some(side);
        }
        self.conflict.strategy = TextStrategy::Blocks;
        self.conflict.manual_text = false;
        self.conflict.active_block = index;
        self.mirror_conflict_choices(cx);
        cx.notify();
    }

    /// “全部用本地 / 全部用仓库”：更新选择并同步到 Diff 组件视图。
    pub fn choose_all_conflict_blocks(&mut self, side: ConflictSide, cx: &mut Context<Self>) {
        for slot in self.conflict.choices.iter_mut() {
            *slot = Some(side);
        }
        self.conflict.strategy = TextStrategy::Blocks;
        self.conflict.manual_text = false;
        self.conflict.active_block = 0;
        self.mirror_conflict_choices(cx);
        cx.notify();
    }

    /// 把 ConflictState 的逐块选择重放到 Diff 组件视图（组件不再发用户事件，无环）。
    fn mirror_conflict_choices(&self, cx: &mut Context<Self>) {
        let (Some(state), Some(path)) = (
            self.conflict_diff_state.as_ref(),
            self.conflict.owner_file.as_ref(),
        ) else {
            return;
        };
        let choices = self.conflict.choices.clone();
        let path = path.clone();
        state.update(cx, |state, cx| {
            for (index, side) in choices.iter().enumerate() {
                let resolution = side.map(|side| match side {
                    ConflictSide::Local => DiffConflictResolution::Current,
                    ConflictSide::Incoming => DiffConflictResolution::Incoming,
                    ConflictSide::Both => DiffConflictResolution::Both,
                });
                state.resolve_conflict(&path, index, resolution, cx);
            }
        });
    }

    /// 把含冲突标记的工作文件解析为组件冲突视图；组件的逐块
    /// 选择通过事件同步回 `ConflictState.choices`。解析失败或块数不一致时
    /// 不构建，界面保持旧的块卡片。
    fn sync_conflict_view(&mut self, cx: &mut Context<Self>) {
        self.conflict_diff_state = None;
        let Some(details) = self.conflict.details.as_ref() else {
            return;
        };
        if !details.text {
            return;
        }
        let (Some(working), Some(path)) =
            (details.working.clone(), self.conflict.owner_file.clone())
        else {
            return;
        };
        let Ok(file) = DiffFile::parse_conflicts(path.as_str(), &working) else {
            return;
        };
        if file.conflicts().len() != self.conflict.blocks.len() {
            return;
        }
        let state = cx.new(|cx| DiffState::new([file], cx));
        cx.subscribe(&state, |this, view, event: &DiffEvent, cx| {
            let DiffEvent::ConflictResolved(resolved_path, index) = event else {
                return;
            };
            let side = match view.read(cx).conflict_resolution(resolved_path, *index) {
                Some(DiffConflictResolution::Current) => Some(ConflictSide::Local),
                Some(DiffConflictResolution::Incoming) => Some(ConflictSide::Incoming),
                Some(DiffConflictResolution::Both) => Some(ConflictSide::Both),
                Some(_) | None => None,
            };
            if let Some(slot) = this.conflict.choices.get_mut(*index) {
                *slot = side;
            }
            this.conflict.active_block = *index;
            cx.notify();
        })
        .detach();
        self.mirror_conflict_choices(cx);
        self.conflict_diff_state = Some(state);
    }

    pub fn choose_conflict_property(&mut self, value: Option<String>, cx: &mut Context<Self>) {
        let index = self.conflict.property_index;
        if let Some(slot) = self.conflict.property_values.get_mut(index) {
            *slot = value;
        }
        if let Some(reviewed) = self.conflict.property_reviewed.get_mut(index) {
            *reviewed = true;
        }
        cx.notify();
    }

    pub fn conflict_can_apply(&self, cx: &Context<Self>) -> bool {
        if self.conflict.free_edit {
            self.conflict.details.is_some()
                && !self.conflict.loading
                && self.conflict.property_ready()
                && self.conflict.tree_ready()
                && !has_conflict_markers(&self.conflict_editor.read(cx).value())
        } else {
            self.conflict.can_apply()
        }
    }

    fn conflict_edit_seed(&self) -> String {
        self.conflict
            .resolved_text()
            .or_else(|| {
                self.conflict
                    .details
                    .as_ref()
                    .and_then(|details| details.working.clone())
            })
            .unwrap_or_default()
    }

    pub fn start_conflict_free_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conflict.details.is_none() {
            return;
        }
        let seed = self.conflict_edit_seed();
        self.conflict.free_edit = true;
        self.conflict.manual_text = false;
        self.conflict_editor.update(cx, |editor, cx| {
            editor.set_value(seed, window, cx);
        });
        cx.notify();
    }

    pub fn reset_conflict_free_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.conflict.free_edit {
            return;
        }
        let seed = self.conflict_edit_seed();
        self.conflict_editor.update(cx, |editor, cx| {
            editor.set_value(seed, window, cx);
        });
        cx.notify();
    }

    pub fn move_conflict_block(&mut self, delta: isize, cx: &mut Context<Self>) {
        let total = self.conflict.blocks.len();
        if total == 0 {
            return;
        }
        let current = self.conflict.active_block.min(total - 1) as isize;
        let next = (current + delta).clamp(0, total as isize - 1) as usize;
        self.conflict.active_block = next;
        self.conflict_scroll.scroll_to_item(next);
        if std::env::var_os("GPUISVN_DEBUG").is_some() {
            eprintln!("[gpuisvn] conflict block -> {}", next + 1);
        }
        cx.notify();
    }

    fn on_prev_conflict(&mut self, _: &PrevConflictBlock, _: &mut Window, cx: &mut Context<Self>) {
        if self.conflict.details.is_some() {
            self.move_conflict_block(-1, cx);
        }
    }

    fn on_next_conflict(&mut self, _: &NextConflictBlock, _: &mut Window, cx: &mut Context<Self>) {
        if self.conflict.details.is_some() {
            self.move_conflict_block(1, cx);
        }
    }

    fn on_toggle_conflict_editor(
        &mut self,
        _: &ToggleConflictEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conflict.details.is_none() {
            return;
        }
        if self.conflict.free_edit {
            self.conflict.free_edit = false;
            cx.notify();
        } else {
            self.start_conflict_free_edit(window, cx);
        }
    }

    fn on_apply_conflict(&mut self, _: &ApplyConflict, _: &mut Window, cx: &mut Context<Self>) {
        if self.conflict.details.is_some() {
            self.apply_conflict_resolution(cx);
        }
    }

    pub fn run_file_action(&mut self, path: String, action: FileAction, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let files = vec![path.clone()];
                match action {
                    FileAction::Add => svn_core::svn::add(&workspace, &files)
                        .await
                        .map_err(|e| e.to_string()),
                    FileAction::Delete => {
                        let full = workspace_join(&workspace, &path);
                        let result = match full.as_ref() {
                            Some(full) if full.is_dir() => std::fs::remove_dir_all(full),
                            Some(full) if full.exists() => std::fs::remove_file(full),
                            _ => {
                                return svn_core::svn::delete(&workspace, &files)
                                    .await
                                    .map_err(|e| e.to_string());
                            }
                        };
                        result
                            .map(|_| String::from("已删除本地文件"))
                            .map_err(|e| e.to_string())
                    }
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(message) => {
                        this.notice = Some(
                            message
                                .lines()
                                .last()
                                .unwrap_or(this.lang().pick("完成", "Done"))
                                .to_string(),
                        )
                    }
                    Err(error) => this.error = Some(error),
                }
                this.refresh_workspace(cx);
                // 属性页发起的单文件动作：详情面板需重读目标才能反映新状态。
                if matches!(this.page, Page::Properties) {
                    if let Some(selected) = this.prop_selected_file.clone() {
                        this.select_property_file(selected, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// 打开撤销确认浮层并异步加载影响范围（对应旧版 svn_revert_preview 流程）。
    /// 支持多个目标：revert_reviewed 要求一次审查一个范围，逐目标缓存预览后依次执行。
    pub fn start_revert_review(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let groups = vec![Vec::new(); paths.len()];
        self.revert_review = Some(RevertReview {
            paths: paths.clone(),
            groups,
            collapsed: Default::default(),
            loading: true,
            error: None,
        });
        cx.notify();
        self.load_revert_preview(paths, cx);
    }

    fn load_revert_preview(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let mut groups = Vec::with_capacity(paths.len());
                for path in &paths {
                    match svn_core::svn::revert_preview(&workspace, path).await {
                        Ok(entries) => groups.push(entries),
                        Err(error) => return Err(format!("{path}: {error}")),
                    }
                }
                Ok(groups)
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                let Some(review) = this.revert_review.as_mut() else {
                    return;
                };
                review.loading = false;
                match result {
                    Ok(groups) => review.groups = groups,
                    Err(error) => review.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn dismiss_revert_review(&mut self, cx: &mut Context<Self>) {
        self.revert_review = None;
        cx.notify();
    }

    pub fn toggle_revert_collapse(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(review) = self.revert_review.as_mut() else {
            return;
        };
        if !review.collapsed.remove(path) {
            review.collapsed.insert(path.to_string());
        }
        cx.notify();
    }

    pub fn reload_revert_review(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.revert_review.as_mut() else {
            return;
        };
        let paths = review.paths.clone();
        review.loading = true;
        review.error = None;
        cx.notify();
        self.load_revert_preview(paths, cx);
    }

    /// 用确认时缓存的预览逐目标调用 revert_reviewed：状态被后台刷新改变时后端会拒绝执行。
    pub fn confirm_revert_review(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let Some(review) = self.revert_review.as_ref() else {
            return;
        };
        if review.loading || review.error.is_some() || review.groups.is_empty() {
            return;
        }
        let scopes: Vec<(String, Vec<svn_core::SvnStatus>)> = review
            .paths
            .iter()
            .cloned()
            .zip(review.groups.iter().cloned())
            .collect();
        let affected: Vec<String> = review.paths.clone();
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let mut failures = Vec::new();
                let mut done = 0usize;
                for (path, preview) in &scopes {
                    let outcome = svn_core::svn::revert_reviewed(
                        &workspace,
                        std::slice::from_ref(path),
                        Some(preview),
                    )
                    .await;
                    match outcome {
                        Ok(_) => done += 1,
                        Err(error) => failures.push(format!("{path}: {error}")),
                    }
                }
                if failures.is_empty() {
                    Ok(done)
                } else {
                    Err(failures.join("\n"))
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(done) => {
                        this.revert_review = None;
                        this.selected_files.clear();
                        this.invalidate_selection_if_affected(&affected);
                        this.notice = Some(match this.lang() {
                            Lang::ZhCn => format!("已撤销 {done} 个目标"),
                            Lang::EnUs => format!("Reverted {done} target(s)"),
                        });
                        this.refresh_workspace(cx);
                    }
                    Err(error) => {
                        // 影响范围已变化：保持浮层打开，展示错误并允许重新检查。
                        if let Some(review) = this.revert_review.as_mut() {
                            review.error = Some(error);
                        } else {
                            this.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_file_selection(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.selected_files.remove(&path) {
            self.selected_files.insert(path);
        }
        cx.notify();
    }

    pub fn set_file_selection(&mut self, paths: Vec<String>, select: bool, cx: &mut Context<Self>) {
        if select {
            self.selected_files.extend(paths);
        } else {
            for path in paths {
                self.selected_files.remove(&path);
            }
        }
        cx.notify();
    }

    pub fn clear_file_selection(&mut self, cx: &mut Context<Self>) {
        self.selected_files.clear();
        cx.notify();
    }

    /// 批量加入版本控制/标记冲突已解决：非破坏性，直接执行。
    pub fn run_batch_op(&mut self, op: BatchOp, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let affected: Vec<String> = match &op {
            BatchOp::Add(files) | BatchOp::Delete(files) | BatchOp::Resolve(files) => files.clone(),
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                match op {
                    BatchOp::Add(files) => {
                        let count = files.len();
                        svn_core::svn::add(&workspace, &files)
                            .await
                            .map(move |_| format!("已标记 {count} 个文件加入版本控制"))
                            .map_err(|e| e.to_string())
                    }
                    BatchOp::Resolve(files) => {
                        let count = files.len();
                        svn_core::svn::resolve(&workspace, &files, "working")
                            .await
                            .map(|_| format!("已按本地版本标记 {count} 个冲突为已解决"))
                            .map_err(|e| e.to_string())
                    }
                    BatchOp::Delete(files) => {
                        let count = files.len();
                        svn_core::svn::delete_unversioned_files(&workspace, &files)
                            .map(|_| format!("已删除 {count} 个未纳管文件"))
                            .map_err(|e| e.to_string())
                    }
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.confirm = None;
                match result {
                    Ok(message) => {
                        this.notice = Some(message);
                        this.selected_files.clear();
                        this.invalidate_selection_if_affected(&affected);
                        this.refresh_workspace(cx);
                        // 属性页发起的批量动作：详情面板需重读目标才能反映新状态。
                        if matches!(this.page, Page::Properties) {
                            if let Some(selected) = this.prop_selected_file.clone() {
                                this.select_property_file(selected, cx);
                            }
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 删除类操作先走统一确认浮层。
    pub fn request_batch_delete(&mut self, files: Vec<String>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        self.confirm = Some(PendingConfirm {
            op: BatchOp::Delete(files),
        });
        cx.notify();
    }

    pub fn dismiss_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm = None;
        cx.notify();
    }

    pub fn accept_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.confirm.take() else {
            return;
        };
        cx.notify();
        self.run_batch_op(pending.op, cx);
    }

    pub fn toggle_commit_file(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.commit_selected.remove(&path) {
            self.commit_selected.insert(path);
        }
        cx.notify();
    }

    pub fn toggle_commit_dir(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.commit_expanded.remove(&path) {
            self.commit_expanded.insert(path);
        }
        cx.notify();
    }

    /// 子树勾选：以目录下可提交文件全集为准，与搜索筛选、展开状态无关。
    pub fn toggle_commit_dir_selection(&mut self, dir: String, cx: &mut Context<Self>) {
        let prefix = format!("{dir}/");
        let descendants: Vec<&String> = self
            .statuses
            .iter()
            .filter(|file| {
                model::is_committable(file) && (file.path == dir || file.path.starts_with(&prefix))
            })
            .map(|file| &file.path)
            .collect();
        if descendants.is_empty() {
            return;
        }
        let all_selected = descendants
            .iter()
            .all(|path| self.commit_selected.contains(*path));
        if all_selected {
            for path in descendants {
                self.commit_selected.remove(path);
            }
        } else {
            for path in descendants {
                self.commit_selected.insert(path.clone());
            }
        }
        cx.notify();
    }

    pub fn select_all_committable(&mut self, select: bool, cx: &mut Context<Self>) {
        if select {
            for file in model::filter_files(&self.statuses, StatusFilter::Modified, "") {
                if model::is_committable(file) {
                    self.commit_selected.insert(file.path.clone());
                }
            }
        } else {
            self.commit_selected.clear();
        }
        cx.notify();
    }

    pub fn submit_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let message = self.commit_message.read(cx).value().to_string();
        if message.trim().is_empty() {
            self.error = Some(
                self.lang()
                    .pick("请填写提交说明", "Commit message is required")
                    .into(),
            );
            cx.notify();
            return;
        }
        let files: Vec<String> = self.commit_selected.iter().cloned().collect();
        if files.is_empty() {
            self.error = Some(
                self.lang()
                    .pick("请选择要提交的文件", "Select at least one file")
                    .into(),
            );
            cx.notify();
            return;
        }
        let commit_message = self.commit_message.clone();
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::commit(&workspace, &message, Some(&files))
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Commit, &handle, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok(output)) => {
                        this.notice = Some(
                            output
                                .lines()
                                .last()
                                .unwrap_or(this.lang().pick("提交成功", "Committed"))
                                .to_string(),
                        );
                        commit_message.update(cx, |state, cx| {
                            state.set_value(String::new(), window, cx);
                        });
                        this.commit_selected.clear();
                        this.refresh_workspace(cx);
                    }
                    Ok(Err(error)) => this.fail_with_retry(error, RetryAction::Commit, cx),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn fail_with_retry(&mut self, error: String, retry: RetryAction, cx: &mut Context<Self>) {
        if let Some((kind, server, suggested)) = crate::connection::parse_connection_failure(&error)
        {
            self.prompt = Some(ConnectionPrompt {
                kind,
                server,
                suggested_username: suggested,
                legacy_tls: true,
                trust_certificate: true,
                remember: true,
                error: None,
            });
            self.pending_retry = Some(retry);
            self.error = None;
        } else {
            self.error = Some(error);
        }
        cx.notify();
    }

    pub fn dismiss_connection_prompt(&mut self, cx: &mut Context<Self>) {
        self.prompt = None;
        self.pending_retry = None;
        cx.notify();
    }

    pub fn set_security_option(
        &mut self,
        legacy_tls: Option<bool>,
        trust_certificate: Option<bool>,
        remember: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if let Some(prompt) = self.prompt.as_mut() {
            if let Some(value) = legacy_tls {
                prompt.legacy_tls = value;
            }
            if let Some(value) = trust_certificate {
                prompt.trust_certificate = value;
            }
            if let Some(value) = remember {
                prompt.remember = value;
            }
            cx.notify();
        }
    }

    pub fn toggle_prompt_remember(&mut self, cx: &mut Context<Self>) {
        if let Some(prompt) = self.prompt.as_mut() {
            prompt.remember = !prompt.remember;
            cx.notify();
        }
    }

    /// Deletes a saved credential from the OS secret store and this session.
    pub fn forget_saved_credential(
        &mut self,
        record: svn_core::svn::keychain::SavedCredential,
        cx: &mut Context<Self>,
    ) {
        match svn_core::svn::keychain::forget_record(&record) {
            Ok(()) => {
                self.notice = Some(
                    self.lang()
                        .pick(
                            "已从系统钥匙串删除该凭据",
                            "Removed the credential from the system keychain",
                        )
                        .to_string(),
                );
            }
            Err(error) => {
                self.error = Some(format!(
                    "{}: {error}",
                    self.lang()
                        .pick("删除凭据失败", "Could not remove the credential")
                ));
            }
        }
        cx.notify();
    }

    pub fn submit_connection_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let mut auth_attempt: Option<(String, String)> = None;
        let result = match prompt.kind {
            ConnectionKind::Auth => {
                let username = self.auth_username.read(cx).value().to_string();
                let password = self.auth_password.read(cx).value().to_string();
                if username.trim().is_empty() || password.is_empty() {
                    let message = self
                        .lang()
                        .pick("请输入账号和密码", "Enter a username and password")
                        .to_string();
                    if let Some(prompt) = self.prompt.as_mut() {
                        prompt.error = Some(message);
                    }
                    cx.notify();
                    return;
                }
                let outcome = svn_core::svn::configure_credentials(
                    &prompt.server,
                    username.clone(),
                    password.clone(),
                )
                .map_err(|e| e.to_string());
                if outcome.is_ok() {
                    auth_attempt = Some((username.trim().to_string(), password));
                }
                outcome
            }
            ConnectionKind::Tls => svn_core::svn::configure_server_security(
                &prompt.server,
                prompt.legacy_tls,
                false,
                &crate::config::app_data_dir(),
            )
            .map(|_| ())
            .map_err(|e| e.to_string()),
            ConnectionKind::Certificate => svn_core::svn::configure_server_security(
                &prompt.server,
                false,
                prompt.trust_certificate,
                &crate::config::app_data_dir(),
            )
            .map(|_| ())
            .map_err(|e| e.to_string()),
        };
        match result {
            Ok(()) => {
                if let Some((username, password)) = auth_attempt {
                    if prompt.remember {
                        if let Err(error) =
                            svn_core::svn::keychain::remember(&prompt.server, &username, &password)
                        {
                            eprintln!("[gpuisvn] could not save credentials: {error}");
                            self.notice = Some(
                                self.lang()
                                    .pick(
                                        "登录成功，但凭据未能写入系统钥匙串",
                                        "Signed in, but the password could not be saved to the system keychain",
                                    )
                                    .to_string(),
                            );
                        }
                    } else if let Err(error) =
                        svn_core::svn::keychain::forget(&prompt.server, &username)
                    {
                        eprintln!("[gpuisvn] could not drop saved credentials: {error}");
                    }
                }
                if !prompt.kind.is_auth() {
                    let (legacy, trust) = if prompt.remember {
                        (prompt.legacy_tls, prompt.trust_certificate)
                    } else {
                        (false, false)
                    };
                    self.cfg
                        .remember_security_exception(&prompt.server, legacy, trust);
                }
                self.prompt = None;
                self.auth_password
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.retry_pending(window, cx);
            }
            Err(error) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    fn retry_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.pending_retry.take() else {
            return;
        };
        self.busy = false;
        match action {
            RetryAction::Refresh => self.refresh_workspace(cx),
            RetryAction::Log => self.load_logs(cx),
            RetryAction::Incoming => self.load_incoming(cx),
            RetryAction::Update => self.run_update(cx),
            RetryAction::Checkout => self.run_checkout(window, cx),
            RetryAction::Commit => self.submit_commit(window, cx),
            RetryAction::BrowseRemote => self.browse_remote(cx),
            RetryAction::Diff(file) => {
                self.selected_file = None;
                self.select_file(file, cx);
            }
            RetryAction::Blame(file) => self.run_blame_file(file, cx),
        }
    }

    /// 把一批日志的说明首行并进复用列表：跨分页去重，最新优先，最多留 30 条。
    fn note_log_messages(&mut self, logs: &[svn_core::SvnLogEntry]) {
        for entry in logs {
            let Some(first) = entry
                .message
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
            else {
                continue;
            };
            if self.recent_messages.iter().any(|known| known == first) {
                continue;
            }
            self.recent_messages.insert(0, first.to_string());
        }
        self.recent_messages.truncate(30);
    }

    /// 用历史提交说明填充提交框。
    pub fn use_recent_message(
        &mut self,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let box_state = self.commit_message.clone();
        box_state.update(cx, |state, cx| state.set_value(message, window, cx));
        cx.notify();
    }

    pub fn load_logs(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        let (keyword, author, date_from, date_to) = self.log_filters(cx);

        if !date_from.is_empty() && !date_to.is_empty() && date_from > date_to {
            self.error = Some(
                self.lang()
                    .pick("开始日期不能晚于结束日期", "Start date is after end date")
                    .into(),
            );
            cx.notify();
            return;
        }

        self.log_page_anchors = vec![None];
        self.log_has_more = true;
        self.fetch_log_page(path, keyword, author, date_from, date_to, 0, None, cx);
    }

    /// Day selected in a log date picker as `YYYY-MM-DD`, empty when unset.
    fn log_date_value(&self, picker: &Entity<DatePickerState>, cx: &Context<Self>) -> String {
        picker
            .read(cx)
            .date_time()
            .format("%Y-%m-%d")
            .map(|value| value.to_string())
            .unwrap_or_default()
    }

    /// Raw filter values sent to `svn log`.
    fn log_filters(&self, cx: &Context<Self>) -> (String, String, String, String) {
        (
            self.log_keyword.read(cx).value().to_string(),
            self.log_author.read(cx).value().to_string(),
            self.log_date_value(&self.log_date_from, cx),
            self.log_date_value(&self.log_date_to, cx),
        )
    }

    /// Rows requested per page, as picked by the user.
    pub fn log_page_size(&self) -> usize {
        normalize_log_page_size(self.log_rows_per_page)
    }

    /// Switches the page size and reloads the log from the first page.
    pub fn set_log_page_size(&mut self, size: usize, cx: &mut Context<Self>) {
        let size = normalize_log_page_size(size);
        if size == self.log_page_size() {
            return;
        }
        self.log_rows_per_page = size;
        self.cfg.log_page_size = size;
        self.cfg.save();
        self.log_scroll.set_offset(point(px(0.), px(0.)));
        self.load_logs(cx);
    }

    pub fn log_next_page(&mut self, cx: &mut Context<Self>) {
        if self.log_loading || !self.log_has_more {
            return;
        }
        self.reload_log_page(self.log_page + 1, cx);
    }

    pub fn log_prev_page(&mut self, cx: &mut Context<Self>) {
        if self.log_loading || self.log_page == 0 {
            return;
        }
        self.reload_log_page(self.log_page - 1, cx);
    }

    /// Reads `page` from the repository, starting at its revision cursor.
    fn reload_log_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        let (keyword, author, date_from, date_to) = self.log_filters(cx);
        let start_rev = self.log_page_anchors.get(page).copied().flatten();
        self.fetch_log_page(
            path, keyword, author, date_from, date_to, page, start_rev, cx,
        );
    }

    /// Drops the change preview shown under the selected revision.
    pub fn clear_log_diff(&mut self) {
        self.abort_log_diff_task();
        self.log_diff = None;
        self.log_diff_loading = false;
        self.log_diff_error = None;
        self.log_diff_image = None;
        self.log_diff_binary = false;
    }

    /// 中止日志面板里正在计算的 diff（不动界面显示）。
    fn abort_log_diff_task(&mut self) {
        if let Some(task) = self.log_diff_task.take() {
            task.abort();
        }
        self.log_diff_request = None;
    }

    /// 用户手动取消日志 diff：停止 `svn diff` 并清空加载状态。
    pub fn cancel_log_diff(&mut self, cx: &mut Context<Self>) {
        if !self.log_diff_loading {
            return;
        }
        self.abort_log_diff_task();
        self.log_diff_loading = false;
        cx.notify();
    }

    /// Reads what a single changed path did in `revision`, so the changed paths
    /// of a commit can be compared as text the same way the working copy is.
    pub fn select_log_change(&mut self, revision: u64, path: String, cx: &mut Context<Self>) {
        let request = (revision, path);
        if self.log_diff_request.as_ref() == Some(&request)
            && (self.log_diff.is_some() || self.log_diff_loading)
        {
            return;
        }
        // 换路径时先停掉上一个仍在跑的 `svn diff`。
        self.abort_log_diff_task();
        self.log_diff_request = Some(request.clone());
        self.log_diff = None;
        self.log_diff_error = None;
        self.log_diff_image = None;
        self.log_diff_binary = false;
        self.log_diff_loading = true;
        self.log_diff_scroll
            .0
            .borrow_mut()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
        cx.notify();
        let Some(workspace) = self.current_path.clone() else {
            self.log_diff_loading = false;
            self.log_diff_request = None;
            return;
        };
        let expected = request.clone();
        let (revision, path) = request;
        let handle = svn_bridge::spawn(async move {
            // A repository-relative target also resolves paths the working
            // copy no longer has, such as the ones a commit deleted.
            // 走 file_preview：图片/二进制先分类，只有文本才真的算 diff。
            let target = format!("^{path}");
            svn_core::svn::file_preview(&workspace, &target, Some(revision), None)
                .await
                .map_err(|e| e.to_string())
        });
        self.log_diff_task = Some(handle.abort_handle());
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                // A reply for a path the user already left must not land.
                if this.log_diff_request.as_ref() != Some(&expected) {
                    return;
                }
                this.log_diff_task = None;
                // 日志页的 log_diff_request 兼任「当前展示对象」标识（头部徽章、
                // 路径高亮、面板分支判断），成功后必须保留，只在切换/取消/翻页时清。
                this.log_diff_loading = false;
                match result {
                    Ok(Ok(preview)) => {
                        this.log_diff_binary = preview.preview_kind == "binary";
                        this.log_diff_image = preview.image_data.as_deref().and_then(|url| {
                            let (mime, bytes) = svn_core::svn::decode_image_data(url)?;
                            let format = ImageFormat::from_mime_type(mime)?;
                            Some(Arc::new(Image::from_bytes(format, bytes)))
                        });
                        this.log_diff = Some(preview.result);
                    }
                    Ok(Err(error)) => this.log_diff_error = Some(error),
                    // 被取消：状态已由取消方清理。
                    Err(_cancelled) => {}
                }
                // 图片和二进制没有文本差异可解析，Diff 组件视图保持空。
                if !this.log_diff_binary && this.log_diff_image.is_none() {
                    this.sync_diff_views(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_log_page(
        &mut self,
        path: String,
        keyword: String,
        author: String,
        date_from: String,
        date_to: String,
        page: usize,
        start_rev: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let limit = self.log_page_size().max(1) as u32;
        // The preview belongs to the rows on screen, so a new page drops it.
        self.clear_log_diff();
        // Paging walks revisions downward, so every page but the first starts at
        // the revision right after the previous page's last entry.
        let end_rev = start_rev.map(|_| 1);
        self.log_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let keyword = keyword.trim();
                let author = author.trim();
                let keyword = if keyword.is_empty() {
                    None
                } else {
                    Some(keyword)
                };
                let author = if author.is_empty() {
                    None
                } else {
                    Some(author)
                };
                let date_from = if date_from.is_empty() {
                    None
                } else {
                    Some(date_from)
                };
                let date_to = if date_to.is_empty() {
                    None
                } else {
                    Some(date_to)
                };
                svn_core::svn::log(
                    &path,
                    Some(limit),
                    start_rev,
                    end_rev,
                    keyword,
                    author,
                    date_from.as_deref(),
                    date_to.as_deref(),
                )
                .await
                .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.log_loading = false;
                match result {
                    Ok(logs) => {
                        let next_cursor = logs
                            .last()
                            .map(|entry| entry.revision.saturating_sub(1))
                            .filter(|revision| *revision >= 1);
                        let has_more = logs.len() >= limit as usize && next_cursor.is_some();
                        this.note_log_messages(&logs);
                        this.logs = logs;
                        this.log_page = page;
                        this.log_selected = this.logs.first().map(|_| 0);
                        this.log_has_more = has_more;
                        this.log_page_anchors.truncate(page);
                        this.log_page_anchors.push(start_rev);
                        if has_more {
                            this.log_page_anchors.push(next_cursor);
                        }
                    }
                    Err(error) => this.fail_with_retry(error, RetryAction::Log, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reset_log_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [self.log_keyword.clone(), self.log_author.clone()] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        let (default_from, default_to) = default_log_date_range();
        for (picker, date) in [
            (self.log_date_from.clone(), default_from),
            (self.log_date_to.clone(), default_to),
        ] {
            picker.update(cx, |state, cx| {
                state.set_date(date, window, cx);
            });
        }
        self.load_logs(cx);
    }

    pub fn load_incoming(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        self.update_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::incoming_state(&path, 200)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.update_loading = false;
                match result {
                    Ok(state) => {
                        // 清单变了，旧选中项与差异预览不再对应，默认落在最新一条。
                        let selected = state.logs.first().map(|_| 0);
                        this.incoming = Some(state);
                        this.incoming_selected = selected;
                        this.clear_update_diff();
                    }
                    Err(error) => this.fail_with_retry(error, RetryAction::Incoming, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 登记一个已投递到 SVN 运行时的任务，并让耗时保持刷新。
    fn begin_task<T>(
        &mut self,
        kind: TaskKind,
        handle: &tokio::task::JoinHandle<Result<T, String>>,
        cx: &mut Context<Self>,
    ) {
        self.task = Some(RunningTask::new(kind, handle.abort_handle()));
        self.busy = true;
        self.error = None;
        cx.notify();
        self.tick_task(cx);
    }

    /// 任务自然结束：返回 false 表示已被用户取消，迟到的结果不再覆盖提示。
    fn finish_task(&mut self, cx: &mut Context<Self>) -> bool {
        let live = self.task.take().is_some();
        if live {
            self.busy = false;
            cx.notify();
        }
        live
    }

    /// 任务存活期间每半秒重绘一次，让头部耗时跟着走。
    fn tick_task(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                // 睡眠放在 SVN 运行时里，GPUI 执行器上没有 tokio 的 reactor。
                let nap = svn_bridge::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    Ok::<(), String>(())
                });
                let _ = nap.await;
                let Ok(live) = this.update(cx, |this, _| this.task.is_some()) else {
                    break;
                };
                if !live {
                    break;
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }

    /// 取消当前任务：只杀本任务的 svn 子进程，已经落盘的变更不回滚。
    pub fn cancel_task(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task.take() else {
            return;
        };
        task.abort.abort();
        self.busy = false;
        let lang = self.lang();
        self.notice = Some(format!(
            "{}：{}",
            lang.pick("已取消", "Cancelled"),
            task.kind.label(lang)
        ));
        self.error = None;
        // 中断可能留下半成品工作副本，顺手刷新；刷新失败与取消提示并存。
        if self.current_path.is_some() {
            self.refresh_workspace(cx);
        }
        cx.notify();
    }

    pub fn run_update(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        self.update_result = None;
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::update_with_result(&path, None)
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Update, &handle, cx);
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                // 用户已取消时，结果由 cancel_task 的提示接手。
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok(update)) => {
                        this.notice = Some(format!(
                            "{}: {}",
                            this.lang().pick("更新完成", "Update complete"),
                            update.files.len()
                        ));
                        this.update_result = Some(update);
                        // 更新完直接落在「更新结果」清单上，便于逐个文件看差异。
                        this.update_files_tab = UpdateFilesTab::Result;
                        this.refresh_workspace(cx);
                        this.load_incoming(cx);
                    }
                    Ok(Err(error)) => this.fail_with_retry(error, RetryAction::Update, cx),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 清理工作副本：解除中断操作留下的锁定（E155004）并回收未用空间。
    pub fn run_cleanup(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::cleanup(&path)
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Cleanup, &handle, cx);
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok(_)) => {
                        this.notice =
                            Some(this.lang().pick("清理完成", "Cleanup complete").to_string());
                        this.refresh_workspace(cx);
                    }
                    Ok(Err(error)) => this.error = Some(error),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_checkout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.checkout_url.read(cx).value().to_string();
        let path = self.checkout_path.read(cx).value().to_string();
        if url.trim().is_empty() || path.trim().is_empty() {
            self.error = Some(
                self.lang()
                    .pick(
                        "请填写仓库地址和目标目录",
                        "Repository URL and target folder are required",
                    )
                    .into(),
            );
            cx.notify();
            return;
        }
        self.checkout_error = None;
        // 目标目录按下发时的值定格，用户随后改输入框也不会影响本次检出。
        let target = path.clone();
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::checkout(&url, &target, None)
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Checkout, &handle, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.await;
            let _ = this.update_in(cx, |this, _window, cx| {
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok(output)) => {
                        this.notice = Some(
                            output
                                .lines()
                                .last()
                                .unwrap_or(this.lang().pick("检出完成", "Checked out"))
                                .to_string(),
                        );
                        this.open_workspace(path.clone(), cx);
                        this.set_page(Page::Workspace, cx);
                    }
                    // 失败文案直接落进检出页，本地化报错不依赖是否含英文 "Error"。
                    Ok(Err(error)) => {
                        if let Some((kind, server, suggested)) =
                            crate::connection::parse_connection_failure(&error)
                        {
                            this.prompt = Some(ConnectionPrompt {
                                kind,
                                server,
                                suggested_username: suggested,
                                legacy_tls: true,
                                trust_certificate: true,
                                remember: true,
                                error: None,
                            });
                            this.pending_retry = Some(RetryAction::Checkout);
                        }
                        this.checkout_error = Some(error);
                    }
                    Err(error) => this.checkout_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 中止检出并清掉结果态；已写入磁盘的半成品目录由用户自行处理。
    pub fn cancel_checkout(&mut self, cx: &mut Context<Self>) {
        self.checkout_error = None;
        self.cancel_task(cx);
    }

    /// 打开远端浏览浮层：先解析仓库根，再懒加载根目录。
    pub fn browse_remote(&mut self, cx: &mut Context<Self>) {
        let url = self.checkout_url.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.checkout_error = Some(
                self.lang()
                    .pick("请先填写仓库地址", "Enter a repository URL first")
                    .into(),
            );
            cx.notify();
            return;
        }
        self.start_remote_browse(url, RemoteBrowseTarget::Checkout, cx);
    }

    /// 从 Switch 对话框打开仓库浏览，选中目录后回填目标分支 URL。
    pub fn browse_switch_remote(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.switch_dialog.as_ref() else {
            return;
        };
        let seed = switch_browse_seed(
            &dialog.url.read(cx).value(),
            self.info
                .as_ref()
                .map(|info| info.url.as_str())
                .unwrap_or_default(),
        );
        if seed.is_empty() {
            return;
        }
        self.start_remote_browse(seed, RemoteBrowseTarget::Switch, cx);
    }

    fn start_remote_browse(
        &mut self,
        url: String,
        target: RemoteBrowseTarget,
        cx: &mut Context<Self>,
    ) {
        self.remote_browse_generation += 1;
        let generation = self.remote_browse_generation;
        self.remote_browse_target = target;
        self.remote_browse_seed = url.clone();
        self.remote_browse = Some(RemoteBrowse::begin(generation));
        cx.notify();
        let seed = url.clone();
        let handle = svn_bridge::spawn(async move {
            // 仓库地址不是本地目录，必须作为命令参数传入；否则子进程会因
            // 工作目录不存在而报出「SVN 未安装」的误导错误。
            svn_core::svn::connection_info(&seed)
                .await
                .map(|info| info.repository_root)
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if this.remote_browse_generation != generation {
                    return;
                }
                match result {
                    Ok(Ok(root)) => this.open_remote_root(root, &url, generation, cx),
                    Ok(Err(error)) => this.fail_remote_browse(ROOT.to_string(), error, cx),
                    Err(error) => this.fail_remote_browse(ROOT.to_string(), error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    /// 仓库根就绪后定位到已填写的地址，并加载根目录条目。
    fn open_remote_root(
        &mut self,
        root: String,
        url: &str,
        generation: usize,
        cx: &mut Context<Self>,
    ) {
        let root = root.trim_end_matches('/').to_string();
        let mut preload: Vec<String> = Vec::new();
        if let Some(browse) = self.remote_browse.as_mut() {
            browse.root = root.clone();
            browse.loading.remove(ROOT);
            if let Some(relative) = path_under_root(&root, url) {
                for ancestor in ancestor_paths(&relative) {
                    browse.expanded.insert(ancestor.clone());
                    preload.push(ancestor);
                }
                browse.selected = Some(relative);
            }
        }
        cx.notify();
        self.load_remote_dir(ROOT.to_string(), generation, cx);
        // 预选展开的祖先链同样要加载，否则出现「已展开却看不到子项」的空档。
        for ancestor in preload {
            self.load_remote_dir(ancestor, generation, cx);
        }
    }

    /// 懒加载一个远端目录，重复请求由 loading 集合挡住。
    fn load_remote_dir(&mut self, path: String, generation: usize, cx: &mut Context<Self>) {
        let Some(browse) = self.remote_browse.as_mut() else {
            return;
        };
        if browse.generation != generation
            || browse.loading.contains(&path)
            || browse.entries.contains_key(&path)
        {
            return;
        }
        let url = browse.url_for(&path);
        browse.error = None;
        browse.failed = None;
        browse.loading.insert(path.clone());
        cx.notify();
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::remote_list(&url, None)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                let Some(browse) = this.remote_browse.as_mut() else {
                    return;
                };
                if browse.generation != generation {
                    return;
                }
                browse.loading.remove(&path);
                match result {
                    Ok(Ok(entries)) => {
                        browse.entries.insert(path, entries);
                    }
                    Ok(Err(error)) => this.fail_remote_browse_inner(path, error, cx),
                    Err(error) => {
                        this.fail_remote_browse_inner(path, error.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 记录浏览失败：认证与证书问题交给连接浮层，其余留在浮层内联重试。
    fn fail_remote_browse(&mut self, path: String, message: String, cx: &mut Context<Self>) {
        self.fail_remote_browse_inner(path, message, cx);
        cx.notify();
    }

    fn fail_remote_browse_inner(&mut self, path: String, message: String, cx: &mut Context<Self>) {
        let connection = crate::connection::parse_connection_failure(&message).is_some();
        if let Some(browse) = self.remote_browse.as_mut() {
            browse.failed = Some(path);
            if !connection {
                browse.error = Some(message.clone());
            }
        }
        if connection {
            self.fail_with_retry(message, RetryAction::BrowseRemote, cx);
        } else {
            self.error = Some(message);
        }
    }

    /// 展开目录（必要时加载）并选中它；文件不可选中。
    pub fn open_remote_dir(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(browse) = self.remote_browse.as_mut() else {
            return;
        };
        let generation = browse.generation;
        browse.selected = Some(path.clone());
        browse.expanded.insert(path.clone());
        let cached = browse.entries.contains_key(&path);
        let loading = browse.loading.contains(&path);
        cx.notify();
        if !cached && !loading {
            self.load_remote_dir(path, generation, cx);
        }
    }

    /// 折叠一个已展开的目录，缓存保留以便再次展开。
    pub fn toggle_remote_dir(&mut self, path: String, cx: &mut Context<Self>) {
        if self.remote_browse.is_none() {
            return;
        }
        let expanded = self
            .remote_browse
            .as_ref()
            .map(|browse| browse.expanded.contains(&path))
            .unwrap_or(false);
        if !expanded {
            self.open_remote_dir(path, cx);
            return;
        }
        if let Some(browse) = self.remote_browse.as_mut() {
            browse.expanded.remove(&path);
            cx.notify();
        }
    }

    /// 重试最近一次失败的目录；仓库根还没解析出来时整轮重来。
    pub fn retry_remote_browse(&mut self, cx: &mut Context<Self>) {
        let Some(browse) = self.remote_browse.clone() else {
            return;
        };
        if browse.root.is_empty() {
            if !browse.loading.contains(ROOT) && !self.remote_browse_seed.is_empty() {
                let seed = self.remote_browse_seed.clone();
                let target = self.remote_browse_target;
                self.start_remote_browse(seed, target, cx);
            }
            return;
        }
        let path = browse.failed.clone().unwrap_or_else(|| ROOT.to_string());
        self.load_remote_dir(path, browse.generation, cx);
    }

    pub fn close_remote_browse(&mut self, cx: &mut Context<Self>) {
        self.remote_browse_generation += 1;
        self.remote_browse = None;
        cx.notify();
    }

    /// 把选中的远端目录写回检出地址或 Switch 目标地址，浮层随之关闭。
    pub fn confirm_remote_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browse) = self.remote_browse.clone() else {
            return;
        };
        self.remote_browse_generation += 1;
        self.remote_browse = None;
        if let Some(selected) = browse.selected.clone() {
            let url = browse.url_for(&selected);
            let input = match self.remote_browse_target {
                RemoteBrowseTarget::Checkout => Some(self.checkout_url.clone()),
                RemoteBrowseTarget::Switch => {
                    self.switch_dialog.as_ref().map(|dialog| dialog.url.clone())
                }
            };
            let Some(input) = input else { return };
            input.update(cx, |state, cx| state.set_value(url, window, cx));
        }
        cx.notify();
    }

    pub fn pick_checkout_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = self.checkout_path.clone();
        cx.spawn_in(window, async move |_this, cx| {
            if let Some(folder) = svn_bridge::pick_folder().await {
                let _ = cx.update(|window, cx| {
                    entity.update(cx, |state, cx| state.set_value(folder, window, cx));
                });
            }
        })
        .detach();
    }

    pub fn apply_svn_executable(&mut self, executable: Option<String>, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let requested = executable.clone();
        let explicit = executable.is_some();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::configure_svn_executable(requested.as_deref(), None)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(info) => {
                        let version = info.version.clone();
                        if let Some(executable) = executable {
                            this.cfg.svn_executable = executable;
                            this.cfg.save();
                        }
                        this.runtime = Some(info);
                        this.svn_setup_needed = false;
                        this.svn_setup_error = None;
                        this.notice = Some(format!(
                            "{} {}",
                            this.lang().pick("已启用 SVN", "SVN ready"),
                            version
                        ));
                        // 探测成功后再恢复工作副本，避免抢在未解析出可执行路径时发命令；
                        // 启动探测只消费一次，后续设置页重试不重复触发。
                        let restore_pending = std::mem::take(&mut this.startup_restore_pending);
                        if (explicit || restore_pending)
                            && this.current_path.is_some()
                            && !this.loading
                        {
                            this.refresh_workspace(cx);
                        }
                    }
                    Err(error) => {
                        if this.runtime.is_none() {
                            this.svn_setup_needed = true;
                            this.svn_setup_error = Some(error);
                        } else {
                            this.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_filter_rules(&mut self, cx: &mut Context<Self>) {
        self.cfg.filter_rules = self.settings_filter_rules.read(cx).value().to_string();
        self.cfg.save();
        self.notice = Some(
            self.lang()
                .pick("过滤规则已保存", "Filter rules saved")
                .into(),
        );
        cx.notify();
    }

    /// 当前「打开方式」对应编辑器的显示名称。
    pub fn editor_name(&self) -> String {
        match self.cfg.editor_preset.as_str() {
            "vscode" => "VS Code".into(),
            "cursor" => "Cursor".into(),
            "sublime" => "Sublime Text".into(),
            "zed" => "Zed".into(),
            "idea" => "IntelliJ IDEA".into(),
            "custom" => {
                let command = self.cfg.editor_command.trim();
                if command.is_empty() {
                    self.lang()
                        .pick("系统默认应用", "System default app")
                        .into()
                } else {
                    command
                        .split_whitespace()
                        .next()
                        .unwrap_or(command)
                        .to_string()
                }
            }
            _ => self
                .lang()
                .pick("系统默认应用", "System default app")
                .into(),
        }
    }

    /// 工具栏按钮提示语，例如「用 VS Code 打开」。
    pub fn editor_tooltip(&self) -> String {
        let name = self.editor_name();
        match self.lang() {
            Lang::ZhCn => format!("用 {name} 打开"),
            Lang::EnUs => format!("Open in {name}"),
        }
    }

    pub fn set_editor_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        let preset = match preset {
            "vscode" | "cursor" | "sublime" | "zed" | "idea" | "custom" => preset,
            _ => "system",
        };
        if self.cfg.editor_preset == preset {
            return;
        }
        self.cfg.editor_preset = preset.to_string();
        self.cfg.save();
        cx.notify();
    }

    pub fn save_editor_command(&mut self, cx: &mut Context<Self>) {
        let command = self
            .settings_editor_command
            .read(cx)
            .value()
            .trim()
            .to_string();
        self.cfg.editor_command = command.clone();
        if !command.is_empty() {
            self.cfg.editor_preset = "custom".into();
        } else if self.cfg.editor_preset == "custom" {
            self.cfg.editor_preset = "system".into();
        }
        self.cfg.save();
        self.notice = Some(
            self.lang()
                .pick("外部编辑器已保存", "External editor saved")
                .into(),
        );
        cx.notify();
    }

    /// 用设置中的开发编辑器打开文件，未配置时回退到系统默认应用。
    ///
    /// 预设编辑器在本机不可用时会回退，并提示用户，避免静默地什么都没发生。
    pub fn open_in_editor(&mut self, path: &str, cx: &mut Context<Self>) {
        let preset = self.cfg.editor_preset.clone();
        let custom = self.cfg.editor_command.clone();
        let configured = matches!(
            preset.as_str(),
            "vscode" | "cursor" | "sublime" | "zed" | "idea"
        ) || (preset == "custom" && !custom.trim().is_empty());
        if configured && !svn_bridge::editor_available(&preset, &custom) {
            let name = self.editor_name();
            self.notice = Some(match self.lang() {
                Lang::ZhCn => format!("未检测到 {name}，已用系统默认应用打开"),
                Lang::EnUs => {
                    format!("{name} not found; opened with the system default app")
                }
            });
        }
        svn_bridge::open_editor(&preset, &custom, path);
        cx.notify();
    }

    /// 顶栏「打开」按钮：选中了文件就按打开方式直接打开该文件（与差异面板一致，
    /// 系统默认时走 OS 文件关联而非文本编辑）；没有选中文件时打开工作区目录——
    /// 自定义编辑器可用则在编辑器中打开工程，否则回退文件管理器。
    pub fn open_from_toolbar(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let preset = self.cfg.editor_preset.clone();
        let custom = self.cfg.editor_command.clone();
        let configured = matches!(
            preset.as_str(),
            "vscode" | "cursor" | "sublime" | "zed" | "idea"
        ) || (preset == "custom" && !custom.trim().is_empty());
        let available = !configured || svn_bridge::editor_available(&preset, &custom);
        if configured && !available {
            let name = self.editor_name();
            self.notice = Some(match self.lang() {
                Lang::ZhCn => format!("未检测到 {name}，已用系统默认应用打开"),
                Lang::EnUs => {
                    format!("{name} not found; opened with the system default app")
                }
            });
        }
        let target = match self.selected_file.clone() {
            Some(file) if file != "." => workspace_join(&workspace, &file)
                .map(|joined| joined.to_string_lossy().into_owned())
                .unwrap_or(file),
            _ => workspace.clone(),
        };
        if available {
            svn_bridge::open_editor(&preset, &custom, &target);
        } else {
            svn_bridge::open_in("default", &target);
        }
        cx.notify();
    }

    /// 设置页选择外部比对工具预设。
    pub fn set_diff_tool_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        let preset = if svn_bridge::DIFF_TOOL_PRESETS.contains(&preset) {
            preset
        } else {
            "none"
        };
        if self.cfg.diff_tool_preset == preset {
            return;
        }
        self.cfg.diff_tool_preset = preset.to_string();
        self.cfg.save();
        cx.notify();
    }

    /// 保存自定义比对工具路径；非空即切换到 `custom` 预设。
    pub fn save_diff_tool_path(&mut self, cx: &mut Context<Self>) {
        let path = self
            .settings_diff_tool_path
            .read(cx)
            .value()
            .trim()
            .to_string();
        self.cfg.diff_tool_path = path.clone();
        self.cfg.diff_tool_preset = if path.is_empty() {
            "none".into()
        } else {
            "custom".into()
        };
        self.cfg.save();
        self.notice = Some(
            self.lang()
                .pick("外部比对工具已保存", "External compare tool saved")
                .into(),
        );
        cx.notify();
    }

    /// 用两份样例内容立刻启动外部比对工具，供设置页「测试」按钮使用。
    pub fn test_diff_tool(&mut self, cx: &mut Context<Self>) {
        let preset = self.cfg.diff_tool_preset.clone();
        let custom = self.cfg.diff_tool_path.clone();
        if preset == "none" {
            self.notice = Some(
                self.lang()
                    .pick(
                        "请先选择外部比对工具",
                        "Pick an external compare tool first",
                    )
                    .into(),
            );
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let dir = external_diff_dir("test")?;
                let left = write_diff_side(&dir, "left", "sample.txt", "one\ntwo\nthree\n")?;
                let right = write_diff_side(&dir, "right", "sample.txt", "one\n2\nthree\nfour\n")?;
                svn_bridge::launch_diff_tool(&preset, &custom, &left, &right, None, None)
            })
            .await;
            let _ = this.update(cx, |this, cx| this.report_external_diff(result, cx));
        })
        .detach();
    }

    /// 工作区差异的外部比对：左侧为 BASE（导出到临时目录），右侧为工作副本本体，
    /// 外部工具里保存即直接改回工作副本。
    pub fn open_external_diff(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let Some(file) = self.selected_file.clone() else {
            return;
        };
        let preset = self.cfg.diff_tool_preset.clone();
        let custom = self.cfg.diff_tool_path.clone();
        let Some(working) = workspace_join(&workspace, &file) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let base = svn_core::svn::cat(&workspace, &file, "BASE")
                    .await
                    .map_err(|e| e.to_string())?;
                let dir = external_diff_dir("workspace")?;
                let name = diff_display_name(&file);
                let base_path = write_diff_side(&dir, "base", &name, &base)?;
                svn_bridge::launch_diff_tool(&preset, &custom, &base_path, &working, None, None)
            })
            .await;
            let _ = this.update(cx, |this, cx| this.report_external_diff(result, cx));
        })
        .detach();
    }

    /// 日志版本差异的外部比对：新旧修订各导出一份临时文件；
    /// 新增或删除的文件用空内容占位，让外部工具仍能展示单侧变化。
    pub fn open_external_log_diff(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.log_diff.clone() else {
            return;
        };
        self.open_external_revision_diff(diff, "log", cx);
    }

    /// 冲突的外部比对：本地/仓库/共同祖先各写一份临时文件（保留原文件名以命中
    /// 语法高亮），有祖先时以工作副本本体为合并输出，可直接在外部工具里保存结果。
    pub fn open_external_conflict_diff(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let Some(file) = self.conflict.owner_file.clone() else {
            return;
        };
        let Some(details) = self.conflict.details.clone() else {
            return;
        };
        let (Some(local), Some(incoming)) = (details.local.clone(), details.incoming.clone())
        else {
            self.error = Some(
                self.lang()
                    .pick(
                        "该冲突缺少本地或仓库版本，无法用外部工具比对。",
                        "This conflict has no local or repository side to compare.",
                    )
                    .into(),
            );
            cx.notify();
            return;
        };
        let preset = self.cfg.diff_tool_preset.clone();
        let custom = self.cfg.diff_tool_path.clone();
        let base = details.base.clone();
        let Some(working) = workspace_join(&workspace, &file) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                let dir = external_diff_dir("conflict")?;
                let name = diff_display_name(&file);
                let left = write_diff_side(&dir, "LOCAL", &name, &local)?;
                let right = write_diff_side(&dir, "REPOSITORY", &name, &incoming)?;
                let base_path = match &base {
                    Some(base) => Some(write_diff_side(&dir, "BASE", &name, base)?),
                    None => None,
                };
                // 没有共同祖先时退化为两栏比对，不传合并输出，避免工具把
                // 工作副本文件误当成第三栏输入。
                let result_target = if base_path.is_some() {
                    Some(working.as_path())
                } else {
                    None
                };
                svn_bridge::launch_diff_tool(
                    &preset,
                    &custom,
                    &left,
                    &right,
                    base_path.as_deref(),
                    result_target,
                )
            })
            .await;
            let _ = this.update(cx, |this, cx| this.report_external_diff(result, cx));
        })
        .detach();
    }

    pub(crate) fn report_external_diff(
        &mut self,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.notice = Some(
                    self.lang()
                        .pick(
                            "已在外部比对工具中打开",
                            "Opened in the external compare tool",
                        )
                        .into(),
                );
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    /// 外部比对按钮的悬停提示，例如「用 Beyond Compare 比对」。
    pub fn diff_tool_tooltip(&self) -> String {
        let name = diff_tool_display_name(&self.cfg.diff_tool_preset, &self.cfg.diff_tool_path);
        match self.lang() {
            Lang::ZhCn => format!("用 {name} 比对"),
            Lang::EnUs => format!("Compare in {name}"),
        }
    }

    /// 把当前配置与缓存密码同步给 `svn-core`。
    fn apply_proxy_settings(&mut self) -> Result<(), String> {
        let mode = proxy_mode_from_cfg(&self.cfg.proxy_mode);
        let config = proxy_config_from_cfg(&self.cfg, &self.proxy_password);
        svn_core::svn::configure_proxy(mode, config).map_err(|error| error.to_string())
    }

    pub fn set_proxy_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        let mode = match mode {
            "off" | "manual" => mode,
            _ => "auto",
        };
        if self.cfg.proxy_mode == mode {
            return;
        }
        self.cfg.proxy_mode = mode.to_string();
        self.cfg.save();
        // 切到手动模式时地址往往还没填，校验错误留到「保存并应用」。
        let _ = self.apply_proxy_settings();
        if mode == "auto" {
            self.refresh_proxy_detection(cx);
        }
        cx.notify();
    }

    pub fn save_proxy_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.settings_proxy_host.read(cx).value().trim().to_string();
        let port = match parse_proxy_port(&self.settings_proxy_port.read(cx).value()) {
            Ok(port) => port,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let username = self
            .settings_proxy_username
            .read(cx)
            .value()
            .trim()
            .to_string();
        let password_input = self.settings_proxy_password.read(cx).value().to_string();
        let exceptions = self
            .settings_proxy_exceptions
            .read(cx)
            .value()
            .trim()
            .to_string();
        let password_submitted = !password_input.is_empty();

        let old_account = (!self.cfg.proxy_username.trim().is_empty()).then(|| {
            (
                self.cfg.proxy_host.clone(),
                parse_proxy_port(&self.cfg.proxy_port).ok().flatten(),
                self.cfg.proxy_username.clone(),
            )
        });
        let new_account = (!username.is_empty()).then(|| (host.clone(), port, username.clone()));

        if password_submitted && !username.is_empty() {
            self.proxy_password = password_input;
        } else if password_submitted || old_account != new_account {
            // 未填写账号，或账号/地址变了而密码留空，旧密码不再适用。
            self.proxy_password.clear();
        }

        self.cfg.proxy_host = host;
        self.cfg.proxy_port = port.map(|port| port.to_string()).unwrap_or_default();
        self.cfg.proxy_username = username;
        self.cfg.proxy_exceptions = exceptions;
        self.cfg.save();

        if let Err(error) = self.apply_proxy_settings() {
            self.error = Some(error);
            cx.notify();
            return;
        }

        // 钥匙串可能阻塞或弹出授权，放到后台线程处理。
        let password = self.proxy_password.clone();
        let password_changed = password_submitted && !self.cfg.proxy_username.is_empty();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    if let Some((host, port, username)) = old_account {
                        if new_account.as_ref() != Some(&(host.clone(), port, username.clone())) {
                            let _ = svn_core::svn::keychain::forget_proxy_password(
                                &host, port, &username,
                            );
                        }
                    }
                    if password_changed {
                        if let Some((host, port, username)) = new_account {
                            if !password.is_empty() {
                                svn_core::svn::keychain::remember_proxy_password(
                                    &host, port, &username, &password,
                                )
                                .map_err(|error| error.to_string())?;
                            }
                        }
                    }
                    Ok(())
                })
                .await
                .map_err(|error| format!("代理密码保存中断: {error}"))?
            })
            .await;
            if let Err(error) = result {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();

        if password_submitted {
            self.settings_proxy_password
                .update(cx, |state, cx| state.set_value(String::new(), window, cx));
        }
        self.notice = Some(
            self.lang()
                .pick("网络代理配置已保存", "Proxy settings saved")
                .into(),
        );
        cx.notify();
    }

    pub fn refresh_proxy_detection(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let detected = svn_bridge::run(async {
                tokio::task::spawn_blocking(svn_core::svn::detect_system_proxy)
                    .await
                    .map_err(|error| format!("系统代理检测中断: {error}"))
            })
            .await
            .unwrap_or(None);
            let _ = this.update(cx, |this, cx| {
                this.proxy_detected = detected;
                cx.notify();
            });
        })
        .detach();
    }

    /// 选择主题：`light`、`dark` 或 `auto`（跟随系统）。
    pub fn set_theme(&mut self, theme: &str, cx: &mut Context<Self>) {
        let theme = match theme.to_ascii_lowercase().as_str() {
            "light" => "light",
            "dark" => "dark",
            _ => "auto",
        };
        if self.cfg.theme != theme {
            self.cfg.theme = theme.into();
            self.cfg.save();
        }
        self.apply_theme_preference(cx);
        cx.notify();
    }

    /// 按当前偏好重新应用主题，并同步原生窗口外观。
    fn apply_theme_preference(&self, cx: &mut Context<Self>) {
        cx.set_window_appearance(theme_appearance_preference(&self.cfg.theme));
        Theme::change(
            resolve_theme_mode(&self.cfg.theme, cx.window_appearance()),
            None,
            cx,
        );
    }

    /// 工具栏按钮：在当前实际主题的相反模式间切换。
    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let theme = if cx.theme().is_dark() {
            "light"
        } else {
            "dark"
        };
        self.set_theme(theme, cx);
    }

    /// 占位符写在各输入框自己的子组件状态里，语言切换后必须重新写入，
    /// 否则英文界面会残留中文提示。
    fn sync_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        macro_rules! placeholder {
            ($field:ident, $zh:expr, $en:expr) => {
                let text = lang.pick($zh, $en);
                self.$field
                    .update(cx, |state, cx| state.set_placeholder(text, window, cx));
            };
        }
        placeholder!(file_search, "搜索文件…", "Search files…");
        placeholder!(commit_message, "填写提交说明…", "Commit message…");
        placeholder!(
            conflict_editor,
            "在此编辑合并结果…",
            "Edit the merged result here…"
        );
        placeholder!(auth_username, "账号", "Username");
        placeholder!(auth_password, "密码", "Password");
        placeholder!(commit_search, "筛选待提交文件…", "Filter files to commit…");
        placeholder!(log_keyword, "搜索提交说明…", "Search commit messages…");
        placeholder!(log_author, "作者（精确匹配）", "Author (exact match)");
        placeholder!(
            settings_svn_path,
            "svn 可执行文件路径（留空自动探测）",
            "Path to the svn executable (empty to auto-detect)"
        );
        placeholder!(
            settings_proxy_username,
            "代理账号（可选）",
            "Proxy username (optional)"
        );
        placeholder!(
            settings_proxy_password,
            "代理密码（留空保持不变）",
            "Proxy password (empty keeps the current one)"
        );
        placeholder!(
            settings_diff_tool_path,
            "外部比对工具可执行文件完整路径",
            "Full path to the external diff tool executable"
        );
        placeholder!(prop_search, "搜索项目文件…", "Search project files…");
        placeholder!(
            prop_name_input,
            "属性名，例如 svn:ignore",
            "Property name, e.g. svn:ignore"
        );
        placeholder!(
            prop_value_input,
            "属性值（可为多行）",
            "Property value (multi-line allowed)"
        );
        placeholder!(
            blame_file,
            "工作副本内文件路径",
            "File path inside the working copy"
        );
        placeholder!(
            sidebar_search,
            "搜索分组、名称或路径…",
            "Search groups, names or paths…"
        );
    }

    pub fn set_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let next = if Lang::from_code(code) == Lang::EnUs {
            "en-US"
        } else {
            "zh-CN"
        };
        let changed = self.cfg.language != next;
        if changed {
            self.cfg.language = next.into();
            self.cfg.save();
            // 提示文案是按下发时的语言定格的字符串，切语言后无法回译，先清掉避免中英混排。
            self.notice = None;
        }
        self.sync_component_locale();
        self.sync_placeholders(window, cx);
        crate::menu::refresh(self.lang(), cx);
        // 已创建的日期选择器持有自己的渲染状态，语言变化后需要重新布局，
        // 日历弹层里的月份与星期文案才会跟着切换。
        self.log_date_from.update(cx, |_, cx| cx.notify());
        self.log_date_to.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn toggle_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.lang() == Lang::ZhCn {
            "en-US"
        } else {
            "zh-CN"
        };
        self.set_language(next, window, cx);
    }

    pub fn search_properties(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let query = self.prop_search.read(cx).value().to_string();
        if query.trim().is_empty() {
            self.prop_results.clear();
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::workspace_search(&workspace, &query)
                    .map(|items| items.into_iter().take(400).collect::<Vec<_>>())
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(items) => this.prop_results = items,
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 从工作区右键直接跳转属性页：回填搜索框并选中该文件，免手动搜索。
    pub fn open_properties_for(
        &mut self,
        file: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_page(Page::Properties, cx);
        self.prop_search.update(cx, |state, cx| {
            state.set_value(file.clone(), window, cx);
        });
        self.search_properties(cx);
        self.select_property_file(file, cx);
    }

    pub fn select_property_file(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        self.prop_selected_file = Some(file.clone());
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::property_details(&workspace, &file)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(details) => this.prop_selected = Some(details),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn edit_property_value(
        &mut self,
        name: String,
        value: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prop_name_input
            .update(cx, |state, cx| state.set_value(name, window, cx));
        self.prop_value_input.update(cx, |state, cx| {
            state.set_value(value.unwrap_or_default(), window, cx)
        });
        cx.notify();
    }

    pub fn clear_property_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prop_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.prop_value_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub fn save_property_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.prop_name_input.read(cx).value().to_string();
        let value = self.prop_value_input.read(cx).value().to_string();
        if name.trim().is_empty() {
            self.error = Some(
                self.lang()
                    .pick("请填写属性名", "Enter a property name")
                    .into(),
            );
            cx.notify();
            return;
        }
        self.apply_property(name, Some(value), window, cx);
    }

    pub fn delete_property_form(
        &mut self,
        fallback: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = self.prop_name_input.read(cx).value().to_string();
        let name = if typed.trim().is_empty() {
            fallback.unwrap_or_default()
        } else {
            typed
        };
        if name.trim().is_empty() {
            self.error = Some(
                self.lang()
                    .pick("请选择或填写要删除的属性", "Choose a property to delete")
                    .into(),
            );
            cx.notify();
            return;
        }
        self.apply_property(name, None, window, cx);
    }

    pub fn delete_property_named(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_property(name, None, window, cx);
    }

    fn apply_property(
        &mut self,
        name: String,
        value: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(workspace), Some(file)) =
            (self.current_path.clone(), self.prop_selected_file.clone())
        else {
            return;
        };
        self.busy = true;
        cx.notify();
        let property_value = value.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::set_property(&workspace, &file, &name, property_value.as_deref())
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        this.notice = Some(
                            if value.is_some() {
                                this.lang().pick("属性已保存", "Property saved")
                            } else {
                                this.lang().pick("属性已删除", "Property deleted")
                            }
                            .to_string(),
                        );
                        this.prop_value_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        if let Some(file) = this.prop_selected_file.clone() {
                            this.select_property_file(file, cx);
                        }
                        this.refresh_workspace(cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 打开属性页的文件操作输入浮层。Relocate 作用于工作副本，其余针对当前选中项。
    pub fn open_file_op(&mut self, kind: FileOpKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let file = self.prop_selected_file.clone().unwrap_or_default();
        let info_url = self
            .prop_selected
            .as_ref()
            .and_then(|details| details.info.as_ref())
            .map(|info| info.url.clone())
            .or_else(|| self.info.as_ref().map(|info| info.url.clone()))
            .unwrap_or_default();
        if (kind != FileOpKind::Delete && info_url.is_empty())
            || (kind != FileOpKind::Relocate && file.is_empty())
        {
            return;
        }
        // 打开新浮层时清掉上一次操作的残留报错，避免成功执行后旧横幅误导。
        self.error = None;
        let placeholder = match kind {
            FileOpKind::Restore => self
                .lang()
                .pick("目标版本号，例如 3", "Target revision, e.g. 3"),
            FileOpKind::Move => self.lang().pick(
                "目标路径（工作副本内绝对或相对，含新文件名）",
                "Destination path inside the working copy (absolute or relative)",
            ),
            FileOpKind::Relocate => self.lang().pick(
                "新的仓库根 URL（本机可填绝对路径）",
                "New repository root URL (local path allowed)",
            ),
            FileOpKind::CancelAdd | FileOpKind::Delete => {
                self.lang().pick("无需输入", "No input needed")
            }
        };
        let prefill = match kind {
            FileOpKind::Move => format!("{workspace}/{file}"),
            // Relocate 作用于整个工作副本，预填根 URL 而不是当前选中文件的 URL。
            FileOpKind::Relocate => self
                .info
                .as_ref()
                .map(|info| info.url.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        if !prefill.is_empty() {
            input.update(cx, |state, cx| state.set_value(prefill, window, cx));
        }
        self.file_op = Some(FileOpDialog {
            kind,
            file,
            input,
            error: None,
            versioned: self
                .prop_selected
                .as_ref()
                .is_some_and(|details| details.info.is_some()),
        });
        cx.notify();
    }

    pub fn close_file_op(&mut self, cx: &mut Context<Self>) {
        self.file_op = None;
        cx.notify();
    }

    pub fn submit_file_op(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.file_op.clone() else {
            return;
        };
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let lang = self.lang();
        let value = dialog.input.read(cx).value().trim().to_string();
        // 本机仓库常直接粘贴绝对路径，重定位时补全 file:// 前缀。
        let value = if dialog.kind == FileOpKind::Relocate {
            relocate_url_input(&value)
        } else {
            value
        };
        let problem = match dialog.kind {
            FileOpKind::Restore if parse_positive_revision(&value).is_none() => Some(lang.pick(
                "请输入有效的正整数版本号（可带 r 前缀）",
                "Enter a valid revision number (r-prefix allowed)",
            )),
            FileOpKind::Move if !valid_move_destination(&value) => Some(lang.pick(
                "请填写不含 .svn 目录段的目标路径",
                "Enter a destination path outside .svn",
            )),
            FileOpKind::Move
                if std::path::Path::new(&value).is_absolute()
                    && move_destination(&workspace, &value).is_none() =>
            {
                Some(lang.pick(
                    "目标必须位于当前工作副本内",
                    "Destination must be inside the working copy",
                ))
            }
            FileOpKind::Relocate if !valid_relocate_url(&value) => Some(lang.pick(
                "URL 需以 http/https/svn/svn+ssh/file 开头（本机仓库可直接填绝对路径）",
                "URL must start with http/https/svn/svn+ssh/file (a local absolute path works too)",
            )),
            _ => None,
        };
        if let Some(message) = problem {
            if let Some(open) = self.file_op.as_mut() {
                open.error = Some(message.to_string());
            }
            cx.notify();
            return;
        }
        self.file_op = None;
        self.run_file_op(workspace, value, dialog, window, cx);
    }

    fn run_file_op(
        &mut self,
        workspace: String,
        value: String,
        dialog: FileOpDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = dialog.kind;
        let versioned = dialog.versioned;
        let file = dialog.file;
        self.busy = true;
        cx.notify();
        let file_for_task = file.clone();
        let value_for_task = value.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = svn_bridge::run(async move {
                match kind {
                    FileOpKind::Restore => {
                        svn_core::svn::restore_file_revision(
                            &workspace,
                            &file_for_task,
                            parse_positive_revision(&value_for_task).unwrap_or(0),
                        )
                        .await
                    }
                    FileOpKind::CancelAdd => {
                        svn_core::svn::cancel_add(&workspace, &file_for_task).await
                    }
                    FileOpKind::Move => {
                        // svn-core 只接受工作副本相对路径；绝对路径换算后再传。
                        let destination =
                            move_destination(&workspace, &value_for_task).unwrap_or(value_for_task);
                        svn_core::svn::move_target(&workspace, &file_for_task, &destination).await
                    }
                    FileOpKind::Relocate => {
                        svn_core::svn::relocate(&workspace, &value_for_task).await
                    }
                    FileOpKind::Delete => {
                        if versioned {
                            svn_core::svn::delete(&workspace, std::slice::from_ref(&file_for_task))
                                .await
                        } else {
                            svn_core::svn::delete_unversioned_files(
                                &workspace,
                                std::slice::from_ref(&file_for_task),
                            )
                            .map(|_| String::new())
                            .map_err(svn_core::svn::SvnError::CommandFailed)
                        }
                    }
                }
                .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.busy = false;
                match result {
                    Ok(_) => this.finish_file_op(kind, &file, &value, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_file_op(
        &mut self,
        kind: FileOpKind,
        file: &str,
        destination: &str,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang();
        self.notice = Some(
            match kind {
                FileOpKind::Restore => lang.pick("已还原所选文件", "File restored"),
                FileOpKind::CancelAdd => lang.pick("已取消加入", "Added node unversioned"),
                FileOpKind::Move => lang.pick("已移动到目标路径", "Moved to destination"),
                FileOpKind::Relocate => lang.pick("已重定位工作副本", "Working copy relocated"),
                FileOpKind::Delete => lang.pick("已删除所选目标", "Target deleted"),
            }
            .to_string(),
        );
        match kind {
            FileOpKind::Move => {
                self.invalidate_selection_if_affected(&[file.to_string()]);
                let relative = self
                    .current_path
                    .as_deref()
                    .and_then(|workspace| move_destination(workspace, destination));
                self.prop_selected = None;
                self.prop_selected_file = relative.clone();
                if let Some(relative) = relative {
                    self.select_property_file(relative, cx);
                }
            }
            FileOpKind::Relocate => {
                // Relocate 不改本地内容，但 info.url 变了，需要重读属性详情。
                if let Some(selected) = self.prop_selected_file.clone() {
                    self.select_property_file(selected, cx);
                }
            }
            FileOpKind::Delete => {
                self.invalidate_selection_if_affected(&[file.to_string()]);
                self.prop_selected = None;
                self.prop_selected_file = None;
            }
            _ => {
                self.invalidate_selection_if_affected(&[file.to_string()]);
                if let Some(selected) = self.prop_selected_file.clone() {
                    self.select_property_file(selected, cx);
                }
            }
        }
        self.refresh_workspace(cx);
    }

    // ---------- 分支 / 标签 / 切换 / 合并 ----------

    pub fn open_branch_dialog(
        &mut self,
        kind: BranchKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.info.is_none() || self.current_path.is_none() {
            return;
        }
        self.error = None;
        let lang = self.lang();
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(lang.pick(
                "分支名称，例如 feature-login",
                "Branch name, e.g. feature-login",
            ))
        });
        let revision = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(lang.pick("源版本（留空 = HEAD）", "Source revision (blank = HEAD)"))
        });
        let message = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(lang.pick("提交说明（必填）", "Log message (required)"))
        });
        self.branch_dialog = Some(BranchDialog {
            kind,
            name,
            revision,
            message,
            switch_after: kind == BranchKind::Branch,
            error: None,
        });
        cx.notify();
    }

    pub fn close_branch_dialog(&mut self, cx: &mut Context<Self>) {
        self.branch_dialog = None;
        cx.notify();
    }

    pub fn set_branch_kind(&mut self, kind: BranchKind, cx: &mut Context<Self>) {
        if let Some(dialog) = self.branch_dialog.as_mut() {
            if dialog.kind != kind {
                dialog.kind = kind;
                dialog.switch_after = kind == BranchKind::Branch;
                dialog.error = None;
                cx.notify();
            }
        }
    }

    pub fn toggle_branch_switch(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.branch_dialog.as_mut() {
            dialog.switch_after = !dialog.switch_after;
            cx.notify();
        }
    }

    pub fn submit_branch_dialog(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.branch_dialog.clone() else {
            return;
        };
        let (Some(_), Some(info)) = (self.current_path.clone(), self.info.clone()) else {
            return;
        };
        let lang = self.lang();
        let name = dialog.name.read(cx).value().trim().to_string();
        let revision_text = dialog.revision.read(cx).value().trim().to_string();
        let message = dialog.message.read(cx).value().trim().to_string();
        let problem = if branch_target_url(&info.repository_root, dialog.kind, &name).is_none() {
            Some(lang.pick(
                "名称不能为空，且不能包含路径分隔符、@ 或空白字符",
                "Name must not be empty or contain path separators, @ or whitespace",
            ))
        } else if !revision_text.is_empty() && parse_positive_revision(&revision_text).is_none() {
            Some(lang.pick(
                "源版本需为正整数（可带 r 前缀），或留空表示 HEAD",
                "Source revision must be a positive integer (r-prefix allowed) or blank for HEAD",
            ))
        } else if message.is_empty() {
            Some(lang.pick("请填写提交说明", "Enter a log message"))
        } else {
            None
        };
        if let Some(message_text) = problem {
            if let Some(open) = self.branch_dialog.as_mut() {
                open.error = Some(message_text.to_string());
            }
            cx.notify();
            return;
        }
        let target =
            branch_target_url(&info.repository_root, dialog.kind, &name).unwrap_or_default();
        let revision = parse_positive_revision(&revision_text);
        let switch_after = dialog.switch_after && dialog.kind == BranchKind::Branch;
        self.branch_dialog = None;
        self.run_branch_create(info.url, target, revision, message, switch_after, cx);
    }

    fn run_branch_create(
        &mut self,
        from_url: String,
        target: String,
        revision: Option<u64>,
        message: String,
        switch_after: bool,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.current_path.clone().unwrap_or_default();
        let kind_label = self
            .lang()
            .pick(
                if switch_after {
                    "创建并切换"
                } else {
                    "创建"
                },
                "create",
            )
            .to_string();
        let handle = svn_bridge::spawn(async move {
            let output = svn_core::svn::create_branch(&from_url, &target, revision, &message)
                .await
                .map_err(|e| e.to_string())?;
            let mut switched: Option<(usize, bool)> = None;
            if switch_after {
                let result = svn_core::svn::switch_with_result(&workspace, &target)
                    .await
                    .map_err(|e| format!("{e}（分支已创建，切换失败）"))?;
                switched = Some((result.files.len(), result.has_conflicts));
            }
            Ok::<_, String>((output, switched))
        });
        self.begin_task(TaskKind::Branch, &handle, cx);
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok((_, switched))) => {
                        let lang = this.lang();
                        let mut notice = format!(
                            "{}: {}",
                            kind_label,
                            lang.pick("分支/标签已创建", "branch/tag created")
                        );
                        if let Some((files, conflicts)) = switched {
                            let detail = if conflicts {
                                lang.pick(
                                    "已切换，存在冲突请先解决",
                                    "switched with conflicts, resolve first",
                                )
                                .to_string()
                            } else {
                                format!(
                                    "{} ({files})",
                                    lang.pick(
                                        "已切换到新分支，文件变更",
                                        "switched, files changed"
                                    )
                                )
                            };
                            notice.push_str(" · ");
                            notice.push_str(&detail);
                            this.set_page(Page::Workspace, cx);
                        }
                        this.notice = Some(notice);
                        this.refresh_workspace(cx);
                        this.load_incoming(cx);
                    }
                    Ok(Err(error)) => this.error = Some(error),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_switch_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.info.clone() else {
            return;
        };
        self.error = None;
        let lang = self.lang();
        let url = cx.new(|cx| {
            InputState::new(window, cx).placeholder(lang.pick(
                "要切换到的分支 URL（本机仓库可填绝对路径）",
                "Branch URL to switch to (local path allowed)",
            ))
        });
        url.update(cx, |state, cx| state.set_value(info.url, window, cx));
        self.switch_dialog = Some(SwitchDialog { url, error: None });
        cx.notify();
    }

    pub fn close_switch_dialog(&mut self, cx: &mut Context<Self>) {
        self.switch_dialog = None;
        self.branch_picker = None;
        if self.remote_browse_target == RemoteBrowseTarget::Switch {
            self.remote_browse_generation += 1;
            self.remote_browse = None;
        }
        cx.notify();
    }

    /// 打开分支选择浮层，后台枚举仓库 trunk/branches/tags 布局。
    pub fn open_branch_picker(&mut self, target: BranchPickerTarget, cx: &mut Context<Self>) {
        let Some(root) = self.info.as_ref().map(|info| info.repository_root.clone()) else {
            return;
        };
        self.branch_picker = Some(BranchPicker {
            target,
            entries: Vec::new(),
            error: None,
            loading: true,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::list_branch_layout(&root)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(picker) = this.branch_picker.as_mut() {
                    picker.loading = false;
                    match result {
                        Ok(entries) => picker.entries = entries,
                        Err(error) => picker.error = Some(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn close_branch_picker(&mut self, cx: &mut Context<Self>) {
        self.branch_picker = None;
        cx.notify();
    }

    /// 点选分支：把 URL 回填到目标输入框并关闭浮层；合并源选中后自动查询未合并版本。
    pub fn pick_branch(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.branch_picker.as_ref().map(|picker| picker.target) else {
            return;
        };
        let input = match target {
            BranchPickerTarget::Switch => {
                self.switch_dialog.as_ref().map(|dialog| dialog.url.clone())
            }
            BranchPickerTarget::MergeSource => self
                .merge_dialog
                .as_ref()
                .map(|dialog| dialog.source.clone()),
        };
        if let Some(input) = input {
            input.update(cx, |state, cx| state.set_value(&url, window, cx));
        }
        self.branch_picker = None;
        if target == BranchPickerTarget::MergeSource && self.merge_dialog.is_some() {
            self.load_merge_eligible(cx);
        }
        cx.notify();
    }

    pub fn submit_switch_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.switch_dialog.clone() else {
            return;
        };
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let lang = self.lang();
        let url = relocate_url_input(dialog.url.read(cx).value().trim());
        if !valid_relocate_url(&url) {
            if let Some(open) = self.switch_dialog.as_mut() {
                open.error = Some(
                    lang.pick(
                        "URL 需以 http/https/svn/svn+ssh/file 开头（本机仓库可直接填绝对路径）",
                        "URL must start with http/https/svn/svn+ssh/file (a local absolute path works too)",
                    )
                    .to_string(),
                );
            }
            cx.notify();
            return;
        }
        self.switch_dialog = None;
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::switch_with_result(&workspace, &url)
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Switch, &handle, cx);
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok(switched)) => {
                        let lang = this.lang();
                        this.notice = Some(format!(
                            "{}: {}{}",
                            lang.pick("切换完成", "Switch complete"),
                            switched.files.len(),
                            if switched.has_conflicts {
                                format!(
                                    " · {}",
                                    lang.pick(
                                        "存在冲突，请在工作区解决",
                                        "has conflicts, resolve in workspace"
                                    )
                                )
                            } else {
                                String::new()
                            }
                        ));
                        this.set_page(Page::Workspace, cx);
                        this.refresh_workspace(cx);
                        this.load_incoming(cx);
                    }
                    Ok(Err(error)) => this.error = Some(error),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_merge_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_path.is_none() {
            return;
        }
        self.error = None;
        let lang = self.lang();
        let source = cx.new(|cx| {
            InputState::new(window, cx).placeholder(lang.pick(
                "源分支 URL（本机仓库可填绝对路径）",
                "Source branch URL (local path allowed)",
            ))
        });
        let from_rev = cx.new(|cx| {
            InputState::new(window, cx).placeholder(lang.pick("起始版本", "From revision"))
        });
        let to_rev = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(lang.pick("结束版本（HEAD 可填最新号）", "To revision"))
        });
        let target = cx.new(|cx| {
            InputState::new(window, cx).placeholder(lang.pick(
                "合并到工作副本内的相对路径（留空 = 根）",
                "Relative target inside the working copy (blank = root)",
            ))
        });
        self.merge_dialog = Some(MergeDialog {
            source,
            mode: MergeMode::Branch,
            from_rev,
            to_rev,
            target,
            eligible: None,
            preview: None,
            error: None,
            loading: false,
        });
        cx.notify();
    }

    pub fn close_merge_dialog(&mut self, cx: &mut Context<Self>) {
        self.merge_dialog = None;
        self.branch_picker = None;
        cx.notify();
    }

    pub fn set_merge_mode(&mut self, mode: MergeMode, cx: &mut Context<Self>) {
        if let Some(dialog) = self.merge_dialog.as_mut() {
            if dialog.mode != mode {
                dialog.mode = mode;
                dialog.preview = None;
                dialog.error = None;
                cx.notify();
            }
        }
    }

    /// 当前表单里的合并参数校验；Ok(None) = 分支全量合并，Ok(Some) = 区间。
    fn merge_params(
        &self,
        dialog: &MergeDialog,
        cx: &Context<Self>,
    ) -> Result<Option<(u64, u64)>, String> {
        let lang = self.lang();
        let source = relocate_url_input(dialog.source.read(cx).value().trim());
        if !valid_relocate_url(&source) {
            return Err(lang
                .pick(
                    "请填写源分支 URL（http/https/svn/svn+ssh/file，本机仓库可填绝对路径）",
                    "Enter a source branch URL (http/https/svn/svn+ssh/file, local path allowed)",
                )
                .to_string());
        }
        if dialog.mode == MergeMode::Range {
            let from = dialog.from_rev.read(cx).value().trim().to_string();
            let to = dialog.to_rev.read(cx).value().trim().to_string();
            let (Some(start), Some(end)) =
                (parse_positive_revision(&from), parse_positive_revision(&to))
            else {
                return Err(lang
                    .pick(
                        "区间合并需填写起止版本（正整数）",
                        "Range merge needs both revisions",
                    )
                    .to_string());
            };
            if start == end {
                return Err(lang
                    .pick("起止版本不能相同", "Start and end revisions must differ")
                    .to_string());
            }
            return Ok(Some((start, end)));
        }
        Ok(None)
    }

    pub fn load_merge_eligible(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.merge_dialog.clone() else {
            return;
        };
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let source = relocate_url_input(dialog.source.read(cx).value().trim());
        if !valid_relocate_url(&source) || dialog.loading {
            return;
        }
        if let Some(open) = self.merge_dialog.as_mut() {
            open.loading = true;
            open.error = None;
        }
        cx.notify();
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::merge_info(&source, &workspace)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.merge_dialog.as_mut() {
                    open.loading = false;
                    match result {
                        Ok(Ok(info)) => open.eligible = Some(info.eligible),
                        Ok(Err(error)) => open.error = Some(error),
                        Err(error) => open.error = Some(error.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn preview_merge(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.merge_dialog.clone() else {
            return;
        };
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        if dialog.loading {
            return;
        }
        let params = match self.merge_params(&dialog, cx) {
            Ok(range) => range,
            Err(error) => {
                if let Some(open) = self.merge_dialog.as_mut() {
                    open.error = Some(error);
                }
                cx.notify();
                return;
            }
        };
        let source = relocate_url_input(dialog.source.read(cx).value().trim());
        let target_input = dialog.target.read(cx).value().trim().to_string();
        let target = if target_input.is_empty() {
            None
        } else {
            Some(target_input)
        };
        if let Some(open) = self.merge_dialog.as_mut() {
            open.loading = true;
            open.error = None;
            open.preview = None;
        }
        cx.notify();
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::merge_preview(&workspace, &source, params, target.as_deref())
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.merge_dialog.as_mut() {
                    open.loading = false;
                    match result {
                        Ok(Ok(preview)) => open.preview = Some(preview),
                        Ok(Err(error)) => open.error = Some(error),
                        Err(error) => open.error = Some(error.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply_merge(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.merge_dialog.clone() else {
            return;
        };
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let params = match self.merge_params(&dialog, cx) {
            Ok(range) => range,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let source = relocate_url_input(dialog.source.read(cx).value().trim());
        let target_input = dialog.target.read(cx).value().trim().to_string();
        let target = if target_input.is_empty() {
            None
        } else {
            Some(target_input)
        };
        self.merge_dialog = None;
        let handle = svn_bridge::spawn(async move {
            svn_core::svn::merge_apply(&workspace, &source, params, target.as_deref())
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Merge, &handle, cx);
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_task(cx) {
                    return;
                }
                match result {
                    Ok(Ok(merged)) => {
                        let lang = this.lang();
                        if merged.has_conflicts {
                            this.error = Some(format!(
                                "{}（{} {}）",
                                lang.pick(
                                    "合并完成但存在冲突，请先在工作区解决",
                                    "Merged with conflicts, resolve them in the workspace",
                                ),
                                merged.changes.len(),
                                lang.pick("个文件受影响", "files affected")
                            ));
                            this.set_page(Page::Workspace, cx);
                        } else {
                            this.notice = Some(format!(
                                "{}: {}（{}）",
                                lang.pick("合并完成", "Merge complete"),
                                merged.changes.len(),
                                lang.pick("个文件待提交，尚未写入仓库", "files pending commit")
                            ));
                            this.set_page(Page::Commit, cx);
                        }
                        this.refresh_workspace(cx);
                        this.load_incoming(cx);
                    }
                    Ok(Err(error)) => this.error = Some(error),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── SVN→Git 迁移向导 ────────────────────────────────────────────────

    /// 打开迁移向导：`source` 是侧边栏右键带入的工作副本路径，缺省用当前副本。
    pub fn open_migrate_wizard(
        &mut self,
        source: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.migrate_wizard.is_some() {
            return;
        }
        self.error = None;
        let lang = self.lang();
        let source = source
            .or_else(|| self.current_path.clone())
            .or_else(|| self.info.as_ref().map(|info| info.url.clone()))
            .unwrap_or_default();
        let target = suggested_target(&source);
        let wizard = crate::migrate::Wizard {
            step: crate::migrate::STEP_SOURCE,
            source: wizard_field(
                &source,
                lang.pick(
                    "SVN 工作副本路径或仓库 URL",
                    "Working copy path or repository URL",
                ),
                window,
                cx,
            ),
            target: wizard_field(
                &target,
                lang.pick("目标 git 目录（需为空）", "Empty target directory"),
                window,
                cx,
            ),
            from_rev: wizard_field(
                "",
                lang.pick("起始修订，例如 400", "Start revision, e.g. 400"),
                window,
                cx,
            ),
            domain: wizard_field(
                "svn.local",
                lang.pick("默认邮箱域，例如 corp.example", "Default email domain"),
                window,
                cx,
            ),
            trunk: wizard_field(
                "trunk",
                lang.pick("trunk 路径段", "Trunk segment"),
                window,
                cx,
            ),
            branches: wizard_field(
                "branches",
                lang.pick("branches 路径段", "Branches segment"),
                window,
                cx,
            ),
            tags: wizard_field("tags", lang.pick("tags 路径段", "Tags segment"), window, cx),
            main_branch: wizard_field(
                "main",
                lang.pick("主干分支名", "Main branch name"),
                window,
                cx,
            ),
            granularity: crate::migrate::Granularity::Full,
            authors: Vec::new(),
            authors_uuid: None,
            precheck: None,
            loading: false,
            error: None,
            report: None,
            progress: None,
            aborted: false,
        };
        self.migrate_wizard = Some(wizard);
        cx.notify();
    }

    pub fn close_migrate_wizard(&mut self, cx: &mut Context<Self>) {
        if self
            .migrate_wizard
            .as_ref()
            .is_some_and(|wizard| wizard.step == crate::migrate::STEP_RUNNING)
        {
            // 运行中不给直接关闭：先请求停止，等结果页出来再关。
            self.stop_migration(cx);
            return;
        }
        self.migrate_wizard = None;
        self.migrate_cancel = None;
        cx.notify();
    }

    pub fn set_migrate_granularity(
        &mut self,
        pick: crate::migrate::Granularity,
        cx: &mut Context<Self>,
    ) {
        let Some(wizard) = self.migrate_wizard.as_mut() else {
            return;
        };
        if wizard.granularity != pick {
            wizard.granularity = pick;
            wizard.error = None;
            cx.notify();
        }
    }

    /// 步骤条回跳：只允许回到已完成的步骤（前面的输入都还在）。
    pub fn goto_migrate_step(&mut self, step: usize, cx: &mut Context<Self>) {
        let Some(wizard) = self.migrate_wizard.as_mut() else {
            return;
        };
        if step == 0 || step >= wizard.step || step > crate::migrate::STEP_REVIEW {
            return;
        }
        wizard.step = step;
        wizard.error = None;
        cx.notify();
    }

    pub fn prev_migrate_step(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.migrate_wizard.as_mut() else {
            return;
        };
        if wizard.step > crate::migrate::STEP_SOURCE {
            wizard.step -= 1;
            wizard.error = None;
            cx.notify();
        }
    }

    pub fn next_migrate_step(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.migrate_wizard.clone() else {
            return;
        };
        let lang = self.lang();
        let draft = wizard.draft(cx);
        let problem = match wizard.step {
            crate::migrate::STEP_SOURCE => crate::migrate::check_scope(&draft, wizard.granularity),
            crate::migrate::STEP_AUTHORS => crate::migrate::check_authors(&draft),
            crate::migrate::STEP_LAYOUT => crate::migrate::check_layout(&draft),
            _ => None,
        };
        if let Some(issue) = problem {
            if let Some(open) = self.migrate_wizard.as_mut() {
                open.error = Some(views::migrate::issue_text(&issue, lang));
            }
            cx.notify();
            return;
        }
        // 进入作者步要日志；进入预检步时若来源或起始修订变过就得重探。
        let stale = !wizard.precheck_matches(&crate::migrate::probe_key(
            &draft.source,
            wizard.granularity,
            &draft.from_rev,
        ));
        let probe_first = wizard.step == crate::migrate::STEP_SOURCE
            || (wizard.step == crate::migrate::STEP_LAYOUT && stale);
        if let Some(open) = self.migrate_wizard.as_mut() {
            open.step = crate::migrate::next_step(wizard.step);
            open.error = None;
        }
        cx.notify();
        if probe_first {
            self.load_migrate_authors(cx);
        }
    }

    /// 探测仓库 + 本机 git + 收集区间日志作者，一次填好预检页与作者表。
    pub fn load_migrate_authors(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.migrate_wizard.clone() else {
            return;
        };
        if wizard.loading {
            return;
        }
        let lang = self.lang();
        let draft = wizard.draft(cx);
        let problem = crate::migrate::check_scope(&draft, wizard.granularity)
            .or_else(|| crate::migrate::check_layout(&draft));
        if let Some(issue) = problem {
            if let Some(open) = self.migrate_wizard.as_mut() {
                open.error = Some(views::migrate::issue_text(&issue, lang));
            }
            cx.notify();
            return;
        }
        let key = crate::migrate::probe_key(&draft.source, wizard.granularity, &draft.from_rev);
        let source = draft.source.clone();
        let pick = wizard.granularity;
        let start_text = draft.from_rev.clone();
        if let Some(open) = self.migrate_wizard.as_mut() {
            open.loading = true;
            open.error = None;
        }
        cx.notify();
        let handle = svn_bridge::spawn(async move {
            let src = svn_core::migrate::source::probe(&source)
                .await
                .map_err(|e| e.to_string())?;
            let git = svn_core::git::configure_git_executable(None)
                .await
                .map_err(|e| e.to_string())?;
            let start = match pick {
                crate::migrate::Granularity::From => {
                    parse_positive_revision(&start_text).unwrap_or(1).max(1)
                }
                crate::migrate::Granularity::Snapshot => src.head_revision,
                crate::migrate::Granularity::Full => 1,
            };
            let entries = svn_core::migrate::source::revisions(&src, start, src.head_revision)
                .await
                .map_err(|e| e.to_string())?;
            let authors: Vec<String> = entries.iter().map(|entry| entry.author.clone()).collect();
            Ok::<_, String>((src, git.version, authors))
        });
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(open) = this.migrate_wizard.as_mut() else {
                    return;
                };
                open.loading = false;
                let (src, git_version, authors) = match result {
                    Ok(Ok(value)) => value,
                    Ok(Err(error)) => {
                        open.error = Some(error);
                        cx.notify();
                        return;
                    }
                    Err(error) => {
                        open.error = Some(error.to_string());
                        cx.notify();
                        return;
                    }
                };
                open.precheck = Some(crate::migrate::Precheck {
                    root_url: src.root_url.clone(),
                    uuid: src.repository_uuid.clone(),
                    head_revision: src.head_revision,
                    git_version,
                    key: key.clone(),
                });
                // 同一仓库的历史映射先带出，日志里新出现的账号补空行。
                let saved = crate::migrate::load_authors(&src.repository_uuid);
                let mut names =
                    crate::migrate::distinct_authors(authors.iter().map(String::as_str));
                for (svn, _name, _email) in &saved {
                    if !names.iter().any(|known| known == svn) {
                        names.push(svn.clone());
                    }
                }
                let rows = names
                    .into_iter()
                    .map(|svn| {
                        let preset = saved.iter().find(|(known, _, _)| *known == svn);
                        crate::migrate::AuthorRow {
                            name: wizard_field(
                                preset.map(|(_, name, _)| name.as_str()).unwrap_or(""),
                                lang.pick("Git 姓名", "Git name"),
                                window,
                                cx,
                            ),
                            email: wizard_field(
                                preset.map(|(_, _, email)| email.as_str()).unwrap_or(""),
                                lang.pick("name@example.com", "name@example.com"),
                                window,
                                cx,
                            ),
                            svn,
                        }
                    })
                    .collect();
                open.authors = rows;
                open.authors_uuid = Some(src.repository_uuid);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pick_migrate_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(source), Some(target)) = (
            self.migrate_wizard.as_ref().map(|w| w.source.clone()),
            self.migrate_wizard.as_ref().map(|w| w.target.clone()),
        ) else {
            return;
        };
        cx.spawn_in(window, async move |_this, cx| {
            let Some(folder) = svn_bridge::pick_folder().await else {
                return;
            };
            let suggested = suggested_target(&folder);
            let _ = cx.update(|window, cx| {
                source.update(cx, |state, cx| state.set_value(folder, window, cx));
                if target.read(cx).value().trim().is_empty() && !suggested.is_empty() {
                    target.update(cx, |state, cx| state.set_value(suggested, window, cx));
                }
            });
        })
        .detach();
    }

    pub fn pick_migrate_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.migrate_wizard.as_ref().map(|w| w.target.clone()) else {
            return;
        };
        cx.spawn_in(window, async move |_this, cx| {
            let Some(folder) = svn_bridge::pick_folder().await else {
                return;
            };
            let _ = cx.update(|window, cx| {
                target.update(cx, |state, cx| state.set_value(folder, window, cx));
            });
        })
        .detach();
    }

    /// 开始迁移：批次切分与落盘都在库层，UI 只收尾并展示报告。
    pub fn start_migration(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.migrate_wizard.clone() else {
            return;
        };
        if self.busy || wizard.loading {
            return;
        }
        let lang = self.lang();
        let draft = wizard.draft(cx);
        let resumable = crate::migrate::inspect_target(std::path::Path::new(&draft.target))
            == crate::migrate::TargetState::Resumable;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let request = match crate::migrate::build_request(
            &draft,
            wizard.granularity,
            resumable,
            cancel.clone(),
        ) {
            Ok(request) => request,
            Err(issue) => {
                if let Some(open) = self.migrate_wizard.as_mut() {
                    open.error = Some(views::migrate::issue_text(&issue, lang));
                }
                cx.notify();
                return;
            }
        };
        if let Some(uuid) = wizard.authors_uuid.clone() {
            crate::migrate::save_authors(&uuid, &draft.authors);
        }
        self.migrate_cancel = Some(cancel);
        if let Some(open) = self.migrate_wizard.as_mut() {
            open.step = crate::migrate::STEP_RUNNING;
            open.error = None;
            open.report = None;
            open.progress = None;
            open.aborted = false;
        }
        let handle = svn_bridge::spawn(async move {
            svn_core::migrate::migrate(&request)
                .await
                .map_err(|e| e.to_string())
        });
        self.begin_task(TaskKind::Migrate, &handle, cx);
        cx.spawn(async move |this, cx| {
            let outcome = handle.await;
            let _ = this.update(cx, |this, cx| {
                this.migrate_cancel = None;
                if !this.finish_task(cx) {
                    // 被顶部「取消」中止：退回预检步，续跑提示按目标目录重算。
                    if let Some(open) = this.migrate_wizard.as_mut() {
                        if open.step == crate::migrate::STEP_RUNNING {
                            open.step = crate::migrate::STEP_REVIEW;
                        }
                    }
                    return;
                }
                match outcome {
                    Ok(Ok(outcome)) => {
                        if let Some(open) = this.migrate_wizard.as_mut() {
                            open.step = crate::migrate::STEP_RESULT;
                            open.report = Some(outcome.report);
                            open.progress = Some(outcome.progress);
                            open.aborted = outcome.aborted;
                        }
                    }
                    Ok(Err(error)) => {
                        if let Some(open) = this.migrate_wizard.as_mut() {
                            open.step = crate::migrate::STEP_REVIEW;
                            open.error = Some(error);
                        }
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 请求停止：置位协作式取消标志，驱动层在当前批次边界收尾并出报告。
    pub fn stop_migration(&mut self, cx: &mut Context<Self>) {
        let Some(flag) = self.migrate_cancel.as_ref() else {
            return;
        };
        if flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let lang = self.lang();
        self.notice = Some(
            lang.pick(
                "将在当前批次结束后停止迁移",
                "Stopping the migration after the current batch",
            )
            .to_string(),
        );
        cx.notify();
    }

    /// 导出选中项：系统保存对话框选一个不存在的新路径，后台执行 svn export。
    pub fn export_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(workspace), Some(file)) =
            (self.current_path.clone(), self.prop_selected_file.clone())
        else {
            return;
        };
        if self
            .prop_selected
            .as_ref()
            .and_then(|details| details.info.as_ref())
            .is_none()
        {
            return;
        }
        let name = file
            .rsplit(['/', '\\'])
            .next()
            .filter(|value| !value.is_empty())
            .unwrap_or("svn")
            .to_string();
        let receiver = cx.prompt_for_new_path(
            std::path::Path::new(&workspace),
            Some(&format!("{name}-export")),
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(destination))) = receiver.await else {
                return;
            };
            let destination = destination.to_string_lossy().to_string();
            let _ = this.update_in(cx, |this, _window, cx| {
                this.busy = true;
                cx.notify();
            });
            let target = destination.clone();
            let result = svn_bridge::run(async move {
                svn_core::svn::export(&workspace, &file, &target)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.busy = false;
                match result {
                    Ok(_) => {
                        let lang = this.lang();
                        this.notice = Some(format!(
                            "{}: {}",
                            lang.pick("已导出到", "Exported to"),
                            destination
                        ));
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 导出某个修订碰过的路径：默认落在工作副本旁边的 <副本名>-r<修订>。
    pub fn export_revision_changes(
        &mut self,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let start = std::path::Path::new(&workspace)
            .parent()
            .map(|parent| parent.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from(&workspace));
        let name = crate::model::workspace_name(&workspace);
        let receiver = cx.prompt_for_new_path(&start, Some(&format!("{name}-r{revision}")));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(destination))) = receiver.await else {
                return;
            };
            let destination = destination.to_string_lossy().to_string();
            let _ = this.update(cx, |this, cx| {
                this.busy = true;
                cx.notify();
            });
            let target = destination.clone();
            let result = svn_bridge::run(async move {
                svn_core::svn::export_revision_changes(&workspace, revision, &target)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let lang = this.lang();
                match result {
                    Ok(summary) => {
                        let mut notice = format!(
                            "{}{}（{}）",
                            lang.pick("已导出 ", "Exported "),
                            summary.files,
                            lang.pick("个文件", "files")
                        );
                        if !summary.skipped.is_empty() {
                            notice.push_str(&format!(
                                " {}",
                                lang.pick(
                                    "· 修订里其他仓库路径未包含",
                                    "· other repository paths skipped"
                                )
                            ));
                        }
                        this.notice = Some(notice);
                        // 导出成功后直接在系统文件管理器里打开结果目录。
                        svn_bridge::open_in("path", &summary.destination);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 跳转到追溯页并立即读取目标。`file` 可以是工作副本相对路径，    /// 也可以是日志跳转携带的 `^/repo/path@rev` 仓库目标。
    pub fn open_blame(&mut self, file: String, window: &mut Window, cx: &mut Context<Self>) {
        self.blame_file
            .update(cx, |state, cx| state.set_value(file.clone(), window, cx));
        self.set_page(Page::Blame, cx);
        self.run_blame_file(file, cx);
    }

    /// 文件选择框选中的文件直接追溯，工作副本内时自动转成相对路径。
    pub fn pick_blame_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_dir = self.current_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Some(picked) = svn_bridge::pick_file(default_dir).await {
                let _ = this.update_in(cx, |this, window, cx| {
                    let file = store_relative_path(this.current_path.as_deref(), &picked);
                    this.open_blame(file, window, cx);
                });
            }
        })
        .detach();
    }

    pub fn run_blame(&mut self, cx: &mut Context<Self>) {
        let file = self.blame_file.read(cx).value().to_string();
        self.run_blame_file(file, cx);
    }

    pub fn run_blame_file(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        if file.trim().is_empty() {
            return;
        }
        self.blame_loading = true;
        cx.notify();
        let task_file = file.clone();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                svn_core::svn::blame(&workspace, &task_file)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.blame_loading = false;
                match result {
                    Ok(lines) => this.blame_lines = lines,
                    Err(error) => this.fail_with_retry(error, RetryAction::Blame(file.clone()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stash_selected(&mut self, cx: &mut Context<Self>) {
        let (Some(workspace), Some(file)) = (self.current_path.clone(), self.selected_file.clone())
        else {
            return;
        };
        let message = self.lang().pick("手动暂存", "Manual stash").to_string();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                crate::stash::create_stash(&workspace, &file, &message).await
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(entry) => {
                        this.notice = Some(match this.lang() {
                            Lang::ZhCn => format!("已暂存 {}", entry.file),
                            Lang::EnUs => format!("Stashed {}", entry.file),
                        });
                        this.stashes = crate::stash::load_stashes();
                        this.refresh_workspace(cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stash_unversioned_selected(&mut self, cx: &mut Context<Self>) {
        let (Some(workspace), Some(file)) = (self.current_path.clone(), self.selected_file.clone())
        else {
            return;
        };
        if !self
            .statuses
            .iter()
            .any(|status| status.path == file && status.status_code == "unversioned")
        {
            self.error = Some(
                self.lang()
                    .pick(
                        "仅可暂存未纳管的文件或目录",
                        "Only unversioned files or directories can be stashed",
                    )
                    .into(),
            );
            cx.notify();
            return;
        }
        self.busy = true;
        cx.notify();
        let files = vec![file.clone()];
        let message = self
            .lang()
            .pick("暂存未纳管文件", "Unversioned stash")
            .to_string();
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                crate::stash::create_unversioned_stash(&workspace, &files, &message).await
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(stash) => {
                        this.notice = Some(format!(
                            "{}: {}",
                            this.lang()
                                .pick("已暂存未纳管项", "Stashed unversioned paths"),
                            stash.files.len()
                        ));
                        this.unversioned_stashes = crate::stash::load_unversioned_stashes();
                        this.selected_file = None;
                        this.diff = None;
                        this.refresh_workspace(cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply_unversioned_stash(&mut self, id: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result =
                svn_bridge::run(async move { crate::stash::apply_unversioned_stash(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.notice = Some(
                            this.lang()
                                .pick("未纳管项已恢复到工作副本", "Unversioned paths restored")
                                .into(),
                        );
                        this.unversioned_stashes = crate::stash::load_unversioned_stashes();
                        this.refresh_workspace(cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove_unversioned_stash(&mut self, id: String, cx: &mut Context<Self>) {
        crate::stash::remove_unversioned_stash(&id);
        self.unversioned_stashes = crate::stash::load_unversioned_stashes();
        cx.notify();
    }

    pub fn apply_stash(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result =
                svn_bridge::run(async move { crate::stash::apply_stash(&workspace, &id).await })
                    .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.notice = Some(
                            this.lang()
                                .pick(
                                    "暂存已恢复到工作副本",
                                    "Stash restored into the working copy",
                                )
                                .into(),
                        );
                        this.stashes = crate::stash::load_stashes();
                        this.refresh_workspace(cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove_stash(&mut self, id: String, cx: &mut Context<Self>) {
        crate::stash::remove_stash(&id);
        self.stashes = crate::stash::load_stashes();
        cx.notify();
    }

    fn render_toolbar(&mut self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang();
        let open_editor_tooltip = self.editor_tooltip();
        let app_icon = if cx.theme().is_dark() {
            "icons/gpuisvn-dark.png"
        } else {
            "icons/gpuisvn.png"
        };
        let mut nav = h_flex().items_center().gap_1();
        for page in Page::toolbar_pages() {
            nav = nav.child(nav_item(page, page.title(lang), p, self.page == page, cx));
        }

        // TitleBar 负责拖拽移窗、双击缩放与各平台的窗口按钮；它的样式覆盖只写颜色和
        // 尺寸，左右内边距留给组件（macOS 要空出红绿灯，Windows 要把按钮排在末尾）。
        component::TitleBar::new()
            .h(TOOLBAR_HEIGHT)
            .flex_none()
            .bg(p.toolbar)
            .border_b_1()
            .border_color(p.outline_variant)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pr_3()
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap_2()
                            .pl(px(BRAND_LEADING_GAP))
                            .child(
                                div()
                                    .size(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .overflow_hidden()
                                    .child(img(app_icon).size(px(28.))),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("GpuiSVN"),
                            ),
                    )
                    .child(nav)
                    .child(div().flex_1())
                    .child(
                        Button::new("toolbar-refresh")
                            .ghost()
                            .small()
                            .icon(IconName::RefreshCw)
                            .tooltip(lang.pick("刷新", "Refresh"))
                            .disabled(self.loading || self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_current(cx))),
                    )
                    .child(
                        Button::new("toolbar-open-finder")
                            .ghost()
                            .small()
                            .icon(IconName::FolderClosed)
                            .tooltip(lang.pick("在文件管理器中打开", "Open in File Manager"))
                            .disabled(self.current_path.is_none())
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(path) = this.current_path.clone() {
                                    svn_bridge::open_in("path", &path);
                                }
                            })),
                    )
                    .child(
                        Button::new("toolbar-open-vscode")
                            .ghost()
                            .small()
                            .icon(IconName::ExternalLink)
                            .tooltip(SharedString::from(open_editor_tooltip))
                            .disabled(self.current_path.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_from_toolbar(cx);
                            })),
                    )
                    .child(
                        Button::new("toolbar-terminal")
                            .ghost()
                            .small()
                            .icon(IconName::SquareTerminal)
                            .tooltip(lang.pick("在终端中打开", "Open in Terminal"))
                            .disabled(self.current_path.is_none())
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(path) = this.current_path.clone() {
                                    svn_bridge::open_in("terminal", &path);
                                }
                            })),
                    )
                    .child(div().w(px(1.)).h(px(22.)).bg(p.outline_variant))
                    .child(
                        Button::new("toolbar-branch")
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::GitBranch)
                            .tooltip(lang.pick("创建分支/标签…", "Branch / Tag…"))
                            .disabled(self.current_path.is_none() || self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_branch_dialog(BranchKind::Branch, window, cx)
                            })),
                    )
                    .child(
                        Button::new("toolbar-switch")
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::Repeat)
                            .tooltip(lang.pick("切换到分支…", "Switch to branch…"))
                            .disabled(self.current_path.is_none() || self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_switch_dialog(window, cx)
                            })),
                    )
                    .child(
                        Button::new("toolbar-merge")
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::GitMerge)
                            .tooltip(lang.pick("合并…", "Merge…"))
                            .disabled(self.current_path.is_none() || self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_merge_dialog(window, cx)
                            })),
                    )
                    .child(
                        Button::new("toolbar-cleanup")
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::Wrench)
                            .tooltip(
                                lang.pick("清理锁定（cleanup）", "Cleanup locked working copy"),
                            )
                            .disabled(self.current_path.is_none() || self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.run_cleanup(cx))),
                    )
                    .child(div().w(px(1.)).h(px(22.)).bg(p.outline_variant))
                    .child(
                        Button::new("toolbar-migrate")
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::FolderGit)
                            .tooltip(lang.pick("迁移到 Git…", "Migrate to Git…"))
                            .disabled(self.current_path.is_none() || self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_migrate_wizard(None, window, cx)
                            })),
                    )
                    .child(div().w(px(1.)).h(px(22.)).bg(p.outline_variant))
                    .child(
                        Button::new("toolbar-theme")
                            .ghost()
                            .small()
                            .icon(if p.dark {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            })
                            .tooltip(lang.pick("切换主题", "Toggle theme"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx))),
                    )
                    .child(
                        Button::new("toolbar-language")
                            .ghost()
                            .small()
                            .label(if lang == Lang::ZhCn { "中" } else { "EN" })
                            .tooltip(lang.pick("切换语言", "Switch language"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_language(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("toolbar-settings")
                            .ghost()
                            .small()
                            .icon(IconName::Settings)
                            .selected(self.page == Page::Settings)
                            .tooltip(lang.pick("设置", "Settings"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.set_page(Page::Settings, cx)),
                            ),
                    )
                    .into_any_element(),
            )
            .into_any_element()
    }

    fn render_sidebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang();
        let query = self
            .sidebar_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase()
            .to_string();
        let searching = !query.is_empty();
        // 预先展开成 (路径, 显示名, 分组) 三元组，避免渲染过程中反复借用 cfg。
        let rows: Vec<(String, String, String)> = self
            .cfg
            .recent_workspaces
            .iter()
            .map(|path| {
                (
                    path.clone(),
                    self.cfg.display_name(path),
                    self.cfg.group_of(path).to_string(),
                )
            })
            .collect();
        let group_names: Vec<String> = self
            .cfg
            .sidebar_groups
            .iter()
            .map(|group| group.name.clone())
            .collect();
        let hits = |text: &str| text.to_lowercase().contains(&query);
        let row_visible = |path: &str, name: &str, group: &str| {
            !searching || hits(path) || hits(name) || (!group.is_empty() && hits(group))
        };

        let mut projects = v_flex().gap_1();
        let has_groups = !self.cfg.sidebar_groups.is_empty();
        for group in self.cfg.sidebar_groups.clone().into_iter() {
            let members: Vec<&(String, String, String)> = rows
                .iter()
                .filter(|(_, _, owner)| owner == &group.name)
                .collect();
            let shown: Vec<&(String, String, String)> = members
                .iter()
                .filter(|(path, name, owner)| row_visible(path, name, owner))
                .copied()
                .collect();
            if shown.is_empty() {
                continue;
            }
            // 搜索命中时临时展开，清掉搜索后回到保存的折叠状态。
            let collapsed = group.collapsed && !searching;
            projects = projects.child(group_header(
                &group.name,
                shown.len(),
                collapsed,
                self.busy,
                lang,
                p,
                cx,
            ));
            if collapsed {
                continue;
            }
            let mut body = v_flex().gap_1().pl(px(10.));
            for (rank, (path, name, _)) in shown.iter().enumerate() {
                body = body.child(project_item(
                    path,
                    name,
                    rank == 0,
                    rank + 1 == shown.len(),
                    self.current_path.as_deref() == Some(path.as_str()),
                    if self.current_path.as_deref() == Some(path.as_str()) {
                        changed_count(&self.statuses)
                    } else {
                        0
                    },
                    self.busy,
                    &group_names,
                    lang,
                    p,
                    cx,
                ));
            }
            projects = projects.child(body);
        }
        let ungrouped: Vec<&(String, String, String)> = rows
            .iter()
            .filter(|(_, _, owner)| owner.is_empty())
            .filter(|(path, name, owner)| row_visible(path, name, owner))
            .collect();
        if has_groups && !ungrouped.is_empty() {
            projects = projects.child(
                div()
                    .px_2()
                    .pt_2()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .child(lang.pick("未分组", "Ungrouped")),
            );
        }
        for (rank, (path, name, _)) in ungrouped.iter().enumerate() {
            projects = projects.child(project_item(
                path,
                name,
                rank == 0,
                rank + 1 == ungrouped.len(),
                self.current_path.as_deref() == Some(path.as_str()),
                if self.current_path.as_deref() == Some(path.as_str()) {
                    changed_count(&self.statuses)
                } else {
                    0
                },
                self.busy,
                &group_names,
                lang,
                p,
                cx,
            ));
        }
        if self.cfg.recent_workspaces.is_empty() {
            projects = projects.child(
                div()
                    .px_2()
                    .py_4()
                    .text_xs()
                    .text_color(p.muted)
                    .child(lang.pick("暂无工作副本", "No working copies yet")),
            );
        }

        v_flex()
            .w(px(self.cfg.sidebar_width))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(p.outline_variant)
            .bg(p.sidebar)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.sidebar_search).small()),
                    )
                    .child(
                        Button::new("new-sidebar-group")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .tooltip(lang.pick("新建分组", "New group"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_name_prompt(NamePromptTarget::NewGroup, window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .id("sidebar-projects")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px_2()
                    .child(projects),
            )
            .child(
                v_flex()
                    .gap_1()
                    .p_2()
                    .border_t_1()
                    .border_color(p.outline_variant)
                    .child(
                        Button::new("add-local-copy")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label(lang.pick("添加本地副本", "Add local copy"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.pick_and_open(cx))),
                    )
                    .child(
                        Button::new("add-remote-copy")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowDown)
                            .label(lang.pick("添加远程副本", "Add remote copy"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.set_page(Page::Checkout, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_header(&mut self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang();
        let repo = self
            .info
            .as_ref()
            .map(|info| {
                info.repository_root
                    .rsplit('/')
                    .next()
                    .unwrap_or(&info.repository_root)
                    .to_string()
            })
            .unwrap_or_else(|| {
                self.current_path
                    .as_deref()
                    .map(|path| self.cfg.display_name(path))
                    .unwrap_or_else(|| lang.pick("欢迎", "Welcome").to_string())
            });
        let revision = self
            .info
            .as_ref()
            .map(|info| format!("r{}", info.revision))
            .unwrap_or_default();

        let mut right = h_flex().items_center().gap_2();
        if let Some(error) = self.error.clone() {
            right = right
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .text_xs()
                        .text_color(p.error)
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(error),
                )
                .child(
                    Button::new("dismiss-error")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(lang.pick("关闭提示", "Dismiss"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.error = None;
                            cx.notify();
                        })),
                );
        }
        if let Some(task) = self.task.clone() {
            let seconds = task.started.elapsed().as_secs();
            right = right.child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(p.primary)
                    .child(Icon::new(IconName::Loader).xsmall())
                    .child(format!("{} · {}s", task.kind.label(lang), seconds)),
            );
            right = right.child(
                Button::new("cancel-task")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .label(lang.pick("取消", "Cancel"))
                    .tooltip(lang.pick(
                        "只中止本次 SVN 命令，已完成的变更不会回滚",
                        "Stops this SVN command only; changes already made are not rolled back",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_task(cx))),
            );
        } else {
            right = right.child(div().text_xs().text_color(p.muted).child(if self.busy {
                lang.pick("操作执行中…", "Working…").to_string()
            } else {
                revision
            }));
        }

        h_flex()
            .h(px(46.))
            .flex_none()
            .items_center()
            .justify_between()
            .px_4()
            .bg(p.surface_low)
            .border_b_1()
            .border_color(p.outline_variant)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(3.)).h(px(16.)).rounded(px(2.)).bg(p.primary))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(repo),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.muted)
                            .child(format!("/ {}", self.page.title(lang))),
                    ),
            )
            .child(right)
            .into_any_element()
    }

    fn render_statusbar(&mut self, p: &Palette, _cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang();
        let path = self
            .current_path
            .clone()
            .unwrap_or_else(|| lang.pick("未打开工作副本", "No working copy").to_string());
        let changed = changed_count(&self.statuses);
        let source = self
            .runtime
            .as_ref()
            .map(|info| match info.source {
                "custom" => lang.pick("自定义 SVN", "Custom SVN"),
                "bundled" => lang.pick("内置 SVN", "Bundled SVN"),
                _ => lang.pick("系统 SVN", "System SVN"),
            })
            .unwrap_or("");
        let version = self
            .runtime
            .as_ref()
            .map(|info| info.version.clone())
            .unwrap_or_default();

        let mut bar = h_flex()
            .items_center()
            .gap_3()
            .child(div().overflow_hidden().child(path));
        // 状态栏直接展示工作副本对应的仓库 URL（含分支），点击复制。
        if let Some(info) = self.info.clone() {
            if !info.url.is_empty() {
                let url = info.url;
                bar = bar
                    .child(div().w(px(1.)).h(px(14.)).bg(p.outline_variant))
                    .child(
                        div()
                            .id("statusbar-url")
                            .overflow_hidden()
                            .cursor_pointer()
                            .text_color(p.primary)
                            .child(url.clone())
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                            }),
                    );
            }
        }
        if let Some(notice) = self.notice.clone() {
            bar = bar.child(div().text_color(p.success).child(notice));
        }

        let mut right = h_flex()
            .items_center()
            .gap_3()
            .child(div().child(format!("{} {}", lang.pick("变更", "Changes"), changed)))
            .child(div().child(if version.is_empty() {
                String::new()
            } else {
                format!("{source} {version}")
            }));
        // 发现新版本时在状态栏给出可点击入口，点击后打开发布页。
        if self.update_state == crate::update::UpdateState::Available {
            let label = match (self.update_latest.clone(), lang) {
                (Some(latest), crate::i18n::Lang::ZhCn) => format!("发现新版本 v{latest}"),
                (Some(latest), crate::i18n::Lang::EnUs) => format!("Update v{latest} available"),
                (None, _) => lang.pick("发现新版本", "Update available").to_string(),
            };
            let url = self.update_release_url.clone();
            right = right.child(
                div()
                    .id("update-chip")
                    .cursor_pointer()
                    .text_color(p.primary)
                    .child(label)
                    .on_click(move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                        svn_bridge::open_url(&url);
                    }),
            );
        }

        h_flex()
            .h(px(28.))
            .flex_none()
            .items_center()
            .justify_between()
            .px_3()
            .bg(p.surface_low)
            .border_t_1()
            .border_color(p.outline_variant)
            .text_xs()
            .text_color(p.muted)
            .child(bar)
            .child(right)
            .into_any_element()
    }

    fn render_page(
        &mut self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.page {
            Page::Workspace => views::workspace::render(self, window, cx, p),
            Page::Commit => views::commit::render(self, window, cx, p),
            Page::Log => views::log::render(self, window, cx, p),
            Page::Update => views::update::render(self, window, cx, p),
            Page::Settings => views::settings::render(self, window, cx, p),
            Page::Checkout => views::checkout::render(self, window, cx, p),
            Page::Properties => views::properties::render(self, window, cx, p),
            Page::Blame => views::blame::render(self, window, cx, p),
            Page::Stash => views::stash::render(self, window, cx, p),
        }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx.theme().is_dark());
        let toolbar = self.render_toolbar(&p, cx);
        let sidebar = self.render_sidebar(&p, cx);
        let header = self.render_header(&p, cx);
        let page = self.render_page(&p, window, cx);
        let statusbar = self.render_statusbar(&p, cx);
        let overlay = if self.prompt.is_some() {
            Some(views::prompt::render(self, cx, &p))
        } else if self.revert_review.is_some() {
            Some(views::revert_review::render(self, cx, &p))
        } else if self.file_op.is_some() {
            Some(views::file_op::render(self, cx, &p))
        } else if self.remote_browse.is_some() {
            // 浏览浮层可能从 Switch 对话框打开，需要盖在对话框之上。
            Some(views::remote_browse::render(self, cx, &p))
        } else if self.branch_dialog.is_some() {
            Some(views::branches::render_branch(self, cx, &p))
        } else if self.switch_dialog.is_some() {
            Some(views::branches::render_switch(self, cx, &p))
        } else if self.merge_dialog.is_some() {
            Some(views::branches::render_merge(self, cx, &p))
        } else if self.name_prompt.is_some() {
            Some(views::name_prompt::render(self, cx, &p))
        } else if self.migrate_wizard.is_some() {
            Some(views::migrate::render(self, cx, &p))
        } else if self.confirm.is_some() {
            Some(views::confirm::render(self, cx, &p))
        } else if self.svn_setup_needed {
            Some(views::setup::render(self, cx, &p))
        } else {
            None
        };

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .text_color(p.on_surface)
            .on_action(cx.listener(Self::on_prev_conflict))
            .on_action(cx.listener(Self::on_next_conflict))
            .on_action(cx.listener(Self::on_toggle_conflict_editor))
            .on_action(cx.listener(Self::on_apply_conflict))
            .child(toolbar)
            .child(
                div().flex().flex_1().min_h(px(0.)).child(sidebar).child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .child(header)
                        .child(div().flex_1().min_h(px(0.)).bg(p.surface).child(page)),
                ),
            )
            .child(statusbar);
        if let Some(overlay) = overlay {
            root = root.child(overlay);
        }
        // 分支选择器叠加在 Switch/Merge 对话框之上。
        if self.branch_picker.is_some() {
            root = root.child(views::branches::render_branch_picker(self, cx, &p));
        }
        root
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FileAction {
    Add,
    Delete,
}

/// 撤销确认浮层的数据：多个撤销目标、各自的影响范围预览、折叠状态与错误。
#[derive(Clone, Debug)]
pub struct RevertReview {
    pub paths: Vec<String>,
    pub groups: Vec<Vec<svn_core::SvnStatus>>,
    pub collapsed: std::collections::BTreeSet<String>,
    pub loading: bool,
    pub error: Option<String>,
}

/// 工作区批量操作。Delete 需要先经确认浮层。
#[derive(Clone, Debug)]
pub enum BatchOp {
    Add(Vec<String>),
    Delete(Vec<String>),
    Resolve(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct PendingConfirm {
    pub op: BatchOp,
}

/// 属性页文件操作浮层的类别。导出走系统保存对话框，不经过本浮层。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOpKind {
    Restore,
    CancelAdd,
    Move,
    Relocate,
    Delete,
}

#[derive(Clone, Debug)]
pub struct FileOpDialog {
    pub kind: FileOpKind,
    /// 工作副本相对路径；Relocate 时为空（作用于整个工作副本）。
    pub file: String,
    pub input: Entity<InputState>,
    pub error: Option<String>,
    /// 目标是否已版本化：决定删除走 svn delete 还是磁盘删除。
    pub versioned: bool,
}

/// 分支/标签浮层的目标类型，决定拼接到 /branches 还是 /tags。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchKind {
    Branch,
    Tag,
}

#[derive(Clone)]
pub struct BranchDialog {
    pub kind: BranchKind,
    pub name: Entity<InputState>,
    /// 源版本，空 = HEAD。
    pub revision: Entity<InputState>,
    pub message: Entity<InputState>,
    /// 创建成功后是否把工作副本切换到新分支（标签不建议）。
    pub switch_after: bool,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct SwitchDialog {
    pub url: Entity<InputState>,
    pub error: Option<String>,
}

/// 合并模式：分支全部可合并版本（IDEA 的 Merge all from branch）或版本区间。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMode {
    Branch,
    Range,
}

#[derive(Clone)]
pub struct MergeDialog {
    pub source: Entity<InputState>,
    pub mode: MergeMode,
    pub from_rev: Entity<InputState>,
    pub to_rev: Entity<InputState>,
    /// 合并落点：工作副本内相对路径，空 = 根。
    pub target: Entity<InputState>,
    /// 分支模式下查询到的未合并修订区间。
    pub eligible: Option<Vec<svn_core::svn::RevisionRange>>,
    /// dry-run 预览结果，展示后允许应用。
    pub preview: Option<svn_core::svn::MergeResult>,
    pub error: Option<String>,
    pub loading: bool,
}

/// 分支选择器的回填目标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchPickerTarget {
    Switch,
    MergeSource,
}

/// 远端浏览浮层的回填目标：检出地址或 Switch 对话框地址。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RemoteBrowseTarget {
    #[default]
    Checkout,
    Switch,
}

/// 浏览种子地址：优先用输入框里的目标，空则回退当前工作副本 URL。
fn switch_browse_seed(dialog_url: &str, info_url: &str) -> String {
    let dialog = dialog_url.trim();
    if dialog.is_empty() {
        info_url.trim().to_string()
    } else {
        dialog.to_string()
    }
}

/// 仓库标准布局的分支/标签列表浮层（对应 IDEA Switch 对话框里的分支下拉）。
#[derive(Clone)]
pub struct BranchPicker {
    pub target: BranchPickerTarget,
    pub entries: Vec<svn_core::svn::BranchEntry>,
    pub error: Option<String>,
    pub loading: bool,
}

/// 侧边栏文本浮层的目标：分组增改名、工作副本显示名。
#[derive(Clone, Debug)]
pub enum NamePromptTarget {
    NewGroup,
    RenameGroup { name: String },
    DisplayName { path: String },
}

#[derive(Clone, Debug)]
pub struct NamePrompt {
    pub target: NamePromptTarget,
    pub input: Entity<InputState>,
    pub error: Option<String>,
}

/// 更新页右栏上方清单显示的内容来源。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateFilesTab {
    /// 选中待更新版本的变更路径。
    Incoming,
    /// 最近一次更新实际改动的文件。
    Result,
}

/// 更新页要预览的一条差异：`svn diff` 的目标、版本区间与展示用路径。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UpdateDiffRequest {
    /// 头部徽章与列表高亮用的修订号。
    pub revision: u64,
    /// 列表里展示的路径（仓库相对或工作副本相对）。
    pub path: String,
    /// 交给 `svn diff` 的目标：`^/...` 仓库路径或自带 peg 的 URL。
    pub target: String,
    pub old_rev: Option<u64>,
    pub new_rev: Option<u64>,
}

/// 待更新版本的变更路径按修订本身比对（`-c`），新增与删除都能出差异。
pub(crate) fn incoming_diff_request(revision: u64, path: &str) -> UpdateDiffRequest {
    UpdateDiffRequest {
        revision,
        path: path.to_string(),
        target: format!("^/{}", path.trim_start_matches('/')),
        old_rev: Some(revision),
        new_rev: None,
    }
}

/// 更新结果里的文件按更新前后的 BASE 修订比对，目标 URL 自带 peg；
/// 修订号缺失（更新后快照失败）时没有可比对的区间。
pub(crate) fn updated_diff_request(file: &svn_core::svn::UpdatedFile) -> Option<UpdateDiffRequest> {
    if file.new_revision == 0 {
        return None;
    }
    Some(UpdateDiffRequest {
        revision: file.new_revision,
        path: file.path.clone(),
        target: file.target.clone(),
        old_rev: Some(file.old_revision),
        new_rev: Some(file.new_revision),
    })
}

/// 去掉 SVN 目标尾部的 `@修订号`，供 `svn cat` 这类自己追加 peg 的命令使用。
pub(crate) fn strip_peg_revision(target: &str) -> &str {
    match target.rsplit_once('@') {
        Some((head, tail))
            if !head.is_empty()
                && !tail.is_empty()
                && tail.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            head
        }
        _ => target,
    }
}

/// 可取消的 SVN 长任务类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Checkout,
    Update,
    Commit,
    Branch,
    Switch,
    Merge,
    Cleanup,
    Migrate,
}

impl TaskKind {
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            TaskKind::Checkout => lang.pick("检出", "Checkout"),
            TaskKind::Update => lang.pick("更新", "Update"),
            TaskKind::Commit => lang.pick("提交", "Commit"),
            TaskKind::Branch => lang.pick("创建分支/标签", "Create branch/tag"),
            TaskKind::Switch => lang.pick("切换分支", "Switch"),
            TaskKind::Merge => lang.pick("合并", "Merge"),
            TaskKind::Cleanup => lang.pick("清理", "Cleanup"),
            TaskKind::Migrate => lang.pick("迁移到 Git", "Migrate to Git"),
        }
    }
}

/// 正在运行的 SVN 任务：起始时刻用于耗时，句柄只中止本任务的 svn 子进程。
#[derive(Clone)]
pub struct RunningTask {
    pub kind: TaskKind,
    pub started: std::time::Instant,
    abort: tokio::task::AbortHandle,
}

impl RunningTask {
    fn new(kind: TaskKind, abort: tokio::task::AbortHandle) -> Self {
        Self {
            kind,
            started: std::time::Instant::now(),
            abort,
        }
    }
}

/// 还原版本号输入：仅接受 `^[1-9]\d*$` 且可落入 u64。
pub(crate) fn parse_positive_revision(input: &str) -> Option<u64> {
    let value = input.trim();
    // 兼容 `r123` 写法（svn 惯例前缀），大小写均可。
    let value = match value.strip_prefix(['r', 'R']) {
        Some(stripped) => stripped.trim(),
        None => value,
    };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) || value.starts_with('0') {
        return None;
    }
    value.parse::<u64>().ok().filter(|r| *r > 0)
}

/// 造一个带占位文案与初值的迁移向导输入框。
fn wizard_field(
    value: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<AppView>,
) -> Entity<InputState> {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    if !value.is_empty() {
        input.update(cx, |state, cx| {
            state.set_value(value.to_string(), window, cx)
        });
    }
    input
}

/// 迁移目标建议值：本地工作副本取其同级 `<目录名>-git`；URL 留空让用户自己选。
pub(crate) fn suggested_target(source: &str) -> String {
    let path = std::path::Path::new(source.trim());
    if !path.is_dir() {
        return String::new();
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| format!("{n}-git"))
        .unwrap_or_else(|| "migration-git".into());
    match path.parent() {
        Some(parent) => parent.join(name).display().to_string(),
        None => name,
    }
}

/// 移动目标：允许绝对路径或工作副本相对路径，但任何一段都不能是 `.svn`。
/// 绝对路径会在执行前换算为相对路径（svn-core 只接受工作副本内相对路径）。
pub(crate) fn valid_move_destination(input: &str) -> bool {
    let value = input.trim();
    if value.is_empty() {
        return false;
    }
    std::path::Path::new(value)
        .components()
        .all(|c| !matches!(&c, std::path::Component::Normal(s) if s.to_string_lossy().eq_ignore_ascii_case(".svn")))
}

/// 把移动输入换算成 svn-core 需要的工作副本相对路径；绝对路径剥掉工作区前缀。
pub(crate) fn move_destination(workspace: &str, input: &str) -> Option<String> {
    let value = input.trim();
    if std::path::Path::new(value).is_absolute() {
        relative_workspace_path(workspace, value)
    } else {
        Some(value.replace('\\', "/"))
    }
}

/// 重定位 URL 的前端预检；完整语法仍由 svn-core 的 url::Url 校验。
pub(crate) fn valid_relocate_url(input: &str) -> bool {
    let value = input.trim().to_ascii_lowercase();
    ["http://", "https://", "svn://", "svn+ssh://", "file://"]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

/// 拼出 `<仓库根>/branches|tags/<名称>` 目标 URL；名称含路径分隔、`@`（peg
/// 歧义）或空白时返回 None。
pub(crate) fn branch_target_url(root: &str, kind: BranchKind, name: &str) -> Option<String> {
    let name = name.trim();
    let segment = match kind {
        BranchKind::Branch => "branches",
        BranchKind::Tag => "tags",
    };
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('@')
        || name.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some(format!("{}/{segment}/{name}", root.trim_end_matches('/')))
}

/// 重定位输入：本机绝对路径补成 SVN 可用的 file:// URL，其余原样返回。
pub(crate) fn relocate_url_input(input: &str) -> String {
    let value = input.trim();
    let absolute = value.starts_with('/')
        || (value.len() >= 3
            && value.as_bytes()[1] == b':'
            && matches!(value.as_bytes()[2], b'\\' | b'/'));
    if !absolute || value.to_ascii_lowercase().starts_with("file:") {
        return value.to_string();
    }
    crate::svn_bridge::file_url(std::path::Path::new(value))
}

/// 把移动后的绝对目标换算回工作副本相对路径；不在副本内则 None。
pub(crate) fn relative_workspace_path(workspace: &str, absolute: &str) -> Option<String> {
    let rest = std::path::Path::new(absolute)
        .strip_prefix(workspace.trim_end_matches('/'))
        .ok()?;
    let relative = rest.to_string_lossy().replace('\\', "/");
    (!relative.is_empty()).then_some(relative)
}

/// Minimum height of one commit log row: revision/author line, message line and
/// the row padding. Rows grow past it instead of clipping their content.
pub const LOG_ROW_MIN_HEIGHT: f32 = 64.0;

/// Page sizes offered in the commit log pager.
pub const LOG_PAGE_SIZES: [usize; 4] = [10, 20, 50, 100];

/// Rows per page used until the user picks another size.
pub const DEFAULT_LOG_PAGE_SIZE: usize = LOG_PAGE_SIZES[0];

/// Keeps a stored page size on one of the offered values.
fn normalize_log_page_size(size: usize) -> usize {
    if LOG_PAGE_SIZES.contains(&size) {
        size
    } else {
        DEFAULT_LOG_PAGE_SIZE
    }
}

fn proxy_mode_from_cfg(value: &str) -> svn_core::svn::ProxyMode {
    match value {
        "off" => svn_core::svn::ProxyMode::Off,
        "manual" => svn_core::svn::ProxyMode::Manual,
        _ => svn_core::svn::ProxyMode::Auto,
    }
}

fn proxy_config_from_cfg(cfg: &Config, password: &str) -> svn_core::svn::ProxyConfig {
    svn_core::svn::ProxyConfig {
        host: cfg.proxy_host.clone(),
        port: parse_proxy_port(&cfg.proxy_port).ok().flatten(),
        username: cfg.proxy_username.clone(),
        password: password.to_string(),
        exceptions: cfg.proxy_exceptions.clone(),
    }
}

fn parse_proxy_port(value: &str) -> Result<Option<u16>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .map(Some)
        .ok_or_else(|| "代理端口必须是 1-65535 之间的数字".to_string())
}

fn load_proxy_password(cfg: &Config) -> String {
    if cfg.proxy_username.trim().is_empty() {
        return String::new();
    }
    let port = parse_proxy_port(&cfg.proxy_port).ok().flatten();
    svn_core::svn::keychain::proxy_password(&cfg.proxy_host, port, &cfg.proxy_username)
        .unwrap_or_default()
}

/// Date range the log filters start from: the past month, today included.
fn default_log_date_range() -> (jiff::civil::Date, jiff::civil::Date) {
    let today = jiff::ZonedDateTime::now().date();
    let (year, month) = if today.month() == 1 {
        (today.year() - 1, 12)
    } else {
        (today.year(), today.month() - 1)
    };
    let first_of_month = jiff::civil::Date::new(year, month, 1).unwrap_or(today);
    // Clamp to the shorter month, so 31 March turns into 28/29 February.
    let day = today.day().min(first_of_month.days_in_month());
    let from = jiff::civil::Date::new(year, month, day).unwrap_or(today);
    (from, today)
}

#[cfg(test)]
mod tests {
    use super::{
        branch_target_url, incoming_diff_request, move_destination, normalize_log_page_size,
        parse_positive_revision, parse_proxy_port, proxy_mode_from_cfg, relative_workspace_path,
        relocate_url_input, resolve_theme_mode, store_relative_path, strip_peg_revision,
        strip_svn_property_sections, switch_browse_seed, theme_appearance_preference,
        updated_diff_request, valid_move_destination, valid_relocate_url, BranchKind, ThemeMode,
        UpdateFilesTab, WindowAppearance, DEFAULT_LOG_PAGE_SIZE, LOG_PAGE_SIZES,
    };

    #[test]
    fn incoming_diff_requests_compare_the_revision_itself() {
        let request = incoming_diff_request(7, "/trunk/src/a.txt");
        assert_eq!(request.revision, 7);
        assert_eq!(request.path, "/trunk/src/a.txt");
        assert_eq!(request.target, "^/trunk/src/a.txt");
        assert_eq!((request.old_rev, request.new_rev), (Some(7), None));
        // 仓库路径已带前导斜杠时不重复拼接。
        assert_eq!(incoming_diff_request(3, "docs/b.md").target, "^/docs/b.md");
    }

    #[test]
    fn updated_diff_requests_reuse_the_pegged_target() {
        let file = svn_core::svn::UpdatedFile {
            directory: false,
            path: "src/a.txt".into(),
            action: "M".into(),
            old_revision: 2,
            new_revision: 3,
            target: "file:///repo/src/a.txt@3".into(),
        };
        let request = updated_diff_request(&file).unwrap();
        assert_eq!(request.revision, 3);
        assert_eq!(request.target, "file:///repo/src/a.txt@3");
        assert_eq!((request.old_rev, request.new_rev), (Some(2), Some(3)));
        // 快照失败时两条修订都是 0，没有可比对的区间。
        let unknown = svn_core::svn::UpdatedFile {
            new_revision: 0,
            ..file
        };
        assert!(updated_diff_request(&unknown).is_none());
    }

    #[test]
    fn peg_revisions_are_only_stripped_when_numeric() {
        assert_eq!(strip_peg_revision("file:///r/a.txt@3"), "file:///r/a.txt");
        assert_eq!(strip_peg_revision("^/trunk/a.txt"), "^/trunk/a.txt");
        assert_eq!(strip_peg_revision("file:///r/a@b.txt"), "file:///r/a@b.txt");
        assert_eq!(strip_peg_revision("file:///r/a@"), "file:///r/a@");
    }

    #[test]
    fn update_files_tab_switches_between_the_two_lists() {
        assert_ne!(UpdateFilesTab::Incoming, UpdateFilesTab::Result);
    }

    #[test]
    fn switch_browse_seed_prefers_input_and_falls_back_to_info() {
        assert_eq!(
            switch_browse_seed("  file:///repo/branches/v1 ", "file:///repo/trunk"),
            "file:///repo/branches/v1"
        );
        assert_eq!(
            switch_browse_seed("   ", "file:///repo/trunk"),
            "file:///repo/trunk"
        );
        assert_eq!(switch_browse_seed("", ""), "");
    }

    #[test]
    fn branch_target_urls_follow_repository_layout() {
        assert_eq!(
            branch_target_url("https://h/svn/repo/", BranchKind::Branch, "feature-x"),
            Some("https://h/svn/repo/branches/feature-x".to_string())
        );
        assert_eq!(
            branch_target_url("https://h/svn/repo", BranchKind::Tag, "v1.0"),
            Some("https://h/svn/repo/tags/v1.0".to_string())
        );
        for name in [
            "",
            "  ",
            "a/b",
            "a\\b",
            "r@rev",
            "..",
            ".",
            "two words",
            "中文 名",
        ] {
            assert_eq!(
                branch_target_url("https://h/repo", BranchKind::Branch, name),
                None,
                "{name:?}"
            );
        }
        // 中文单段名称合法。
        assert!(branch_target_url("https://h/repo", BranchKind::Branch, "登录功能").is_some());
    }

    #[test]
    fn svn_style_diffs_parse_for_the_diff_view() {
        use gpui_kit::component::diff::{DiffFile, DiffParseOptions};
        let options = DiffParseOptions::new().truncated_hunks(true);
        let edited = "Index: src/main.rs\n\
            ===================================================================\n\
            --- src/main.rs\t(revision 42)\n\
            +++ src/main.rs\t(working copy)\n\
            @@ -1,3 +1,4 @@\n keep\n-old\n+new\n+added\n tail\n";
        let files = DiffFile::parse_with(edited, options).expect("svn unified diff should parse");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "src/main.rs");
        assert_eq!(files[0].additions(), 2);
        assert_eq!(files[0].deletions(), 1);

        let added = "Index: src/new.txt\n\
            ===================================================================\n\
            --- src/new.txt\t(nonexistent)\n\
            +++ src/new.txt\t(working copy)\n\
            @@ -0,0 +1,2 @@\n+one\n+two\n";
        let files = DiffFile::parse_with(added, options).expect("svn synthetic add should parse");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 2);

        // `svn diff` appends a property section after the textual hunks; the
        // parser must skip it instead of failing over into the fallback view.
        let with_props = "Index: src/main.rs\n\
            ===================================================================\n\
            --- src/main.rs\t(revision 42)\n\
            +++ src/main.rs\t(working copy)\n\
            @@ -1,2 +1,2 @@\n keep\n-old\n+new\n\
            Property changes on: src/main.rs\n\
            ___________________________________________________________________\n\
            Modified: svn:mime-type\n   + application/octet-stream\n";
        let cleaned = strip_svn_property_sections(with_props);
        let files = DiffFile::parse_with(&cleaned, options)
            .expect("property section stripped before parsing");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "src/main.rs");
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
    }

    #[test]
    fn log_page_size_stays_on_an_offered_value() {
        assert_eq!(DEFAULT_LOG_PAGE_SIZE, 10);
        for size in LOG_PAGE_SIZES {
            assert_eq!(normalize_log_page_size(size), size);
        }
        assert_eq!(normalize_log_page_size(0), DEFAULT_LOG_PAGE_SIZE);
        assert_eq!(normalize_log_page_size(7), DEFAULT_LOG_PAGE_SIZE);
        assert_eq!(normalize_log_page_size(1000), DEFAULT_LOG_PAGE_SIZE);
    }

    #[test]
    fn picked_files_are_made_relative_to_the_workspace() {
        assert_eq!(
            store_relative_path(Some("/Users/me/wc"), "/Users/me/wc/src/main.rs"),
            "src/main.rs"
        );
        assert_eq!(
            store_relative_path(Some("/Users/me/wc"), "/Users/me/other.rs"),
            "/Users/me/other.rs"
        );
        assert_eq!(
            store_relative_path(Some("/Users/me/wc"), "/Users/me/wc"),
            ""
        );
        assert_eq!(store_relative_path(None, "/tmp/a.rs"), "/tmp/a.rs");
        // Windows 路径大小写不敏感。
        assert_eq!(
            store_relative_path(Some("C:\\Work\\Wc"), "c:\\work\\wc\\src\\a.rs"),
            "src/a.rs"
        );
    }

    #[test]
    fn proxy_port_is_optional_and_bounded() {
        assert_eq!(parse_proxy_port(""), Ok(None));
        assert_eq!(parse_proxy_port(" 8080 "), Ok(Some(8080)));
        assert_eq!(parse_proxy_port("65535"), Ok(Some(65535)));
        for invalid in ["0", "65536", "http", "-1"] {
            assert!(parse_proxy_port(invalid).is_err());
        }
    }

    #[test]
    fn proxy_mode_values_fall_back_to_automatic() {
        use svn_core::svn::ProxyMode;
        assert_eq!(proxy_mode_from_cfg("off"), ProxyMode::Off);
        assert_eq!(proxy_mode_from_cfg("manual"), ProxyMode::Manual);
        assert_eq!(proxy_mode_from_cfg("auto"), ProxyMode::Auto);
        assert_eq!(proxy_mode_from_cfg(""), ProxyMode::Auto);
        assert_eq!(proxy_mode_from_cfg("unexpected"), ProxyMode::Auto);
    }

    #[test]
    fn theme_preference_follows_the_system_only_when_auto() {
        assert_eq!(
            resolve_theme_mode("dark", WindowAppearance::Light),
            ThemeMode::Dark
        );
        assert_eq!(
            resolve_theme_mode("light", WindowAppearance::Dark),
            ThemeMode::Light
        );
        assert_eq!(
            resolve_theme_mode("auto", WindowAppearance::Dark),
            ThemeMode::Dark
        );
        assert_eq!(
            resolve_theme_mode("auto", WindowAppearance::Light),
            ThemeMode::Light
        );
        assert_eq!(
            resolve_theme_mode("unexpected", WindowAppearance::Dark),
            ThemeMode::Dark
        );

        assert_eq!(
            theme_appearance_preference("dark"),
            Some(WindowAppearance::Dark)
        );
        assert_eq!(
            theme_appearance_preference("light"),
            Some(WindowAppearance::Light)
        );
        assert_eq!(theme_appearance_preference("auto"), None);
    }

    #[test]
    fn parses_positive_revisions_for_restore() {
        assert_eq!(parse_positive_revision("3"), Some(3));
        assert_eq!(parse_positive_revision("r3"), Some(3));
        assert_eq!(parse_positive_revision(" R12 "), Some(12));
        assert_eq!(parse_positive_revision("r"), None);
        assert_eq!(parse_positive_revision("rx1"), None);
        assert_eq!(parse_positive_revision(" 12 "), Some(12));
        assert_eq!(parse_positive_revision("0"), None);
        assert_eq!(parse_positive_revision("-1"), None);
        assert_eq!(parse_positive_revision("1.5"), None);
        assert_eq!(parse_positive_revision("01"), None);
        assert_eq!(parse_positive_revision(""), None);
        assert_eq!(parse_positive_revision("99999999999999999999999"), None);
    }

    #[test]
    fn validates_move_destinations() {
        assert!(valid_move_destination("/tmp/wc/new.rs"));
        assert!(valid_move_destination("C:\\wc\\new.rs"));
        assert!(valid_move_destination("docs/moved.txt"));
        assert!(valid_move_destination("/tmp/wc/entry.svn/new.rs"));
        assert!(!valid_move_destination(""));
        assert!(!valid_move_destination("/tmp/wc/.svn/new.rs"));
        assert!(!valid_move_destination("/tmp/wc/.SVN/new.rs"));
        // Windows 上 `/tmp/...` 没有盘符前缀，Path::is_absolute() 为 false，
        // 只有带盘符的路径才会走绝对路径换算分支。
        if cfg!(windows) {
            assert_eq!(
                move_destination(r"C:\wc", r"C:\wc\docs\moved.txt").as_deref(),
                Some("docs/moved.txt")
            );
            assert_eq!(move_destination(r"C:\wc", r"C:\other\moved.txt"), None);
        } else {
            assert_eq!(
                move_destination("/tmp/wc", "/tmp/wc/docs/moved.txt").as_deref(),
                Some("docs/moved.txt")
            );
            assert_eq!(move_destination("/tmp/wc", "/other/moved.txt"), None);
        }
        assert_eq!(
            move_destination("/tmp/wc", "docs/moved.txt").as_deref(),
            Some("docs/moved.txt")
        );
    }

    #[test]
    fn validates_relocate_url_prefixes() {
        assert!(valid_relocate_url("https://svn.example.com/repo"));
        assert!(valid_relocate_url(" file:///tmp/gpuisvn-repo "));
        assert!(valid_relocate_url("SVN+SSH://host/repo"));
        assert!(!valid_relocate_url("svn.example.com/repo"));
        assert!(!valid_relocate_url("ftp://host/repo"));
        assert!(!valid_relocate_url(""));
    }

    #[test]
    fn relocate_input_folds_local_paths_into_file_urls() {
        assert_eq!(
            relocate_url_input("  https://svn.example.com/repo  "),
            "https://svn.example.com/repo"
        );
        assert_eq!(relocate_url_input("file:///tmp/repo"), "file:///tmp/repo");
        assert_eq!(
            relocate_url_input("svn+ssh://host/repo"),
            "svn+ssh://host/repo"
        );
        if cfg!(windows) {
            assert_eq!(relocate_url_input(r"C:\repos\foo"), "file:///C:/repos/foo");
            assert_eq!(relocate_url_input(r"\\server\share"), r"\\server\share");
        } else {
            assert_eq!(
                relocate_url_input("/tmp/repos/foo"),
                "file:///tmp/repos/foo"
            );
        }
    }

    #[test]
    fn maps_move_targets_back_to_relative_paths() {
        assert_eq!(
            relative_workspace_path("/tmp/gpuisvn-wc", "/tmp/gpuisvn-wc/docs/x.md").as_deref(),
            Some("docs/x.md")
        );
        assert_eq!(
            relative_workspace_path("/tmp/gpuisvn-wc/", "/tmp/gpuisvn-wc/docs/x.md").as_deref(),
            Some("docs/x.md")
        );
        assert_eq!(
            relative_workspace_path("/tmp/gpuisvn-wc", "/tmp/other/x.md"),
            None
        );
        assert_eq!(
            relative_workspace_path("/tmp/gpuisvn-wc", "/tmp/gpuisvn-wc"),
            None
        );
    }
}

/// Drag payload for reordering the sidebar project list.
struct ProjectDrag {
    path: String,
}

/// Ghost preview drawn under the cursor while dragging a project.
struct ProjectDragGhost {
    name: SharedString,
}

impl Render for ProjectDragGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx.theme().is_dark());
        h_flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .max_w(px(280.))
            .overflow_hidden()
            .rounded(px(6.))
            .bg(p.surface_low)
            .border_1()
            .border_color(p.outline_variant)
            .child(Icon::new(IconName::Folder).xsmall().text_color(p.primary))
            .child(div().text_sm().child(self.name.clone()))
    }
}

fn workspace_join(workspace: &str, file: &str) -> Option<std::path::PathBuf> {
    svn_core::resolve_workspace_child(std::path::Path::new(workspace), file).ok()
}

/// 文件选择框返回绝对路径；位于工作副本内时转成 SVN 目标的相对路径，
/// 工作副本外（或已是仓库目标）时保持原样。
fn store_relative_path(workspace: Option<&str>, picked: &str) -> String {
    let Some(workspace) = workspace else {
        return picked.to_string();
    };
    let normalized_workspace = workspace.replace('\\', "/");
    let normalized_picked = picked.replace('\\', "/");
    let base = normalized_workspace.trim_end_matches('/');
    if base.is_empty() {
        return picked.to_string();
    }
    if let Some(rest) = normalized_picked.strip_prefix(&format!("{base}/")) {
        return rest.to_string();
    }
    if normalized_picked.eq_ignore_ascii_case(base) {
        return String::new();
    }
    // Windows 路径大小写不敏感。
    let base_lower = base.to_lowercase();
    if normalized_picked
        .to_lowercase()
        .starts_with(&format!("{base_lower}/"))
    {
        return normalized_picked[base.len() + 1..].to_string();
    }
    picked.to_string()
}

fn nav_item(
    page: Page,
    label: &str,
    p: &Palette,
    active: bool,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let mut item = h_flex()
        .id(format!("nav-{}", page.title(Lang::EnUs)))
        .cursor_pointer()
        .items_center()
        .gap_1()
        .h(px(30.))
        .px_2()
        .rounded(px(6.))
        .text_sm();
    if active {
        item = item
            .bg(p.primary_container)
            .text_color(p.on_primary_container);
    } else {
        item = item.text_color(p.on_surface_variant);
    }
    item.child(Icon::new(page.icon()).xsmall())
        .child(SharedString::from(label.to_string()))
        .on_click(cx.listener(move |this, _, _, cx| this.set_page(page, cx)))
        .into_any_element()
}

/// 侧边栏分组标题行：点击折叠/展开，右键改名、排序与删除。
fn group_header(
    name: &str,
    count: usize,
    collapsed: bool,
    busy: bool,
    lang: Lang,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let owned = name.to_string();
    let menu_name = owned.clone();
    let view = cx.entity().downgrade();
    let icon = if collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    h_flex()
        .id(format!("sidebar-group-{name}"))
        .items_center()
        .gap_1()
        .px_1()
        .pt_2()
        .pb_1()
        .cursor_pointer()
        .rounded(px(6.))
        .child(Icon::new(icon).xsmall().text_color(p.muted))
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.on_surface_variant)
                .child(SharedString::from(name.to_string())),
        )
        .child(div().text_xs().text_color(p.muted).child(count.to_string()))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(owned.clone(), cx)))
        .context_menu(move |menu, _window, _cx| {
            let view = view.clone();
            let (rename_view, rename_name) = (view.clone(), menu_name.clone());
            let rename = PopupMenuItem::new(lang.pick("重命名分组…", "Rename group…"))
                .icon(IconName::Replace)
                .on_click(move |_, window, cx| {
                    let name = rename_name.clone();
                    let _ = rename_view.update(cx, |this, cx| {
                        this.open_name_prompt(NamePromptTarget::RenameGroup { name }, window, cx)
                    });
                });

            let (up_view, up_name) = (view.clone(), menu_name.clone());
            let up = PopupMenuItem::new(lang.pick("分组上移", "Move group up"))
                .icon(IconName::ArrowUp)
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    let name = up_name.clone();
                    let _ = up_view.update(cx, |this, cx| this.move_group(name, -1, cx));
                });

            let (down_view, down_name) = (view.clone(), menu_name.clone());
            let down = PopupMenuItem::new(lang.pick("分组下移", "Move group down"))
                .icon(IconName::ArrowDown)
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    let name = down_name.clone();
                    let _ = down_view.update(cx, |this, cx| this.move_group(name, 1, cx));
                });

            let (fold_view, fold_name) = (view.clone(), menu_name.clone());
            let fold_label = if collapsed {
                lang.pick("展开分组", "Expand group")
            } else {
                lang.pick("折叠分组", "Collapse group")
            };
            let fold = PopupMenuItem::new(fold_label)
                .icon(if collapsed {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .on_click(move |_, _, cx| {
                    let name = fold_name.clone();
                    let _ = fold_view.update(cx, |this, cx| this.toggle_group(name, cx));
                });

            let (delete_view, delete_name) = (view.clone(), menu_name.clone());
            let delete = PopupMenuItem::new(lang.pick("删除分组", "Delete group"))
                .icon(IconName::Delete)
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    let name = delete_name.clone();
                    let _ = delete_view.update(cx, |this, cx| this.delete_group(name, cx));
                });

            menu.min_w(px(208.))
                .item(rename)
                .separator()
                .item(up)
                .item(down)
                .item(fold)
                .separator()
                .item(delete)
        })
        .into_any_element()
}

fn project_item(
    path: &str,
    name: &str,
    first: bool,
    last: bool,
    active: bool,
    count: usize,
    busy: bool,
    groups: &[String],
    lang: Lang,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let owned_path = path.to_string();
    let menu_path = owned_path.clone();
    let drag_path = owned_path.clone();
    let hover_path = owned_path.clone();
    let drop_target = owned_path.clone();
    let drag_palette = *p;
    let name = name.to_string();
    let ghost_name = name.clone();
    let group_names = groups.to_vec();
    let view = cx.entity().downgrade();
    let drop_view = view.clone();
    let mut item = v_flex()
        .id(format!("project-{path}"))
        .cursor_pointer()
        .gap_1()
        .px_2()
        .py_2()
        .rounded(px(6.));
    if active {
        item = item.bg(p.primary_container);
    }
    let text_color = if active {
        p.on_primary_container
    } else {
        p.on_surface
    };
    let sub_color = if active {
        p.on_primary_container
    } else {
        p.muted
    };
    item.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(Icon::new(IconName::Folder).xsmall().text_color(p.primary))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text_color)
                    .child(name),
            )
            .child(badge_count(count, p)),
    )
    .child(
        div()
            .pl(px(22.))
            .text_xs()
            .text_color(sub_color)
            .overflow_hidden()
            .child(SharedString::from(path.to_string())),
    )
    .on_click(cx.listener(move |this, _, _, cx| this.open_workspace(owned_path.clone(), cx)))
    .on_drag(ProjectDrag { path: drag_path }, move |_, _, _, cx| {
        let label: SharedString = ghost_name.clone().into();
        cx.new(|_| ProjectDragGhost { name: label })
    })
    .can_drop(|value, _, _| value.downcast_ref::<ProjectDrag>().is_some())
    .drag_over::<ProjectDrag>(move |style, drag, _, _| {
        if drag.path == hover_path || busy {
            style
        } else {
            style.bg(drag_palette.primary_container).rounded(px(6.))
        }
    })
    .on_drop(move |drag: &ProjectDrag, _, cx| {
        let source = drag.path.clone();
        let target = drop_target.clone();
        let _ = drop_view.update(cx, |this, cx| this.reorder_project(&source, &target, cx));
    })
    .context_menu(move |menu, window, menu_cx| {
        let path_for = |view: &WeakEntity<AppView>| (view.clone(), menu_path.clone());

        let (reveal, reveal_path) = path_for(&view);
        let reveal = PopupMenuItem::new(lang.pick("在访达中打开", "Open in Finder"))
            .icon(IconName::FolderClosed)
            .on_click(move |_, _, cx| {
                let path = reveal_path.clone();
                let _ = reveal.update(cx, |this, cx| this.reveal_project(path, cx));
            });

        let (copy, copy_path) = path_for(&view);
        let copy = PopupMenuItem::new(lang.pick("复制路径", "Copy path"))
            .icon(IconName::Copy)
            .on_click(move |_, _, cx| {
                let path = copy_path.clone();
                let _ = copy.update(cx, |this, cx| this.copy_project_path(path, cx));
            });

        let (up, up_path) = path_for(&view);
        let up = PopupMenuItem::new(lang.pick("上移", "Move up"))
            .icon(IconName::ArrowUp)
            .disabled(busy || first)
            .on_click(move |_, _, cx| {
                let path = up_path.clone();
                let _ = up.update(cx, |this, cx| this.move_project(&path, -1, cx));
            });

        let (down, down_path) = path_for(&view);
        let down = PopupMenuItem::new(lang.pick("下移", "Move down"))
            .icon(IconName::ArrowDown)
            .disabled(busy || last)
            .on_click(move |_, _, cx| {
                let path = down_path.clone();
                let _ = down.update(cx, |this, cx| this.move_project(&path, 1, cx));
            });

        let (rename, rename_path) = path_for(&view);
        let rename = PopupMenuItem::new(lang.pick("设置显示名…", "Set display name…"))
            .icon(IconName::Replace)
            .on_click(move |_, window, cx| {
                let path = rename_path.clone();
                let _ = rename.update(cx, |this, cx| {
                    this.open_name_prompt(NamePromptTarget::DisplayName { path }, window, cx)
                });
            });

        let mut move_targets: Vec<(String, String)> =
            vec![(String::new(), lang.pick("未分组", "Ungrouped").to_string())];
        move_targets.extend(
            group_names
                .iter()
                .map(|group| (group.clone(), group.clone())),
        );

        let (remove, remove_path) = path_for(&view);
        let remove = PopupMenuItem::new(lang.pick("从列表移除", "Remove from list"))
            .icon(IconName::Delete)
            .disabled(busy)
            .on_click(move |_, _, cx| {
                let path = remove_path.clone();
                let _ = remove.update(cx, |this, cx| this.remove_project(&path, cx));
            });

        let (migrate, migrate_path) = path_for(&view);
        let migrate = PopupMenuItem::new(lang.pick("迁移到 Git…", "Migrate to Git…"))
            .icon(gpui_kit::assets::IconName::GitBranch)
            .on_click(move |_, window, cx| {
                let path = migrate_path.clone();
                let _ = migrate.update(cx, |this, cx| {
                    this.open_migrate_wizard(Some(path), window, cx)
                });
            });

        let submenu_label = lang.pick("移动到分组", "Move to group").to_string();
        let submenu_path = menu_path.clone();
        let submenu_view = view.clone();
        menu.min_w(px(208.))
            .item(reveal)
            .item(copy)
            .separator()
            .item(up)
            .item(down)
            .item(rename)
            .submenu(submenu_label, window, menu_cx, move |mut menu, _, _| {
                for (group, label) in move_targets.clone() {
                    let target = submenu_view.clone();
                    let item_path = submenu_path.clone();
                    let group_name = group.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .icon(if group.is_empty() {
                                IconName::FolderClosed
                            } else {
                                IconName::Folder
                            })
                            .on_click(move |_, _, cx| {
                                let path = item_path.clone();
                                let group = group_name.clone();
                                let _ = target
                                    .update(cx, |this, cx| this.assign_group(path, group, cx));
                            }),
                    );
                }
                menu
            })
            .separator()
            .item(migrate)
            .item(remove)
    })
    .into_any_element()
}

fn badge_count(count: usize, p: &Palette) -> AnyElement {
    if count == 0 {
        return div().into_any_element();
    }
    div()
        .px_1()
        .rounded(px(4.))
        .bg(p.primary)
        .text_color(p.primary_fg)
        .text_xs()
        .child(if count > 99 {
            "99+".to_string()
        } else {
            count.to_string()
        })
        .into_any_element()
}

#[allow(dead_code)]
fn counts(statuses: &[svn_core::SvnStatus]) -> (usize, usize, usize, usize) {
    (
        changed_count(statuses),
        unversioned_count(statuses),
        conflicted_count(statuses),
        missing_count(statuses),
    )
}

/// 外部比对工具的临时目录：按场景分子目录，顺带清理一天前的历史残留。
pub(crate) fn external_diff_dir(scenario: &str) -> Result<std::path::PathBuf, String> {
    let root = std::env::temp_dir().join("GpuiSVN-external-diff");
    if let Ok(entries) = std::fs::read_dir(&root) {
        let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
        for entry in entries.flatten() {
            let expired = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .map(|modified| modified < cutoff)
                .unwrap_or(false);
            if expired {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let dir = root.join(scenario);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建临时目录：{e}"))?;
    Ok(dir)
}

/// 把一侧内容写入 `<dir>/<slot>/<name>`，保留原文件名让工具能命中语法高亮。
pub(crate) fn write_diff_side(
    dir: &std::path::Path,
    slot: &str,
    name: &str,
    content: impl AsRef<[u8]>,
) -> Result<std::path::PathBuf, String> {
    let slot_dir = dir.join(slot);
    std::fs::create_dir_all(&slot_dir).map_err(|e| format!("无法创建临时目录：{e}"))?;
    let path = slot_dir.join(name);
    std::fs::write(&path, content).map_err(|e| format!("写入临时文件失败：{e}"))?;
    Ok(path)
}

/// 从 SVN 目标（相对路径、`^/...` 仓库路径或 URL）取出展示用的文件名。
pub(crate) fn diff_display_name(target: &str) -> String {
    let trimmed = target.trim_end_matches('/').trim_end_matches('@');
    let last = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('@');
    if last.is_empty() {
        "file".to_string()
    } else {
        last.to_string()
    }
}

/// 外部比对工具的展示名，用于提示语。
pub(crate) fn diff_tool_display_name(preset: &str, custom: &str) -> String {
    match preset {
        "beyond-compare" => "Beyond Compare".into(),
        "kdiff3" => "KDiff3".into(),
        "meld" => "Meld".into(),
        "winmerge" => "WinMerge".into(),
        "p4merge" => "P4Merge".into(),
        "custom" => {
            let custom = custom.trim();
            if custom.is_empty() {
                "外部工具".into()
            } else {
                std::path::Path::new(custom)
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| custom.to_string())
            }
        }
        _ => "外部工具".into(),
    }
}

/// Diff 组件解析的字节上限：`DiffFile::parse` 在主线程整段建索引，超过该
/// 规模直接回退旧虚拟列表（debug 构建实测 32MB 约 1.8s，会卡住界面）。
const DIFF_VIEW_PARSE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// `svn diff` 在内容 hunk 之后附带 `Property changes on:` 段，其中的缩进
/// 文本（如 `   + 值`）会被 diff 解析器判为 hunk 外内容行；解析前裁掉该段，
/// 只保留纯内容补丁。属性变更在旧虚拟列表路径仍完整可见。
fn strip_svn_property_sections(patch: &str) -> std::borrow::Cow<'_, str> {
    if !patch.contains("Property changes on:") {
        return std::borrow::Cow::Borrowed(patch);
    }
    let mut out = String::with_capacity(patch.len());
    let mut skipping = false;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("Property changes on:") {
            skipping = true;
            continue;
        }
        if skipping && line.starts_with("Index: ") {
            skipping = false;
        }
        if !skipping {
            out.push_str(line);
        }
    }
    std::borrow::Cow::Owned(out)
}
