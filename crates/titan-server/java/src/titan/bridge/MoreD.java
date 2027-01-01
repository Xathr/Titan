package titan.bridge;

/** The happen names for the remaining Paper player, server and world events. */
final class MoreD {
    private MoreD() { }

    static void register() {
        More.on("tab_complete", "io.papermc.paper.event.player.AsyncChatCommandDecorateEvent");
        More.on("spawn_change", "io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent");
        More.on("input", "io.papermc.paper.event.player.ChatEvent");
        More.on("statistic",
            "io.papermc.paper.event.player.PlayerAdvancementCriterionRevokeEvent",
            "io.papermc.paper.event.player.PlayerAdvancementRevokeEvent");
        More.on("set_spawn", "io.papermc.paper.event.player.PlayerBedFailEnterEvent");
        More.on("window_click", "io.papermc.paper.event.player.PlayerCustomClickEvent");
        More.on("time_skip", "io.papermc.paper.event.player.PlayerDeepSleepEvent");
        More.on("pick_block", "io.papermc.paper.event.player.PlayerPickItemEvent");
        More.on("whitelist", "io.papermc.paper.event.player.PlayerServerFullCheckEvent");
        More.on("remote_command", "io.papermc.paper.event.player.PlayerSignCommandPreprocessEvent");
        More.on("armor_change", "io.papermc.paper.event.player.PlayerSwapWithEquipmentSlotEvent");
        More.on("breed", "io.papermc.paper.event.player.PlayerToggleEntityAgeLockEvent");
        More.on("spectate", "io.papermc.paper.event.player.PlayerTrackEntityEvent");
        More.on("spectate_end", "io.papermc.paper.event.player.PlayerUntrackEntityEvent");
        More.on("block_change",
            "io.papermc.paper.event.player.PlayerFlowerPotManipulateEvent",
            "io.papermc.paper.event.player.PlayerItemFrameChangeEvent",
            "io.papermc.paper.event.server.AsyncServerDataFixerRemoveBlockEntityEvent");
        More.on("item_damage",
            "io.papermc.paper.event.player.PlayerItemCooldownEvent",
            "io.papermc.paper.event.player.PlayerItemGroupCooldownEvent",
            "io.papermc.paper.event.player.PlayerMapFilledEvent");
        More.on("game_rule", "io.papermc.paper.event.server.ServerResourcesReloadedEvent");
        More.on("world_save", "io.papermc.paper.event.world.StructuresLocateEvent");
        More.on("border_size", "io.papermc.paper.event.world.border.WorldBorderEvent");
        More.on("tick", "org.bukkit.event.Event");
    }
}
