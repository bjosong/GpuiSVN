//! SVN 侧取数：仓库探针、区间日志、文件原始字节、批量属性、整树清单。
//!
//! 全部走 svn-core 既有执行器；文件内容必须用 `execute_svn_raw`，
//! 否则会经字符集探测把二进制改坏（见 `svn::executor::CaptureMode::BufferedRaw`）。

use std::collections::HashMap;

use base64::Engine;
use quick_xml::events::Event;
use quick_xml::Reader;

use crate::svn::execute_svn;
use crate::svn::execute_svn_raw;
use crate::svn::SvnError;
use crate::SvnLogEntry;

/// 单次 `svn log` 拉取的修订跨度，避免一次性把几万修订的 XML 压在内存里。
const LOG_PAGE: u64 = 500;
/// 单次 `svn proplist` 的目标数上限，防止命令行长度超限。
const PROPS_BATCH: usize = 40;

/// 迁移源：仓库根 URL、库 UUID 与根节点 HEAD 修订。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSource {
    pub root_url: String,
    pub repository_uuid: String,
    pub head_revision: u64,
}

/// 探针：工作副本路径或仓库 URL 都可以，返回按「整库」视角的信息。
pub async fn probe(target: &str) -> Result<RepoSource, SvnError> {
    let trimmed = target.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(SvnError::InvalidArguments("迁移源不能为空".to_string()));
    }
    let info = if trimmed.contains("://") {
        let xml = execute_svn(&["info", "--xml", "--", trimmed], None).await?;
        crate::svn::parse_info_xml(&xml)?
    } else {
        crate::svn::remote_info(trimmed).await?
    };
    let root_url = info.repository_root.trim_end_matches('/').to_string();
    if root_url.is_empty() {
        return Err(SvnError::InvalidArguments(
            "未能从 svn info 解析出仓库根 URL".to_string(),
        ));
    }
    // 根的 HEAD 修订才是迁移上界：工作副本可能是 mixed-revision。
    let root_xml = execute_svn(&["info", "--xml", "--", &root_url], None).await?;
    let root_info = crate::svn::parse_info_xml(&root_xml)?;
    let head_revision = if root_info.revision > 0 {
        root_info.revision
    } else {
        info.revision
    };
    Ok(RepoSource {
        root_url,
        repository_uuid: info.repository_uuid,
        head_revision,
    })
}

/// 按修订升序取区间日志（含 changed paths）。
pub async fn revisions(
    source: &RepoSource,
    from: u64,
    to: u64,
) -> Result<Vec<SvnLogEntry>, SvnError> {
    if to < from {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let mut high = to;
    loop {
        let low = high.saturating_sub(LOG_PAGE - 1).max(from);
        let range = format!("{low}:{high}");
        let xml = execute_svn(
            &[
                "log",
                "--xml",
                "--verbose",
                "-r",
                &range,
                "--",
                &source.root_url,
            ],
            None,
        )
        .await?;
        let page = crate::svn::parse_log_xml(&xml)?;
        entries.extend(
            page.into_iter()
                .filter(|entry| entry.revision >= from && entry.revision <= high),
        );
        if low <= from {
            break;
        }
        high = low - 1;
    }
    entries.sort_by_key(|entry| entry.revision);
    Ok(entries)
}

/// 仓库相对路径（`/trunk/x`）→ 带 peg 修订的 URL。
/// peg 形式而不是 `-r`，这样路径后来被改名或删除也取得到当时内容。
/// 空路径表示仓库根，直接拼在根 URL 后面，不留多余的斜杠。
pub fn peg_url(source: &RepoSource, repo_path: &str, revision: u64) -> String {
    let path = repo_path.trim_matches('/');
    if path.is_empty() {
        format!("{}@{}", source.root_url, revision)
    } else {
        format!("{}/{}@{}", source.root_url, path, revision)
    }
}

/// 取文件在该修订下的原始字节。
pub async fn file_bytes(
    source: &RepoSource,
    repo_path: &str,
    revision: u64,
) -> Result<Vec<u8>, SvnError> {
    let url = peg_url(source, repo_path, revision);
    execute_svn_raw(&["cat", "--", &url], None).await
}

/// 单个节点的迁移相关属性。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeProps {
    pub executable: bool,
    /// `svn:special` 的 `link <target>`，已解出目标路径。
    pub symlink_target: Option<String>,
    /// `svn:ignore` 每行一条。
    pub ignores: Vec<String>,
    pub has_externals: bool,
    pub has_mergeinfo: bool,
}

impl NodeProps {
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        let mut out = Self::default();
        for (name, value) in pairs {
            match name.as_str() {
                "svn:executable" => out.executable = true,
                "svn:special" => {
                    out.symlink_target = value
                        .strip_prefix("link ")
                        .or_else(|| value.strip_prefix("link"))
                        .map(|rest| rest.trim().to_string())
                        .filter(|rest| !rest.is_empty());
                }
                "svn:ignore" => {
                    out.ignores = value
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_string)
                        .collect()
                }
                "svn:externals" => out.has_externals = !value.trim().is_empty(),
                "svn:mergeinfo" => out.has_mergeinfo = !value.trim().is_empty(),
                _ => {}
            }
        }
        out
    }
}

/// 一次取多个路径的属性，返回按入参仓库路径索引的映射。
///
/// 一批一次调用；svn 按入参顺序输出 `<target>`，所以按下标对齐即可。
/// 整批失败（某个路径在该修订已不存在就会非零退出）时退化为逐个取，
/// 单个仍失败则记空属性，让文件模式回落到 100644 而不是中断整个迁移。
pub async fn props_at(
    source: &RepoSource,
    repo_paths: &[String],
    revision: u64,
) -> Result<HashMap<String, NodeProps>, SvnError> {
    let mut out = HashMap::new();
    for chunk in repo_paths.chunks(PROPS_BATCH) {
        let targets: Vec<String> = chunk
            .iter()
            .map(|path| peg_url(source, path, revision))
            .collect();
        let mut args: Vec<&str> = vec!["proplist", "--xml", "--verbose"];
        args.extend(targets.iter().map(String::as_str));
        let groups = match execute_svn(&args, None).await {
            Ok(xml) => parse_target_properties(&xml),
            Err(_) => {
                let mut per_target = Vec::with_capacity(targets.len());
                for target in &targets {
                    let xml = execute_svn(&["proplist", "--xml", target], None)
                        .await
                        .unwrap_or_default();
                    per_target.extend(parse_target_properties(&xml));
                }
                per_target
            }
        };
        // 无属性的目标不会出现在 XML 里，按 path 对齐才不会把属性错配给下一个文件。
        let mut by_path: HashMap<String, Vec<(String, String)>> = groups
            .into_iter()
            .map(|(attr, pairs)| (target_repo_path(source, &attr), pairs))
            .collect();
        for path in chunk {
            let pairs = by_path.remove(path).unwrap_or_default();
            out.insert(path.clone(), NodeProps::from_pairs(pairs));
        }
    }
    Ok(out)
}

/// `<target path>`（完整 URL，可能带百分号编码）→ 仓库根相对路径（带首斜杠）。
fn target_repo_path(source: &RepoSource, attr: &str) -> String {
    let decoded = percent_decode(attr);
    let root = percent_decode(&source.root_url);
    let tail = match decoded.strip_prefix(root.as_str()) {
        Some(rest) => rest.to_string(),
        None => match decoded.rfind(root.as_str()) {
            Some(position) => decoded[position + root.len()..].to_string(),
            None => decoded,
        },
    };
    let mut tail = tail.trim_start_matches('/').to_string();
    if tail.is_empty() {
        return String::new();
    }
    tail.insert(0, '/');
    tail
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|text| u8::from_str_radix(text, 16).ok());
            if let Some(byte) = hex {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 按文档顺序返回每个 `<target>` 的属性对。
/// 解析 `svn proplist --xml --verbose`，按 `<target path>` 返回属性组。
/// 没有任何属性的目标在 XML 里整段缺席，所以调用方必须按 path 对齐而不是按顺序。
fn parse_target_properties(xml: &str) -> Vec<(String, Vec<(String, String)>)> {
    let normalized = xml.replace("\r\n", "\n");
    let mut reader = Reader::from_str(&normalized);
    reader.config_mut().trim_text(false);
    let mut groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut current_name: Option<(String, bool)> = None;
    let mut current_value = String::new();
    loop {
        match reader
            .read_event()
            .map_err(|error| SvnError::ParseError(error.to_string()))
            .unwrap_or(Event::Eof)
        {
            Event::Eof => break,
            Event::Start(event) if event.name().as_ref() == b"target" => {
                let path = event
                    .attributes()
                    .flatten()
                    .find(|attribute| attribute.key.as_ref() == b"path")
                    .and_then(|attribute| attribute.unescape_value().ok())
                    .map(|value| value.into_owned())
                    .unwrap_or_default();
                groups.push((path, Vec::new()));
            }
            Event::Start(event) if event.name().as_ref() == b"property" => {
                let mut name = String::new();
                let mut encoded = false;
                // 属性解析失败（畸形 XML）跳过该属性，不中断整份属性表。
                for attribute in event.attributes().flatten() {
                    let value = attribute.unescape_value().unwrap_or_default().into_owned();
                    match attribute.key.as_ref() {
                        b"name" => name = value,
                        b"encoding" => encoded = value == "base64",
                        _ => {}
                    }
                }
                current_name = Some((name, encoded));
                current_value.clear();
            }
            Event::Text(text) if current_name.is_some() => {
                current_value.push_str(&String::from_utf8_lossy(&text));
            }
            Event::End(event) if event.name().as_ref() == b"property" && current_name.is_some() => {
                let (name, encoded) = current_name.take().unwrap_or_default();
                let value = if encoded {
                    let cleaned: String = current_value
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    base64::engine::general_purpose::STANDARD
                        .decode(cleaned)
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                        .unwrap_or(current_value.clone())
                } else {
                    unescape_xml(&current_value)
                };
                if let Some(group) = groups.last_mut() {
                    group.1.push((name, value));
                }
                current_value.clear();
            }
            _ => {}
        }
    }
    groups
}

fn unescape_xml(value: &str) -> String {
    value
        .replace("&#13;", "\r")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 整树清单（快照模式用）：仓库相对路径 + 是否目录。
pub async fn list_tree(
    source: &RepoSource,
    revision: u64,
) -> Result<Vec<(String, bool)>, SvnError> {
    let url = peg_url(source, "", revision);
    let xml = execute_svn(&["list", "--xml", "--recursive", "--", &url], None).await?;
    let mut entries = Vec::new();
    let normalized = xml.replace("\r\n", "\n");
    let mut reader = Reader::from_str(&normalized);
    reader.config_mut().trim_text(true);
    loop {
        match reader
            .read_event()
            .map_err(|error| SvnError::ParseError(error.to_string()))?
        {
            Event::Eof => break,
            Event::Start(event) if event.name().as_ref() == b"entry" => {
                let kind = event
                    .try_get_attribute("kind")
                    .map_err(|error| SvnError::ParseError(error.to_string()))?
                    .map(|value| String::from_utf8_lossy(value.value.as_ref()).into_owned())
                    .unwrap_or_else(|| "file".to_string());
                let mut name = String::new();
                loop {
                    match reader
                        .read_event()
                        .map_err(|error| SvnError::ParseError(error.to_string()))?
                    {
                        Event::End(end) if end.name().as_ref() == b"entry" => break,
                        Event::Start(inner) if inner.name().as_ref() == b"name" => {
                            let text = reader
                                .read_event()
                                .map_err(|error| SvnError::ParseError(error.to_string()))?;
                            if let Event::Text(text) = text {
                                name = String::from_utf8_lossy(&text).into_owned();
                            }
                        }
                        _ => {}
                    }
                }
                let name = name.trim_matches('/').to_string();
                if name.is_empty() {
                    continue;
                }
                entries.push((format!("/{name}"), kind == "dir"));
            }
            _ => {}
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> RepoSource {
        RepoSource {
            root_url: "svn://host/repo".to_string(),
            repository_uuid: "uuid".to_string(),
            head_revision: 10,
        }
    }

    #[test]
    fn peg_urls_keep_leading_slash() {
        assert_eq!(
            peg_url(&source(), "/trunk/a.txt", 4),
            "svn://host/repo/trunk/a.txt@4"
        );
        assert_eq!(
            peg_url(&source(), "trunk/a.txt", 4),
            "svn://host/repo/trunk/a.txt@4"
        );
        assert_eq!(peg_url(&source(), "", 9), "svn://host/repo@9");
    }

    #[test]
    fn node_props_pick_up_the_flags_we_care_about() {
        let props = NodeProps::from_pairs(vec![
            ("svn:executable".to_string(), "*".to_string()),
            (
                "svn:special".to_string(),
                "link ../shared/lib.so".to_string(),
            ),
            ("svn:ignore".to_string(), "target\n.idea\n\n".to_string()),
            ("svn:mergeinfo".to_string(), "/trunk:1-3".to_string()),
            ("svn:needs-lock".to_string(), String::new()),
        ]);
        assert!(props.executable);
        assert_eq!(props.symlink_target.as_deref(), Some("../shared/lib.so"));
        assert_eq!(
            props.ignores,
            vec!["target".to_string(), ".idea".to_string()]
        );
        assert!(props.has_mergeinfo);
        assert!(!props.has_externals);
    }

    #[test]
    fn parses_targets_keyed_by_path() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<targets>
<target path="svn://host/repo/trunk/src/lib.rs">
<property name="svn:executable">*</property>
<property name="svn:ignore" encoding="base64">YnVpbGQK</property>
</target>
<target path="svn://host/repo/trunk/src">
<property name="svn:mime-type">application/octet-stream</property>
</target>
</targets>"#;
        let groups = parse_target_properties(xml);
        assert_eq!(groups.len(), 2, "两个 target 应各自成组");
        assert_eq!(groups[0].0, "svn://host/repo/trunk/src/lib.rs");
        assert_eq!(
            groups[0].1,
            vec![
                ("svn:executable".to_string(), "*".to_string()),
                ("svn:ignore".to_string(), "build\n".to_string())
            ]
        );
        assert_eq!(
            groups[1].1,
            vec![(
                "svn:mime-type".to_string(),
                "application/octet-stream".to_string()
            )]
        );
    }

    #[test]
    fn xml_entities_are_decoded_back_to_text() {
        let xml = r#"<targets><target path="u"><property name="k">a &amp; b &lt;c&gt;</property></target></targets>"#;
        let groups = parse_target_properties(xml);
        assert_eq!(groups[0].1[0].1, "a & b <c>");
    }

    #[test]
    fn target_paths_map_back_to_repo_paths() {
        let source = RepoSource {
            root_url: "svn://host/repo".to_string(),
            repository_uuid: "u".to_string(),
            head_revision: 4,
        };
        // 没有属性的目标不会出现在 XML 中，因此必须按 path 认领。
        assert_eq!(
            target_repo_path(&source, "svn://host/repo/trunk/src/lib.rs"),
            "/trunk/src/lib.rs"
        );
        assert_eq!(target_repo_path(&source, "svn://host/repo"), "");
        let spaced = RepoSource {
            root_url: "file:///srv/my%20repo".to_string(),
            repository_uuid: "u".to_string(),
            head_revision: 4,
        };
        assert_eq!(
            target_repo_path(&spaced, "file:///srv/my%20repo/trunk/a%201.txt"),
            "/trunk/a 1.txt"
        );
        assert_eq!(percent_decode("100%25"), "100%");
    }
}
