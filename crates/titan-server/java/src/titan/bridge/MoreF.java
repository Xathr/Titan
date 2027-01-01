package titan.bridge;

final class MoreF {
    private MoreF() { }

    static void register() {
        More.on("effect",
                "org.bukkit.event.entity.EntitySpellCastEvent");
        More.on("jump",
                "org.bukkit.event.entity.HorseJumpEvent");
        More.on("lightning",
                "org.bukkit.event.entity.PigZapEvent");
        More.on("target",
                "org.bukkit.event.entity.PigZombieAngerEvent");
        More.on("spawn_change",
                "org.bukkit.event.entity.SpawnerSpawnEvent");
        More.on("moisture",
                "org.bukkit.event.entity.StriderTemperatureChangeEvent");
        More.on("raid",
                "org.bukkit.event.entity.TrialSpawnerSpawnEvent");
        More.on("trade",
                "org.bukkit.event.entity.VillagerAcquireTradeEvent",
                "org.bukkit.event.entity.VillagerReplenishTradeEvent");
        More.on("transform",
                "org.bukkit.event.entity.VillagerCareerChangeEvent");
        More.on("block_change",
                "org.bukkit.event.hanging.HangingEvent",
                "org.bukkit.event.player.PlayerBucketEvent");
        More.on("smelt",
                "org.bukkit.event.inventory.FurnaceStartSmeltEvent");
        More.on("window_open",
                "org.bukkit.event.inventory.InventoryEvent");
        More.on("window_click",
                "org.bukkit.event.inventory.InventoryInteractEvent");
        More.on("input",
                "org.bukkit.event.player.AsyncPlayerChatPreviewEvent",
                "org.bukkit.event.player.PlayerChatEvent",
                "org.bukkit.event.player.PlayerEvent");
        More.on("armor_change",
                "org.bukkit.event.player.PlayerArmorStandManipulateEvent");
        More.on("pick_entity",
                "org.bukkit.event.player.PlayerBucketEntityEvent");
        More.on("fish",
                "org.bukkit.event.player.PlayerBucketFishEvent");
        More.on("client_settings",
                "org.bukkit.event.player.PlayerChangedMainHandEvent");
        More.on("remote_command",
                "org.bukkit.event.player.PlayerChannelEvent");
        More.on("tab_complete",
                "org.bukkit.event.player.PlayerChatTabCompleteEvent");
        More.on("experience",
                "org.bukkit.event.player.PlayerExpCooldownChangeEvent");
    }
}
