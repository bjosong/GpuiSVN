use crate::config::app_data_dir;
use crate::model::StashEntry;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use svn_core::svn::StashUnversionedEntry;

fn stash_dir() -> PathBuf {
    app_data_dir().join("stashes")
}

fn index_path() -> PathBuf {
    stash_dir().join("index.json")
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UnversionedStash {
    pub id: String,
    pub workspace: String,
    pub files: Vec<String>,
    pub message: String,
    pub created: String,
    pub applied: bool,
    pub entries: Vec<StashUnversionedEntry>,
}

fn unversioned_index_path() -> PathBuf {
    stash_dir().join("unversioned.json")
}

pub fn load_unversioned_stashes() -> Vec<UnversionedStash> {
    fs::read_to_string(unversioned_index_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_unversioned_index(entries: &[UnversionedStash]) {
    let _ = fs::create_dir_all(stash_dir());
    if let Ok(text) = serde_json::to_string_pretty(entries) {
        let _ = fs::write(unversioned_index_path(), text);
    }
}

/// Captures unversioned files/directories (including binary content and empty
/// directories) into a local snapshot, then removes them from the working copy
/// so they do not collide with a later restore.
pub async fn create_unversioned_stash(
    workspace: &str,
    files: &[String],
    message: &str,
) -> Result<UnversionedStash, String> {
    let entries = svn_core::svn::read_unversioned_files(workspace, files).await?;
    let stash = UnversionedStash {
        id: new_id(),
        workspace: workspace.to_string(),
        files: files.to_vec(),
        message: message.to_string(),
        created: chrono_like_now(),
        applied: false,
        entries,
    };
    let mut stashes = load_unversioned_stashes();
    stashes.insert(0, stash.clone());
    save_unversioned_index(&stashes);
    if let Err(error) = svn_core::svn::delete_unversioned_files(workspace, files) {
        stashes.retain(|entry| entry.id != stash.id);
        save_unversioned_index(&stashes);
        return Err(error);
    }
    Ok(stash)
}

pub fn apply_unversioned_stash(id: &str) -> Result<(), String> {
    let mut stashes = load_unversioned_stashes();
    let Some(stash) = stashes.iter().find(|entry| entry.id == id).cloned() else {
        return Err("找不到该暂存记录".into());
    };
    svn_core::svn::restore_unversioned_files(&stash.workspace, &stash.entries, false)?;
    if let Some(entry) = stashes.iter_mut().find(|entry| entry.id == id) {
        entry.applied = true;
    }
    save_unversioned_index(&stashes);
    Ok(())
}

pub fn remove_unversioned_stash(id: &str) {
    let mut stashes = load_unversioned_stashes();
    stashes.retain(|entry| entry.id != id);
    save_unversioned_index(&stashes);
}

pub fn load_stashes() -> Vec<StashEntry> {
    fs::read_to_string(index_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_index(entries: &[StashEntry]) {
    let _ = fs::create_dir_all(stash_dir());
    if let Ok(text) = serde_json::to_string_pretty(entries) {
        let _ = fs::write(index_path(), text);
    }
}

fn new_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    format!("stash-{millis}")
}

pub async fn create_stash(
    workspace: &str,
    file: &str,
    message: &str,
) -> Result<StashEntry, String> {
    let diff = svn_core::svn::diff(workspace, file, None, None)
        .await
        .map_err(|e| e.to_string())?;
    if diff.diff.trim().is_empty() {
        return Err("该文件没有可暂存的文本改动".into());
    }
    // Revert the working copy to BASE, then keep the patch for later restore.
    svn_core::svn::apply_patch(workspace, &diff.diff, true)
        .await
        .map_err(|e| e.to_string())?;

    let id = new_id();
    fs::create_dir_all(stash_dir()).map_err(|e| e.to_string())?;
    fs::write(stash_dir().join(format!("{id}.patch")), &diff.diff).map_err(|e| e.to_string())?;

    let entry = StashEntry {
        id,
        file: file.to_string(),
        message: message.to_string(),
        created: chrono_like_now(),
        applied: false,
    };
    let mut entries = load_stashes();
    entries.insert(0, entry.clone());
    save_index(&entries);
    Ok(entry)
}

pub async fn apply_stash(workspace: &str, id: &str) -> Result<(), String> {
    let patch_path = stash_dir().join(format!("{id}.patch"));
    let patch = fs::read_to_string(&patch_path).map_err(|e| e.to_string())?;
    svn_core::svn::apply_patch(workspace, &patch, false)
        .await
        .map_err(|e| e.to_string())?;

    let mut entries = load_stashes();
    if let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) {
        entry.applied = true;
    }
    save_index(&entries);
    Ok(())
}

pub fn remove_stash(id: &str) {
    let _ = fs::remove_file(stash_dir().join(format!("{id}.patch")));
    let mut entries = load_stashes();
    entries.retain(|entry| entry.id != id);
    save_index(&entries);
}

fn chrono_like_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Howard Hinnant's days-to-civil conversion.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn run(dir: &Path, program: &str, args: &[&str]) -> String {
        let output = Command::new(program)
            .args(args)
            .current_dir(dir)
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{program} {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn unversioned_snapshot_round_trip_keeps_binary_and_empty_directories() {
        let _guard = crate::svn_bridge::SVN_TEST_LOCK.lock().unwrap();
        for program in ["svn", "svnadmin"] {
            if Command::new(program).arg("--version").output().is_err() {
                return;
            }
        }
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-gpui-stash-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let data = root.join("data");
        let wc = root.join("wc");
        fs::create_dir_all(&root).unwrap();
        std::env::set_var("GPUISVN_DATA_DIR", &data);
        run(&root, "svnadmin", &["create", "repo"]);
        let url = crate::svn_bridge::file_url(&root.join("repo"));
        run(&root, "svn", &["checkout", "-q", &url, "wc"]);
        fs::write(wc.join("note.bin"), [0u8, 1, 2, 255]).unwrap();
        fs::create_dir_all(wc.join("empty-dir")).unwrap();

        let workspace = wc.to_string_lossy().into_owned();
        let files = vec!["note.bin".to_string(), "empty-dir".to_string()];
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let stash = runtime
            .block_on(create_unversioned_stash(&workspace, &files, "test"))
            .unwrap();
        assert!(!wc.join("note.bin").exists());
        assert!(!wc.join("empty-dir").exists());

        apply_unversioned_stash(&stash.id).unwrap();
        assert_eq!(fs::read(wc.join("note.bin")).unwrap(), [0, 1, 2, 255]);
        assert!(wc.join("empty-dir").is_dir());
        assert!(load_unversioned_stashes()
            .iter()
            .find(|entry| entry.id == stash.id)
            .is_some_and(|entry| entry.applied));

        remove_unversioned_stash(&stash.id);
        assert!(load_unversioned_stashes().is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
