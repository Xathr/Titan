//! Saying in the console when a newer release is out.
//!
//! A build of exactly a release (a download, or one built from the source at
//! a release's tag) knows its name; others, newer than the last release, skip the
//! check. The question goes to GitHub's public API with a plain user agent
//! and nothing about the proxy, on a thread of its own.

/// The release this build is, if it is exactly one (see `build_version.rs`).
pub const RELEASE: Option<&str> = option_env!("TITAN_RELEASE_TAG");
/// The version shown: the release, or the newest one with `+dev` and the commit.
pub const VERSION: &str = env!("TITAN_VERSION");

const LATEST: &str = "https://api.github.com/repos/Xathr/Titan/releases/latest";
const PAGE: &str = "https://github.com/Xathr/Titan/releases/latest";

/// The newest release's name, from GitHub's answer, if it is not this one.
fn newer(answer: &str, own: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(answer).ok()?;
    let latest = value.get("tag_name")?.as_str()?;
    (latest != own && !latest.is_empty()).then(|| latest.to_owned())
}

/// Asks, in the background, and says so if there is a newer release.
pub fn check(enabled: bool) {
    let (true, Some(own)) = (enabled, RELEASE) else { return };
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).user_agent("Titan").build();
        let Ok(reply) = agent.get(LATEST).set("Accept", "application/vnd.github+json").call() else { return };
        let mut body = String::new();
        if std::io::Read::read_to_string(&mut std::io::Read::take(reply.into_reader(), 1 << 20), &mut body).is_err() {
            return;
        }
        if let Some(latest) = newer(&body, own) {
            crate::info!("A newer Titan Proxy is out: §a{latest}§r (this is {own}). Get it at {PAGE}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_different_latest_release_is_newer() {
        assert_eq!(newer(r#"{"tag_name":"v2"}"#, "v1").as_deref(), Some("v2"));
        assert_eq!(newer(r#"{"tag_name":"v1"}"#, "v1"), None);
        assert_eq!(newer("{}", "v1"), None);
    }
}
