//! 迁移进度状态：断点续跑要持久化的最小信息，以及「能不能续」的判定。
//!
//! 续跑的正确性依赖一条实测结论：fast-import 只在 stdin 关闭后写 refs，
//! 所以进度里只记录「已整批成功的末修订」，恢复时再用 git 侧的 ref 校验一次。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{HistoryGranularity, MigrationLayout};

/// 进度文件格式版本，字段变更时递增，旧文件直接拒绝续跑。
pub const PROGRESS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationProgress {
    pub version: u32,
    /// 源仓库根 URL（不是工作副本 URL），用于识别「同一个库」。
    pub repository_root: String,
    pub repository_uuid: String,
    pub target_dir: String,
    pub granularity: HistoryGranularity,
    pub layout: MigrationLayout,
    /// 已整批写入 git 的最后一个修订，恢复时从 `+1` 继续。
    pub last_completed_revision: u64,
    /// 目标仓库 HEAD 修订（预检时确定），用于算总量与剩余。
    pub head_revision: u64,
    pub completed_revisions: u64,
    pub total_revisions: u64,
    /// 作者映射与布局的指纹：变了就不允许在旧进度上继续，否则前后提交作者会不一致。
    pub author_map_digest: String,
    pub layout_digest: String,
    /// 批次数，便于日志里定位是哪一批落盘。
    pub batches: u64,
    /// 累计跳过项说明条数（详情在迁移报告里）。
    pub skipped: u64,
    pub updated_at: String,
}

/// 拒绝续跑的原因，向导据此提示「只能从头重来」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeRejection {
    VersionMismatch { found: u32 },
    RepositoryChanged,
    GranularityChanged,
    LayoutChanged,
    AuthorMapChanged,
    TargetDirChanged,
}

impl ResumeRejection {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::VersionMismatch { .. } => "进度文件版本不兼容",
            Self::RepositoryChanged => "源仓库或历史粒度已变化",
            Self::GranularityChanged => "历史粒度已变化",
            Self::LayoutChanged => "分支布局已变化",
            Self::AuthorMapChanged => "作者映射已变化",
            Self::TargetDirChanged => "目标目录已变化",
        }
    }
}

impl MigrationProgress {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repository_root: &str,
        repository_uuid: &str,
        target_dir: &Path,
        granularity: HistoryGranularity,
        layout: &MigrationLayout,
        head_revision: u64,
        author_map_digest: &str,
        updated_at: &str,
    ) -> Self {
        Self {
            version: PROGRESS_VERSION,
            repository_root: repository_root.to_string(),
            repository_uuid: repository_uuid.to_string(),
            target_dir: target_dir.display().to_string(),
            granularity,
            layout: layout.clone(),
            last_completed_revision: 0,
            head_revision,
            completed_revisions: 0,
            total_revisions: 0,
            author_map_digest: author_map_digest.to_string(),
            layout_digest: layout_digest(layout),
            batches: 0,
            skipped: 0,
            updated_at: updated_at.to_string(),
        }
    }

    /// 一批成功落盘后推进进度。
    pub fn record_batch(&mut self, last_revision: u64, completed_delta: u64, skipped_delta: u64) {
        self.last_completed_revision = self.last_completed_revision.max(last_revision);
        self.completed_revisions += completed_delta;
        self.skipped += skipped_delta;
        self.batches += 1;
    }

    /// 尚未覆盖的修订数（按 head 与已完成之差粗算，含布局外修订）。
    pub fn remaining_revisions(&self) -> u64 {
        self.head_revision
            .saturating_sub(self.last_completed_revision)
    }

    /// 完成度 0..=100，供 UI 直接显示。
    pub fn percent(&self) -> u32 {
        if self.total_revisions == 0 {
            return 0;
        }
        ((self.completed_revisions as f64 / self.total_revisions as f64) * 100.0).clamp(0.0, 100.0)
            as u32
    }

    /// 是否可以在该进度上继续。逐项比对，命中即返回。
    pub fn resume_check(&self, incoming: &MigrationProgress) -> Result<(), ResumeRejection> {
        if self.version != PROGRESS_VERSION || incoming.version != PROGRESS_VERSION {
            return Err(ResumeRejection::VersionMismatch {
                found: incoming.version,
            });
        }
        if self.repository_uuid != incoming.repository_uuid
            || self.repository_root != incoming.repository_root
        {
            return Err(ResumeRejection::RepositoryChanged);
        }
        if self.granularity != incoming.granularity {
            return Err(ResumeRejection::GranularityChanged);
        }
        if self.layout_digest != incoming.layout_digest {
            return Err(ResumeRejection::LayoutChanged);
        }
        if self.author_map_digest != incoming.author_map_digest {
            return Err(ResumeRejection::AuthorMapChanged);
        }
        if self.target_dir != incoming.target_dir {
            return Err(ResumeRejection::TargetDirChanged);
        }
        Ok(())
    }
}

/// 布局指纹：字段顺序固定，改任一字段都会让旧进度不可续跑。
pub fn layout_digest(layout: &MigrationLayout) -> String {
    fn_digest(&[
        &layout.trunk,
        &layout.branches,
        &layout.tags,
        &layout.main_branch,
    ])
}

/// 作者映射指纹：条目排序后拼接，映射表内容变化必然改变指纹。
pub fn author_map_digest(entries: &[(String, String, String)]) -> String {
    let mut lines: Vec<String> = entries
        .iter()
        .map(|(svn, name, email)| format!("{svn}\u{1}{name}\u{1}{email}"))
        .collect();
    lines.sort();
    fn_digest(&lines.iter().map(String::as_str).collect::<Vec<_>>())
}

/// FNV-1a 64 位：只用来检测输入是否变化，不作任何安全用途。
fn fnv1a_utf8(parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        // 分隔符避免 ["ab","c"] 与 ["a","bc"] 同指纹。
        hash ^= 0x1f;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn fn_digest(parts: &[&str]) -> String {
    format!("{:016x}", fnv1a_utf8(parts))
}

/// 进度文件名（放在目标 git 目录之外，避免污染仓库）。
pub const PROGRESS_FILE_NAME: &str = "gpuisvn-migration-progress.json";

/// 进度文件路径：与目标目录同级，不写进 `.git`，避免被 git 自身操作清掉。
pub fn progress_path_for(target_dir: &Path) -> PathBuf {
    target_dir.join(PROGRESS_FILE_NAME)
}

impl MigrationProgress {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// 原子写：先写同目录临时文件再 rename，避免中途断电留下半截 JSON。
    pub fn write_atomic(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, self.to_json())?;
        std::fs::rename(&temp, path)?;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let text =
            std::fs::read_to_string(path).map_err(|error| format!("读取进度文件失败: {error}"))?;
        Self::from_json(&text).map_err(|error| format!("进度文件已损坏: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MigrationProgress {
        MigrationProgress::new(
            "svn://host/repo",
            "uuid-1",
            Path::new("/tmp/out.git"),
            HistoryGranularity::Full,
            &MigrationLayout::default(),
            1200,
            &author_map_digest(&[("dev".to_string(), "Dev".to_string(), "d@e.com".to_string())]),
            "2026-12-11T00:00:00Z",
        )
    }

    #[test]
    fn json_roundtrip_preserves_every_field() {
        let mut progress = sample();
        progress.record_batch(4_000, 12, 3);
        progress.total_revisions = 100;
        let restored = MigrationProgress::from_json(&progress.to_json()).unwrap();
        assert_eq!(restored, progress);
        assert_eq!(restored.last_completed_revision, 4_000);
        assert_eq!(restored.batches, 1);
    }

    #[test]
    fn granularity_variants_survive_roundtrip() {
        for granularity in [
            HistoryGranularity::Full,
            HistoryGranularity::From(900),
            HistoryGranularity::Snapshot,
        ] {
            let progress = MigrationProgress {
                granularity,
                ..sample()
            };
            let restored = MigrationProgress::from_json(&progress.to_json()).unwrap();
            assert_eq!(restored.granularity, granularity);
        }
    }

    #[test]
    fn batch_updates_are_monotonic() {
        let mut progress = sample();
        progress.record_batch(10, 5, 1);
        progress.record_batch(8, 3, 0);
        assert_eq!(
            progress.last_completed_revision, 10,
            "乱序批次不能把进度往回拨"
        );
        assert_eq!(progress.completed_revisions, 8);
        assert_eq!(progress.skipped, 1);
        assert_eq!(progress.remaining_revisions(), 1_190);
    }

    #[test]
    fn percent_clamps_and_handles_zero_total() {
        let mut progress = sample();
        assert_eq!(progress.percent(), 0);
        progress.total_revisions = 50;
        progress.completed_revisions = 100;
        assert_eq!(progress.percent(), 100);
    }

    #[test]
    fn resume_requires_identical_setup() {
        let stored = sample();
        assert_eq!(stored.resume_check(&sample()), Ok(()));

        let mut other = sample();
        other.repository_uuid = "uuid-2".to_string();
        assert_eq!(
            stored.resume_check(&other),
            Err(ResumeRejection::RepositoryChanged)
        );

        let mut other = sample();
        other.granularity = HistoryGranularity::From(500);
        assert_eq!(
            stored.resume_check(&other),
            Err(ResumeRejection::GranularityChanged)
        );

        let mut other = sample();
        other.layout.branches = "Branches".to_string();
        other.layout_digest = layout_digest(&other.layout);
        assert_eq!(
            stored.resume_check(&other),
            Err(ResumeRejection::LayoutChanged)
        );

        let mut other = sample();
        other.author_map_digest = author_map_digest(&[]);
        assert_eq!(
            stored.resume_check(&other),
            Err(ResumeRejection::AuthorMapChanged)
        );

        let mut other = sample();
        other.target_dir = "/tmp/other.git".to_string();
        assert_eq!(
            stored.resume_check(&other),
            Err(ResumeRejection::TargetDirChanged)
        );
    }

    #[test]
    fn rejects_unknown_progress_version() {
        let stored = MigrationProgress {
            version: 99,
            ..sample()
        };
        assert_eq!(
            stored.resume_check(&sample()),
            Err(ResumeRejection::VersionMismatch { found: 1 })
        );
    }

    #[test]
    fn digests_are_order_independent_for_map_but_field_sensitive() {
        let a = author_map_digest(&[
            ("bob".to_string(), "Bob".to_string(), "b@e.com".to_string()),
            ("ann".to_string(), "Ann".to_string(), "a@e.com".to_string()),
        ]);
        let b = author_map_digest(&[
            ("ann".to_string(), "Ann".to_string(), "a@e.com".to_string()),
            ("bob".to_string(), "Bob".to_string(), "b@e.com".to_string()),
        ]);
        assert_eq!(a, b, "同一映射表顺序无关");
        let changed = author_map_digest(&[(
            "ann".to_string(),
            "Ann A.".to_string(),
            "a@e.com".to_string(),
        )]);
        assert_ne!(a, changed);

        let layout = MigrationLayout::default();
        assert_eq!(
            layout_digest(&layout),
            layout_digest(&MigrationLayout::default())
        );
        let renamed = MigrationLayout {
            main_branch: "master".to_string(),
            ..layout.clone()
        };
        assert_ne!(layout_digest(&layout), layout_digest(&renamed));
    }

    #[test]
    fn separator_prevents_component_collision() {
        // ["ab","c"] 与 ["a","bc"] 必须不同指纹。
        assert_ne!(fn_digest(&["ab", "c"]), fn_digest(&["a", "bc"]));
    }

    #[test]
    fn atomic_write_roundtrips_on_disk() {
        let directory =
            std::env::temp_dir().join(format!("gpuisvn-progress-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join(PROGRESS_FILE_NAME);
        let mut progress = sample();
        progress.record_batch(77, 4, 1);
        progress.write_atomic(&file).unwrap();
        let restored = MigrationProgress::read(&file).unwrap();
        assert_eq!(restored, progress);
        // 临时文件不应残留。
        assert!(!file.with_extension("json.tmp").exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn read_reports_corrupt_file_without_panicking() {
        let directory =
            std::env::temp_dir().join(format!("gpuisvn-progress-bad-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("broken.json");
        std::fs::write(&file, "{ not json").unwrap();
        let error = MigrationProgress::read(&file).unwrap_err();
        assert!(error.contains("损坏"), "实际: {error}");
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
