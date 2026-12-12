//! The few built-in chat commands.

use crate::players::Players;

/// The commands announced to clients; keep in sync with [`run`].
pub const NAMES: [&str; 2] = ["help", "list"];

/// Runs `/command` (given without the slash) and returns the reply lines.
pub fn run(command: &str, players: &Players) -> Vec<String> {
    let name = command.split_whitespace().next().unwrap_or_default();
    match name {
        "help" | "?" => vec!["Available commands: /help, /list".to_owned()],
        "list" => {
            let names = players.names();
            vec![format!(
                "There are {} of a max of {} players online: {}",
                names.len(),
                players.max(),
                names.join(", ")
            )]
        }
        "" => vec!["Type /help for a list of commands.".to_owned()],
        other => vec![format!("Unknown command: /{other}. Type /help for a list of commands.")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn list_and_help_and_unknown() {
        let players = Players::new(8);
        let a = players.reserve(Uuid::from_u128(1), "Zed", 1).unwrap();
        let b = players.reserve(Uuid::from_u128(2), "Amy", 2).unwrap();
        let _rx = players.subscribe();
        a.announce();
        b.announce();
        assert_eq!(run("list", &players), ["There are 2 of a max of 8 players online: Amy, Zed"]);
        assert!(run("help", &players)[0].contains("/list"));
        assert!(run("fly now", &players)[0].starts_with("Unknown command: /fly"));
        assert!(run("", &players)[0].contains("/help"));
        for name in NAMES {
            assert!(!run(name, &players)[0].starts_with("Unknown"), "/{name} is announced but unknown");
        }
    }
}
