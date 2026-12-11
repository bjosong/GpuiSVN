//! Git 侧能力：运行时探测与 `git fast-import` 批处理。
//!
//! 目前只服务 SVN→Git 迁移，不提供 commit/push 等日常 Git 操作，因此这里不引入
//! 凭据、代理与 TLS 处理：写入目标是本地新目录，不触碰远端。

mod executor;

pub use executor::{
    configure_git_executable, current_git_executable, execute_git, init_repository, list_refs,
    parse_show_ref, rev_messages, tip_message, FastImport, GitError, GitRuntimeInfo,
    GIT_BATCH_TIMEOUT, GIT_TIMEOUT,
};
