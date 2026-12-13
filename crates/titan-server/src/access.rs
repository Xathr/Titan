//! Who may join: `whitelist.txt` (when `whitelist = true`) and `banned.txt`.
//!
//! Both are plain text, one player name per line, case does not matter, and
//! lines starting with `#` are notes. They are read when the server starts.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub struct Access {
    whitelist_on: bool,
    allowed: HashSet<String>,
    banned: HashSet<String>,
}

static ACTIVE: OnceLock<Access> = OnceLock::new();

fn names(text: &str) -> HashSet<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_lowercase).collect()
}

fn read_or_create(path: &Path, header: &str) -> Result<String, String> {
    if !path.exists() {
        std::fs::write(path, header).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    }
    std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))
}

impl Access {
    pub fn parse(whitelist_on: bool, allowed: &str, banned: &str) -> Self {
        Self { whitelist_on, allowed: names(allowed), banned: names(banned) }
    }

    /// `None` when the player may join, otherwise the reason they may not.
    pub fn refusal(&self, name: &str) -> Option<String> {
        let key = name.to_lowercase();
        if self.banned.contains(&key) {
            return Some(crate::lang::tr("banned"));
        }
        if self.whitelist_on && !self.allowed.contains(&key) {
            return Some(crate::lang::tr("not_whitelisted"));
        }
        None
    }
}

/// Reads (and on first run creates) the two lists next to `titan.toml`.
pub fn load(whitelist_on: bool) -> Result<(), String> {
    let allowed = read_or_create(Path::new("whitelist.txt"), "# Players allowed to join when `whitelist = true` in titan.toml.\n# One name per line. Restart the server after editing.\n")?;
    let banned = read_or_create(Path::new("banned.txt"), "# Players who may not join. One name per line. Restart the server after editing.\n")?;
    let _ = ACTIVE.set(Access::parse(whitelist_on, &allowed, &banned));
    Ok(())
}

pub fn refusal(name: &str) -> Option<String> {
    ACTIVE.get().and_then(|a| a.refusal(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bans_and_whitelist_ignore_case_and_notes() {
        let a = Access::parse(true, "# friends\nAmy\n\nzed", "Griefer");
        assert!(a.refusal("AMY").is_none() && a.refusal("Zed").is_none());
        assert!(a.refusal("Bob").is_some());
        assert!(a.refusal("griefer").is_some());
        let open = Access::parse(false, "", "x");
        assert!(open.refusal("Anyone").is_none() && open.refusal("X").is_some());
    }
}
