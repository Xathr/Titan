//! Who may join the network: `banned.txt` and `whitelist.txt`, beside the
//! settings file.
//!
//! Each is plain text with one entry on a line; lines starting with `#` are
//! notes. An entry is a player's name or UUID, and in `banned.txt` it may also
//! be an address, and may be followed by the reason. They are read when the
//! proxy starts and by `reload`; the console commands that change them write
//! them back straight away. Being checked here, once, they cover every server
//! behind the proxy.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use uuid::Uuid;

const BANNED: &str = "banned.txt";
const WHITELIST: &str = "whitelist.txt";
const BANNED_HEAD: &str = "# Players who may not join any server behind the proxy. One on a line: a name, a UUID or an\n# address, then (if you like) the reason, which the player is shown.\n# \"ban <name> [reason]\" and \"unban <name>\" in the proxy's console change this file for you.\n";
const WHITELIST_HEAD: &str = "# Players allowed to join while the whitelist is on (`whitelist = true` in titan-proxy.toml,\n# or \"whitelist on\" in the console). One name or UUID on a line. Admins may always join.\n# \"whitelist add <name>\" and \"whitelist remove <name>\" change this file for you.\n";

/// Entries by lower-case key: how each was written, and what followed it.
type Entries = BTreeMap<String, (String, String)>;

#[derive(Debug, Default)]
pub struct Access {
    /// Where the files are; `None` for lists that only live in memory (tests).
    dir: Option<PathBuf>,
    banned: Entries,
    allowed: Entries,
}

fn entries(text: &str) -> Entries {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|line| {
            let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            (key.to_lowercase(), (key.to_owned(), rest.trim().to_owned()))
        })
        .collect()
}

fn read_or_create(path: &Path, head: &str) -> Result<String, String> {
    if !path.exists() {
        std::fs::write(path, head).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    }
    std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))
}

impl Access {
    /// Reads both files from `dir`, making them with their notes if they are not there.
    pub fn load(dir: &Path) -> Result<Self, String> {
        Ok(Self { dir: Some(dir.to_owned()), banned: entries(&read_or_create(&dir.join(BANNED), BANNED_HEAD)?), allowed: entries(&read_or_create(&dir.join(WHITELIST), WHITELIST_HEAD)?) })
    }

    fn save(&self, file: &str, head: &str, list: &Entries) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let mut text = head.to_owned();
        for (shown, rest) in list.values() {
            text.push_str(shown);
            if !rest.is_empty() {
                text.push(' ');
                text.push_str(rest);
            }
            text.push('\n');
        }
        let path = dir.join(file);
        std::fs::write(&path, text).map_err(|e| format!("could not write {}: {e}", path.display()))
    }

    fn find<'a>(list: &'a Entries, name: &str, uuid: Uuid, ip: Option<IpAddr>) -> Option<&'a (String, String)> {
        list.get(&name.to_lowercase())
            .or_else(|| list.get(&uuid.to_string()))
            .or_else(|| list.get(&uuid.simple().to_string()))
            .or_else(|| ip.and_then(|ip| list.get(&ip.to_string())))
    }

    /// The reason a banned player is given; `None` if they are not banned.
    pub fn ban_of(&self, name: &str, uuid: Uuid, ip: IpAddr) -> Option<String> {
        Self::find(&self.banned, name, uuid, Some(ip)).map(|(_, reason)| reason.clone())
    }

    pub fn is_whitelisted(&self, name: &str, uuid: Uuid) -> bool {
        Self::find(&self.allowed, name, uuid, None).is_some()
    }

    /// Bans a name, UUID or address. False if it was banned already (the reason is updated).
    pub fn ban(&mut self, who: &str, reason: &str) -> Result<bool, String> {
        let new = self.banned.insert(who.to_lowercase(), (who.to_owned(), reason.to_owned())).is_none();
        self.save(BANNED, BANNED_HEAD, &self.banned)?;
        Ok(new)
    }

    /// False if there was no such ban.
    pub fn unban(&mut self, who: &str) -> Result<bool, String> {
        let was = self.banned.remove(&who.to_lowercase()).is_some();
        self.save(BANNED, BANNED_HEAD, &self.banned)?;
        Ok(was)
    }

    pub fn allow(&mut self, who: &str) -> Result<bool, String> {
        let new = self.allowed.insert(who.to_lowercase(), (who.to_owned(), String::new())).is_none();
        self.save(WHITELIST, WHITELIST_HEAD, &self.allowed)?;
        Ok(new)
    }

    pub fn disallow(&mut self, who: &str) -> Result<bool, String> {
        let was = self.allowed.remove(&who.to_lowercase()).is_some();
        self.save(WHITELIST, WHITELIST_HEAD, &self.allowed)?;
        Ok(was)
    }

    /// The bans, each with its reason.
    pub fn bans(&self) -> Vec<(String, String)> {
        self.banned.values().cloned().collect()
    }

    pub fn whitelisted(&self) -> Vec<String> {
        self.allowed.values().map(|(shown, _)| shown.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bans_and_the_whitelist_are_kept_in_their_files() {
        let dir = std::env::temp_dir().join(format!("titan-proxy-access-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut access = Access::load(&dir).unwrap();
        assert!(dir.join("banned.txt").exists() && dir.join("whitelist.txt").exists(), "made with their notes");
        let (steve, notch) = (Uuid::from_u128(1), Uuid::from_u128(0x069a79f444e94726a5befca90e38aaf5));
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        assert_eq!(access.ban_of("Steve", steve, ip), None);

        assert!(access.ban("Steve", "griefing the spawn").unwrap());
        assert!(!access.ban("steve", "griefing the spawn").unwrap(), "already banned");
        access.ban("069a79f4-44e9-4726-a5be-fca90e38aaf5", "").unwrap();
        access.ban("203.0.113.9", "bots").unwrap();
        access.allow("Alex").unwrap();

        // Read back from the files, as after a restart.
        let mut access = Access::load(&dir).unwrap();
        assert_eq!(access.ban_of("STEVE", steve, ip).as_deref(), Some("griefing the spawn"), "by name, whatever the case");
        assert_eq!(access.ban_of("Renamed", notch, ip).as_deref(), Some(""), "by UUID, whatever the name is now");
        assert_eq!(access.ban_of("Anyone", steve, "203.0.113.9".parse().unwrap()).as_deref(), Some("bots"), "by address");
        assert!(access.is_whitelisted("alex", steve) && !access.is_whitelisted("Steve", steve));
        assert_eq!(access.bans().len(), 3);

        assert!(access.unban("Steve").unwrap() && !access.unban("Steve").unwrap());
        assert!(access.disallow("Alex").unwrap());
        let access = Access::load(&dir).unwrap();
        assert_eq!(access.ban_of("Steve", steve, ip), None);
        assert!(access.whitelisted().is_empty());
        assert!(std::fs::read_to_string(dir.join("banned.txt")).unwrap().starts_with("# Players who may not join"), "the notes are kept");
        let _ = std::fs::remove_dir_all(dir);
    }
}
