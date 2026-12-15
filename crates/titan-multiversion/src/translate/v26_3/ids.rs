//! Packet ids for 26.4 (protocol 778, the backend) and 26.3 (protocol 777, the client).
//! 26.4 added one clientbound play packet (entity motion, 2) and a configuration packet
//! (commands, last). Serverbound packets are the same in both.

pub mod new {
    // clientbound play (26.4)
    pub const ADD_ENTITY: i32 = 1;
    pub const ADD_ENTITY_MOTION: i32 = 2;
    pub const ANIMATE: i32 = 3;
    pub const BLOCK_ENTITY_DATA: i32 = 7;
    pub const BLOCK_EVENT: i32 = 8;
    pub const BLOCK_UPDATE: i32 = 9;
    pub const BOSS_EVENT: i32 = 10;
    pub const CHUNKS_BIOMES: i32 = 14;
    pub const COMMANDS: i32 = 17;
    pub const CONTAINER_SET_CONTENT: i32 = 19;
    pub const CONTAINER_SET_DATA: i32 = 20;
    pub const CONTAINER_SET_SLOT: i32 = 21;
    pub const COOLDOWN: i32 = 23;
    pub const DEBUG_ENTITY_VALUE: i32 = 29;
    pub const DISCONNECT: i32 = 33;
    pub const DISGUISED_CHAT: i32 = 34;
    pub const ENTITY_POSITION_SYNC: i32 = 36;
    pub const EXPLODE: i32 = 37;
    pub const LEVEL_CHUNK_WITH_LIGHT: i32 = 47;
    pub const LEVEL_EVENT: i32 = 48;
    pub const LEVEL_PARTICLES: i32 = 49;
    pub const LIGHT_UPDATE: i32 = 50;
    pub const LOGIN: i32 = 51;
    pub const MAP_ITEM_DATA: i32 = 53;
    pub const MERCHANT_OFFERS: i32 = 54;
    pub const MOVE_ENTITY_POS: i32 = 55;
    pub const MOVE_ENTITY_POS_ROT: i32 = 56;
    pub const MOVE_ENTITY_ROT: i32 = 58;
    pub const OPEN_SCREEN: i32 = 61;
    pub const OPEN_SIGN_EDITOR: i32 = 62;
    pub const PLACE_GHOST_RECIPE: i32 = 65;
    pub const PLAYER_CHAT: i32 = 67;
    pub const PLAYER_COMBAT_KILL: i32 = 70;
    pub const PLAYER_INFO_UPDATE: i32 = 72;
    pub const RECIPE_BOOK_ADD: i32 = 76;
    pub const REMOVE_ENTITIES: i32 = 79;
    pub const RESPAWN: i32 = 85;
    pub const SECTION_BLOCKS_UPDATE: i32 = 87;
    pub const SERVER_DATA: i32 = 89;
    pub const SET_ACTION_BAR_TEXT: i32 = 90;
    pub const SET_CURSOR_ITEM: i32 = 99;
    pub const SET_ENTITY_DATA: i32 = 102;
    pub const SET_EQUIPMENT: i32 = 105;
    pub const SET_OBJECTIVE: i32 = 109;
    pub const SET_PLAYER_INVENTORY: i32 = 111;
    pub const SET_PLAYER_TEAM: i32 = 112;
    pub const SET_SCORE: i32 = 113;
    pub const SET_SUBTITLE_TEXT: i32 = 115;
    pub const SET_TITLE_TEXT: i32 = 117;
    pub const SOUND: i32 = 120;
    pub const SOUND_ENTITY: i32 = 119;
    pub const STOP_SOUND: i32 = 122;
    pub const SYSTEM_CHAT: i32 = 125;
    pub const TAB_LIST: i32 = 126;
    pub const TRANSFER: i32 = 133;
    pub const UPDATE_ADVANCEMENTS: i32 = 134;
    pub const UPDATE_RECIPES: i32 = 137;
    pub const UPDATE_TAGS: i32 = 138;
    pub const PLAY_C_COUNT: i32 = 145;
    // clientbound config (26.4)
    pub const CONFIG_DISCONNECT: i32 = 2;
    pub const CONFIG_REGISTRY_DATA: i32 = 7;
    pub const CONFIG_UPDATE_TAGS: i32 = 14;
    pub const TRANSFER_CONFIG: i32 = 12;
    pub const CONFIG_COMMANDS: i32 = 21;
    // serverbound play (both)
    pub const S_PLAYER_ACTION: i32 = 41;
    pub const S_SET_CREATIVE_MODE_SLOT: i32 = 57;
    pub const S_CONTAINER_CLICK: i32 = 18;
}

pub mod old {
    // clientbound play (26.3)
    pub const EXPLODE: i32 = 36;
    pub const ROTATE_HEAD: i32 = 85;
}

/// Clientbound play id 26.4 → 26.3. `None` = the client has no such packet (drop or special-case).
pub fn play_clientbound(id: i32) -> Option<i32> {
    match id {
        0..=1 => Some(id),
        new::ADD_ENTITY_MOTION => None,
        3..=144 => Some(id - 1),
        _ => None,
    }
}

/// Clientbound configuration id 26.4 → 26.3 (the same, less the commands packet).
pub fn config_clientbound(id: i32) -> Option<i32> {
    (0..new::CONFIG_COMMANDS).contains(&id).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn id_maps_are_consistent() {
        // 26.3 clientbound: LOGIN 50, RESPAWN 84, SET_ENTITY_DATA 101, UPDATE_TAGS 137, SHOW_DIALOG 143
        assert_eq!(play_clientbound(new::ADD_ENTITY), Some(1));
        assert_eq!(play_clientbound(new::ADD_ENTITY_MOTION), None);
        assert_eq!(play_clientbound(new::ANIMATE), Some(2));
        assert_eq!(play_clientbound(new::LOGIN), Some(50));
        assert_eq!(play_clientbound(new::RESPAWN), Some(84));
        assert_eq!(play_clientbound(new::SET_ENTITY_DATA), Some(101));
        assert_eq!(play_clientbound(new::UPDATE_TAGS), Some(137));
        assert_eq!(play_clientbound(144), Some(143));
        assert_eq!(play_clientbound(145), None);
        assert_eq!(play_clientbound(new::EXPLODE), Some(old::EXPLODE));
        assert_eq!(config_clientbound(new::CONFIG_REGISTRY_DATA), Some(7));
        assert_eq!(config_clientbound(20), Some(20));
        assert_eq!(config_clientbound(new::CONFIG_COMMANDS), None);
    }
}
