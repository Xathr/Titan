//! The numbers of the few packets the proxy reads, in each version.
//!
//! Packets are renumbered from one version of the game to the next. The proxy
//! passes nearly all of them on unread, so it only needs these.

/// The oldest version taken: 1.8.
pub const OLDEST: i32 = 47;
/// The first version with a configuration phase (1.20.2), which is how a
/// player is moved between servers from then on. Older games are moved by
/// handing them the new server's join packet and a respawn (see `session`).
pub const CONFIGURATION: i32 = 764;
/// The newest version known (26.4.1).
pub const NEWEST: i32 = 779;

/// Versions by protocol number, for messages.
const NAMES: [(i32, &str); 52] = [
    (47, "1.8"),
    (107, "1.9"),
    (108, "1.9.1"),
    (109, "1.9.2"),
    (110, "1.9.4"),
    (210, "1.10"),
    (315, "1.11"),
    (316, "1.11.2"),
    (335, "1.12"),
    (338, "1.12.1"),
    (340, "1.12.2"),
    (393, "1.13"),
    (401, "1.13.1"),
    (404, "1.13.2"),
    (477, "1.14"),
    (480, "1.14.1"),
    (485, "1.14.2"),
    (490, "1.14.3"),
    (498, "1.14.4"),
    (573, "1.15"),
    (575, "1.15.1"),
    (578, "1.15.2"),
    (735, "1.16"),
    (736, "1.16.1"),
    (751, "1.16.2"),
    (753, "1.16.3"),
    (754, "1.16.5"),
    (755, "1.17"),
    (756, "1.17.1"),
    (757, "1.18.1"),
    (758, "1.18.2"),
    (759, "1.19"),
    (760, "1.19.2"),
    (761, "1.19.3"),
    (762, "1.19.4"),
    (763, "1.20.1"),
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
    NAMES.iter().any(|(p, _)| *p == protocol)
}

/// Whether a version is moved between servers without a configuration phase.
pub fn before_configuration(protocol: i32) -> bool {
    protocol < CONFIGURATION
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
    // Only read for versions before 1.20.2 (-1 from then on, and where a
    // version does not have the packet):
    /// The packet that puts the game in a world (`login` in the game's own names).
    pub c_join: i32,
    pub c_respawn: i32,
    pub c_keep_alive: i32,
    pub s_keep_alive: i32,
    /// The player list: one packet for everything before 1.19.3, two after.
    pub c_player_info: i32,
    pub c_player_info_remove: i32,
    pub c_player_info_update: i32,
    /// Titles: one packet with an action before 1.17, then one to clear them.
    pub c_title: i32,
    pub c_clear_titles: i32,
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
        c_join: -1,
        c_respawn: -1,
        c_keep_alive: -1,
        s_keep_alive: -1,
        c_player_info: -1,
        c_player_info_remove: -1,
        c_player_info_update: -1,
        c_title: -1,
        c_clear_titles: -1,
    }
}

/// A version before 1.20.2. `command` is the chat packet up to 1.18.2 (a
/// command is chat starting with `/`), and the command packet from 1.19.
#[allow(clippy::too_many_arguments)]
const fn old(join: i32, respawn: i32, disconnect: i32, chat: i32, payload: i32, boss: i32, commands: i32, keep_alive: i32, info: i32, info_remove: i32, info_update: i32, title: i32, clear_titles: i32, command: i32, chat_ack: i32, settings: i32, s_payload: i32, s_keep_alive: i32) -> Ids {
    Ids {
        c_start_configuration: -1,
        c_boss_event: boss,
        c_commands: commands,
        c_disconnect: disconnect,
        c_system_chat: chat,
        c_payload: payload,
        s_configuration_acknowledged: -1,
        s_client_information: settings,
        s_chat_command: command,
        s_chat_command_signed: -1,
        s_chat_ack: chat_ack,
        s_payload,
        cc_payload: -1,
        cc_disconnect: -1,
        cc_finish: -1,
        sc_client_information: -1,
        sc_payload: -1,
        sc_finish: -1,
        c_join: join,
        c_respawn: respawn,
        c_keep_alive: keep_alive,
        s_keep_alive,
        c_player_info: info,
        c_player_info_remove: info_remove,
        c_player_info_update: info_update,
        c_title: title,
        c_clear_titles: clear_titles,
    }
}

/// The numbers for a version; `None` if it is not one the proxy takes.
pub fn for_protocol(protocol: i32) -> Option<&'static Ids> {
    if before_configuration(protocol) {
        return old_ids(protocol);
    }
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

fn old_ids(protocol: i32) -> Option<&'static Ids> {
    static TABLE: [Ids; 14] = [
        old(1, 7, 64, 2, 63, -1, -1, 0, 56, -1, -1, 69, -1, 1, -1, 21, 23, 0),          // 1.8
        old(35, 51, 26, 15, 24, 12, -1, 31, 45, -1, -1, 69, -1, 2, -1, 4, 9, 11),       // 1.9 to 1.11.2
        old(35, 52, 26, 15, 24, 12, -1, 31, 45, -1, -1, 71, -1, 3, -1, 5, 10, 12),      // 1.12
        old(35, 53, 26, 15, 24, 12, -1, 31, 46, -1, -1, 72, -1, 2, -1, 4, 9, 11),       // 1.12.1, 1.12.2
        old(37, 56, 27, 14, 25, 12, 17, 33, 48, -1, -1, 75, -1, 2, -1, 4, 10, 14),      // 1.13
        old(37, 58, 26, 14, 24, 12, 17, 32, 51, -1, -1, 79, -1, 3, -1, 5, 11, 15),      // 1.14
        old(38, 59, 27, 15, 25, 13, 18, 33, 52, -1, -1, 80, -1, 3, -1, 5, 11, 15),      // 1.15
        old(37, 58, 26, 14, 24, 12, 17, 32, 51, -1, -1, 79, -1, 3, -1, 5, 11, 16),      // 1.16, 1.16.1
        old(36, 57, 25, 14, 23, 12, 16, 31, 50, -1, -1, 79, -1, 3, -1, 5, 11, 16),      // 1.16.2 to 1.16.5
        old(38, 61, 26, 15, 24, 13, 18, 33, 54, -1, -1, -1, 16, 3, -1, 5, 10, 15),      // 1.17 to 1.18.2
        old(35, 59, 23, 95, 21, 10, 15, 30, 52, -1, -1, -1, 13, 3, -1, 7, 12, 17),      // 1.19
        old(37, 62, 25, 98, 22, 10, 15, 32, 55, -1, -1, -1, 13, 4, -1, 8, 13, 18),      // 1.19.1, 1.19.2
        old(36, 61, 23, 96, 21, 10, 14, 31, -1, 53, 54, -1, 12, 4, 3, 7, 12, 17),       // 1.19.3
        old(40, 65, 26, 100, 23, 11, 16, 35, -1, 57, 58, -1, 14, 4, 3, 8, 13, 18),      // 1.19.4 to 1.20.1
    ];
    let row = match protocol {
        47 => 0,
        107..=316 => 1,
        335 => 2,
        338 | 340 => 3,
        393..=404 => 4,
        477..=498 => 5,
        573..=578 => 6,
        735 | 736 => 7,
        751..=754 => 8,
        755..=758 => 9,
        759 => 10,
        760 => 11,
        761 => 12,
        762 | 763 => 13,
        _ => return None,
    };
    supported(protocol).then(|| &TABLE[row])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_taken_has_its_numbers() {
        for &(protocol, _) in &NAMES {
            let ids = for_protocol(protocol).unwrap_or_else(|| panic!("{protocol}"));
            assert_eq!(ids.s_chat_command_signed == -1, protocol < 766);
            assert_eq!(ids.c_join == -1, protocol >= CONFIGURATION);
        }
        assert!(for_protocol(46).is_none() && for_protocol(100).is_none() && for_protocol(780).is_none());
        // Known from the games themselves: 1.8, 1.12.2 and 1.20.1.
        let first = for_protocol(47).unwrap();
        assert_eq!((first.c_join, first.c_respawn, first.c_disconnect, first.c_payload, first.s_payload, first.s_keep_alive), (0x01, 0x07, 0x40, 0x3F, 0x17, 0x00));
        let twelve = for_protocol(340).unwrap();
        assert_eq!((twelve.c_join, twelve.c_respawn, twelve.c_keep_alive, twelve.c_system_chat, twelve.c_payload), (0x23, 0x35, 0x1F, 0x0F, 0x18));
        let twenty = for_protocol(763).unwrap();
        assert_eq!((twenty.c_join, twenty.c_respawn, twenty.c_system_chat, twenty.c_keep_alive, twenty.s_chat_ack), (0x28, 0x41, 0x64, 0x23, 0x03));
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
