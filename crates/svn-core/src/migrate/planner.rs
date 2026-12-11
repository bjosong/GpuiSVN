//! 修订归属判定：把 SVN 的逐修订变更路径换算成 Git ref 上的动作。
//!
//! 输入是 `svn log --xml --verbose` 的解析结果，输出每修订一组 [`RefOp`]，
//! 由驱动层（`migrate::source`）据此取内容并喂给 fast-import。这里不碰网络、不碰磁盘。

use std::collections::{BTreeSet, HashMap};

use super::MigrationLayout;
use crate::SvnLogEntry;
use crate::SvnLogPath;

/// 一个 SVN 路径变更在 Git 侧对应的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefOp {
    /// 新建分支：内容取 `from_reference` 在 `from_revision` 时的整棵树。
    /// 来源无法定位时两个 `from` 字段为 `None`，驱动层按孤儿分支处理。
    Branch {
        reference: String,
        from_reference: Option<String>,
        from_revision: Option<u64>,
    },
    /// 新建标签。标签内容取来源修订的整棵树，之后不再跟随分支变化。
    Tag {
        reference: String,
        from_reference: Option<String>,
        from_revision: Option<u64>,
    },
    /// 文件内容变更，或目录的属性变更（`directory` 为真时 `path` 是目录路径，
    /// 驱动层只据此读取 `svn:ignore` 合成 `.gitignore`，不导出目录本身）。
    Modify {
        reference: String,
        path: String,
        directory: bool,
        copy_from: Option<(String, u64)>,
    },
    /// 删除文件/目录。
    Delete { reference: String, path: String },
    /// 整个分支或标签被删除。
    DeleteRef { reference: String },
}

/// 单个修订的迁移计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionPlan {
    pub revision: u64,
    pub author: String,
    pub date: String,
    pub message: String,
    pub ops: Vec<RefOp>,
    /// 布局外路径、标签内容变更、ref 改名等说明，最终汇入迁移报告。
    pub notes: Vec<String>,
}

/// 单修订的累加器：把 ops 与 notes 一起传递，避免每个分支方法都带两个可变引用。
#[derive(Default)]
struct Accum {
    ops: Vec<RefOp>,
    notes: Vec<String>,
}

/// 路径归属。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Main,
    Branch(String),
    Tag(String),
    Outside,
}

/// 有状态的归属判定器：分支根要靠遍历历史中的 copyfrom 才能确定，所以按修订升序复用同一个实例。
pub struct Planner<'a> {
    layout: &'a MigrationLayout,
    branch_roots: BTreeSet<String>,
    tag_roots: BTreeSet<String>,
    used_refs: BTreeSet<String>,
    /// 分支根 → 实际 ref。同一分支的每次变更必须落在同一个 ref 上，不能重新分配。
    ref_names: HashMap<String, String>,
    /// 实际 ref → 该分支在仓库里的根路径（驱动层据此拼 cat/proplist 目标）。
    ref_roots: HashMap<String, String>,
}

impl<'a> Planner<'a> {
    pub fn new(layout: &'a MigrationLayout) -> Self {
        let mut used_refs = BTreeSet::new();
        used_refs.insert(layout.main_reference());
        Self {
            layout,
            branch_roots: BTreeSet::new(),
            tag_roots: BTreeSet::new(),
            used_refs,
            ref_names: HashMap::new(),
            ref_roots: HashMap::from([(
                layout.main_reference(),
                format!("/{}", layout.trunk.trim_matches('/')),
            )]),
        }
    }

    /// 逐修订生成计划。入参顺序不敏感，内部按修订号升序处理（写 fast-import 必须严格升序）。
    pub fn plan(
        &mut self,
        entries: &[SvnLogEntry],
        start_revision: Option<u64>,
    ) -> Vec<RevisionPlan> {
        let mut ordered: Vec<&SvnLogEntry> = entries
            .iter()
            .filter(|entry| start_revision.is_none_or(|start| entry.revision >= start))
            .collect();
        ordered.sort_by_key(|entry| entry.revision);
        ordered
            .iter()
            .map(|entry| self.plan_entry(entry, start_revision))
            .collect()
    }

    fn plan_entry(&mut self, entry: &SvnLogEntry, start_revision: Option<u64>) -> RevisionPlan {
        let mut out = Accum::default();
        for changed in &entry.changed_paths {
            let normalized = self.layout.normalize(&changed.path);
            // SVN 1.8+ 的重命名是 A + copyfrom，旧客户端也会直接给 R。
            let is_create = matches!(changed.action.to_ascii_uppercase().as_str(), "A" | "R");
            match self.classify(&normalized, is_create, &mut out.notes) {
                Target::Outside => {
                    // `branches`/`tags` 容器目录本身不在映射范围内，属于布局脚手架，不记噪音。
                    let is_container = changed.directory
                        && (normalized == self.layout.branches || normalized == self.layout.tags);
                    if !is_container {
                        out.notes.push(format!(
                            "r{}: 路径 /{} 不在布局（{}/{}/{}）内，跳过",
                            entry.revision,
                            normalized,
                            self.layout.trunk,
                            self.layout.branches,
                            self.layout.tags
                        ));
                    }
                }
                Target::Main => self.plan_main(changed, &mut out),
                Target::Branch(name) => {
                    self.plan_branch(entry.revision, &name, changed, start_revision, &mut out)
                }
                Target::Tag(name) => self.plan_tag(entry.revision, &name, changed, &mut out),
            }
        }

        RevisionPlan {
            revision: entry.revision,
            author: entry.author.clone(),
            date: entry.date.clone(),
            message: entry.message.clone(),
            ops: out.ops,
            notes: out.notes,
        }
    }

    fn plan_main(&mut self, changed: &SvnLogPath, out: &mut Accum) {
        let normalized = self.layout.normalize(&changed.path);
        let action = changed.action.to_ascii_uppercase();
        let reference = self.layout.main_reference();
        let path = self.relative_to_trunk(&normalized).unwrap_or_default();
        if path.is_empty() && action == "D" {
            // 删除 trunk 根：主分支保留最后一个内容，不连带删 ref。
            out.notes.push(format!(
                "布局根 /{normalized} 被删除，主分支 {} 保留最后内容",
                self.layout.main_branch
            ));
            return;
        }
        if action == "D" {
            out.ops.push(RefOp::Delete { reference, path });
            return;
        }
        out.ops.push(RefOp::Modify {
            reference,
            path,
            directory: changed.directory,
            copy_from: copy_source(changed),
        });
    }

    fn plan_branch(
        &mut self,
        revision: u64,
        name: &str,
        changed: &SvnLogPath,
        start_revision: Option<u64>,
        out: &mut Accum,
    ) {
        let normalized = self.layout.normalize(&changed.path);
        let action = changed.action.to_ascii_uppercase();
        let path = self
            .relative_to_root(&normalized, &self.layout.branches, name)
            .unwrap_or_default();
        // 分支恒为 heads，命名空间不能按 directory 猜。
        let reference = self.ref_for_name("heads", name);

        if path.is_empty() && matches!(action.as_str(), "A" | "R") {
            let (from_reference, from_revision) =
                self.resolve_source(changed, revision, start_revision, &mut out.notes);
            out.ops.push(RefOp::Branch {
                reference,
                from_reference,
                from_revision,
            });
            return;
        }
        if path.is_empty() && action == "D" {
            out.ops.push(RefOp::DeleteRef { reference });
            return;
        }
        if action == "D" {
            out.ops.push(RefOp::Delete { reference, path });
        } else {
            out.ops.push(RefOp::Modify {
                reference,
                path,
                directory: changed.directory,
                copy_from: copy_source(changed),
            });
        }
    }

    fn plan_tag(&mut self, revision: u64, name: &str, changed: &SvnLogPath, out: &mut Accum) {
        let normalized = self.layout.normalize(&changed.path);
        let action = changed.action.to_ascii_uppercase();
        let path = self
            .relative_to_root(&normalized, &self.layout.tags, name)
            .unwrap_or_default();
        let reference = self.ref_for_name("tags", name);

        if path.is_empty() && matches!(action.as_str(), "A" | "R") {
            let (from_reference, from_revision) =
                self.resolve_source(changed, revision, None, &mut out.notes);
            out.ops.push(RefOp::Tag {
                reference,
                from_reference,
                from_revision,
            });
            return;
        }
        if path.is_empty() && action == "D" {
            out.ops.push(RefOp::DeleteRef { reference });
            return;
        }
        // 标签在 SVN 里并非只读，就地改动只记说明，不改变 Git 标签快照。
        out.notes.push(format!(
            "r{revision}: 标签 /{normalized} 下的{action}变更不重打标签，跳过"
        ));
    }

    /// 把 copyfrom 来源换算成 Git ref + 修订；来源不在布局内或早于起始修订时返回 `None`。
    fn resolve_source(
        &self,
        changed: &SvnLogPath,
        revision: u64,
        start_revision: Option<u64>,
        notes: &mut Vec<String>,
    ) -> (Option<String>, Option<u64>) {
        let target = changed.path.trim_matches('/');
        let (Some(from_path), Some(from_rev)) =
            (changed.copy_from_path.as_deref(), changed.copy_from_rev)
        else {
            notes.push(format!(
                "r{revision}: /{target} 新建但没有复制来源，按空分支处理"
            ));
            return (None, None);
        };

        let normalized = self.layout.normalize(from_path);
        let reference = match self.classify_readonly(&normalized) {
            Target::Main => self.layout.main_reference(),
            Target::Branch(name) => self.layout.branch_reference(&name),
            Target::Tag(name) => self.layout.tag_reference(&name),
            Target::Outside => {
                notes.push(format!(
                    "r{revision}: /{target} 的复制来源 /{normalized} 不在布局内，按空分支处理"
                ));
                return (None, None);
            }
        };

        if start_revision.is_some_and(|start| from_rev < start) {
            notes.push(format!(
                "r{revision}: /{target} 的来源 r{from_rev} 早于起始修订，无法定位，按孤儿分支处理"
            ));
            return (None, None);
        }
        (Some(reference), Some(from_rev))
    }

    /// 判定归属；`is_create` 为真时把新出现的分支/标签根登记进索引。
    fn classify(&mut self, normalized: &str, is_create: bool, notes: &mut Vec<String>) -> Target {
        if normalized.is_empty() {
            return Target::Outside;
        }
        if self.relative_to_trunk(normalized).is_some() {
            return Target::Main;
        }
        if let Some(rest) = self.layout.under(normalized, &self.layout.branches) {
            let rest = rest.to_string();
            let root = Self::root_of(&rest, is_create, &mut self.branch_roots, notes);
            return Target::Branch(root);
        }
        if let Some(rest) = self.layout.under(normalized, &self.layout.tags) {
            let rest = rest.to_string();
            let root = Self::root_of(&rest, is_create, &mut self.tag_roots, notes);
            return Target::Tag(root);
        }
        Target::Outside
    }

    /// 只读归属判定，用于解析复制来源（不改动索引）。
    fn classify_readonly(&self, normalized: &str) -> Target {
        if normalized.is_empty() {
            return Target::Outside;
        }
        if self.relative_to_trunk(normalized).is_some() {
            return Target::Main;
        }
        if let Some(rest) = self.layout.under(normalized, &self.layout.branches) {
            return Target::Branch(self.known_root_or_first(rest, &self.branch_roots));
        }
        if let Some(rest) = self.layout.under(normalized, &self.layout.tags) {
            return Target::Tag(self.known_root_or_first(rest, &self.tag_roots));
        }
        Target::Outside
    }

    /// 已知根优先（支持嵌套），未知时按首段登记。
    /// 深层路径上的 copy 只有紧贴在已知根下面时才算新分支根，否则视作分支内的目录复制。
    fn root_of(
        rest: &str,
        is_create: bool,
        roots: &mut BTreeSet<String>,
        notes: &mut Vec<String>,
    ) -> String {
        if let Some(root) = longest_root(rest, roots) {
            let is_direct_child = rest != root
                && rest
                    .rsplit_once('/')
                    .is_some_and(|(parent, _)| parent == root);
            if is_create && is_direct_child {
                roots.insert(rest.to_string());
                notes.push(format!("嵌套分支根 /{rest} 单独成支"));
                return rest.to_string();
            }
            return root;
        }

        let first = rest.split('/').next().unwrap_or(rest).to_string();
        roots.insert(first.clone());
        if !is_create && rest != first {
            notes.push(format!(
                "按首段推断分支/标签根 /{first}（未见到它的创建记录，路径 /{rest}）"
            ));
        }
        first
    }

    fn known_root_or_first(&self, rest: &str, roots: &BTreeSet<String>) -> String {
        longest_root(rest, roots)
            .unwrap_or_else(|| rest.split('/').next().unwrap_or(rest).to_string())
    }

    /// `trunk` 与 `trunk/x` 归主分支，`trunkx` 不算。
    fn relative_to_trunk(&self, normalized: &str) -> Option<String> {
        let trunk = self.layout.trunk.trim_matches('/');
        if trunk.is_empty() {
            return None;
        }
        if normalized == trunk {
            return Some(String::new());
        }
        normalized
            .strip_prefix(&format!("{trunk}/"))
            .map(str::to_string)
    }

    fn relative_to_root(&self, normalized: &str, container: &str, root: &str) -> Option<String> {
        let prefix = format!("{}/{}", container.trim_matches('/'), root);
        if normalized == prefix {
            return Some(String::new());
        }
        normalized
            .strip_prefix(&format!("{prefix}/"))
            .map(str::to_string)
    }

    /// 同一分支根复用已分配的 ref，首次出现时才命名，并记下它的仓库根路径。
    fn ref_for_name(&mut self, namespace: &str, desired: &str) -> String {
        let key = format!("refs/{namespace}/{desired}");
        if let Some(existing) = self.ref_names.get(&key) {
            return existing.clone();
        }
        let allocated = self.allocate_reference(namespace, desired);
        let container = if namespace == "tags" {
            self.layout.tags.clone()
        } else {
            self.layout.branches.clone()
        };
        self.ref_roots
            .insert(allocated.clone(), format!("/{container}/{desired}"));
        self.ref_names.insert(key, allocated.clone());
        allocated
    }

    /// 分配不与已有 ref 形成目录/文件冲突的 ref 名。
    /// `app` 已存在时 `app/ui` 无法并存（松散引用会撞文件路径），
    /// 加后缀也绕不开前缀冲突，所以先把嵌套名压平成 `app-ui`，再按编号避让。
    fn allocate_reference(&mut self, namespace: &str, desired: &str) -> String {
        let base = format!("refs/{namespace}/");
        let flat = desired.replace('/', "-");
        let mut candidate = desired.to_string();
        let mut attempt = 0;
        while self.ref_taken(&base, &candidate) {
            candidate = match attempt {
                0 => flat.clone(),
                1 => format!("{flat}-branch"),
                extra => format!("{flat}-branch{extra}"),
            };
            attempt += 1;
        }
        self.used_refs.insert(format!("{base}{candidate}"));
        format!("{base}{candidate}")
    }

    /// 同一命名空间内 `a` 与 `a/b` 不能并存（松散引用会撞文件路径）。
    fn ref_taken(&self, base: &str, candidate: &str) -> bool {
        self.used_refs.iter().any(|used| {
            used.strip_prefix(base)
                .is_some_and(|used_name| names_conflict(used_name, candidate))
        })
    }
}

fn copy_source(changed: &SvnLogPath) -> Option<(String, u64)> {
    changed
        .copy_from_rev
        .map(|rev| (changed.copy_from_path.clone().unwrap_or_default(), rev))
}

fn longest_root(rest: &str, roots: &BTreeSet<String>) -> Option<String> {
    roots
        .iter()
        .filter(|root| *root == rest || rest.starts_with(&format!("{root}/")))
        .max_by_key(|root| root.len())
        .cloned()
}

fn names_conflict(existing: &str, candidate: &str) -> bool {
    existing == candidate
        || existing.starts_with(&format!("{candidate}/"))
        || candidate.starts_with(&format!("{existing}/"))
}

/// 计划产物：逐修订计划 + ref→仓库根路径映射。
#[derive(Debug, Clone, Default)]
pub struct PlanOutput {
    pub revisions: Vec<RevisionPlan>,
    pub ref_roots: HashMap<String, String>,
}

/// 便捷入口：一次性的计划换算（只要计划）。
pub fn plan_revisions(
    entries: &[SvnLogEntry],
    layout: &MigrationLayout,
    start_revision: Option<u64>,
) -> Vec<RevisionPlan> {
    Planner::new(layout).plan(entries, start_revision)
}

/// 带 ref 根路径的计划换算，驱动层用这条。
pub fn plan_with_roots(
    entries: &[SvnLogEntry],
    layout: &MigrationLayout,
    start_revision: Option<u64>,
) -> PlanOutput {
    let mut planner = Planner::new(layout);
    let revisions = planner.plan(entries, start_revision);
    PlanOutput {
        revisions,
        ref_roots: planner.ref_roots.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> MigrationLayout {
        MigrationLayout::default()
    }

    fn path(p: &str, action: &str, directory: bool) -> SvnLogPath {
        SvnLogPath {
            path: p.to_string(),
            action: action.to_string(),
            directory,
            copy_from_path: None,
            copy_from_rev: None,
        }
    }

    fn copied(p: &str, from: &str, from_rev: u64, directory: bool) -> SvnLogPath {
        SvnLogPath {
            copy_from_path: Some(from.to_string()),
            copy_from_rev: Some(from_rev),
            ..path(p, "A", directory)
        }
    }

    fn entry(revision: u64, paths: Vec<SvnLogPath>) -> SvnLogEntry {
        SvnLogEntry {
            revision,
            author: "dev".to_string(),
            date: "2024-01-15T10:30:00Z".to_string(),
            message: format!("r{revision}"),
            changed_paths: paths,
        }
    }

    fn reference(op: &RefOp) -> String {
        match op {
            RefOp::Branch { reference, .. }
            | RefOp::Tag { reference, .. }
            | RefOp::Modify { reference, .. }
            | RefOp::Delete { reference, .. }
            | RefOp::DeleteRef { reference } => reference.clone(),
        }
    }

    #[test]
    fn maps_trunk_branches_and_tags_to_refs() {
        let entries = vec![
            entry(1, vec![path("/trunk/pom.xml", "A", false)]),
            entry(2, vec![path("/branches/feature1/src/A.java", "M", false)]),
            entry(3, vec![path("/tags/v1/pom.xml", "A", false)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(
            plans[0].ops,
            vec![RefOp::Modify {
                reference: "refs/heads/main".to_string(),
                path: "pom.xml".to_string(),
                directory: false,
                copy_from: None,
            }]
        );
        assert_eq!(
            plans[1].ops,
            vec![RefOp::Modify {
                reference: "refs/heads/feature1".to_string(),
                path: "src/A.java".to_string(),
                directory: false,
                copy_from: None,
            }]
        );
        // 标签下直接新增文件（没有标签根的 copyfrom）只记说明。
        assert!(plans[2].ops.is_empty());
        assert!(plans[2].notes[0].contains("不重打标签"));
    }

    #[test]
    fn sibling_path_with_trunk_prefix_is_not_main() {
        let entries = vec![entry(1, vec![path("/trunkcopy/a.txt", "M", false)])];
        let plans = plan_revisions(&entries, &layout(), None);
        assert!(plans[0].ops.is_empty());
        assert!(plans[0].notes[0].contains("不在布局"));
    }

    #[test]
    fn restores_branch_from_copy_metadata() {
        let entries = vec![
            entry(1, vec![path("/trunk/app.txt", "A", false)]),
            entry(
                2,
                vec![copied(
                    "/branches/release/app.txt",
                    "/trunk/app.txt",
                    1,
                    true,
                )],
            ),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        // 深层 copy 不算新分支根，落在 branches 首段上。
        assert_eq!(
            plans[1].ops,
            vec![RefOp::Modify {
                reference: "refs/heads/release".to_string(),
                path: "app.txt".to_string(),
                directory: true,
                copy_from: Some(("/trunk/app.txt".to_string(), 1)),
            }]
        );
    }

    #[test]
    fn branch_root_copy_becomes_branch_op() {
        let entries = vec![entry(
            2,
            vec![copied("/branches/release/", "/trunk", 1, true)],
        )];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(
            plans[0].ops,
            vec![RefOp::Branch {
                reference: "refs/heads/release".to_string(),
                from_reference: Some("refs/heads/main".to_string()),
                from_revision: Some(1),
            }]
        );
    }

    #[test]
    fn tag_creation_becomes_tag_op() {
        let entries = vec![entry(5, vec![copied("/tags/v1/", "/trunk", 4, true)])];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(
            plans[0].ops,
            vec![RefOp::Tag {
                reference: "refs/tags/v1".to_string(),
                from_reference: Some("refs/heads/main".to_string()),
                from_revision: Some(4),
            }]
        );
    }

    #[test]
    fn nested_branch_root_gets_its_own_ref() {
        let entries = vec![
            entry(1, vec![copied("/branches/app/", "/trunk", 1, true)]),
            entry(
                2,
                vec![copied("/branches/app/ui/", "/branches/app", 1, true)],
            ),
            entry(3, vec![path("/branches/app/ui/main.cpp", "M", false)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(
            plans[1].ops,
            vec![RefOp::Branch {
                // 与 refs/heads/app 冲突，改名而不是静默覆盖。
                reference: "refs/heads/app-ui".to_string(),
                from_reference: Some("refs/heads/app".to_string()),
                from_revision: Some(1),
            }]
        );
        assert!(plans[1]
            .notes
            .iter()
            .any(|note| note.contains("嵌套分支根")));
        // 后续改动落在子分支而不是 app。
        match &plans[2].ops[0] {
            RefOp::Modify {
                reference, path, ..
            } => {
                assert_eq!(reference, "refs/heads/app-ui");
                assert_eq!(path, "main.cpp");
            }
            other => panic!("期望 Modify，实际 {other:?}"),
        }
    }

    #[test]
    fn deletes_ref_when_branch_root_removed() {
        let entries = vec![
            entry(1, vec![copied("/branches/tmp/", "/trunk", 1, true)]),
            entry(2, vec![path("/branches/tmp", "D", true)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(
            plans[1].ops,
            vec![RefOp::DeleteRef {
                reference: "refs/heads/tmp".to_string()
            }]
        );
    }

    #[test]
    fn tag_root_delete_removes_tag_ref() {
        let entries = vec![entry(4, vec![path("/tags/v0.9", "D", true)])];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(
            plans[0].ops,
            vec![RefOp::DeleteRef {
                reference: "refs/tags/v0.9".to_string()
            }]
        );
    }

    #[test]
    fn trunk_root_delete_keeps_main_branch() {
        let entries = vec![entry(9, vec![path("/trunk", "D", true)])];
        let plans = plan_revisions(&entries, &layout(), None);
        assert!(plans[0].ops.is_empty());
        assert!(plans[0].notes[0].contains("保留最后内容"));
    }

    #[test]
    fn ignores_paths_outside_layout() {
        let entries = vec![entry(1, vec![path("/infra/scripts/deploy.sh", "M", false)])];
        let plans = plan_revisions(&entries, &layout(), None);
        assert!(plans[0].ops.is_empty());
        assert!(plans[0].notes[0].contains("不在布局"));
    }

    #[test]
    fn start_revision_marks_unresolvable_branch_source() {
        let entries = [
            entry(1, vec![path("/trunk/a.txt", "A", false)]),
            entry(2, vec![copied("/branches/old/", "/trunk", 1, true)]),
            entry(3, vec![path("/branches/old/a.txt", "M", false)]),
        ];
        let plans = plan_revisions(&entries[1..], &layout(), Some(2));
        assert_eq!(plans[0].revision, 2);
        assert_eq!(
            plans[0].ops,
            vec![RefOp::Branch {
                reference: "refs/heads/old".to_string(),
                from_reference: None,
                from_revision: None,
            }]
        );
        assert!(plans[0].notes.iter().any(|note| note.contains("孤儿分支")));
        assert_eq!(reference(&plans[1].ops[0]), "refs/heads/old");
    }

    #[test]
    fn plans_are_ascending_even_when_input_is_not() {
        let entries = vec![
            entry(3, vec![path("/trunk/c.txt", "M", false)]),
            entry(1, vec![path("/trunk/a.txt", "A", false)]),
            entry(2, vec![path("/trunk/b.txt", "A", false)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        let revisions: Vec<_> = plans.iter().map(|plan| plan.revision).collect();
        assert_eq!(revisions, vec![1, 2, 3]);
    }

    #[test]
    fn recreated_branch_reuses_its_ref() {
        let entries = vec![
            entry(1, vec![copied("/branches/a/", "/trunk", 1, true)]),
            entry(2, vec![path("/branches/a", "D", true)]),
            entry(3, vec![copied("/branches/a/", "/trunk", 2, true)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(reference(&plans[0].ops[0]), "refs/heads/a");
        assert_eq!(reference(&plans[1].ops[0]), "refs/heads/a");
        assert_eq!(reference(&plans[2].ops[0]), "refs/heads/a");
    }

    #[test]
    fn real_branch_colliding_with_flattened_name_gets_suffix() {
        let entries = vec![
            entry(1, vec![copied("/branches/app/", "/trunk", 1, true)]),
            // 嵌套分支被压平成 refs/heads/app-ui。
            entry(
                2,
                vec![copied("/branches/app/ui/", "/branches/app", 1, true)],
            ),
            // 与压平结果同名的真实分支只能再避让。
            entry(3, vec![copied("/branches/app-ui/", "/trunk", 2, true)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(reference(&plans[0].ops[0]), "refs/heads/app");
        assert_eq!(reference(&plans[1].ops[0]), "refs/heads/app-ui");
        assert_eq!(reference(&plans[2].ops[0]), "refs/heads/app-ui-branch");
    }

    #[test]
    fn branch_and_tag_namespaces_do_not_collide() {
        let entries = vec![
            entry(1, vec![copied("/branches/same/", "/trunk", 1, true)]),
            entry(2, vec![copied("/tags/same/", "/trunk", 1, true)]),
        ];
        let plans = plan_revisions(&entries, &layout(), None);
        assert_eq!(reference(&plans[0].ops[0]), "refs/heads/same");
        assert_eq!(reference(&plans[1].ops[0]), "refs/tags/same");
    }

    #[test]
    fn conflicts_when_one_ref_is_a_prefix_path_of_another() {
        assert!(names_conflict("app", "app/ui"));
        assert!(names_conflict("app/ui", "app"));
        assert!(!names_conflict("app", "application"));
    }
}
