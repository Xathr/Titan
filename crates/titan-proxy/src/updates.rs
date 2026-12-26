//! Saying in the console when a newer release is out.
//!
//! A build of exactly a release (a download, or one built from the source at
//! a release's tag) knows its name; others, newer than the last release, skip the
//! check. The question goes to Titan's website with a plain user agent
//! and nothing about the proxy, on a thread of its own.

/// The release this build is, if it is exactly one (see `build_version.rs`).
pub const RELEASE: Option<&str> = option_env!("TITAN_RELEASE_TAG");
/// The version shown: the release, or the newest one with `+dev` and the commit.
pub const VERSION: &str = env!("TITAN_VERSION");

/// The list of releases the website keeps (the newest first).
const LATEST: &str = "https://thetitanproject.dev/data/releases.json";
const PAGE: &str = "https://thetitanproject.dev/titan/download/";

/// The newest release's name, from the website's answer, if it is not this one.
fn newer(answer: &str, own: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(answer).ok()?;
    // The newest first; one that is only a preview is passed over if a finished one is there.
    let all = value.get("releases")?.as_array()?;
    let latest = all.iter().find(|r| r["prerelease"] != true).or(all.first())?.get("tag")?.as_str()?;
    (latest != own && !latest.is_empty()).then(|| latest.to_owned())
}

/// Asks, in the background, and says so if there is a newer release.
pub fn check(enabled: bool) {
    let (true, Some(own)) = (enabled, RELEASE) else { return };
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).user_agent("Titan").build();
        let Ok(reply) = agent.get(LATEST).set("Accept", "application/json").call() else { return };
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
        assert_eq!(newer(r#"{"releases":[{"tag":"v2","prerelease":false}]}"#, "v1").as_deref(), Some("v2"));
        assert_eq!(newer(r#"{"releases":[{"tag":"v1","prerelease":false}]}"#, "v1"), None);
        assert_eq!(newer("{}", "v1"), None);
    }
}
