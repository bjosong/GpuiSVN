//! 迁移结果汇总：给 CLI 打印，也给二期向导的结果页直接用。

/// 一次迁移的产出与代价。计数字段只统计实际写入 git 的部分，
/// 明细列表按出现顺序保留，条数过多时由 UI 侧截断显示。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// 写入的 commit 数（含同一 SVN 修订触及多分支时产生的多条）。
    pub commits: u64,
    /// 除主干外新建的分支 ref 数。
    pub branches: u64,
    pub tags: u64,
    pub deleted_refs: u64,
    /// 见到 `svn:mergeinfo` 的节点次数。合并历史被线性化，不还原拓扑，只作提示。
    pub detected_merges: u64,
    /// 有日志但没有任何 ref 落点的修订（纯布局外路径改动等）。
    pub skipped_revisions: Vec<u64>,
    /// 跳过的具体路径说明。
    pub skipped_paths: Vec<String>,
    /// 出现 `svn:externals` 的位置，按决策不转换。
    pub externals: Vec<String>,
    /// 未在作者映射表里、按默认规则补全的 SVN 作者。
    pub unmapped_authors: Vec<String>,
    pub warnings: Vec<String>,
    /// 首个导出修订（`From(N)` 或断点续跑时可能不是 r1）。
    pub first_revision: Option<u64>,
    pub last_revision: u64,
    /// 是否因取消而提前结束。
    pub aborted: bool,
}

impl MigrationReport {
    /// 记录一条说明：同时进 warnings 与 skipped_paths，避免调用方两处重复写。
    pub fn push_note(&mut self, note: impl Into<String>) {
        self.warnings.push(note.into());
    }

    pub fn absorb_notes(&mut self, notes: Vec<String>) {
        for note in notes {
            self.push_note(note);
        }
    }

    /// 单行摘要，CLI 收尾与状态栏共用。
    pub fn summary_line(&self) -> String {
        let range = match (self.first_revision, self.last_revision) {
            (Some(first), last) => format!("r{first}..r{last}"),
            (None, 0) => "无修订".to_string(),
            (None, last) => format!("r1..r{last}"),
        };
        format!(
            "{commits} commits / {branches} branches / {tags} tags（{range}）",
            commits = self.commits,
            branches = self.branches,
            tags = self.tags
        )
    }

    /// 多行报告文本。
    pub fn to_text(&self) -> String {
        let mut lines = vec![format!(
            "SVN→Git 迁移{}",
            if self.aborted { "（已中断）" } else { "" }
        )];
        lines.push(format!("  提交: {}", self.commits));
        lines.push(format!("  分支: {}", self.branches));
        lines.push(format!("  标签: {}", self.tags));
        if self.deleted_refs > 0 {
            lines.push(format!("  删除引用: {}", self.deleted_refs));
        }
        if self.detected_merges > 0 {
            lines.push(format!(
                "  合并痕迹: {} 处 svn:mergeinfo（已线性化，未还原合并拓扑）",
                self.detected_merges
            ));
        }
        lines.push(format!("  修订范围: {}", self.summary_line()));
        if !self.unmapped_authors.is_empty() {
            lines.push(format!(
                "  未映射作者: {}（按默认邮箱域补全）",
                self.unmapped_authors.join(", ")
            ));
        }
        if !self.externals.is_empty() {
            lines.push(format!(
                "  未迁移的 svn:externals: {} 处",
                self.externals.len()
            ));
            for item in self.externals.iter().take(20) {
                lines.push(format!("    - {item}"));
            }
        }
        if !self.skipped_revisions.is_empty() {
            lines.push(format!(
                "  无落点修订: {} 个（前 20: {}）",
                self.skipped_revisions.len(),
                self.skipped_revisions
                    .iter()
                    .take(20)
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !self.skipped_paths.is_empty() {
            lines.push(format!("  跳过路径: {} 条", self.skipped_paths.len()));
        }
        if !self.warnings.is_empty() {
            lines.push(format!("  说明: {} 条", self.warnings.len()));
            for warning in self.warnings.iter().take(40) {
                lines.push(format!("    ! {warning}"));
            }
            if self.warnings.len() > 40 {
                lines.push(format!("    … 其余 {} 条", self.warnings.len() - 40));
            }
        }
        lines.join("\n")
    }
}

/// 作者映射：SVN 用户名 → Git 身份。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthorMap {
    entries: HashMap<String, (String, String)>,
    default_domain: String,
}

use std::collections::HashMap;

impl AuthorMap {
    pub fn new(default_domain: &str) -> Self {
        Self {
            entries: HashMap::new(),
            default_domain: if default_domain.trim().is_empty() {
                "svn.local".to_string()
            } else {
                default_domain.trim().to_string()
            },
        }
    }

    pub fn insert(&mut self, svn_name: &str, name: &str, email: &str) {
        self.entries
            .insert(svn_name.to_string(), (name.to_string(), email.to_string()));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 映射后的 (name, email)；未映射时按默认域补全并返回 `false` 供调用方记录。
    pub fn resolve(&self, svn_name: &str) -> ((String, String), bool) {
        if let Some(entry) = self.entries.get(svn_name) {
            return (entry.clone(), true);
        }
        let name = if svn_name.trim().is_empty() {
            "unknown".to_string()
        } else {
            svn_name.to_string()
        };
        (
            (name.clone(), format!("{svn_name}@{}", self.default_domain)),
            false,
        )
    }

    /// 供进度指纹使用：条目内容无关顺序。
    pub fn sorted_entries(&self) -> Vec<(String, String, String)> {
        let mut rows: Vec<(String, String, String)> = self
            .entries
            .iter()
            .map(|(svn, (name, email))| (svn.clone(), name.clone(), email.clone()))
            .collect();
        rows.sort();
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_mapped_and_falls_back_for_unknown() {
        let mut map = AuthorMap::new("example.com");
        map.insert("bjosong", "B. Josong", "bj@example.com");
        assert_eq!(
            map.resolve("bjosong"),
            (
                ("B. Josong".to_string(), "bj@example.com".to_string()),
                true
            )
        );
        let ((name, email), mapped) = map.resolve("guest");
        assert_eq!(
            (name, email, mapped),
            ("guest".to_string(), "guest@example.com".to_string(), false)
        );
    }

    #[test]
    fn empty_domain_falls_back_to_svn_local() {
        let map = AuthorMap::new("   ");
        assert_eq!(map.resolve("x").0 .1, "x@svn.local");
    }

    #[test]
    fn entries_digest_input_is_order_independent() {
        let mut a = AuthorMap::new("e.com");
        a.insert("bob", "Bob", "b@e.com");
        a.insert("ann", "Ann", "a@e.com");
        let rows = a.sorted_entries();
        assert_eq!(rows[0].0, "ann");
        assert_eq!(rows[1].0, "bob");
    }

    #[test]
    fn summary_and_text_render_the_counts() {
        let mut report = MigrationReport {
            commits: 120,
            branches: 3,
            tags: 2,
            first_revision: Some(5),
            last_revision: 400,
            unmapped_authors: vec!["guest".to_string()],
            ..Default::default()
        };
        report.push_note("r7: 布局外路径跳过".to_string());
        assert_eq!(
            report.summary_line(),
            "120 commits / 3 branches / 2 tags（r5..r400）"
        );
        let text = report.to_text();
        assert!(text.contains("提交: 120"));
        assert!(text.contains("未映射作者: guest"));
        assert!(text.contains("r7: 布局外路径跳过"));
        assert!(!text.contains("已中断"));
    }

    #[test]
    fn truncated_sections_stay_bounded() {
        let mut report = MigrationReport::default();
        for index in 0..60 {
            report.push_note(format!("w{index}"));
        }
        let text = report.to_text();
        assert!(text.contains("说明: 60 条"));
        assert!(text.contains("其余 20 条"));
        assert!(!text.contains("w59"));
    }
}
