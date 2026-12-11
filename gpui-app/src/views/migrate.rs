use gpui_kit::assets::IconName as Asset;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{button::Button, h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use gpui_kit::*;

use crate::app::AppView;
use crate::i18n::Lang;
use crate::migrate::{self, Granularity, Issue};
use crate::ui::Palette;

/// 向导浮层宽度：比分支对话框宽一点，作者表三列要放得下。
const CARD_WIDTH: f32 = 620.;
/// 进度条可用宽度（卡片内容区）。
const BAR_WIDTH: f32 = CARD_WIDTH - 32.;

fn card_shell(p: &Palette, icon: Asset, title: &str, hint: &str) -> Div {
    v_flex()
        .w(px(CARD_WIDTH))
        .gap_3()
        .p_4()
        .rounded(px(12.))
        .border_1()
        .border_color(p.outline_variant)
        .bg(p.surface_lowest)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).with_size(px(20.)).text_color(p.primary))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(title.to_string())),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(SharedString::from(hint.to_string())),
        )
}

fn overlay(card: Div, id: &'static str) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .child(card)
        .into_any_element()
}

fn mono_line(text: String, p: &Palette) -> AnyElement {
    div()
        .text_xs()
        .font_family("Menlo")
        .text_color(p.on_surface_variant)
        .overflow_hidden()
        .child(SharedString::from(text))
        .into_any_element()
}

fn dialog_error(error: &Option<String>, p: &Palette) -> Option<AnyElement> {
    error.as_ref().map(|message| {
        div()
            .text_xs()
            .text_color(p.warning)
            .child(SharedString::from(message.clone()))
            .into_any_element()
    })
}

fn labelled(caption: &'static str, field: &Entity<InputState>, p: &Palette) -> Div {
    h_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(104.))
                .flex_none()
                .text_xs()
                .text_color(p.muted)
                .child(caption),
        )
        .child(div().flex_1().child(Input::new(field).small().w_full()))
}

fn step_name(step: usize, lang: Lang) -> &'static str {
    match step {
        migrate::STEP_SOURCE => lang.pick("来源与范围", "Source & scope"),
        migrate::STEP_AUTHORS => lang.pick("作者映射", "Authors"),
        migrate::STEP_LAYOUT => lang.pick("布局映射", "Layout"),
        migrate::STEP_REVIEW => lang.pick("预检", "Review"),
        migrate::STEP_RUNNING => lang.pick("迁移中", "Running"),
        _ => lang.pick("结果", "Result"),
    }
}

/// 步骤条：只允许点回已完成的步骤，未到达的步骤没有输入可校验。
fn step_rail(reached: usize, lang: Lang, p: &Palette, cx: &mut Context<AppView>) -> Div {
    let mut rail = h_flex().items_center().gap_1();
    for step in 1..=migrate::STEP_TOTAL {
        let active = step == reached;
        let done = step < reached;
        let button = Button::new(format!("migrate-step-{step}"))
            .xsmall()
            .label(format!("{}. {}", step, step_name(step, lang)));
        let button = if active {
            button.primary()
        } else if done {
            button.outline()
        } else {
            button.ghost()
        };
        let button = button
            .disabled(!done)
            .on_click(cx.listener(move |this, _, _, cx| this.goto_migrate_step(step, cx)));
        rail = rail.child(button);
        if step < migrate::STEP_TOTAL {
            rail = rail.child(div().text_xs().text_color(p.muted).child("›"));
        }
    }
    rail
}

pub(crate) fn issue_text(issue: &Issue, lang: Lang) -> String {
    // 作者行的文案要带行号，其余项直接用字面量。
    let (text, row) = match issue {
        Issue::SourceEmpty => (
            lang.pick(
                "请填写 SVN 工作副本路径或仓库 URL",
                "Enter a working copy path or a repository URL",
            ),
            None,
        ),
        Issue::TargetEmpty => (
            lang.pick(
                "请选择迁移产物写入的目录",
                "Pick the directory for the new git repository",
            ),
            None,
        ),
        Issue::TargetOccupied => (
            lang.pick(
                "目标目录非空：只允许残留上次中断的 .git 与进度文件",
                "Target is not empty: only .git and the progress file of an aborted run may stay there",
            ),
            None,
        ),
        Issue::TargetIsFile => (
            lang.pick("目标路径是文件，不是目录", "The target path is a file, not a directory"),
            None,
        ),
        Issue::FromRevision => (
            lang.pick(
                "起始修订需为正整数（可带 r 前缀）",
                "Start revision must be a positive integer (r prefix allowed)",
            ),
            None,
        ),
        Issue::TrunkSegment => (
            lang.pick(
                "trunk 路径段不能为空，也不能含空白",
                "The trunk segment must be non-empty without whitespace",
            ),
            None,
        ),
        Issue::BranchesSegment => (
            lang.pick(
                "branches 路径段不能为空，也不能含空白",
                "The branches segment must be non-empty without whitespace",
            ),
            None,
        ),
        Issue::TagsSegment => (
            lang.pick(
                "tags 路径段不能为空，也不能含空白",
                "The tags segment must be non-empty without whitespace",
            ),
            None,
        ),
        Issue::MainBranch => (
            lang.pick(
                "主干分支名不能含空格、斜杠或 @",
                "The main branch name must not contain spaces, slashes or @",
            ),
            None,
        ),
        Issue::EmailDomain => (
            lang.pick(
                "默认邮箱域需形如 example.com",
                "The default email domain must look like example.com",
            ),
            None,
        ),
        Issue::AuthorName(index) => (
            lang.pick(
                "作者名不能为空，也不能含尖括号或换行",
                "Author name must be non-empty without angle brackets or newlines",
            ),
            Some(index + 1),
        ),
        Issue::AuthorEmail(index) => (
            lang.pick(
                "邮箱需形如 name@example.com",
                "Email must look like name@example.com",
            ),
            Some(index + 1),
        ),
    };
    match row {
        Some(row) => format!("{text} #{row}"),
        None => text.to_string(),
    }
}

fn hint_block(text: String, p: &Palette) -> AnyElement {
    div()
        .text_xs()
        .text_color(p.muted)
        .child(SharedString::from(text))
        .into_any_element()
}

/// 粒度三选项的 id 后缀、标签与图标。
pub(crate) fn granularity_meta(
    value: Granularity,
    lang: Lang,
) -> (&'static str, &'static str, Asset) {
    match value {
        Granularity::Full => (
            "full",
            lang.pick("完整历史", "Full history"),
            Asset::GitBranch,
        ),
        Granularity::From => (
            "from",
            lang.pick("从某修订起", "From revision"),
            Asset::ArrowRightLeft,
        ),
        Granularity::Snapshot => (
            "snapshot",
            lang.pick("仅当前快照", "Snapshot only"),
            Asset::Tag,
        ),
    }
}

/// ① 步的粒度选择行：点击回调由调用方给出，方便脱离窗口做渲染测试。
pub(crate) fn granularity_row<H, F>(selected: Granularity, lang: Lang, on_click: F) -> Div
where
    H: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    F: Fn(Granularity) -> H,
{
    let mut row = h_flex().items_center().gap_2();
    for value in [Granularity::Full, Granularity::From, Granularity::Snapshot] {
        let (suffix, label, icon) = granularity_meta(value, lang);
        let button = Button::new(format!("migrate-gran-{suffix}"))
            .small()
            .icon(icon)
            .label(label)
            .on_click(on_click(value));
        row = row.child(if selected == value {
            button.primary()
        } else {
            button.outline()
        });
    }
    row
}

/// ① 来源与范围。
fn scope_step(wizard: &migrate::Wizard, lang: Lang, p: &Palette, cx: &mut Context<AppView>) -> Div {
    let mut block = v_flex()
        .gap_2()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&wizard.source).small().w_full()),
                )
                .child(
                    Button::new("migrate-source-pick")
                        .outline()
                        .small()
                        .icon(Asset::FolderOpen)
                        .label(lang.pick("选副本…", "Working copy…"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.pick_migrate_source(window, cx)),
                        ),
                )
                .child(
                    Button::new("migrate-target-pick")
                        .outline()
                        .small()
                        .icon(Asset::Folder)
                        .label(lang.pick("选目录…", "Target…"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.pick_migrate_target(window, cx)),
                        ),
                ),
        )
        .child(Input::new(&wizard.target).small().w_full());

    let view = cx.entity().clone();
    let granularity = wizard.granularity;
    let row = granularity_row(granularity, lang, move |value| {
        let target = view.clone();
        move |_, _, cx| {
            target.update(cx, |this, cx| this.set_migrate_granularity(value, cx));
        }
    });
    block = block.child(row);
    if wizard.granularity == Granularity::From {
        block = block.child(Input::new(&wizard.from_rev).small().w_full());
    }
    let note = match wizard.granularity {
        Granularity::Full => lang.pick(
            "逐修订重放全部历史；几万修订会跑几十分钟，可中途停止后续跑。",
            "Replays every revision; tens of thousands take a while but can be stopped and resumed.",
        ),
        Granularity::From => lang.pick(
            "首个提交是孤儿根，窗口外的历史不在 git 里；分支改名等仍需从起点重放。",
            "The first commit is an orphan root; history before the start revision is not in git.",
        ),
        Granularity::Snapshot => lang.pick(
            "只导出当前一次快照，产出一个提交，不带任何历史。",
            "Exports a single snapshot commit only, with no history at all.",
        ),
    };
    block.child(hint_block(note.to_string(), p))
}

/// ② 作者映射。
fn authors_step(
    wizard: &migrate::Wizard,
    lang: Lang,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> Div {
    let mut block = v_flex().gap_2().child(
        h_flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(labelled(
                lang.pick("默认邮箱域", "Email domain"),
                &wizard.domain,
                p,
            )))
            .child(
                Button::new("migrate-authors-load")
                    .outline()
                    .small()
                    .icon(if wizard.loading {
                        Asset::Loader
                    } else {
                        Asset::Search
                    })
                    .label(lang.pick("读取作者", "Load authors"))
                    .disabled(wizard.loading)
                    .on_click(cx.listener(|this, _, _, cx| this.load_migrate_authors(cx))),
            ),
    );
    if wizard.loading {
        block = block.child(hint_block(
            lang.pick("正在读取区间日志…", "Reading the revision log…")
                .to_string(),
            p,
        ));
    }
    if wizard.authors.is_empty() && !wizard.loading {
        block = block.child(hint_block(
            lang.pick(
                "点「读取作者」从区间日志收集作者；未映射的作者按默认邮箱域补全。",
                "Load authors from the revision log; unmapped ones fall back to the default email domain.",
            )
            .to_string(),
            p,
        ));
    }
    for row in &wizard.authors {
        block = block.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .text_xs()
                        .font_family("Menlo")
                        .overflow_hidden()
                        .child(SharedString::from(row.svn.clone())),
                )
                .child(div().flex_1().child(Input::new(&row.name).small().w_full()))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&row.email).small().w_full()),
                ),
        );
    }
    if !wizard.authors.is_empty() {
        block = block.child(hint_block(
            lang.pick(
                "留空即不映射（按 <账号>@<邮箱域> 补全）；映射结果会按仓库保存，下次自动带出。",
                "Leave a row empty to fall back to <account>@<domain>; mappings are saved per repository.",
            )
            .to_string(),
            p,
        ));
    }
    block
}

/// ③ 布局映射。
fn layout_step(wizard: &migrate::Wizard, lang: Lang, p: &Palette) -> Div {
    v_flex()
        .gap_2()
        .child(labelled(
            lang.pick("trunk 路径", "Trunk path"),
            &wizard.trunk,
            p,
        ))
        .child(labelled(
            lang.pick("分支容器", "Branches dir"),
            &wizard.branches,
            p,
        ))
        .child(labelled(
            lang.pick("标签容器", "Tags dir"),
            &wizard.tags,
            p,
        ))
        .child(labelled(
            lang.pick("主干分支名", "Main branch"),
            &wizard.main_branch,
            p,
        ))
        .child(hint_block(
            lang.pick(
                "trunk → refs/heads/<主干分支名>；branches/<名> → refs/heads/<名>；tags/<名> → refs/tags/<名>。svn:ignore 合成 .gitignore，svn:externals 不转换。",
                "trunk → refs/heads/<main>; branches/<name> → refs/heads/<name>; tags/<name> → refs/tags/<name>. svn:ignore becomes .gitignore; svn:externals are not converted.",
            )
            .to_string(),
            p,
        ))
}

/// ④ 预检。
fn review_step(
    this: &AppView,
    wizard: &migrate::Wizard,
    lang: Lang,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> Div {
    let mut block = v_flex().gap_1();
    let Some(info) = wizard.precheck.clone() else {
        return block.child(hint_block(
            if wizard.loading {
                lang.pick("正在探测仓库…", "Probing the repository…")
            } else {
                lang.pick(
                    "点「下一步」时自动探测仓库根、HEAD 修订与本机 git。",
                    "The next step probes the repository root, HEAD revision and local git.",
                )
            }
            .to_string(),
            p,
        ));
    };
    let target = wizard.target.read(cx).value().trim().to_string();
    let resumable =
        migrate::inspect_target(std::path::Path::new(&target)) == migrate::TargetState::Resumable;
    block = block
        .child(mono_line(
            format!(
                "{}: {}",
                lang.pick("仓库根", "repository root"),
                info.root_url
            ),
            p,
        ))
        .child(mono_line(
            format!(
                "{}: r{} · uuid {}",
                lang.pick("HEAD", "HEAD"),
                info.head_revision,
                info.uuid
            ),
            p,
        ))
        .child(mono_line(format!("git: {}", info.git_version), p))
        .child(mono_line(
            format!("{} → {}", lang.pick("目标", "target"), target),
            p,
        ));
    if resumable {
        block = block.child(hint_block(
            lang.pick(
                "目标目录残留上次中断的进度，开始后将续跑（布局或作者映射变化会被拒绝）。",
                "Leftover progress found: the run resumes (layout or author changes are rejected).",
            )
            .to_string(),
            p,
        ));
    }
    block = block.child(
        h_flex().justify_end().child(
            Button::new("migrate-reprobe")
                .ghost()
                .small()
                .icon(Asset::Loader)
                .label(lang.pick("重新探测", "Re-probe"))
                .disabled(wizard.loading)
                .on_click(cx.listener(|this, _, _, cx| this.load_migrate_authors(cx))),
        ),
    );
    if this.busy {
        block = block.child(hint_block(
            lang.pick("有任务在跑，完成后再开始迁移。", "Another task is running.")
                .to_string(),
            p,
        ));
    }
    block
}

/// ⑤ 进度：读驱动层每批落盘的进度文件。
fn running_step(
    wizard: &migrate::Wizard,
    lang: Lang,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> Div {
    let target = wizard.target.read(cx).value().trim().to_string();
    let progress = migrate::read_progress(std::path::Path::new(&target));
    let (done, total, percent, batches, last) = match &progress {
        Some(info) => (
            info.completed_revisions,
            info.total_revisions,
            info.percent(),
            info.batches,
            info.last_completed_revision,
        ),
        None => (0, 0, 0, 0, 0),
    };
    let bar = div()
        .w(px(BAR_WIDTH))
        .h(px(8.))
        .rounded(px(4.))
        .bg(p.outline_variant)
        .child(
            div()
                .h(px(8.))
                .w(px(BAR_WIDTH * percent as f32 / 100.0))
                .rounded(px(4.))
                .bg(p.primary),
        );
    v_flex()
        .gap_2()
        .child(bar)
        .child(mono_line(
            format!(
                "{} {done}/{total} · {percent}% · {} {batches} · r{last}",
                lang.pick("已处理修订", "revisions"),
                lang.pick("批次", "batches")
            ),
            p,
        ))
        .child(hint_block(
            lang.pick(
                "一批 = 一个 fast-import 进程，退出码 0 才写引用与进度；停止会作废当前批，下次进来可续跑。",
                "One batch = one fast-import process; refs and progress are written only after it exits cleanly. Stopping discards the current batch and you can resume later.",
            )
            .to_string(),
            p,
        ))
}

/// ⑥ 结果报告。
fn result_step(wizard: &migrate::Wizard, lang: Lang, p: &Palette) -> Div {
    let Some(report) = wizard.report.clone() else {
        return v_flex().child(hint_block(
            lang.pick("没有报告。", "No report yet.").to_string(),
            p,
        ));
    };
    let mut lines = v_flex().gap_0();
    for line in report.to_text().lines().take(80) {
        lines = lines.child(
            div()
                .text_xs()
                .font_family("Menlo")
                .child(SharedString::from(line.to_string())),
        );
    }
    let mut body = v_flex()
        .gap_2()
        .child(mono_line(report.summary_line(), p))
        .child(
            div()
                .id("migrate-report")
                .w(px(CARD_WIDTH - 32.))
                .max_h(px(240.))
                .overflow_y_scroll()
                .child(lines),
        );
    if wizard.aborted {
        body = body.child(hint_block(
            lang.pick(
                "已中断：已完成的批次保留在目标目录，重新点「开始迁移」即可续跑。",
                "Interrupted: finished batches stay in the target directory. Start again to resume.",
            )
            .to_string(),
            p,
        ));
    }
    if let Some(info) = wizard.progress.as_ref() {
        body = body.child(mono_line(
            format!(
                "{}: {}/{}",
                lang.pick("进度", "progress"),
                info.completed_revisions,
                info.total_revisions
            ),
            p,
        ));
    }
    body
}

/// 迁移向导浮层。
pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(wizard) = this.migrate_wizard.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let step = wizard.step;
    let hint = match step {
        migrate::STEP_SOURCE => lang.pick(
            "把 SVN 仓库历史迁移成本地 Git 仓库：只写目标目录，不碰远端、不 push、不需要 Git 凭据。",
            "Convert SVN history into a local git repository: the target directory only, no remote, no push, no git credentials.",
        ),
        migrate::STEP_AUTHORS => lang.pick(
            "把 SVN 账号映射到 Git 身份（姓名 + 邮箱），留空则按默认邮箱域补全。",
            "Map SVN accounts to git identities; empty rows fall back to the default email domain.",
        ),
        migrate::STEP_LAYOUT => lang.pick(
            "按仓库标准布局把 trunk/branches/tags 映射到 git 引用，可改成实际目录名。",
            "Map trunk/branches/tags to git refs; adjust them to match the real layout.",
        ),
        migrate::STEP_REVIEW => lang.pick(
            "确认仓库与本机 git 就绪后开始迁移。",
            "Confirm the repository and local git, then start the migration.",
        ),
        migrate::STEP_RUNNING => lang.pick(
            "迁移进行中，可停止在当前批次边界。",
            "Migration in progress; it stops at the next batch boundary.",
        ),
        _ => lang.pick(
            "迁移报告：提交数、分支/标签、跳过项与说明。",
            "Migration report: commits, branches/tags, skipped items and notes.",
        ),
    };
    let mut card = card_shell(
        p,
        Asset::ArrowRightLeft,
        lang.pick("迁移到 Git", "Migrate to Git"),
        hint,
    )
    .child(step_rail(step, lang, p, cx));

    card = match step {
        migrate::STEP_SOURCE => card.child(scope_step(&wizard, lang, p, cx)),
        migrate::STEP_AUTHORS => card.child(authors_step(&wizard, lang, p, cx)),
        migrate::STEP_LAYOUT => card.child(layout_step(&wizard, lang, p)),
        migrate::STEP_REVIEW => card.child(review_step(this, &wizard, lang, p, cx)),
        migrate::STEP_RUNNING => card.child(running_step(&wizard, lang, p, cx)),
        _ => card.child(result_step(&wizard, lang, p)),
    };
    if let Some(error) = dialog_error(&wizard.error, p) {
        card = card.child(error);
    }

    let mut actions = h_flex().justify_end().items_center().gap_2();
    if step > migrate::STEP_SOURCE && step < migrate::STEP_RUNNING {
        actions = actions.child(
            Button::new("migrate-back")
                .ghost()
                .small()
                .label(lang.pick("上一步", "Back"))
                .on_click(cx.listener(|this, _, _, cx| this.prev_migrate_step(cx))),
        );
    }
    actions = actions.child(
        Button::new("migrate-close")
            .ghost()
            .small()
            .label(if step == migrate::STEP_RESULT {
                lang.pick("完成", "Done")
            } else {
                lang.pick("取消", "Cancel")
            })
            .on_click(cx.listener(|this, _, _, cx| this.close_migrate_wizard(cx))),
    );
    match step {
        migrate::STEP_REVIEW => {
            actions = actions.child(
                Button::new("migrate-start")
                    .primary()
                    .small()
                    .icon(Asset::ArrowRightLeft)
                    .label(lang.pick("开始迁移", "Start"))
                    .disabled(this.busy || wizard.loading)
                    .on_click(cx.listener(|this, _, _, cx| this.start_migration(cx))),
            );
        }
        migrate::STEP_RUNNING => {
            actions = actions.child(
                Button::new("migrate-stop")
                    .outline()
                    .small()
                    .icon(Asset::Loader)
                    .label(lang.pick("停止在本批后", "Stop after batch"))
                    .on_click(cx.listener(|this, _, _, cx| this.stop_migration(cx))),
            );
        }
        migrate::STEP_RESULT => {}
        _ => {
            actions = actions.child(
                Button::new("migrate-next")
                    .primary()
                    .small()
                    .label(lang.pick("下一步", "Next"))
                    .on_click(cx.listener(|this, _, _, cx| this.next_migrate_step(cx))),
            );
        }
    }
    card = card.child(actions);
    overlay(card, "migrate-wizard-overlay")
}

#[cfg(test)]
mod tests {
    use super::{granularity_meta, granularity_row, issue_text, migrate, step_name};
    use crate::i18n::Lang;
    use crate::migrate::Granularity;
    use crate::migrate::Issue;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        div, px, run_test_once, Context, IntoElement, Render, ScrollHandle, TestAppContext, Window,
    };

    #[test]
    fn granularity_options_are_distinct_in_both_languages() {
        for lang in [Lang::ZhCn, Lang::EnUs] {
            let mut ids = Vec::new();
            let mut labels = Vec::new();
            for value in [Granularity::Full, Granularity::From, Granularity::Snapshot] {
                let (id, label, _) = granularity_meta(value, lang);
                ids.push(id);
                labels.push(label);
            }
            for i in 0..ids.len() {
                for j in i + 1..ids.len() {
                    assert_ne!(ids[i], ids[j], "{lang:?} 粒度 id 重复");
                    assert_ne!(labels[i], labels[j], "{lang:?} 粒度文案重复");
                }
            }
        }
    }

    /// 渲染容器：把粒度行放进固定宽度里，用滚动句柄量出实际占位。
    struct GranularityHarness {
        selected: Granularity,
        scroll: ScrollHandle,
    }

    impl Render for GranularityHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let row = granularity_row(self.selected, Lang::ZhCn, |_| |_event, _window, _cx| {});
            div().w(px(620.)).child(
                div()
                    .id("harness-granularity")
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(row),
            )
        }
    }

    /// 无头渲染：三个粒度选项必须同时出现且不换行（行高约等于一个按钮）。
    #[test]
    fn granularity_row_renders_three_options_in_one_line() {
        for selected in [Granularity::Full, Granularity::From, Granularity::Snapshot] {
            run_test_once(
                0,
                Box::new(move |dispatcher| {
                    let mut cx =
                        TestAppContext::build(dispatcher.clone(), Some("migrate granularity row"));
                    cx.update(|cx| {
                        gpui_kit::init(cx);
                        gpui_kit::component::Theme::change(
                            gpui_kit::component::ThemeMode::Light,
                            None,
                            cx,
                        );
                    });
                    let scroll = ScrollHandle::new();
                    let view_scroll = scroll.clone();
                    let (_view, cx) = cx.add_window_view(move |_window, _cx| GranularityHarness {
                        selected,
                        scroll: view_scroll.clone(),
                    });
                    cx.update(|window, cx| window.draw(cx).clear(cx));

                    let size = scroll.bounds().size;
                    assert!(size.width > px(0.) && size.height > px(0.), "{selected:?}");
                    assert!(
                        size.height < px(64.),
                        "{selected:?} 三个粒度选项应排成一行，实际行高 {:?}",
                        size.height
                    );

                    cx.update(|_window, cx| {
                        cx.background_executor().forbid_parking();
                        cx.quit();
                    });
                    cx.run_until_parked();
                }),
            );
        }
    }

    #[test]
    fn every_issue_has_a_localized_text() {
        let cases = [
            Issue::SourceEmpty,
            Issue::TargetEmpty,
            Issue::TargetOccupied,
            Issue::TargetIsFile,
            Issue::FromRevision,
            Issue::TrunkSegment,
            Issue::BranchesSegment,
            Issue::TagsSegment,
            Issue::MainBranch,
            Issue::EmailDomain,
            Issue::AuthorName(2),
            Issue::AuthorEmail(4),
        ];
        for case in cases {
            let zh = issue_text(&case, Lang::ZhCn);
            let en = issue_text(&case, Lang::EnUs);
            assert!(!zh.is_empty() && !en.is_empty(), "{case:?}");
            assert_ne!(zh, en, "{case:?} 中英文案应不同");
        }
        assert!(issue_text(&Issue::AuthorName(2), Lang::ZhCn).ends_with(" #3"));
    }

    #[test]
    fn step_names_cover_every_step() {
        for step in 1..=migrate::STEP_TOTAL {
            assert!(!step_name(step, Lang::ZhCn).is_empty());
            assert!(!step_name(step, Lang::EnUs).is_empty());
        }
    }
}
