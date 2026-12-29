//! The code of conduct players accept before they come in (`code_of_conduct`): a text file for
//! each language in the folder `codeofconduct`, named after it (`en_us.txt`), as the game's
//! server has it.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Default)]
pub struct Conduct {
    texts: BTreeMap<String, String>,
}

impl Conduct {
    /// Reads the folder, if the server has one of these.
    pub fn load(wanted: bool, folder: &Path) -> Self {
        let mut texts = BTreeMap::new();
        if !wanted {
            return Self { texts };
        }
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path();
            let Some(language) = path.file_stem().and_then(|n| n.to_str()).filter(|_| path.extension().is_some_and(|e| e == "txt")) else { continue };
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    texts.insert(language.to_lowercase(), plain(text.lines().collect::<Vec<_>>().join("\n").as_str()));
                }
                Err(err) => tracing::warn!(%err, "could not read {}", path.display()),
            }
        }
        if texts.is_empty() {
            tracing::warn!("code_of_conduct is on, but there is no text for it: put one in {} (en_us.txt, say)", folder.display());
        }
        Self { texts }
    }

    /// The text for a player's language: English if there is none in theirs, any at all if
    /// there is no English.
    pub fn for_language(&self, language: &str) -> Option<&str> {
        self.texts.get(&language.to_lowercase()).or_else(|| self.texts.get("en_us")).or_else(|| self.texts.values().next()).map(String::as_str)
    }
}

/// Without colour codes (`StringUtil.stripColor`).
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{a7}' && chars.peek().is_some_and(|n| matches!(n.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r')) {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_player_gets_it_in_their_language() {
        let dir = std::env::temp_dir().join(format!("titan-conduct-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("en_us.txt"), "\u{a7}cBe kind.\r\nHave fun.\n").unwrap();
        std::fs::write(dir.join("de_de.txt"), "Sei nett.").unwrap();
        std::fs::write(dir.join("notes.md"), "not one").unwrap();
        let all = Conduct::load(true, &dir);
        assert_eq!((all.for_language("DE_de"), all.for_language("fr_fr")), (Some("Sei nett."), Some("Be kind.\nHave fun.")));
        assert_eq!(Conduct::load(false, &dir).for_language("en_us"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
