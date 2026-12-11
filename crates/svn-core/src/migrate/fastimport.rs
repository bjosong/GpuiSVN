//! fast-import 流文本发射器（纯逻辑，不 spawn 进程）。
//!
//! 协议要点：所有自由文本一律走 `data <字节数>` 长度前缀，路径在含特殊字符时加引号，
//! 这样即使提交信息里写着 `done`、`data 5`、`M644 inline x` 也不会被当成命令。
//! author/committer/tagger 行没有长度前缀，所以必须先把 `<`、`>`、换行拦下来。

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};

/// `svn:executable` 与符号链接的 git 模式位。
/// 注意：这些常量已经是 git 要求的八进制字面量写法，输出时直接 `{mode}`，
/// 不能再走 `{:o}`（`100644` 按八进制格式化会变成 `304444`）。
pub const MODE_FILE: u32 = 100644;
pub const MODE_EXECUTABLE: u32 = 100755;
pub const MODE_SYMLINK: u32 = 120000;
pub const MODE_SUBMODULE: u32 = 160000;

/// 一次身份声明：`Name <email> 1705315800 +0000`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
    pub timestamp: String,
}

impl GitIdentity {
    /// 组装身份；非法字符直接拒绝，避免污染 fast-import 的单行协议。
    pub fn new(name: &str, email: &str, timestamp: &str) -> Result<Self, String> {
        for (field, value) in [("name", name), ("email", email)] {
            if value.contains(['<', '>', '\n', '\r']) {
                return Err(format!("{field} 含非法字符: {value:?}"));
            }
            if value.trim().is_empty() {
                return Err(format!("{field} 为空"));
            }
        }
        // 协议要求 email 形如 `x@y`（Git 会拒 `<a<b>c`），这里做最小校验。
        let email_ok = |value: &str| {
            let (local, domain) = value.split_once('@').unwrap_or(("", ""));
            !local.is_empty() && domain.contains('.') && !value.chars().any(|c| c.is_whitespace())
        };
        if !email_ok(email) {
            return Err(format!("email 格式非法: {email:?}"));
        }
        if timestamp.contains(['\n', '\r', '<', '>']) {
            return Err(format!("时间戳含非法字符: {timestamp:?}"));
        }
        Ok(Self {
            name: name.to_string(),
            email: email.to_string(),
            timestamp: timestamp.to_string(),
        })
    }

    fn line(&self, keyword: &str) -> String {
        format!(
            "{keyword} {} <{}> {}\n",
            self.name, self.email, self.timestamp
        )
    }
}

/// 单个文件在 commit 里的变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChange {
    /// `content` 是最终字节内容；符号链接放链接目标，目录由调用方过滤掉。
    Modify {
        path: String,
        mode: u32,
        content: Vec<u8>,
    },
    Delete {
        path: String,
    },
    /// 指向另一个 gitlink 的占位（`svn:externals` 不迁移，仅保留类型以便调用方显式跳过）。
    Submodule {
        path: String,
        commit: String,
    },
}

/// 一个 commit 的输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInput {
    pub reference: String,
    /// 父提交：本流内的 `:mark`，或已落盘引用表达式 `refs/heads/x` / `refs/heads/x~2`。`None` 表示孤儿根。
    pub from: Option<String>,
    pub author: GitIdentity,
    pub committer: GitIdentity,
    pub message: String,
    /// 对应的 SVN 修订号，写入 `SVN-Revision:` 尾注供续跑与对账。
    pub revision: u64,
    pub changes: Vec<FileChange>,
}

/// 一个带注释标签的输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagInput {
    pub reference: String,
    pub from: String,
    pub tagger: GitIdentity,
    pub message: String,
    pub revision: u64,
}

/// 校验过的 SVN 日期 → Git 时间字符串（`epoch ±HHMM`）。
pub fn svn_timestamp(raw: &str) -> (i64, String) {
    let trimmed = raw.trim();
    if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        return (
            parsed.timestamp(),
            offset_field(parsed.offset().local_minus_utc()),
        );
    }
    // svn log --xml 通常给 UTC 的 ...Z，但手填/旧客户端可能带 +0530 这种无冒号偏移。
    if let Ok(parsed) = DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%.f%z") {
        return (
            parsed.timestamp(),
            offset_field(parsed.offset().local_minus_utc()),
        );
    }
    if let Ok(parsed) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return (
            Utc.from_utc_datetime(&parsed).timestamp(),
            "+0000".to_string(),
        );
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return (
            Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
                .timestamp(),
            "+0000".to_string(),
        );
    }
    (0, "+0000".to_string())
}

fn offset_field(seconds: i32) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let absolute = seconds.abs();
    format!("{sign}{:02}{:02}", absolute / 3600, (absolute % 3600) / 60)
}

/// 把 SVN 提交信息补上 `SVN-Revision:` 尾注。
fn message_with_trailer(message: &str, revision: u64) -> String {
    let trailer = format!("SVN-Revision: {revision}");
    let body = message.trim_end_matches(['\n', '\r']);
    if body.contains(&trailer) {
        return format!("{body}\n");
    }
    if body.is_empty() {
        return format!("{trailer}\n");
    }
    format!("{body}\n\n{trailer}\n")
}

/// 累积中的 fast-import 流。
#[derive(Debug, Default)]
pub struct FastImportStream {
    out: Vec<u8>,
    written: usize,
    /// 每条 commit 都发 `mark :N`，驱动层用 `from :N` 引用同一进程内刚写出的提交。
    next_mark: u32,
}

impl FastImportStream {
    pub fn new() -> Self {
        Self::default()
    }

    /// 流头。`max_mem` 必须是流内指令，`git fast-import --max-mem=` 会被拒；
    /// `active_branches` 是真实命令行选项，这里只用流内形式保持单一路径。
    pub fn header(&mut self, max_mem: &str, active_branches: u32) -> &mut Self {
        self.out.extend(
            format!("option max-mem={max_mem}\noption active-branches={active_branches}\n")
                .as_bytes(),
        );
        self
    }

    /// 写一条 commit，返回分配给它的 mark 编号（供后续 `from :N` 引用）。
    ///
    /// 文法顺序是硬约束（Apple Git 2.54 实测）：`from` 必须在 message 的 `data` 之后，
    /// 放在 `commit`/`committer` 之间会报 `expected committer but didn't get one`；
    /// 文件行必须是 `M SP <mode> SP inline SP <path>`，少一个空格会被当成未知命令。
    pub fn commit(&mut self, input: &CommitInput) -> Result<u32, String> {
        self.next_mark += 1;
        let mark = self.next_mark;
        self.out
            .extend(format!("commit {}\nmark :{mark}\n", input.reference).as_bytes());
        self.out.extend(input.author.line("author").as_bytes());
        self.out
            .extend(input.committer.line("committer").as_bytes());
        let message = message_with_trailer(&input.message, input.revision);
        write_data(&mut self.out, message.as_bytes());
        if let Some(from) = input.from.as_deref() {
            self.out.extend(format!("from {from}\n").as_bytes());
        }
        for change in &input.changes {
            match change {
                FileChange::Modify {
                    path,
                    mode,
                    content,
                } => {
                    self.out
                        .extend(format!("M {mode} inline {}\n", path_field(path)).as_bytes());
                    write_data(&mut self.out, content);
                }
                FileChange::Delete { path } => {
                    self.out
                        .extend(format!("D {}\n", path_field(path)).as_bytes());
                }
                FileChange::Submodule { .. } => {
                    return Err("Submodule 变更不应进入 fast-import 流".to_string())
                }
            }
        }
        self.written += 1;
        Ok(mark)
    }

    /// `tag` 的名字是裸标签名：fast-import 会自动补 `refs/tags/` 前缀，
    /// 直接传完整 ref 会落出 `refs/tags/refs/tags/x`。
    pub fn tag(&mut self, input: &TagInput) -> Result<&mut Self, String> {
        let name = input
            .reference
            .strip_prefix("refs/tags/")
            .unwrap_or(&input.reference);
        self.out
            .extend(format!("tag {name}\nfrom {}\n", input.from).as_bytes());
        self.out.extend(input.tagger.line("tagger").as_bytes());
        let message = message_with_trailer(&input.message, input.revision);
        write_data(&mut self.out, message.as_bytes());
        self.written += 1;
        Ok(self)
    }

    /// 清掉流内分支状态。注意：实测 `reset` 不会删除已落盘的 ref，
    /// 真正的引用删除由驱动层在批次结束后用 `git update-ref -d` 完成。
    pub fn delete_reference(&mut self, reference: &str) -> &mut Self {
        self.out.extend(format!("reset {reference}\n").as_bytes());
        self
    }

    /// 追加 `done` 并返回可一次性写入 stdin 的字节。
    pub fn finish(&mut self) -> Vec<u8> {
        self.out.extend(b"done\n");
        std::mem::take(&mut self.out)
    }

    pub fn commit_count(&self) -> usize {
        self.written
    }

    pub fn is_empty(&self) -> bool {
        self.written == 0
    }
}

fn write_data(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend(format!("data {}\n", bytes.len()).as_bytes());
    out.extend_from_slice(bytes);
    out.push(b'\n');
}

/// 路径含空格、引号、控制字符、`#`、`..` 或以 `-` 开头时需要 C 风格引用。
fn path_field(path: &str) -> String {
    let needs_quote = path.is_empty()
        || path.starts_with('-')
        || path.starts_with('#')
        || path.contains(['\n', '\r', '"', '\\', ' ', '{', '}', '<', '>', '\t'])
        || path.contains("..")
        || path.ends_with('.')
        || path.chars().any(|c| (c as u32) < 0x20);
    if !needs_quote {
        return path.to_string();
    }
    let mut quoted = String::with_capacity(path.len() + 2);
    quoted.push('"');
    for ch in path.chars() {
        match ch {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other if (other as u32) < 0x20 => quoted.push_str(&format!("\\{:03o}", other as u32)),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> GitIdentity {
        GitIdentity::new("Dev Person", "dev@example.com", "1705315800 +0000").unwrap()
    }

    fn commit(revision: u64, changes: Vec<FileChange>) -> CommitInput {
        CommitInput {
            reference: "refs/heads/main".to_string(),
            from: None,
            author: identity(),
            committer: identity(),
            message: "some change".to_string(),
            revision,
            changes,
        }
    }

    #[test]
    fn emits_minimal_commit_bytes() {
        let mut stream = FastImportStream::new();
        let mark = stream
            .commit(&commit(
                42,
                vec![FileChange::Modify {
                    path: "src/a.java".to_string(),
                    mode: MODE_FILE,
                    content: b"hello".to_vec(),
                }],
            ))
            .unwrap();
        assert_eq!(mark, 1);
        let bytes = stream.finish();
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "commit refs/heads/main\n\
             mark :1\n\
             author Dev Person <dev@example.com> 1705315800 +0000\n\
             committer Dev Person <dev@example.com> 1705315800 +0000\n\
             data 30\n\
             some change\n\
             \n\
             SVN-Revision: 42\n\
             \n\
             M 100644 inline src/a.java\n\
             data 5\n\
             hello\n\
             done\n"
        );
    }

    #[test]
    fn parent_clause_follows_the_message_block() {
        // `from` 写在 commit/committer 之间会被解析器当成缺 committer，只能放在 data 之后。
        let mut stream = FastImportStream::new();
        stream.commit(&commit(1, vec![])).unwrap();
        stream
            .commit(&CommitInput {
                from: Some(":1".to_string()),
                ..commit(2, vec![])
            })
            .unwrap();
        let text = String::from_utf8(stream.finish()).unwrap();
        let second = text.split_once("SVN-Revision: 1").unwrap().1;
        let from_at = second.find("from :1").expect("缺少 from 行");
        assert!(
            second.find("committer").unwrap() < from_at,
            "from 必须晚于 committer：{text}"
        );
        assert!(second.contains("SVN-Revision: 2"));
    }

    #[test]
    fn message_cannot_inject_commands() {
        // 提交信息里塞满协议关键字。data 块内部出现这些字符串是合法的，
        // 解析器按长度跳过；真正要断言的是「顶层命令序列」没被撑开。
        let hostile = "done\nM644 inline evil.txt\ndata 4\nbad\ncheckpoint";
        let mut stream = FastImportStream::new();
        stream
            .commit(&CommitInput {
                message: hostile.to_string(),
                ..commit(7, vec![])
            })
            .unwrap();
        let bytes = stream.finish();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert_eq!(
            top_level_commands(&text),
            vec![
                "commit refs/heads/main".to_string(),
                "mark :1".to_string(),
                "author Dev Person <dev@example.com> 1705315800 +0000".to_string(),
                "committer Dev Person <dev@example.com> 1705315800 +0000".to_string(),
                format!("data {}", hostile.len() + "\n\nSVN-Revision: 7\n".len()),
                "done".to_string()
            ]
        );
        // 顶层只有一条 commit，恶意内容整块留在 data 里。
        assert_eq!(text.matches("commit refs/").count(), 1);
        assert_eq!(
            text.matches("done").count(),
            2,
            "data 块内 1 次 + 结尾 1 次"
        );
    }

    /// 按 fast-import 的读法走一遍流：遇到 `data N` 就吞掉 N 字节，只收集顶层命令。
    fn top_level_commands(text: &str) -> Vec<String> {
        let mut commands = Vec::new();
        let mut rest = text.to_string();
        while let Some(position) = rest.find('\n') {
            let line = rest[..position].to_string();
            rest = rest[position + 1..].to_string();
            if let Some(length) = line.strip_prefix("data ") {
                let length: usize = length.parse().unwrap();
                let head: String = rest.chars().take(length + 1).collect();
                rest = rest.chars().skip(length + 1).collect();
                // 数据块自身也当一行记录，证明它被完整消费。
                commands.push(line);
                let _ = head;
                continue;
            }
            if !line.is_empty() {
                commands.push(line);
            }
        }
        commands
    }

    #[test]
    fn binary_content_uses_byte_length_not_char_count() {
        let content = vec![0u8, 0xFF, 0x00, b'a', 0x80];
        let mut stream = FastImportStream::new();
        stream
            .commit(&commit(
                1,
                vec![FileChange::Modify {
                    path: "bin/x".to_string(),
                    mode: MODE_FILE,
                    content: content.clone(),
                }],
            ))
            .unwrap();
        let bytes = stream.finish();
        let marker = b"data 5\n";
        let position = bytes
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("缺少 data 5");
        assert_eq!(
            &bytes[position + marker.len()..position + marker.len() + 5],
            &content[..]
        );
    }

    #[test]
    fn symlink_and_executable_modes_are_emitted() {
        let mut stream = FastImportStream::new();
        stream
            .commit(&commit(
                2,
                vec![
                    FileChange::Modify {
                        path: "link".to_string(),
                        mode: MODE_SYMLINK,
                        content: b"target/file".to_vec(),
                    },
                    FileChange::Modify {
                        path: "run.sh".to_string(),
                        mode: MODE_EXECUTABLE,
                        content: b"#!/bin/sh\n".to_vec(),
                    },
                ],
            ))
            .unwrap();
        let text = String::from_utf8(stream.finish()).unwrap();
        assert!(text.contains("M 120000 inline link\n"));
        assert!(text.contains("M 100755 inline run.sh\n"));
    }

    #[test]
    fn quoted_paths_for_special_names() {
        assert_eq!(path_field("plain/a.java"), "plain/a.java");
        assert_eq!(path_field("has space.txt"), "\"has space.txt\"");
        assert_eq!(path_field("#tag.txt"), "\"#tag.txt\"");
        assert_eq!(path_field("a\"b"), "\"a\\\"b\"");
        assert_eq!(path_field("x\ny"), "\"x\\ny\"");
        assert_eq!(path_field("-rf"), "\"-rf\"");
    }

    #[test]
    fn delete_and_reset_lines() {
        let mut stream = FastImportStream::new();
        stream
            .commit(&commit(
                3,
                vec![FileChange::Delete {
                    path: "old.txt".into(),
                }],
            ))
            .unwrap();
        stream.delete_reference("refs/heads/tmp");
        let text = String::from_utf8(stream.finish()).unwrap();
        assert!(text.contains("D old.txt\n"));
        assert!(text.ends_with("reset refs/heads/tmp\ndone\n"));
    }

    #[test]
    fn tag_block_is_annotated() {
        let mut stream = FastImportStream::new();
        stream
            .tag(&TagInput {
                reference: "refs/tags/v1".to_string(),
                from: "1234567890abcdef1234567890abcdef12345678".to_string(),
                tagger: identity(),
                message: "release".to_string(),
                revision: 9,
            })
            .unwrap();
        let text = String::from_utf8(stream.finish()).unwrap();
        assert!(
            text.starts_with("tag v1\nfrom 1234567890abcdef1234567890abcdef12345678\n"),
            "标签名要去掉 refs/tags/ 前缀，否则落出双重前缀：{text}"
        );
        assert!(text.contains("tagger Dev Person <dev@example.com> 1705315800 +0000\n"));
        assert!(text.contains("SVN-Revision: 9\n"));
    }

    #[test]
    fn header_uses_inline_options() {
        let mut stream = FastImportStream::new();
        stream.header("128m", 64);
        stream.commit(&commit(1, vec![])).unwrap();
        let text = String::from_utf8(stream.finish()).unwrap();
        assert!(text.starts_with("option max-mem=128m\n"));
        assert!(text.contains("option active-branches=64\n"));
    }

    #[test]
    fn rejects_identity_that_breaks_the_protocol() {
        assert!(GitIdentity::new("a<b", "x@y.com", "0 +0000").is_err());
        assert!(GitIdentity::new("a\ncommit refs/heads/x", "x@y.com", "0 +0000").is_err());
        assert!(GitIdentity::new("a", "not-an-email", "0 +0000").is_err());
        assert!(GitIdentity::new("a", "", "0 +0000").is_err());
        assert!(GitIdentity::new("a", "x@y.com", "0 +0000\nM644 inline p").is_err());
        assert!(GitIdentity::new("张三", "zhang@example.com", "0 +0800").is_ok());
    }

    #[test]
    fn trailer_is_appended_once_and_blank_message_still_valid() {
        assert_eq!(
            message_with_trailer("hello", 5),
            "hello\n\nSVN-Revision: 5\n"
        );
        // 用户信息里已有尾注时不重复。
        assert_eq!(
            message_with_trailer("hello\n\nSVN-Revision: 5", 5),
            "hello\n\nSVN-Revision: 5\n"
        );
        assert_eq!(message_with_trailer("", 5), "SVN-Revision: 5\n");
        assert_eq!(message_with_trailer("a\n\n", 5), "a\n\nSVN-Revision: 5\n");
    }

    #[test]
    fn converts_svn_dates_to_git_timestamps() {
        let (epoch, zone) = svn_timestamp("2024-01-15T10:30:00Z");
        assert_eq!(zone, "+0000");
        assert_eq!(epoch, 1_705_314_600);

        let (epoch, zone) = svn_timestamp("2024-01-15T10:30:00.123456Z");
        assert_eq!((epoch, zone.as_str()), (1_705_314_600, "+0000"));

        // 半时区偏移要写成 ±HHMM。
        let (epoch, zone) = svn_timestamp("2024-01-15T10:30:00+0530");
        assert_eq!(zone, "+0530");
        assert_eq!(epoch, 1_705_314_600 - 5 * 3600 - 30 * 60);

        let (_, zone) = svn_timestamp("2024-01-15T10:30:00-0800");
        assert_eq!(zone, "-0800");

        // 只给日期（旧 fixture 形状）落到 UTC 零点，不报错。
        let (epoch, zone) = svn_timestamp("2024-01-15");
        assert_eq!(epoch, 1_705_276_800);
        assert_eq!(zone, "+0000");

        // 完全解析不出来时退回 epoch 0，让迁移继续而不是中断。
        let (epoch, zone) = svn_timestamp("garbage");
        assert_eq!((epoch, zone), (0, "+0000".to_string()));
    }
}
