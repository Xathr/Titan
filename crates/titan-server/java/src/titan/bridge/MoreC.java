package titan.bridge;

/** Additional event classes for happen names, registered by name alone. */
final class MoreC {
    private MoreC() { }

    static void register() {
        More.on("block_change",
            "io.papermc.paper.event.entity.EntityInsideBlockEvent",
            "io.papermc.paper.event.packet.UncheckedSignChangeEvent");
        More.on("breed",
            "io.papermc.paper.event.entity.ShulkerDuplicateEvent");
        More.on("client_loaded",
            "io.papermc.paper.event.packet.PlayerChunkLoadEvent",
            "io.papermc.paper.event.packet.PlayerChunkUnloadEvent");
        More.on("fertilize",
            "io.papermc.paper.event.entity.EntityFertilizeEggEvent");
        More.on("fly",
            "io.papermc.paper.event.entity.EntityLandEvent");
        More.on("hopper_move",
            "io.papermc.paper.event.entity.ItemTransportingEntitySortEvent",
            "io.papermc.paper.event.entity.ItemTransportingEntityValidateTargetEvent");
        More.on("hopper_pickup",
            "io.papermc.paper.event.entity.SulfurCubeSwallowItemEvent");
        More.on("input",
            "io.papermc.paper.event.player.AbstractChatEvent");
        More.on("item_break",
            "io.papermc.paper.event.entity.EntityBreakByEntityEvent",
            "io.papermc.paper.event.entity.EntityBreakEvent");
        More.on("potion_splash",
            "io.papermc.paper.event.entity.EntityPotentSulfurLaunchEvent");
        More.on("respawned",
            "io.papermc.paper.event.player.AbstractRespawnEvent");
        More.on("shoot_bow",
            "io.papermc.paper.event.entity.EntityLoadCrossbowEvent");
        More.on("swing",
            "io.papermc.paper.event.entity.EntityLungeEvent",
            "io.papermc.paper.event.entity.EntityPushedByEntityAttackEvent");
        More.on("tame",
            "io.papermc.paper.event.entity.EntityToggleSitEvent",
            "io.papermc.paper.event.entity.TameableDeathMessageEvent");
        More.on("target",
            "io.papermc.paper.event.entity.WardenAngerChangeEvent");
        More.on("tick",
            "io.papermc.paper.event.packet.ClientTickEndEvent");
        More.on("transform",
            "io.papermc.paper.event.entity.PufferFishStateChangeEvent");
        More.on("vehicle_create",
            "io.papermc.paper.event.entity.EntityConstructEvent");
        More.on("vehicle_move",
            "io.papermc.paper.event.entity.EntityCollideWithEntityEvent");
    }
}
