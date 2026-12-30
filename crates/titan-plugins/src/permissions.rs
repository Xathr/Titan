//! What each player may do, as a plugin that manages permissions has it.
//!
//! The plugin works out what a player has (their groups, what those inherit)
//! and hands over the outcome: a list of nodes, each given or denied. It is
//! kept for as long as the player is here and no longer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use uuid::Uuid;

/// Nodes and whether each is given (`true`) or denied.
type Nodes = HashMap<Box<str>, bool>;

#[derive(Default)]
struct Kept {
    /// How many connections each player has got through login with (more than one while a new
    /// one takes over from an old).
    here: HashMap<Uuid, u32>,
    /// What each plugin said of each player.
    sets: HashMap<Uuid, Vec<(String, Nodes)>>,
}

#[derive(Default)]
pub struct Permissions {
    kept: Mutex<Kept>,
}

/// A player is here for as long as this is held; what was said of them goes with the last one.
pub struct Here {
    permissions: Arc<Permissions>,
    uuid: Uuid,
}

impl Drop for Here {
    fn drop(&mut self) {
        let mut kept = self.permissions.kept();
        if let Some(count) = kept.here.get_mut(&self.uuid) {
            *count -= 1;
            if *count == 0 {
                kept.here.remove(&self.uuid);
                kept.sets.remove(&self.uuid);
            }
        }
    }
}

/// The nodes in a list of them, one a line or with spaces between; a `-` before one denies it.
fn read(text: &str) -> Nodes {
    text.split_whitespace()
        .map(|node| match node.strip_prefix('-') {
            Some(denied) => (denied.to_ascii_lowercase().into(), false),
            None => (node.to_ascii_lowercase().into(), true),
        })
        .filter(|(node, _): &(Box<str>, bool)| !node.is_empty())
        .collect()
}

/// What a set says of a node: the node itself first, then the closest `*` above it.
fn says(nodes: &Nodes, node: &str) -> Option<bool> {
    if let Some(&said) = nodes.get(node) {
        return Some(said);
    }
    let mut above = node;
    while let Some((shorter, _)) = above.rsplit_once('.') {
        if let Some(&said) = nodes.get(format!("{shorter}.*").as_str()) {
            return Some(said);
        }
        above = shorter;
    }
    nodes.get("*").copied()
}

impl Permissions {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Somebody has begun to log in: from now on what is said of them is kept.
    pub fn arrives(self: &Arc<Self>, uuid: Uuid) -> Here {
        *self.kept().here.entry(uuid).or_default() += 1;
        Here { permissions: self.clone(), uuid }
    }

    /// What a plugin says a player has, in place of what it said before. Whether they are here.
    pub fn set(&self, plugin: &str, uuid: Uuid, nodes: &str) -> bool {
        let nodes = read(nodes);
        let mut kept = self.kept();
        if !kept.here.contains_key(&uuid) {
            return false;
        }
        let sets = kept.sets.entry(uuid).or_default();
        sets.retain(|(by, _)| by != plugin);
        if !nodes.is_empty() {
            sets.push((plugin.to_owned(), nodes));
        }
        true
    }

    /// Whether a player has a node; `None` where nobody has said. (Should two plugins manage
    /// permissions, one that denies it has its way.)
    pub fn has(&self, uuid: Uuid, node: &str) -> Option<bool> {
        let kept = self.kept();
        let sets = kept.sets.get(&uuid)?;
        let node = node.to_ascii_lowercase();
        sets.iter().filter_map(|(_, nodes)| says(nodes, &node)).reduce(|a, b| a && b)
    }

    /// Forgets all the plugins said: they are being loaded again. Whose it was.
    pub fn clear(&self) -> Vec<Uuid> {
        self.kept().sets.drain().map(|(uuid, _)| uuid).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_word_on_a_node_counts() {
        let all = Arc::new(Permissions::default());
        let amy = Uuid::from_u128(1);
        assert!(!all.set("ranks", amy, "a"), "nobody who is not here");
        let here = all.arrives(amy);
        assert!(all.set("ranks", amy, "minecraft.command.*\n-minecraft.command.op\nMod.Kick -staff.* staff.chat"));
        let has = |node: &str| all.has(amy, node);
        assert_eq!((has("minecraft.command.give"), has("minecraft.command.op"), has("Minecraft.Command.OP")), (Some(true), Some(false), Some(false)));
        assert_eq!((has("mod.kick"), has("mod.kick.all"), has("mod"), has("minecraft.command")), (Some(true), None, None, None));
        assert_eq!((has("staff.ban"), has("staff.chat"), has("staff.a.b.c")), (Some(false), Some(true), Some(false)));
        all.set("ranks", amy, "* -secret");
        assert_eq!((has("anything.at.all"), has("secret")), (Some(true), Some(false)));
        // Another plugin's word stands beside it.
        all.set("jail", amy, "-anything.*");
        assert_eq!((has("anything.at.all"), has("else")), (Some(false), Some(true)));
        all.set("jail", amy, "");
        assert_eq!(has("anything.at.all"), Some(true));
        // A second connection takes over from the first.
        let again = all.arrives(amy);
        drop(here);
        assert_eq!(has("x"), Some(true));
        drop(again);
        assert_eq!(has("x"), None);
        assert!(all.kept().sets.is_empty() && all.kept().here.is_empty());
    }
}
