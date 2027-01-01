package titan.bridge;

final class MoreG {
    private MoreG() { }

    static void register() {
        More.on("client_loaded",
                "org.bukkit.event.player.PlayerPreLoginEvent",
                "org.bukkit.event.server.MapInitializeEvent");
        More.on("commands_shown",
                "org.bukkit.event.player.PlayerLinksSendEvent");
        More.on("open_sign",
                "org.bukkit.event.player.PlayerSignOpenEvent");
        More.on("raid",
                "org.bukkit.event.raid.RaidEvent",
                "org.bukkit.event.raid.RaidFinishEvent",
                "org.bukkit.event.raid.RaidSpawnWaveEvent",
                "org.bukkit.event.raid.RaidStopEvent",
                "org.bukkit.event.raid.RaidTriggerEvent");
        More.on("tick",
                "org.bukkit.event.server.PluginEvent",
                "org.bukkit.event.server.ServerEvent",
                "org.bukkit.event.server.ServiceEvent",
                "org.bukkit.event.server.ServiceRegisterEvent",
                "org.bukkit.event.server.ServiceUnregisterEvent");
        More.on("vehicle_move",
                "org.bukkit.event.vehicle.VehicleCollisionEvent",
                "org.bukkit.event.vehicle.VehicleEvent");
        More.on("moisture",
                "org.bukkit.event.weather.WeatherEvent");
        More.on("block_change",
                "org.bukkit.event.world.AsyncStructureGenerateEvent",
                "org.bukkit.event.world.GenericGameEvent");
        More.on("spawn_change",
                "org.bukkit.event.world.AsyncStructureSpawnEvent");
        More.on("world_save",
                "org.bukkit.event.world.ChunkEvent",
                "org.bukkit.event.world.WorldEvent");
        More.on("tree_grow",
                "org.bukkit.event.world.ChunkPopulateEvent");
        More.on("item_spawn",
                "org.bukkit.event.world.LootGenerateEvent");
    }
}
