//! Detection of SVN authentication and TLS/certificate failures.
//!
//! SVN reports these as English diagnostics on stderr. The GUI uses the parsed
//! origin to ask for credentials or a one-time security exception, never
//! guessing from arbitrary errors.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnectionKind {
    Auth,
    Tls,
    Certificate,
}

impl ConnectionKind {
    pub fn is_auth(self) -> bool {
        matches!(self, Self::Auth)
    }
}

#[derive(Clone, Debug)]
pub struct ConnectionPrompt {
    pub kind: ConnectionKind,
    pub server: String,
    pub suggested_username: String,
    pub legacy_tls: bool,
    pub trust_certificate: bool,
    pub remember: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetryAction {
    Refresh,
    Log,
    Incoming,
    Update,
    Checkout,
    Commit,
    BrowseRemote,
    Diff(String),
    Blame(String),
}

/// Parses an SVN failure into `(kind, origin, username)`.
///
/// Only HTTP(S) origins are accepted because credentials and TLS exceptions are
/// scoped to those transports.
pub fn parse_connection_failure(message: &str) -> Option<(ConnectionKind, String, String)> {
    let kind = if message.contains("E230001") {
        ConnectionKind::Certificate
    } else if message.contains("E120171") {
        ConnectionKind::Tls
    } else if message.contains("E215004") || message.contains("E170001") {
        ConnectionKind::Auth
    } else {
        return None;
    };
    let url = extract_http_url(message)?;
    let (origin, username) = split_origin(&url)?;
    Some((kind, origin, username))
}

fn extract_http_url(message: &str) -> Option<String> {
    let lower = message.to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        let mut offset = 0;
        while let Some(found) = lower[offset..].find(scheme) {
            let start = offset + found;
            let rest = &message[start..];
            let end = rest
                .find(|c: char| {
                    c == '\'' || c == '"' || c == '`' || c.is_whitespace() || c == '>' || c == ')'
                })
                .unwrap_or(rest.len());
            let candidate = rest[..end].trim_end_matches(['.', ',', ';', ':']);
            if candidate.len() > scheme.len() + 1 {
                return Some(candidate.to_string());
            }
            offset = start + scheme.len();
        }
    }
    None
}

fn split_origin(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let (userinfo, host) = match authority.rsplit_once('@') {
        Some((userinfo, host)) => (Some(userinfo), host),
        None => (None, authority),
    };
    if host.is_empty() {
        return None;
    }
    let username = userinfo
        .map(|userinfo| userinfo.split(':').next().unwrap_or(userinfo))
        .unwrap_or_default()
        .to_string();
    Some((format!("{scheme}://{host}"), username))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_authentication_failures_with_origin_and_username() {
        let message = "svn: E170001: Unable to connect to a repository at URL 'https://user@example.com:8443/svn/repo'\nsvn: E215004: No more credentials or we tried too many times.";
        let (kind, origin, username) = parse_connection_failure(message).unwrap();
        assert_eq!(kind, ConnectionKind::Auth);
        assert_eq!(origin, "https://example.com:8443");
        assert_eq!(username, "user");
    }

    #[test]
    fn distinguishes_tls_and_certificate_failures() {
        let tls = "svn: E120171: Error running context: SSL handshake failed for URL 'https://legacy.example.com/repo'";
        assert_eq!(
            parse_connection_failure(tls).unwrap().0,
            ConnectionKind::Tls
        );
        let certificate = "svn: E230001: Server SSL certificate verification failed: certificate issued for a different hostname, issuer is not trusted | URL 'https://self.example.com/repo'";
        assert_eq!(
            parse_connection_failure(certificate).unwrap().0,
            ConnectionKind::Certificate
        );
    }

    #[test]
    fn ignores_non_http_and_unrelated_errors() {
        assert!(parse_connection_failure("svn: E170001: Authorization failed").is_none());
        assert!(parse_connection_failure(
            "svn: E170001: URL 'svn://example.com/repo' authorization failed"
        )
        .is_none());
        assert!(parse_connection_failure("svn: E155007: not a working copy").is_none());
    }
}
