// Shared by the server's and the proxy's build scripts: works out which
// release a build is, so it can be shown under the logo and checked for
// updates.
//
// - The release workflow sets TITAN_RELEASE to the release's tag.
// - Otherwise git says: a build of the commit a release was tagged on is that
//   release; a build of any other commit is the newest release with "+dev"
//   and the commit after it. A release is tagged on main, so a clone that only
//   pulls dev may lack its tag: `latest_release.txt` names the newest one, and is
//   believed where git does not know that tag. (Change it with each release.)
// - Without git (source from a zip), the crate's own version is shown.
//
// Sets TITAN_VERSION (shown) and, only for a build of exactly a release,
// TITAN_RELEASE_TAG (used to ask whether a newer one is out).

const LATEST_RELEASE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../titan-server/latest_release.txt"));

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}

fn release_version() {
    println!("cargo:rerun-if-env-changed=TITAN_RELEASE");
    println!("cargo:rerun-if-changed=../titan-server/latest_release.txt");
    if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        // Built again when the commit or the tags change.
        println!("cargo:rerun-if-changed={dir}/HEAD");
        println!("cargo:rerun-if-changed={dir}/packed-refs");
        println!("cargo:rerun-if-changed={dir}/refs/tags");
        if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
            println!("cargo:rerun-if-changed={dir}/{branch}");
        }
    }
    let (shown, exact) = match std::env::var("TITAN_RELEASE").ok().filter(|t| !t.is_empty()) {
        Some(tag) => (tag.clone(), Some(tag)),
        None => match git(&["describe", "--tags", "--exact-match", "--match", "v*", "HEAD"]) {
            Some(tag) => (tag.clone(), Some(tag)),
            None => {
                let tags = git(&["tag", "--list", "v*", "--sort=-creatordate"]).unwrap_or_default();
                let newest = if tags.lines().any(|t| t == LATEST_RELEASE.trim()) { tags.lines().next().map(str::to_owned) } else { Some(LATEST_RELEASE.trim().to_owned()) };
                let commit = git(&["rev-parse", "--short", "HEAD"]);
                match (newest, commit) {
                    (Some(tag), Some(commit)) => (format!("{tag}+dev ({commit})"), None),
                    (None, Some(commit)) => (format!("{} ({commit})", std::env::var("CARGO_PKG_VERSION").unwrap_or_default()), None),
                    _ => (std::env::var("CARGO_PKG_VERSION").unwrap_or_default(), None),
                }
            }
        },
    };
    println!("cargo:rustc-env=TITAN_VERSION={shown}");
    if let Some(tag) = exact {
        println!("cargo:rustc-env=TITAN_RELEASE_TAG={tag}");
    }
}
