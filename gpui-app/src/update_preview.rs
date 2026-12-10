//! 更新页的差异预览：把「待更新版本」或「更新结果」里选中的条目变成一份文本 diff。
//!
//! 状态字段挂在 [`AppView`] 上（`incoming_selected`、`update_files_tab`、`update_diff*`），
//! 这里只放交互入口与外部比对，避免 `app.rs` 继续膨胀。

use gpui_kit::component::diff::DiffMode;
use gpui_kit::*;
use std::sync::Arc;

use crate::app::{AppView, UpdateDiffRequest, UpdateFilesTab};
use crate::svn_bridge;

/// 把 `data:{mime};base64,` 预览串解成 GPUI 图片资源。
fn decode_preview_image(data: Option<&str>) -> Option<Arc<Image>> {
    let (mime, bytes) = svn_core::svn::decode_image_data(data?)?;
    Some(Arc::new(Image::from_bytes(
        ImageFormat::from_mime_type(mime)?,
        bytes,
    )))
}

impl AppView {
    /// 选中一个待更新版本：右栏上方列出它的变更路径。
    pub fn select_incoming(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.incoming_selected == Some(index)
            && self.update_files_tab == UpdateFilesTab::Incoming
        {
            return;
        }
        self.incoming_selected = Some(index);
        self.update_files_tab = UpdateFilesTab::Incoming;
        // 差异属于上一个版本的路径，换版本后不再有效。
        self.clear_update_diff();
        cx.notify();
    }

    /// 切换右栏上方清单：待更新版本的变更路径 / 最近一次更新结果。
    pub fn set_update_files_tab(&mut self, tab: UpdateFilesTab, cx: &mut Context<Self>) {
        if self.update_files_tab == tab {
            return;
        }
        self.update_files_tab = tab;
        cx.notify();
    }

    /// 清空更新页的差异预览，不动清单选中项。
    pub fn clear_update_diff(&mut self) {
        if let Some(task) = self.update_diff_task.take() {
            task.abort();
        }
        self.update_diff_request = None;
        self.update_diff = None;
        self.update_diff_loading = false;
        self.update_diff_error = None;
        self.update_diff_state = None;
        self.update_diff_image = None;
        self.update_diff_binary = false;
    }

    /// 切换/移除工作副本时清空更新页的全部派生状态，含上一次的更新结果。
    pub fn reset_update_state(&mut self) {
        self.clear_update_diff();
        self.incoming = None;
        self.update_result = None;
        self.incoming_selected = None;
        self.update_files_tab = UpdateFilesTab::Incoming;
    }

    /// 用户手动取消更新页 diff：停止 `svn diff` 并清空加载状态。
    pub fn cancel_update_diff(&mut self, cx: &mut Context<Self>) {
        if !self.update_diff_loading {
            return;
        }
        if let Some(task) = self.update_diff_task.take() {
            task.abort();
        }
        self.update_diff_request = None;
        self.update_diff_loading = false;
        cx.notify();
    }

    /// 预览一条差异。`request` 由变更路径或更新结果条目构造。
    pub fn open_update_diff(&mut self, request: UpdateDiffRequest, cx: &mut Context<Self>) {
        if self.update_diff_request.as_ref() == Some(&request)
            && (self.update_diff.is_some() || self.update_diff_loading)
        {
            return;
        }
        // 换目标时先停掉仍在跑的 `svn diff`。
        if let Some(task) = self.update_diff_task.take() {
            task.abort();
        }
        self.update_diff_request = Some(request.clone());
        self.update_diff = None;
        self.update_diff_error = None;
        self.update_diff_state = None;
        self.update_diff_image = None;
        self.update_diff_binary = false;
        self.update_diff_loading = true;
        self.update_diff_scroll
            .0
            .borrow_mut()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
        cx.notify();
        let Some(workspace) = self.current_path.clone() else {
            self.update_diff_loading = false;
            self.update_diff_request = None;
            return;
        };
        let expected = request.clone();
        let handle = svn_bridge::spawn(async move {
            // 走 file_preview：目录/图片/二进制先分类，文本才真的算 diff。
            svn_core::svn::file_preview(
                &workspace,
                &request.target,
                request.old_rev,
                request.new_rev,
            )
            .await
            .map_err(|e| e.to_string())
        });
        self.update_diff_task = Some(handle.abort_handle());
        cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |this, cx| {
                // 用户已经换目标时，迟到的旧结果不得落地。
                if this.update_diff_request.as_ref() != Some(&expected) {
                    return;
                }
                this.update_diff_task = None;
                // update_diff_request 兼任「当前展示对象」标识（头部徽章、行高亮、
                // 面板分支判断），成功后保留，只在切换/取消/重选版本时清。
                this.update_diff_loading = false;
                match result {
                    Ok(Ok(preview)) => {
                        this.update_diff_binary = preview.preview_kind == "binary";
                        this.update_diff_image =
                            decode_preview_image(preview.image_data.as_deref());
                        this.update_diff = Some(preview.result);
                    }
                    Ok(Err(error)) => this.update_diff_error = Some(error),
                    // 被取消：状态已由取消方清理。
                    Err(_cancelled) => {}
                }
                // 图片和二进制没有文本差异可解析，实验性视图保持空。
                if !this.update_diff_binary && this.update_diff_image.is_none() {
                    this.sync_update_diff(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 实验性开关开启时把更新页 diff 解析进 Diff 视图状态。
    pub fn sync_update_diff(&mut self, cx: &mut Context<Self>) {
        Self::sync_diff_view(
            &mut self.update_diff_state,
            self.update_diff.as_ref(),
            self.update_diff_split,
            self.cfg.experimental_features,
            cx,
        );
    }

    /// 更新页实验性 diff 的行内 / 并排切换。
    pub fn set_update_diff_split(&mut self, split: bool, cx: &mut Context<Self>) {
        self.update_diff_split = split;
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        if let Some(state) = self.update_diff_state.clone() {
            state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        cx.notify();
    }

    /// Returns one line of the update diff for the virtual list.
    pub fn update_diff_line(&self, index: usize) -> Option<&str> {
        let diff = self.update_diff.as_ref()?;
        svn_core::diff_document::line_at(&diff.diff, &diff.line_offsets, index)
    }

    /// 更新页差异的外部比对。
    pub fn open_external_update_diff(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.update_diff.clone() else {
            return;
        };
        self.open_external_revision_diff(diff, "update", cx);
    }

    /// 修订区间差异的外部比对：新旧修订各导出一份临时文件；
    /// 新增或删除的文件用空内容占位，让外部工具仍能展示单侧变化。
    pub(crate) fn open_external_revision_diff(
        &mut self,
        diff: svn_core::svn::DiffDisplay,
        scenario: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.current_path.clone() else {
            return;
        };
        let preset = self.cfg.diff_tool_preset.clone();
        let custom = self.cfg.diff_tool_path.clone();
        // 外部工具要拿到原始字节：`cat` 按文本解码会损坏二进制与图片内容。
        let target = diff.path.clone();
        let name_target = crate::app::strip_peg_revision(&target).to_string();
        let (old_rev, new_rev) = (diff.old_revision, diff.new_revision);
        if new_rev == 0 {
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = svn_bridge::run(async move {
                // 新增或删除的路径总有一侧不存在，读不到内容时按空文件比对。
                let old_bytes = svn_core::svn::cat_bytes(&workspace, &target, &old_rev.to_string())
                    .await
                    .unwrap_or_default();
                let new_bytes = svn_core::svn::cat_bytes(&workspace, &target, &new_rev.to_string())
                    .await
                    .unwrap_or_default();
                let dir = crate::app::external_diff_dir(scenario)?;
                let name = crate::app::diff_display_name(&name_target);
                let old_path =
                    crate::app::write_diff_side(&dir, &format!("r{old_rev}"), &name, &old_bytes)?;
                let new_path =
                    crate::app::write_diff_side(&dir, &format!("r{new_rev}"), &name, &new_bytes)?;
                svn_bridge::launch_diff_tool(&preset, &custom, &old_path, &new_path, None, None)
            })
            .await;
            let _ = this.update(cx, |this, cx| this.report_external_diff(result, cx));
        })
        .detach();
    }
}
