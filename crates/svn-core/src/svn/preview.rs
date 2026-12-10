use super::executor::SvnError;
use super::operations::DiffDisplay;
use super::operations::{
    cat_bytes, diff_for_display, normalize_workspace_diff_file, resolve_workspace_file_path,
    strip_peg_revision, BINARY_TYPE_MARKER,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct FilePreviewResult {
    /// 文本差异（含行索引）；非文本预览时为空占位。
    pub result: DiffDisplay,
    pub preview_kind: &'static str,
    pub image_data: Option<String>,
    pub can_open: bool,
}

/// 反解 `data:{mime};base64,` 预览串，供 UI 层直接构造图片资源。
pub fn decode_image_data(url: &str) -> Option<(&str, Vec<u8>)> {
    let rest = url.strip_prefix("data:")?;
    let (mime, b64) = rest.split_once(";base64,")?;
    Some((mime, STANDARD.decode(b64).ok()?))
}

fn image_mime(file: &str) -> Option<&'static str> {
    // 目标可能带 `url@3` 这类 peg 后缀，判断类型时只看文件名本身。
    match Path::new(strip_peg_revision(file))
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Some("image/png"),
        "jpg" | "jpeg" | "jfif" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "svg" => Some("image/svg+xml"),
        "avif" => Some("image/avif"),
        _ => None,
    }
}

fn binary_extension(file: &str) -> bool {
    let extension = Path::new(strip_peg_revision(file))
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
            | "pdf"
            | "rtf"
            | "zip"
            | "jar"
            | "war"
            | "ear"
            | "class"
            | "gz"
            | "7z"
            | "rar"
            | "tar"
            | "exe"
            | "dll"
            | "dylib"
            | "so"
            | "bin"
            | "mp3"
            | "mp4"
            | "wav"
            | "mov"
            | "avi"
            | "tif"
            | "tiff"
            | "heic"
            | "psd"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
    )
}

fn is_text(bytes: &[u8]) -> bool {
    // SVN copies file bytes unchanged, so GBK documents reach the preview as
    // invalid UTF-8; the shared check recognises those legacy encodings.
    crate::text_encoding::is_text_sample(bytes)
}

pub async fn file_preview(
    workspace: &str,
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
) -> Result<FilePreviewResult, SvnError> {
    let file = normalize_workspace_diff_file(workspace, file)?;
    let historical = old_rev.is_some() || new_rev.is_some();
    let (old_revision, new_revision) = match (old_rev, new_rev) {
        (Some(old), Some(new)) => (old, new),
        (Some(change), None) => (change.saturating_sub(1), change),
        (None, Some(_)) => {
            return Err(SvnError::InvalidArguments(
                "新版本不能在没有旧版本的情况下单独指定".to_string(),
            ))
        }
        (None, None) => (0, 0),
    };
    let mut preview = FilePreviewResult {
        result: DiffDisplay {
            path: file.clone(),
            diff: String::new(),
            line_offsets: Vec::new(),
            old_revision,
            new_revision,
            truncated: false,
        },
        preview_kind: "text",
        image_data: None,
        can_open: false,
    };
    if !historical {
        let local = Path::new(workspace).join(&file);
        // Missing/deleted paths still need an SVN diff; other I/O errors must surface.
        match fs::metadata(&local) {
            Ok(_) => {
                let target = resolve_workspace_file_path(workspace, &file)?;
                preview.can_open = true;
                if target.is_dir() {
                    preview.preview_kind = "directory";
                    return Ok(preview);
                }
                if let Some(mime) = image_mime(&file) {
                    let bytes =
                        fs::read(&target).map_err(|e| SvnError::CommandFailed(e.to_string()))?;
                    preview.preview_kind = "image";
                    preview.image_data =
                        Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
                    return Ok(preview);
                }
                if binary_extension(&file) {
                    preview.preview_kind = "binary";
                    return Ok(preview);
                }
                let mut bytes = [0; 8192];
                let mut input =
                    fs::File::open(&target).map_err(|e| SvnError::CommandFailed(e.to_string()))?;
                let mut length = 0;
                while length < bytes.len() {
                    let read = input
                        .read(&mut bytes[length..])
                        .map_err(|e| SvnError::CommandFailed(e.to_string()))?;
                    if read == 0 {
                        break;
                    }
                    length += read;
                }
                if !is_text(&bytes[..length]) {
                    preview.preview_kind = "binary";
                    return Ok(preview);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(SvnError::CommandFailed(error.to_string())),
        }
    }
    if let Some(mime) = image_mime(&file) {
        // 历史修订的内容不在工作副本里，导出对应修订的原始字节再交给 UI。
        // 新增路径只有新版本、删除路径只有旧版本，所以两个修订各试一次。
        for revision in [new_revision, old_revision] {
            if revision == 0 {
                continue;
            }
            if let Ok(bytes) = cat_bytes(workspace, &file, &revision.to_string()).await {
                preview.preview_kind = "image";
                preview.image_data = Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
                return Ok(preview);
            }
        }
        // 两个修订都取不到（目录、仅属性变更等）时退回不支持提示。
        preview.preview_kind = "binary";
        return Ok(preview);
    }
    if binary_extension(&file) {
        preview.preview_kind = "binary";
        return Ok(preview);
    }
    // SVN may mark UTF-8 documents as application/octet-stream; diff_for_display
    // verifies local content and retries as forced text internally.
    preview.result = diff_for_display(workspace, &file, old_rev, new_rev).await?;
    if preview
        .result
        .diff
        .lines()
        .any(|line| line == BINARY_TYPE_MARKER)
    {
        preview.preview_kind = "binary";
        preview.result.diff.clear();
        preview.result.line_offsets.clear();
    }
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_image_data_urls() {
        let (mime, bytes) = decode_image_data("data:image/png;base64,iVBORw0KGgo=").unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(bytes, b"\x89PNG\r\n\x1a\n");
        assert!(decode_image_data("http://x/y.png").is_none());
        assert!(decode_image_data("data:image/png,notbase64").is_none());
        assert!(decode_image_data("data:image/png;base64,@@bad@@").is_none());
    }

    #[test]
    fn distinguishes_text_images_and_binary_content() {
        assert!(is_text("正文\nhello\tworld\r\n".as_bytes()));
        assert!(is_text(b""));
        assert!(!is_text(b"binary\0data"));
        assert!(!is_text(&[0xff, 0xfe]));
        // GBK text must not be mistaken for binary.
        assert!(is_text(&[0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xDA, 0xC8, 0xDD]));
        let split_utf8 = format!("{}汉", "a".repeat(8191));
        assert!(is_text(&split_utf8.as_bytes()[..8192]));
        assert!(binary_extension("Report.DOCX"));
        assert_eq!(image_mime("photo.JPG"), Some("image/jpeg"));
        assert_eq!(image_mime("code.ts"), None);
    }

    #[test]
    fn previews_markdown_with_binary_svn_mime_type() {
        use std::process::Command;
        if Command::new("svn").arg("--version").output().is_err()
            || Command::new("svnadmin").arg("--version").output().is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-markdown-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let run = |program: &str, args: &[&str]| {
            let output = Command::new(program)
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run("svnadmin", &["create", "repo"]);
        let url = format!(
            "file:///{}",
            root.join("repo")
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        run("svn", &["checkout", &url, "wc"]);
        let file = root.join("wc/README.md");
        fs::write(&file, "# Before\n").unwrap();
        run("svn", &["add", "wc/README.md"]);
        run(
            "svn",
            &[
                "propset",
                "svn:mime-type",
                "application/octet-stream",
                "wc/README.md",
            ],
        );
        run("svn", &["commit", "wc", "-m", "fixture"]);
        fs::write(&file, "# After 正文\n").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime
            .block_on(file_preview(
                root.join("wc").to_str().unwrap(),
                "README.md",
                None,
                None,
            ))
            .unwrap();
        assert_eq!(result.preview_kind, "text");
        assert!(result.result.diff.contains("+# After 正文"));
        assert!(result.result.diff.contains("-# Before"));
        fs::write(&file, b"binary\0data").unwrap();
        let result = runtime
            .block_on(file_preview(
                root.join("wc").to_str().unwrap(),
                "README.md",
                None,
                None,
            ))
            .unwrap();
        assert_eq!(result.preview_kind, "binary");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn previews_directories_images_and_documents_without_svn_or_lossy_text() {
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("directory")).unwrap();
        fs::write(root.join("image.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::write(root.join("report.docx"), b"PK\0binary").unwrap();
        fs::write(root.join("unknown"), b"\0binary").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let workspace = root.to_str().unwrap();
            for (file, kind) in [
                ("directory", "directory"),
                ("image.png", "image"),
                ("report.docx", "binary"),
                ("unknown", "binary"),
            ] {
                let result = file_preview(workspace, file, None, None).await.unwrap();
                assert_eq!(result.preview_kind, kind);
                assert!(result.result.diff.is_empty());
                assert!(result.can_open);
                if kind == "image" {
                    assert_eq!(
                        result.image_data.unwrap(),
                        "data:image/png;base64,iVBORw0KGgo="
                    );
                }
            }
            let historical = file_preview(workspace, "image.png", Some(1), Some(2))
                .await
                .unwrap();
            assert_eq!(historical.preview_kind, "binary");
            assert!(historical.image_data.is_none());
            assert!(!historical.can_open);
        });
        fs::remove_dir_all(root).unwrap();
    }

    /// 修订版图片走原始字节预览，归档类文件不再算文本差异。
    #[test]
    fn previews_revision_images_and_skips_binary_archives() {
        use std::process::Command;
        if Command::new("svn").arg("--version").output().is_err()
            || Command::new("svnadmin").arg("--version").output().is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-revision-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let run = |args: &[&str]| {
            let output = Command::new("svn")
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        Command::new("svnadmin")
            .args(["create", "repo"])
            .current_dir(&root)
            .output()
            .unwrap();
        let url = format!(
            "file:///{}",
            root.join("repo")
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        run(&["checkout", &url, "wc"]);
        let png_v1: &[u8] = b"\x89PNG\r\n\x1a\n fake v1 ";
        let png_v2: &[u8] = b"\x89PNG\r\n\x1a\n fake v2 with more bytes";
        let jar_v1: &[u8] = b"PK\x03\x04 jar one";
        let jar_v2: &[u8] = b"PK\x03\x04 jar two bytes";
        fs::write(root.join("wc/logo.png"), png_v1).unwrap();
        fs::write(root.join("wc/app.jar"), jar_v1).unwrap();
        run(&["add", "wc/logo.png", "wc/app.jar"]);
        run(&["commit", "wc", "-m", "v1"]);
        fs::write(root.join("wc/logo.png"), png_v2).unwrap();
        fs::write(root.join("wc/app.jar"), jar_v2).unwrap();
        run(&["commit", "wc", "-m", "v2"]);

        let workspace = root.join("wc");
        let workspace = workspace.to_str().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let image = file_preview(workspace, "logo.png", Some(1), Some(2))
                .await
                .unwrap();
            assert_eq!(image.preview_kind, "image");
            let (mime, bytes) = decode_image_data(image.image_data.as_deref().unwrap()).unwrap();
            assert_eq!(mime, "image/png");
            assert_eq!(bytes, png_v2);

            let archive = file_preview(workspace, "app.jar", Some(1), Some(2))
                .await
                .unwrap();
            assert_eq!(archive.preview_kind, "binary");
            assert!(archive.result.diff.is_empty());

            // 日志页用仓库相对目标（`^/…`），分类与取字节都要同样成立。
            let rooted = file_preview(workspace, "^/logo.png", Some(1), Some(2))
                .await
                .unwrap();
            assert_eq!(rooted.preview_kind, "image");
            assert_eq!(
                decode_image_data(rooted.image_data.as_deref().unwrap())
                    .unwrap()
                    .1,
                png_v2
            );
            let rooted_archive = file_preview(workspace, "^/app.jar", Some(1), Some(2))
                .await
                .unwrap();
            assert_eq!(rooted_archive.preview_kind, "binary");
            assert!(rooted_archive.result.diff.is_empty());

            // 删除提交的图片取不到本次修订，回退到上一个修订的内容。
            run(&["delete", "wc/logo.png"]);
            run(&["commit", "wc", "-m", "v3"]);
            let deleted = file_preview(workspace, "^/logo.png", Some(3), None)
                .await
                .unwrap();
            assert_eq!(deleted.preview_kind, "image");
            assert_eq!(
                decode_image_data(deleted.image_data.as_deref().unwrap())
                    .unwrap()
                    .1,
                png_v2
            );

            // 原始字节不被文本解码破坏；目标自带 peg 时也不会拼成双 peg。
            let raw = cat_bytes(workspace, "app.jar", "1").await.unwrap();
            assert_eq!(raw, jar_v1);
            let pegged = cat_bytes(workspace, &format!("{url}/app.jar@1"), "2")
                .await
                .unwrap();
            assert_eq!(pegged, jar_v2);
        });
        let _ = fs::remove_dir_all(root);
    }
}
