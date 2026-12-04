//! OS secret store backed SVN credentials.
//!
//! Passwords live in the platform secret store — macOS Keychain, Windows
//! Credential Manager or the Linux Secret Service API (GNOME Keyring / KWallet
//! over D-Bus). Nothing else is written to disk: the app data directory only
//! holds a plain index of `server|account` pairs so the UI can list and forget
//! saved credentials without enumerating the secret store.
//!
//! The in-memory table in [`super::executor`] stays the source of truth for a
//! running session; this module only mirrors accepted credentials into the OS
//! store and refills the table on startup.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use super::executor::{self, SvnError};

/// Keyring "service" name shared by every credential we save.
const SERVICE: &str = "GpuiSVN";
const INDEX_FILE: &str = "credentials.json";
/// 网络代理密码使用独立的账号前缀，不进入 SVN 凭据索引。
const PROXY_ACCOUNT_PREFIX: &str = "network-proxy";

/// Platforms whose secret store we can talk to.
const SUPPORTED: bool = cfg!(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
));

/// One saved credential: which server the password belongs to and for whom.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCredential {
    pub server: String,
    pub username: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    saved: Vec<SavedCredential>,
}

#[derive(Default)]
struct Store {
    path: Option<PathBuf>,
    saved: Vec<SavedCredential>,
    initialized: bool,
}

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(Store::default()))
}

fn lock_error() -> SvnError {
    SvnError::CommandFailed("Credential index lock unavailable".into())
}

/// Keyring account name; the service name alone is too coarse because several
/// servers and users can share one machine.
fn account_name(record: &SavedCredential) -> String {
    format!("{}|{}", record.server, record.username)
}

fn record_for(server: &str, username: &str) -> Result<SavedCredential, SvnError> {
    let server = executor::credential_origin(server)
        .ok_or_else(|| SvnError::InvalidArguments("Invalid server URL".into()))?;
    let username = username.trim();
    if username.is_empty() {
        return Err(SvnError::InvalidArguments("Invalid SVN credentials".into()));
    }
    Ok(SavedCredential {
        server,
        username: username.to_string(),
    })
}

// --- OS secret store -------------------------------------------------------

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn secret_set(record: &SavedCredential, password: &str) -> Result<(), SvnError> {
    secret_set_account(&account_name(record), password)
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn secret_set_account(account: &str, password: &str) -> Result<(), SvnError> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|error| SvnError::CommandFailed(format!("Secret store unavailable: {error}")))?;
    entry.set_password(password).map_err(|error| {
        SvnError::CommandFailed(format!("Could not save password to secret store: {error}"))
    })
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn secret_get(record: &SavedCredential) -> Result<String, SvnError> {
    secret_get_account(&account_name(record))
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn secret_get_account(account: &str) -> Result<String, SvnError> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|error| SvnError::CommandFailed(format!("Secret store unavailable: {error}")))?;
    entry.get_password().map_err(|error| match error {
        keyring::Error::NoEntry => {
            SvnError::CommandFailed("Password missing from secret store".into())
        }
        other => SvnError::CommandFailed(format!("Could not read password: {other}")),
    })
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn secret_delete(record: &SavedCredential) -> Result<(), SvnError> {
    secret_delete_account(&account_name(record))
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn secret_delete_account(account: &str) -> Result<(), SvnError> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|error| SvnError::CommandFailed(format!("Secret store unavailable: {error}")))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(SvnError::CommandFailed(format!(
            "Could not delete password: {error}"
        ))),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn secret_set(_record: &SavedCredential, _password: &str) -> Result<(), SvnError> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn secret_set_account(_account: &str, _password: &str) -> Result<(), SvnError> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn secret_get(_record: &SavedCredential) -> Result<String, SvnError> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn secret_get_account(_account: &str) -> Result<String, SvnError> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn secret_delete(_record: &SavedCredential) -> Result<(), SvnError> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn secret_delete_account(_account: &str) -> Result<(), SvnError> {
    Err(unsupported())
}

// --- 网络代理密码 ----------------------------------------------------------
//
// 代理密码同样写入系统机密存储，但使用独立账号名，不进入 SVN 凭据索引，
// 因此不会出现在设置页的“已保存的凭据”列表中。

fn proxy_account(host: &str, port: u16, username: &str) -> Result<String, SvnError> {
    let host = host.trim();
    let username = username.trim();
    if host.is_empty()
        || username.is_empty()
        || host.contains(['|', '\r', '\n'])
        || username.contains(['|', '\r', '\n'])
    {
        return Err(SvnError::InvalidArguments(
            "Invalid proxy credentials".into(),
        ));
    }
    Ok(format!("{PROXY_ACCOUNT_PREFIX}|{host}:{port}|{username}"))
}

/// 保存代理密码；`port` 为 `None` 时以 0 作为账号标识。
pub fn remember_proxy_password(
    host: &str,
    port: Option<u16>,
    username: &str,
    password: &str,
) -> Result<(), SvnError> {
    let account = proxy_account(host, port.unwrap_or(0), username)?;
    secret_set_account(&account, password)
}

/// 读取已保存的代理密码；不存在时返回错误。
pub fn proxy_password(host: &str, port: Option<u16>, username: &str) -> Result<String, SvnError> {
    let account = proxy_account(host, port.unwrap_or(0), username)?;
    secret_get_account(&account)
}

/// 删除已保存的代理密码。
pub fn forget_proxy_password(
    host: &str,
    port: Option<u16>,
    username: &str,
) -> Result<(), SvnError> {
    let account = proxy_account(host, port.unwrap_or(0), username)?;
    secret_delete_account(&account)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn unsupported() -> SvnError {
    SvnError::InvalidArguments("No OS secret store on this platform".into())
}

// --- public API ------------------------------------------------------------

/// True when the running platform has a secret store we can persist to.
pub fn is_supported() -> bool {
    SUPPORTED
}

/// Loads the on-disk index and refills the in-memory table from the secret
/// store. Safe to call repeatedly; only the first call touches disk.
pub fn init(dir: &Path) -> Result<(), SvnError> {
    if store().lock().map_err(|_| lock_error())?.initialized {
        return Ok(());
    }
    let path = dir.join(INDEX_FILE);
    let index: Index = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    {
        let mut state = store().lock().map_err(|_| lock_error())?;
        if state.initialized {
            return Ok(());
        }
        state.path = Some(path);
        state.saved = index.saved;
        state.initialized = true;
    }
    restore_into_memory();
    Ok(())
}

/// Saved `server`/`username` pairs, newest last.
pub fn saved() -> Vec<SavedCredential> {
    store()
        .lock()
        .map(|state| state.saved.clone())
        .unwrap_or_default()
}

/// Reads every saved password out of the secret store into the session table.
/// Entries that cannot be read (locked keychain, revoked item) are skipped.
pub fn restore_into_memory() -> usize {
    let mut restored = 0;
    for record in saved() {
        let Ok(password) = secret_get(&record) else {
            continue;
        };
        if executor::configure_credentials(&record.server, record.username.clone(), password)
            .is_ok()
        {
            restored += 1;
        }
    }
    restored
}

/// Saves `password` to the OS secret store and registers it for this session.
pub fn remember(server: &str, username: &str, password: &str) -> Result<(), SvnError> {
    let record = record_for(server, username)?;
    // Memory first: this session keeps working even if the store is locked.
    executor::configure_credentials(
        &record.server,
        record.username.clone(),
        password.to_string(),
    )?;
    secret_set(&record, password)?;
    upsert(&record)?;
    Ok(())
}

/// Forgets one saved credential, in the secret store, on disk and in memory.
pub fn forget(server: &str, username: &str) -> Result<(), SvnError> {
    let record = record_for(server, username)?;
    forget_record(&record)
}

/// Forgets a credential previously returned by [`saved`].
pub fn forget_record(record: &SavedCredential) -> Result<(), SvnError> {
    executor::drop_credentials(&record.server, &record.username);
    let removed = {
        let mut state = store().lock().map_err(|_| lock_error())?;
        let before = state.saved.len();
        state.saved.retain(|entry| entry != record);
        let removed = before != state.saved.len();
        drop(state);
        if removed {
            persist()?;
        }
        removed
    };
    match secret_delete(record) {
        Ok(()) => Ok(()),
        Err(error) if !removed => Err(error),
        Err(_) => Ok(()),
    }
}

fn upsert(record: &SavedCredential) -> Result<(), SvnError> {
    {
        let mut state = store().lock().map_err(|_| lock_error())?;
        state.saved.retain(|entry| entry != record);
        state.saved.push(record.clone());
    }
    persist()
}

/// Writes the index. Only `server`/`username` pairs are stored; passwords never
/// leave the OS secret store.
fn persist() -> Result<(), SvnError> {
    let (path, index) = {
        let state = store().lock().map_err(|_| lock_error())?;
        let Some(path) = state.path.clone() else {
            return Ok(());
        };
        (
            path,
            Index {
                saved: state.saved.clone(),
            },
        )
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            SvnError::CommandFailed(format!("Could not create app data dir: {error}"))
        })?;
    }
    let bytes = serde_json::to_vec_pretty(&index).map_err(|error| {
        SvnError::CommandFailed(format!("Could not encode credential index: {error}"))
    })?;
    std::fs::write(&path, bytes).map_err(|error| {
        SvnError::CommandFailed(format!("Could not write credential index: {error}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_name_is_unique_per_server_and_user() {
        let a = SavedCredential {
            server: "https://example.com".into(),
            username: "alice".into(),
        };
        let b = SavedCredential {
            server: "https://example.com".into(),
            username: "bob".into(),
        };
        let c = SavedCredential {
            server: "https://other.example.com".into(),
            username: "alice".into(),
        };
        assert_eq!(account_name(&a), "https://example.com|alice");
        assert_ne!(account_name(&a), account_name(&b));
        assert_ne!(account_name(&a), account_name(&c));
    }

    #[test]
    fn record_normalizes_origin_and_rejects_bad_input() {
        let record = record_for("https://example.com/svn/repo", " alice ").expect("valid record");
        assert_eq!(record.server, "https://example.com");
        assert_eq!(record.username, "alice");
        assert!(record_for("ftp://example.com", "alice").is_err());
        assert!(record_for("https://example.com", "  ").is_err());
    }

    #[test]
    fn index_round_trips_through_json() {
        let index = Index {
            saved: vec![SavedCredential {
                server: "https://example.com:8443".into(),
                username: "alice".into(),
            }],
        };
        let bytes = serde_json::to_vec(&index).expect("encode");
        let decoded: Index = serde_json::from_slice(&bytes).expect("decode");
        assert_eq!(decoded.saved, index.saved);
    }

    #[test]
    #[ignore = "writes to the real OS secret store"]
    fn secret_store_round_trip() {
        if !is_supported() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("gpuisvn-keychain-{}", std::process::id()));
        init(&dir).expect("init");
        let server = format!("https://keychain-smoke-{}.example.com", std::process::id());
        remember(&server, "alice", "s3cr3t").expect("remember");
        assert!(saved()
            .iter()
            .any(|record| record.server == server && record.username == "alice"));
        assert_eq!(restore_into_memory(), 1);
        forget(&server, "alice").expect("forget");
        assert!(!saved().iter().any(|record| record.server == server));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
