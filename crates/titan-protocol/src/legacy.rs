//! The server-list ping of games older than 1.7, which the handshake replaced.
//!
//! Such a game starts the connection with `0xFE` instead of a handshake packet, and is
//! answered with a `0xFF` kick packet holding its list entry as UTF-16 (the game's own
//! `LegacyQueryHandler`). It is told the server exists; it cannot then join.

/// What such a game is told the server's version is. It is not a real version number: the
/// game's own server sends 127, so that an old client never thinks it can join.
pub const LEGACY_PROTOCOL: i32 = 127;

/// The kick packet that answers a game older than 1.7: `0xFF`, a short holding how many
/// UTF-16 code units follow, then the text as UTF-16. `old` is for a game before 1.4, which
/// knows only the plain form — the message, then the counts, parted by `§` — and no version.
pub fn pong(motd: &str, version: &str, online: u32, max: u32, old: bool) -> Vec<u8> {
    // A second line cannot be shown in a list entry.
    let motd = motd.replace('\n', " ");
    let text = if old {
        format!("{motd}§{online}§{max}")
    } else {
        format!("§1\0{LEGACY_PROTOCOL}\0{version}\0{motd}\0{online}\0{max}")
    };
    let units: Vec<u16> = text.encode_utf16().take(usize::from(u16::MAX)).collect();
    let mut out = Vec::with_capacity(3 + units.len() * 2);
    out.push(0xFF);
    out.extend_from_slice(&(units.len() as u16).to_be_bytes());
    for unit in units {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text the packet carries, checked against the length it gives.
    fn text_of(packet: &[u8]) -> String {
        assert_eq!(packet[0], 0xFF);
        let units = usize::from(u16::from_be_bytes([packet[1], packet[2]]));
        assert_eq!(packet.len(), 3 + units * 2, "the short counts code units");
        let words: Vec<u16> = packet[3..].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16(&words).unwrap()
    }

    #[test]
    fn an_old_game_is_told_the_version_the_message_and_the_counts() {
        assert_eq!(text_of(&pong("§7Hi §aall", "26.4.1", 3, 20, false)), "§1\u{0}127\u{0}26.4.1\u{0}§7Hi §aall\u{0}3\u{0}20");
        assert_eq!(text_of(&pong("Hi", "26.4.1", 0, 20, false)), "§1\u{0}127\u{0}26.4.1\u{0}Hi\u{0}0\u{0}20");
    }

    #[test]
    fn the_plain_form_is_one_line_of_fields() {
        assert_eq!(text_of(&pong("A §bServer\nsecond line", "", 1, 10, true)), "A §bServer second line§1§10");
    }

    #[test]
    fn an_endless_message_is_cut_to_what_the_short_can_hold() {
        let p = pong(&"x".repeat(70_000), "26.4.1", 0, 20, false);
        assert!(p.len() <= 3 + usize::from(u16::MAX) * 2);
        assert_eq!(usize::from(u16::from_be_bytes([p[1], p[2]])), usize::from(u16::MAX));
    }
}
