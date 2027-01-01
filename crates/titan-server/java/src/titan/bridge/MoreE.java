package titan.bridge;

final class MoreE {
    private MoreE() { }

    static void register() {
        More.on("block_change",
                "org.bukkit.event.block.BlockCanBuildEvent",
                "org.bukkit.event.block.BlockDamageAbortEvent",
                "org.bukkit.event.block.BlockEvent",
                "org.bukkit.event.block.BlockMultiPlaceEvent",
                "org.bukkit.event.block.BlockPistonEvent",
                "org.bukkit.event.block.BlockReceiveGameEvent",
                "org.bukkit.event.entity.EntityBreakDoorEvent",
                "org.bukkit.event.entity.EntityEnterBlockEvent",
                "org.bukkit.event.entity.EntityInteractEvent");
        More.on("item_spawn",
                "org.bukkit.event.block.BlockDropItemEvent",
                "org.bukkit.event.block.VaultDisplayItemEvent",
                "org.bukkit.event.entity.EntityDropItemEvent");
        More.on("shear", "org.bukkit.event.block.BlockShearEntityEvent");
        More.on("brew", "org.bukkit.event.block.BrewingStartEvent");
        More.on("tree_grow", "org.bukkit.event.block.SculkBloomEvent");
        More.on("shoot_bow", "org.bukkit.event.entity.ArrowBodyCountChangeEvent");
        More.on("transform",
                "org.bukkit.event.entity.BatToggleSleepEvent",
                "org.bukkit.event.entity.EnderDragonChangePhaseEvent",
                "org.bukkit.event.entity.EntityPoseChangeEvent");
        More.on("burn", "org.bukkit.event.entity.EntityDamageByBlockEvent");
        More.on("tick", "org.bukkit.event.entity.EntityEvent");
        More.on("statistic", "org.bukkit.event.entity.EntityExhaustionEvent");
        More.on("target", "org.bukkit.event.entity.EntityKnockbackByEntityEvent");
        More.on("vehicle_create", "org.bukkit.event.entity.EntityPlaceEvent");
        More.on("portal", "org.bukkit.event.entity.EntityPortalEnterEvent");
    }
}
