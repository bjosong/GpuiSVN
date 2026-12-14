//! Conflict inspection state and marker parsing for the GPUI conflict UI.
//!
//! Text conflicts are resolved either per marker block or by taking one whole
//! artifact (local/incoming). The resulting text is validated locally before
//! `svn_core::svn::apply_conflict` re-validates it against a fresh token.

use svn_core::svn::{ConflictDetails, ConflictResolution, PropertyResolution};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictMode {
    Text,
    Property,
    Tree,
    Raw,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictSide {
    Local,
    Incoming,
    /// Diff 组件交互提供第三种逐块选择：本地段与仓库段依次拼接。
    Both,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextStrategy {
    #[default]
    Blocks,
    Local,
    Incoming,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TreeChoice {
    #[default]
    None,
    Working,
    Delete,
}

#[derive(Clone, Debug)]
pub struct ConflictBlock {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub local: String,
    pub base: Option<String>,
    pub incoming: String,
}

#[derive(Default)]
pub struct ConflictState {
    pub owner_file: Option<String>,
    pub details: Option<ConflictDetails>,
    pub loading: bool,
    pub error: Option<String>,
    pub mode: ConflictMode,
    pub blocks: Vec<ConflictBlock>,
    pub choices: Vec<Option<ConflictSide>>,
    pub strategy: TextStrategy,
    pub manual_text: bool,
    pub free_edit: bool,
    pub active_block: usize,
    pub property_values: Vec<Option<String>>,
    pub property_reviewed: Vec<bool>,
    pub property_index: usize,
    pub property_manual: bool,
    pub tree_choice: TreeChoice,
    pub tree_reviewed: bool,
}

impl Default for ConflictMode {
    fn default() -> Self {
        Self::Text
    }
}

impl ConflictState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn begin(&mut self, file: String) {
        self.reset();
        self.owner_file = Some(file);
        self.loading = true;
    }

    pub fn set_details(&mut self, details: ConflictDetails) {
        self.loading = false;
        self.error = None;
        self.mode = if details.text {
            ConflictMode::Text
        } else if details.property {
            ConflictMode::Property
        } else if details.tree {
            ConflictMode::Tree
        } else {
            ConflictMode::Raw
        };
        self.blocks = conflict_blocks(details.working.as_deref().unwrap_or_default());
        self.choices = vec![None; self.blocks.len()];
        self.strategy = TextStrategy::Blocks;
        self.manual_text = false;
        self.free_edit = false;
        self.active_block = 0;
        self.property_values = details
            .properties
            .iter()
            .map(|property| property.local.clone())
            .collect();
        self.property_reviewed = vec![false; details.properties.len()];
        self.property_index = 0;
        self.property_manual = false;
        self.tree_choice = TreeChoice::None;
        self.tree_reviewed = false;
        self.details = Some(details);
    }

    pub fn simple_tree(&self) -> bool {
        self.details.as_ref().is_some_and(|details| {
            details.action == "delete"
                && details.reason == "edit"
                && !details.directory
                && !details.text
                && !details.property
        })
    }

    pub fn text_ready(&self) -> bool {
        let Some(details) = &self.details else {
            return false;
        };
        if !details.text {
            return true;
        }
        if self.manual_text {
            return true;
        }
        self.resolved_text()
            .is_some_and(|text| !has_conflict_markers(&text))
    }

    pub fn resolved_text(&self) -> Option<String> {
        let details = self.details.as_ref()?;
        if !details.text || self.manual_text {
            return None;
        }
        match self.strategy {
            TextStrategy::Local => details.local.clone(),
            TextStrategy::Incoming => details.incoming.clone(),
            TextStrategy::Blocks => {
                let working = details.working.as_ref()?;
                if self.choices.iter().any(|choice| choice.is_none()) {
                    return None;
                }
                Some(merge_conflict_choices(working, &self.blocks, &self.choices))
            }
        }
    }

    pub fn property_ready(&self) -> bool {
        let Some(details) = &self.details else {
            return false;
        };
        if !details.property {
            return true;
        }
        if self.property_manual {
            return true;
        }
        !details.properties.is_empty()
            && details
                .properties
                .iter()
                .all(|property| property.incoming_known)
            && self.property_reviewed.iter().all(|reviewed| *reviewed)
    }

    pub fn tree_ready(&self) -> bool {
        let Some(details) = &self.details else {
            return false;
        };
        if !details.tree {
            return true;
        }
        if self.simple_tree() {
            !matches!(self.tree_choice, TreeChoice::None)
        } else {
            self.tree_reviewed
        }
    }

    pub fn can_apply(&self) -> bool {
        self.details.is_some()
            && !self.loading
            && self.text_ready()
            && self.property_ready()
            && self.tree_ready()
    }

    pub fn remaining_blocks(&self) -> usize {
        self.choices
            .iter()
            .filter(|choice| choice.is_none())
            .count()
    }

    pub fn build_resolution(&self, text_override: Option<String>) -> Option<ConflictResolution> {
        let details = self.details.as_ref()?;
        let text = if let Some(text) = text_override {
            if has_conflict_markers(&text) {
                return None;
            }
            Some(text)
        } else if details.text && details.working.is_some() && !self.manual_text {
            let merged = self.resolved_text()?;
            // Never send a result that still contains SVN markers.
            if has_conflict_markers(&merged) {
                return None;
            }
            Some(merged)
        } else {
            None
        };
        let properties = if details.property && !self.property_manual {
            if details.properties.is_empty()
                || self.property_values.len() != details.properties.len()
            {
                return None;
            }
            details
                .properties
                .iter()
                .enumerate()
                .map(|(index, property)| PropertyResolution {
                    name: property.name.clone(),
                    value: self.property_values[index].clone(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let tree = if details.tree {
            if self.simple_tree() {
                match self.tree_choice {
                    TreeChoice::Working => "working",
                    TreeChoice::Delete => "delete",
                    _ => "manual",
                }
            } else {
                "manual"
            }
        } else {
            ""
        };
        Some(ConflictResolution {
            token: details.token.clone(),
            text,
            properties,
            manual_text: self.manual_text,
            manual_properties: self.property_manual,
            tree: tree.to_string(),
        })
    }
}

/// Splits `text` into SVN conflict blocks. Byte offsets are kept so merging can
/// preserve every byte outside a block, including CRLF line endings.
pub fn conflict_blocks(text: &str) -> Vec<ConflictBlock> {
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            lines.push((start, index + 1));
            start = index + 1;
        }
    }
    if start < bytes.len() {
        lines.push((start, bytes.len()));
    }

    let content = |index: usize| -> &str {
        let (begin, end) = lines[index];
        text[begin..end].trim_end_matches(|c| c == '\r' || c == '\n')
    };

    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if !content(index).starts_with("<<<<<<< ") {
            index += 1;
            continue;
        }
        let block_start = index;
        let mut base = None;
        let mut split = None;
        let mut block_end = None;
        let mut scan = index + 1;
        while scan < lines.len() {
            let line = content(scan);
            if line.starts_with("<<<<<<< ") {
                break;
            }
            if line.starts_with("||||||| ") {
                base = Some(scan);
            }
            if line == "=======" {
                split = Some(scan);
            }
            if line.starts_with(">>>>>>> ") {
                block_end = Some(scan);
                break;
            }
            scan += 1;
        }
        let (Some(split), Some(block_end)) = (split, block_end) else {
            index += 1;
            continue;
        };
        if base.is_some_and(|base| base > split) {
            index += 1;
            continue;
        }
        let join = |from: usize, to: usize| -> String {
            if to <= from {
                return String::new();
            }
            let begin = lines[from].0;
            let end = lines[to - 1].1;
            text[begin..end].to_string()
        };
        let local = join(block_start + 1, base.unwrap_or(split));
        blocks.push(ConflictBlock {
            start: lines[block_start].0,
            end: lines[block_end].1,
            line: block_start + 1,
            local,
            base: base.map(|base| join(base + 1, split)),
            incoming: join(split + 1, block_end),
        });
        index = block_end + 1;
    }
    blocks
}

pub fn merge_conflict_choices(
    text: &str,
    blocks: &[ConflictBlock],
    choices: &[Option<ConflictSide>],
) -> String {
    let mut result = String::with_capacity(text.len());
    let mut offset = 0;
    for (index, block) in blocks.iter().enumerate() {
        if block.start < offset || block.end > text.len() {
            continue;
        }
        result.push_str(&text[offset..block.start]);
        match choices.get(index).copied().flatten() {
            Some(ConflictSide::Local) => result.push_str(&block.local),
            Some(ConflictSide::Incoming) => result.push_str(&block.incoming),
            Some(ConflictSide::Both) => {
                result.push_str(&block.local);
                result.push_str(&block.incoming);
            }
            None => result.push_str(&text[block.start..block.end]),
        }
        offset = block.end;
    }
    result.push_str(&text[offset..]);
    result
}

pub fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_end_matches('\r');
        line.starts_with("<<<<<<< ")
            || line.starts_with("||||||| ")
            || line.starts_with(">>>>>>> ")
            || line == "======="
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str =
        "before\n<<<<<<< .mine\nlocal\n||||||| .r1\nbase\n=======\nincoming\n>>>>>>> .r2\nafter\n";

    #[test]
    fn parses_blocks_and_preserves_surrounding_bytes() {
        let blocks = conflict_blocks(SAMPLE);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].local, "local\n");
        assert_eq!(blocks[0].base.as_deref(), Some("base\n"));
        assert_eq!(blocks[0].incoming, "incoming\n");

        let local = merge_conflict_choices(SAMPLE, &blocks, &[Some(ConflictSide::Local)]);
        assert_eq!(local, "before\nlocal\nafter\n");
        let incoming = merge_conflict_choices(SAMPLE, &blocks, &[Some(ConflictSide::Incoming)]);
        assert_eq!(incoming, "before\nincoming\nafter\n");
        assert!(!has_conflict_markers(&local));
    }

    #[test]
    fn manual_edits_override_the_block_merge() {
        let mut state = ConflictState::default();
        state.set_details(ConflictDetails {
            text: true,
            working: Some(SAMPLE.to_string()),
            local: Some("local\n".into()),
            incoming: Some("incoming\n".into()),
            token: "token".into(),
            ..Default::default()
        });
        let edited = "before\nhand-written\nmerge\nafter\n".to_string();
        let resolution = state.build_resolution(Some(edited.clone())).unwrap();
        assert_eq!(resolution.text.as_deref(), Some(edited.as_str()));
        // Text with markers must never reach the core.
        assert!(state.build_resolution(Some(SAMPLE.to_string())).is_none());
    }

    #[test]
    fn keeps_unresolved_blocks_verbatim() {
        let blocks = conflict_blocks(SAMPLE);
        let merged = merge_conflict_choices(SAMPLE, &blocks, &[None]);
        assert_eq!(merged, SAMPLE);
        assert!(has_conflict_markers(&merged));
    }

    #[test]
    fn both_concatenates_local_then_incoming() {
        let blocks = conflict_blocks(SAMPLE);
        let both = merge_conflict_choices(SAMPLE, &blocks, &[Some(ConflictSide::Both)]);
        assert_eq!(both, "before\nlocal\nincoming\nafter\n");
        assert!(!has_conflict_markers(&both));
    }

    #[test]
    fn supports_crlf_and_multiple_blocks() {
        let text = "a\r\n<<<<<<< .mine\r\nx\r\n=======\r\ny\r\n>>>>>>> .r2\r\nb\r\n<<<<<<< .mine\r\nm\r\n=======\r\nn\r\n>>>>>>> .r2\r\n";
        let blocks = conflict_blocks(text);
        assert_eq!(blocks.len(), 2);
        let merged = merge_conflict_choices(
            text,
            &blocks,
            &[Some(ConflictSide::Local), Some(ConflictSide::Incoming)],
        );
        assert_eq!(merged, "a\r\nx\r\nb\r\nn\r\n");
    }
}

/// End-to-end check: a resolution built from [`ConflictState`] must be accepted
/// by `svn_core::svn::apply_conflict` and clear the SVN conflict.
#[cfg(test)]
mod resolution_tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    struct Fixture(PathBuf);

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn command(dir: &Path, program: &str, args: &[&str]) -> std::process::Output {
        crate::svn_bridge::command_output(dir, program, args)
    }

    fn ok(dir: &Path, program: &str, args: &[&str]) -> String {
        let output = command(dir, program, args);
        assert!(
            output.status.success(),
            "{program} {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn text_conflict_fixture() -> Option<Fixture> {
        for program in ["svn", "svnadmin"] {
            if Command::new(program).arg("--version").output().is_err() {
                return None;
            }
        }
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-gpui-conflict-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let repo = root.join("repo");
        ok(&root, "svnadmin", &["create", repo.to_str().unwrap()]);
        let url = crate::svn_bridge::file_url(&repo);
        ok(&root, "svn", &["checkout", "-q", &url, "a"]);
        let file = root.join("a/conflict.txt");
        fs::write(&file, "line one\nline two\nline three\n").unwrap();
        ok(&root, "svn", &["add", "-q", "a/conflict.txt"]);
        ok(&root, "svn", &["commit", "-q", "a", "-m", "init"]);
        ok(&root, "svn", &["checkout", "-q", &url, "b"]);
        fs::write(&file, "line one\nLOCAL from A\nline three\n").unwrap();
        ok(&root, "svn", &["commit", "-q", "a", "-m", "a change"]);
        let b_file = root.join("b/conflict.txt");
        fs::write(&b_file, "line one\nREMOTE from B\nline three\n").unwrap();
        // `svn update` exits non-zero when it produces a conflict.
        let _ = command(
            &root,
            "svn",
            &["update", "--non-interactive", "--accept", "postpone", "b"],
        );
        if !ok(&root, "svn", &["status", "b/conflict.txt"]).contains("C ") {
            let _ = fs::remove_dir_all(&root);
            return None;
        }
        Some(Fixture(root))
    }

    fn tree_conflict_fixture() -> Option<Fixture> {
        for program in ["svn", "svnadmin"] {
            if Command::new(program).arg("--version").output().is_err() {
                return None;
            }
        }
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-gpui-tree-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let repo = root.join("repo");
        ok(&root, "svnadmin", &["create", repo.to_str().unwrap()]);
        let url = crate::svn_bridge::file_url(&repo);
        ok(&root, "svn", &["checkout", "-q", &url, "a"]);
        let file = root.join("a/conflict.txt");
        fs::write(&file, "line one\nline two\n").unwrap();
        ok(&root, "svn", &["add", "-q", "a/conflict.txt"]);
        ok(&root, "svn", &["commit", "-q", "a", "-m", "init"]);
        ok(&root, "svn", &["checkout", "-q", &url, "b"]);
        ok(&root, "svn", &["delete", "-q", "a/conflict.txt"]);
        ok(&root, "svn", &["commit", "-q", "a", "-m", "delete"]);
        let b_file = root.join("b/conflict.txt");
        fs::write(&b_file, "line one\nlocal edit\n").unwrap();
        let _ = command(
            &root,
            "svn",
            &["update", "--non-interactive", "--accept", "postpone", "b"],
        );
        if !ok(&root, "svn", &["status", "b/conflict.txt"]).contains("C ") {
            let _ = fs::remove_dir_all(&root);
            return None;
        }
        Some(Fixture(root))
    }

    fn property_conflict_fixture() -> Option<Fixture> {
        for program in ["svn", "svnadmin"] {
            if Command::new(program).arg("--version").output().is_err() {
                return None;
            }
        }
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-gpui-property-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let repo = root.join("repo");
        ok(&root, "svnadmin", &["create", repo.to_str().unwrap()]);
        let url = crate::svn_bridge::file_url(&repo);
        ok(&root, "svn", &["checkout", "-q", &url, "a"]);
        let file = root.join("a/conflict.txt");
        fs::write(&file, "line one\nline two\n").unwrap();
        ok(&root, "svn", &["add", "-q", "a/conflict.txt"]);
        ok(&root, "svn", &["commit", "-q", "a", "-m", "init"]);
        ok(&root, "svn", &["checkout", "-q", &url, "b"]);
        ok(
            &root,
            "svn",
            &["propset", "-q", "demo:label", "from A", "a/conflict.txt"],
        );
        ok(&root, "svn", &["commit", "-q", "a", "-m", "property"]);
        ok(
            &root,
            "svn",
            &["propset", "-q", "demo:label", "from B", "b/conflict.txt"],
        );
        let _ = command(
            &root,
            "svn",
            &["update", "--non-interactive", "--accept", "postpone", "b"],
        );
        if !ok(&root, "svn", &["status", "b/conflict.txt"]).contains("C") {
            let _ = fs::remove_dir_all(&root);
            return None;
        }
        Some(Fixture(root))
    }

    #[test]
    fn property_choice_is_applied_to_the_working_copy() {
        let _guard = crate::svn_bridge::SVN_TEST_LOCK.lock().unwrap();
        let Some(fixture) = property_conflict_fixture() else {
            return;
        };
        let wc = fixture.0.join("b");
        let wc_str = wc.to_string_lossy().into_owned();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let details = runtime
            .block_on(svn_core::svn::conflict_details(&wc_str, "conflict.txt"))
            .unwrap();
        assert!(details.property && !details.text);
        assert_eq!(details.properties.len(), 1);
        assert!(details.properties[0].incoming_known);
        let mut state = ConflictState::default();
        state.set_details(details);
        assert!(!state.can_apply());
        state.property_values[0] = Some("from A".to_string());
        state.property_reviewed[0] = true;
        assert!(state.can_apply());
        let resolution = state.build_resolution(None).unwrap();
        assert_eq!(resolution.properties.len(), 1);
        assert_eq!(resolution.properties[0].value.as_deref(), Some("from A"));
        assert_eq!(resolution.properties[0].name, "demo:label");

        runtime
            .block_on(svn_core::svn::apply_conflict(
                &wc_str,
                "conflict.txt",
                resolution,
            ))
            .unwrap();

        let value = ok(&wc, "svn", &["propget", "demo:label", "conflict.txt"]);
        assert_eq!(value.trim(), "from A");
        let status = ok(&wc, "svn", &["status", "--xml"]);
        assert!(!status.contains("conflicted"));
    }

    #[test]
    fn edited_text_is_accepted_and_written() {
        let _guard = crate::svn_bridge::SVN_TEST_LOCK.lock().unwrap();
        let Some(fixture) = text_conflict_fixture() else {
            return;
        };
        let wc = fixture.0.join("b");
        let wc_str = wc.to_string_lossy().into_owned();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let details = runtime
            .block_on(svn_core::svn::conflict_details(&wc_str, "conflict.txt"))
            .unwrap();
        let mut state = ConflictState::default();
        state.set_details(details);
        state.free_edit = true;
        let edited = "line one\nhand-written\nline three\n".to_string();
        let resolution = state.build_resolution(Some(edited.clone())).unwrap();
        assert_eq!(resolution.text.as_deref(), Some(edited.as_str()));

        runtime
            .block_on(svn_core::svn::apply_conflict(
                &wc_str,
                "conflict.txt",
                resolution,
            ))
            .unwrap();
        assert_eq!(fs::read_to_string(wc.join("conflict.txt")).unwrap(), edited);
    }

    #[test]
    fn tree_choice_working_marks_the_conflict_resolved() {
        let _guard = crate::svn_bridge::SVN_TEST_LOCK.lock().unwrap();
        let Some(fixture) = tree_conflict_fixture() else {
            return;
        };
        let wc = fixture.0.join("b");
        let wc_str = wc.to_string_lossy().into_owned();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let details = runtime
            .block_on(svn_core::svn::conflict_details(&wc_str, "conflict.txt"))
            .unwrap();
        assert!(details.tree && !details.text && !details.property);
        let mut state = ConflictState::default();
        state.set_details(details);
        assert!(state.simple_tree());
        assert!(!state.can_apply());
        state.tree_choice = TreeChoice::Working;
        assert!(state.can_apply());
        let resolution = state.build_resolution(None).unwrap();
        assert_eq!(resolution.tree, "working");

        runtime
            .block_on(svn_core::svn::apply_conflict(
                &wc_str,
                "conflict.txt",
                resolution,
            ))
            .unwrap();

        let after = fs::read_to_string(wc.join("conflict.txt")).unwrap();
        assert_eq!(after, "line one\nlocal edit\n");
        let status = ok(&wc, "svn", &["status", "--xml"]);
        assert!(!status.contains("tree-conflicted"));
    }

    #[test]
    fn state_resolution_is_accepted_and_clears_the_conflict() {
        let _guard = crate::svn_bridge::SVN_TEST_LOCK.lock().unwrap();
        let Some(fixture) = text_conflict_fixture() else {
            return;
        };
        let wc = fixture.0.join("b");
        let wc_str = wc.to_string_lossy().into_owned();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let details = runtime
            .block_on(svn_core::svn::conflict_details(&wc_str, "conflict.txt"))
            .unwrap();
        assert!(details.text);
        let mut state = ConflictState::default();
        state.set_details(details);
        assert_eq!(state.blocks.len(), 1);
        assert!(!state.can_apply());

        state.choices[0] = Some(ConflictSide::Local);
        assert!(state.can_apply());
        let resolution = state.build_resolution(None).unwrap();
        let merged = resolution.text.as_deref().unwrap().to_string();
        assert!(!has_conflict_markers(&merged));
        assert!(merged.contains("REMOTE from B"));

        runtime
            .block_on(svn_core::svn::apply_conflict(
                &wc_str,
                "conflict.txt",
                resolution,
            ))
            .unwrap();

        let after = fs::read_to_string(wc.join("conflict.txt")).unwrap();
        assert_eq!(after, "line one\nREMOTE from B\nline three\n");
        let status = ok(&wc, "svn", &["status", "--xml"]);
        assert!(!status.contains("conflicted"));
    }
}
