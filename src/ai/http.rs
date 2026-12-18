//! Where Nimbra will send a request, and the HTTP agent it sends it with.
//!
//! The rule: HTTPS to anywhere the user names; plain HTTP only to this machine (Ollama, LM
//! Studio, llama.cpp and Jan listen on localhost without TLS). No redirects, so an endpoint
//! can't hand the request, with its key, to another host. The engine's agent is HTTPS-only,
//! so this one is the AI's own, with the engine's TLS for what it does over HTTPS.

use std::net::IpAddr;
use std::time::Duration;

use url::{Host, Url};

use super::model::AiError;

/// Gives up connecting after this long.
const CONNECT: Duration = Duration::from_secs(10);
/// Gives up when nothing arrives for this long. A local model loading into memory can
/// take a while before its first token.
const QUIET: Duration = Duration::from_secs(120);

/// Whether an endpoint is on this machine: `localhost` or a loopback address. Not other
/// `*.localhost` names: those go to the system's resolver, and some pass them on to the
/// network's, so on a hostile network one could reach another host in the clear.
pub fn is_local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(d)) => d.trim_end_matches('.').eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
        Some(Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
        None => false,
    }
}

/// The endpoint the user typed, checked: `https://` anywhere, `http://` only on this
/// machine, no credentials in it, no query or fragment. A trailing slash is dropped.
pub fn endpoint(text: &str) -> Result<Url, AiError> {
    let url = Url::parse(text.trim()).map_err(|_| AiError::BadEndpoint)?;
    let allowed = match url.scheme() {
        "https" => true,
        "http" => is_local(&url),
        _ => false,
    };
    if !allowed
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(AiError::BadEndpoint);
    }
    let mut url = url;
    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(&path);
    Ok(url)
}

/// `base` with `tail` appended to its path (`https://host/v1` + `chat/completions`).
pub fn join(base: &Url, tail: &str) -> Url {
    let mut url = base.clone();
    let path = format!("{}/{}", base.path().trim_end_matches('/'), tail);
    url.set_path(&path);
    url
}

/// The AI's agent: the engine's TLS for HTTPS (`crate::http`), plain HTTP allowed (only
/// ever to this machine, `endpoint`), no redirect followed, and an error status as an error.
pub fn agent() -> ureq::Agent {
    crate::http::agent(
        crate::http::settings()
            .max_redirects(0)
            .timeout_connect(Some(CONNECT))
            .timeout_recv_response(Some(QUIET))
            .timeout_recv_body(Some(QUIET))
            .timeout_send_body(Some(QUIET))
            .user_agent(concat!("Nimbra/", env!("CARGO_PKG_VERSION")))
            .build(),
    )
}

/// A failed call as an `AiError`: the status when the provider answered, or why it didn't.
pub fn failed(error: ureq::Error) -> AiError {
    match error {
        ureq::Error::StatusCode(status) => AiError::from_status(status),
        ureq::Error::Timeout(_) => AiError::TimedOut,
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => AiError::TimedOut,
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => AiError::BadEndpoint,
        _ => AiError::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_call_says_what_went_wrong() {
        assert_eq!(failed(ureq::Error::StatusCode(401)), AiError::Unauthorized);
        assert_eq!(failed(ureq::Error::StatusCode(404)), AiError::NoSuchModel);
        let global = ureq::Error::Timeout(ureq::Timeout::Global);
        assert_eq!(failed(global), AiError::TimedOut);
        let slow = std::io::Error::from(std::io::ErrorKind::TimedOut);
        assert_eq!(failed(ureq::Error::Io(slow)), AiError::TimedOut);
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert_eq!(failed(ureq::Error::Io(refused)), AiError::Unreachable);
        let bad = ureq::Error::BadUri("no host".into());
        assert_eq!(failed(bad), AiError::BadEndpoint);
        assert_eq!(failed(ureq::Error::HostNotFound), AiError::Unreachable);
    }

    #[test]
    fn https_anywhere() {
        assert!(endpoint("https://api.anthropic.com").is_ok());
        assert!(endpoint("https://openrouter.ai/api/v1/").is_ok());
    }

    #[test]
    fn plain_http_only_on_this_machine() {
        assert!(endpoint("http://localhost:11434/v1").is_ok());
        assert!(endpoint("http://127.0.0.1:1234/v1").is_ok());
        assert!(endpoint("http://[::1]:8080").is_ok());
        assert!(endpoint("http://LOCALHOST.:11434").is_ok());
        assert!(endpoint("http://127.0.0.2:11434").is_ok());
        // Resolved by the network's DNS on some systems.
        assert_eq!(
            endpoint("http://ollama.localhost:11434"),
            Err(AiError::BadEndpoint)
        );
        assert_eq!(
            endpoint("http://192.168.1.20:11434/v1"),
            Err(AiError::BadEndpoint)
        );
        assert_eq!(endpoint("http://example.com/v1"), Err(AiError::BadEndpoint));
        // Looks local, isn't.
        assert_eq!(
            endpoint("http://localhost.example.com/v1"),
            Err(AiError::BadEndpoint)
        );
        assert_eq!(
            endpoint("http://127.0.0.1.nip.io/v1"),
            Err(AiError::BadEndpoint)
        );
    }

    #[test]
    fn refuses_other_schemes_and_credentials() {
        assert_eq!(endpoint("file:///etc/passwd"), Err(AiError::BadEndpoint));
        assert_eq!(endpoint("ftp://localhost"), Err(AiError::BadEndpoint));
        assert_eq!(
            endpoint("https://user:pw@api.example.com"),
            Err(AiError::BadEndpoint)
        );
        assert_eq!(
            endpoint("https://api.example.com/v1?key=1"),
            Err(AiError::BadEndpoint)
        );
        assert_eq!(endpoint("not a url"), Err(AiError::BadEndpoint));
    }

    #[test]
    fn joins_paths() {
        let base = endpoint("http://localhost:11434/v1/").unwrap();
        assert_eq!(
            join(&base, "chat/completions").as_str(),
            "http://localhost:11434/v1/chat/completions"
        );
        let root = endpoint("https://api.anthropic.com").unwrap();
        assert_eq!(
            join(&root, "v1/messages").as_str(),
            "https://api.anthropic.com/v1/messages"
        );
    }
}
