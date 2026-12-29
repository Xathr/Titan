//! Saying in the console when a newer Titan release is out.
//!
//! A build of exactly a release (a download from the Releases page, or one
//! built from the source at a release's tag) knows its name; others, newer
//! than the last release, skip the check. The question goes to Titan's website with a
//! plain user agent and nothing about the server, on a thread of its own, so
//! a slow or missing answer never holds the server up.

/// The release this build is, if it is exactly one (see `build_version.rs`).
pub const RELEASE: Option<&str> = option_env!("TITAN_RELEASE_TAG");
/// The version shown: the release, or the newest one with `+dev` and the commit.
pub const VERSION: &str = env!("TITAN_VERSION");

/// This build's version, as it is shown.
pub fn version() -> &'static str {
    VERSION
}

/// The list of releases the website keeps (the newest first).
const LATEST: &str = "https://thetitanproject.dev/data/releases.json";
pub const PAGE: &str = "https://thetitanproject.dev/titan/download/";

/// The newest release's name, from the website's answer, if it is not this one.
pub fn newer(answer: &str, own: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(answer).ok()?;
    // The newest first; one that is only a preview is passed over if a finished one is there.
    let all = value.get("releases")?.as_array()?;
    let latest = all.iter().find(|r| r["prerelease"] != true).or(all.first())?.get("tag")?.as_str()?;
    (latest != own && !latest.is_empty()).then(|| latest.to_owned())
}

/// The newer release there is, once it has been found.
static NEWER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn found() -> Option<&'static str> {
    NEWER.get().map(String::as_str)
}

/// Asks, in the background, and says so if there is a newer release.
pub fn check(enabled: bool) {
    let (true, Some(own)) = (enabled, RELEASE) else { return };
    #[cfg(feature = "online")]
    std::thread::Builder::new()
        .name("update-check".into())
        .spawn(move || {
            let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).user_agent("Titan").build();
            let Ok(reply) = agent.get(LATEST).set("Accept", "application/json").call() else { return };
            let mut body = String::new();
            if std::io::Read::read_to_string(&mut std::io::Read::take(reply.into_reader(), 1 << 20), &mut body).is_err() {
                return;
            }
            if let Some(latest) = newer(&body, own) {
                tracing::info!("A newer Titan is out: {latest} (this is {own}). Get it at {PAGE}");
                let _ = NEWER.set(latest);
            }
        })
        .ok();
    #[cfg(not(feature = "online"))]
    let _ = own;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_different_latest_release_is_newer() {
        let answer = r#"{"releases":[{"tag":"v0.0.4-12.26","prerelease":true},{"tag":"v0.0.3-12.26","name":"Titan","prerelease":false},{"tag":"v0.0.2-12.26","prerelease":false}]}"#;
        assert_eq!(newer(answer, "v0.0.2-12.26").as_deref(), Some("v0.0.3-12.26"), "a preview is passed over");
        assert_eq!(newer(answer, "v0.0.3-12.26"), None);
        assert_eq!(newer(r#"{"releases":[{"tag":"v2","prerelease":true}]}"#, "v1").as_deref(), Some("v2"), "unless there is nothing else");
        assert_eq!(newer(r#"{"releases":[]}"#, "v1"), None);
        assert_eq!(newer("not json", "v1"), None);
    }
}
