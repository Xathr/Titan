package titan.bridge;

final class MoreA {
    private MoreA() { }

    static void register() {
        More.on("commands_shown",
            "com.destroystokyo.paper.event.brigadier.CommandRegisteredEvent");

        More.on("explosion_prime",
            "com.destroystokyo.paper.event.entity.EnderDragonFireballHitEvent",
            "com.destroystokyo.paper.event.entity.EnderDragonShootFireballEvent");

        More.on("burn",
            "com.destroystokyo.paper.event.entity.EnderDragonFlameEvent");

        More.on("entity_teleport",
            "com.destroystokyo.paper.event.entity.EndermanEscapeEvent");

        More.on("target",
            "com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent",
            "com.destroystokyo.paper.event.entity.EntityPathfindEvent",
            "com.destroystokyo.paper.event.entity.ProjectileCollideEvent");

        More.on("lightning",
            "com.destroystokyo.paper.event.entity.EntityZapEvent");

        More.on("spawn_change",
            "com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent",
            "com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent",
            "com.destroystokyo.paper.event.entity.PreSpawnerSpawnEvent",
            "com.destroystokyo.paper.event.entity.SkeletonHorseTrapEvent");

        More.on("slime_split",
            "com.destroystokyo.paper.event.entity.SlimeChangeDirectionEvent",
            "com.destroystokyo.paper.event.entity.SlimePathfindEvent",
            "com.destroystokyo.paper.event.entity.SlimeSwimEvent",
            "com.destroystokyo.paper.event.entity.SlimeWanderEvent");

        More.on("egg_land",
            "com.destroystokyo.paper.event.entity.TurtleGoHomeEvent",
            "com.destroystokyo.paper.event.entity.TurtleLayEggEvent",
            "com.destroystokyo.paper.event.entity.TurtleStartDiggingEvent");

        More.on("effect",
            "com.destroystokyo.paper.event.entity.WitchConsumePotionEvent");

        More.on("brew",
            "com.destroystokyo.paper.event.entity.WitchReadyPotionEvent");

        More.on("potion_splash",
            "com.destroystokyo.paper.event.entity.WitchThrowPotionEvent");

        More.on("input",
            "com.destroystokyo.paper.event.player.IllegalPacketEvent");

        More.on("statistic",
            "com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent");
    }
}
