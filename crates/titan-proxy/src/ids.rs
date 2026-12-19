//! The numbers of the few packets the proxy reads, in each version.
//!
//! Packets are renumbered from one version of the game to the next. The proxy
//! passes nearly all of them on unread, so it only needs these.

/// The oldest version taken: 1.20.2, the first with a configuration phase,
/// which is what lets a player be moved between servers cleanly.
pub const OLDEST: i32 = 764;
/// The newest version known (26.4.1).
pub const NEWEST: i32 = 779;

/// Versions by protocol number, for messages.
const NAMES: [(i32, &str); 16] = [
    (764, "1.20.2"),
    (765, "1.20.3"),
    (766, "1.20.5"),
    (767, "1.21"),
    (768, "1.21.2"),
    (769, "1.21.4"),
    (770, "1.21.5"),
    (771, "1.21.6"),
    (772, "1.21.7"),
    (773, "1.21.9"),
    (774, "1.21.11"),
    (775, "26.1"),
    (776, "26.2"),
    (777, "26.3"),
    (778, "26.4"),
    (779, "26.4.1"),
];

pub fn version_name(protocol: i32) -> &'static str {
    NAMES.iter().find(|(p, _)| *p == protocol).map_or("?", |(_, n)| n)
}

pub fn supported(protocol: i32) -> bool {
    (OLDEST..=NEWEST).contains(&protocol)
}

/// Login packets, the same in every version taken.
pub mod login {
    pub const C_DISCONNECT: i32 = 0;
    pub const C_ENCRYPTION: i32 = 1;
    pub const C_SUCCESS: i32 = 2;
    pub const C_COMPRESSION: i32 = 3;
    pub const C_PLUGIN_REQUEST: i32 = 4;
    pub const C_COOKIE_REQUEST: i32 = 5;
    pub const C_APPLY_OPTIONS: i32 = 6;
    pub const S_START: i32 = 0;
    pub const S_ENCRYPTION: i32 = 1;
    pub const S_PLUGIN_RESPONSE: i32 = 2;
    pub const S_ACKNOWLEDGED: i32 = 3;
    pub const S_COOKIE_RESPONSE: i32 = 4;
    pub const S_OPTIONS_APPLIED: i32 = 5;
}

/// One version's numbers. `c_` are sent to the client and `s_` to the server;
/// `cc_`/`sc_` are those of the configuration phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ids {
    pub c_start_configuration: i32,
    pub c_boss_event: i32,
    pub c_commands: i32,
    pub c_disconnect: i32,
    pub c_system_chat: i32,
    pub c_payload: i32,
    pub s_configuration_acknowledged: i32,
    pub s_client_information: i32,
    /// A command with nothing signed. Before 1.20.5 there is only the signed kind.
    pub s_chat_command: i32,
    /// A command with signed arguments; -1 where the version has only one kind.
    pub s_chat_command_signed: i32,
    pub s_chat_ack: i32,
    pub s_payload: i32,
    pub cc_payload: i32,
    pub cc_disconnect: i32,
    pub cc_finish: i32,
    pub sc_client_information: i32,
    pub sc_payload: i32,
    pub sc_finish: i32,
}

#[allow(clippy::too_many_arguments)]
const fn play(start: i32, boss: i32, disconnect: i32, chat: i32, payload: i32, ack: i32, command: i32, signed: i32, chat_ack: i32, s_payload: i32, old_configuration: bool) -> Ids {
    Ids {
        c_start_configuration: start,
        c_boss_event: boss,
        // Seven after the boss bar in every version (the list is alphabetical).
        c_commands: boss + 7,
        c_disconnect: disconnect,
        c_system_chat: chat,
        c_payload: payload,
        s_configuration_acknowledged: ack,
        // Always two before the acknowledgement (the list is alphabetical).
        s_client_information: ack - 2,
        s_chat_command: command,
        s_chat_command_signed: signed,
        s_chat_ack: chat_ack,
        s_payload,
        // 1.20.5 put the cookie packets first in configuration.
        cc_payload: if old_configuration { 0 } else { 1 },
        cc_disconnect: if old_configuration { 1 } else { 2 },
        cc_finish: if old_configuration { 2 } else { 3 },
        sc_client_information: 0,
        sc_payload: if old_configuration { 1 } else { 2 },
        sc_finish: if old_configuration { 2 } else { 3 },
    }
}

/// The numbers for a version; `None` if it is not one the proxy takes.
pub fn for_protocol(protocol: i32) -> Option<&'static Ids> {
    static TABLE: [Ids; 10] = [
        play(101, 10, 27, 103, 24, 11, 4, -1, 3, 15, true),   // 1.20.2
        play(103, 10, 27, 105, 24, 11, 4, -1, 3, 16, true),   // 1.20.3
        play(105, 10, 29, 108, 25, 12, 4, 5, 3, 18, false),   // 1.20.5, 1.21
        play(112, 10, 29, 115, 25, 14, 5, 6, 4, 20, false),   // 1.21.2, 1.21.4
        play(111, 9, 28, 114, 24, 14, 5, 6, 4, 20, false),    // 1.21.5
        play(111, 9, 28, 114, 24, 15, 6, 7, 5, 21, false),    // 1.21.6, 1.21.7
        play(116, 9, 32, 119, 24, 15, 6, 7, 5, 21, false),    // 1.21.9, 1.21.11
        play(118, 9, 32, 121, 24, 16, 7, 8, 6, 22, false),    // 26.1, 26.2
        play(120, 9, 32, 124, 24, 16, 7, 8, 6, 22, false),    // 26.3
        play(121, 10, 33, 125, 25, 16, 7, 8, 6, 22, false),   // 26.4, 26.4.1
    ];
    let row = match protocol {
        764 => 0,
        765 => 1,
        766 | 767 => 2,
        768 | 769 => 3,
        770 => 4,
        771 | 772 => 5,
        773 | 774 => 6,
        775 | 776 => 7,
        777 => 8,
        778 | 779 => 9,
        _ => return None,
    };
    Some(&TABLE[row])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_taken_has_its_numbers() {
        for protocol in OLDEST..=NEWEST {
            let ids = for_protocol(protocol).unwrap_or_else(|| panic!("{protocol}"));
            assert_ne!(version_name(protocol), "?");
            assert_eq!(ids.s_chat_command_signed == -1, protocol < 766);
        }
        assert!(for_protocol(763).is_none() && for_protocol(780).is_none());
        // Known from the game itself: 1.20.2, and 26.4.1's own list of packets.
        let old = for_protocol(764).unwrap();
        assert_eq!((old.c_start_configuration, old.c_system_chat, old.s_payload, old.s_client_information), (0x65, 0x67, 0x0F, 0x09));
        let new = for_protocol(779).unwrap();
        assert_eq!((new.c_start_configuration, new.c_boss_event, new.c_disconnect, new.c_system_chat, new.c_payload), (121, 10, 33, 125, 25));
        assert_eq!((old.c_commands, for_protocol(770).unwrap().c_commands, new.c_commands), (17, 16, 17));
        assert_eq!((new.s_configuration_acknowledged, new.s_client_information, new.s_chat_command, new.s_chat_command_signed, new.s_chat_ack, new.s_payload), (16, 14, 7, 8, 6, 22));
        assert_eq!((new.cc_payload, new.cc_disconnect, new.cc_finish, new.sc_payload, new.sc_finish), (1, 2, 3, 2, 3));
    }
}
