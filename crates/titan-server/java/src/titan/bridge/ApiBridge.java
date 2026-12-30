package titan.bridge;

import io.papermc.paper.InternalAPIBridge;

/**
 * What the game's API asks of the server behind its back. A plugin's making needs one of these
 * (its lifecycle events); the rest give back nothing until Titan has what they are for.
 */
public final class ApiBridge implements InternalAPIBridge {
    @Override
    public org.bukkit.block.Biome constructLegacyCustomBiome() {
        return null;
    }

    @Override
    public io.papermc.paper.world.damagesource.CombatEntry createCombatEntry(org.bukkit.entity.LivingEntity a0, org.bukkit.damage.DamageSource a1, float a2) {
        return null;
    }

    @Override
    public io.papermc.paper.world.damagesource.CombatEntry createCombatEntry(org.bukkit.damage.DamageSource a0, float a1, io.papermc.paper.world.damagesource.FallLocationType a2, float a3) {
        return null;
    }

    @Override
    public java.util.function.Predicate<io.papermc.paper.command.brigadier.CommandSourceStack> restricted(java.util.function.Predicate<io.papermc.paper.command.brigadier.CommandSourceStack> a0, boolean a1) {
        return a0;
    }

    @Override
    public io.papermc.paper.datacomponent.item.ResolvableProfile defaultMannequinProfile() {
        return null;
    }

    @Override
    public com.destroystokyo.paper.SkinParts.Mutable allSkinParts() {
        return null;
    }

    @Override
    public net.kyori.adventure.text.Component defaultMannequinDescription() {
        return null;
    }

    @Override
    public <MODERN, LEGACY> org.bukkit.GameRule<LEGACY> legacyGameRuleBridge(org.bukkit.GameRule<MODERN> a0, java.util.function.Function<LEGACY, MODERN> a1, java.util.function.Function<MODERN, LEGACY> a2, java.lang.Class<LEGACY> a3) {
        return null;
    }

    @Override
    public java.util.Set<org.bukkit.entity.Pose> validMannequinPoses() {
        return null;
    }

    @Override
    public io.papermc.paper.entity.poi.PoiType.Occupancy createOccupancy(java.lang.String a0) {
        return null;
    }

    @Override
    public org.bukkit.damage.DamageSource.Builder createDamageSourceBuilder(org.bukkit.damage.DamageType a0) {
        return new TitanServer.Damage(a0).builder;
    }

    @Override
    public org.bukkit.damage.DamageEffect getDamageEffect(java.lang.String a0) {
        return null;
    }

    @Override
    public java.lang.String getTranslationKey(org.bukkit.entity.EntityType a0) {
        return "";
    }

    @Override
    public org.bukkit.entity.SpawnCategory getSpawnCategory(org.bukkit.entity.EntityType a0) {
        return null;
    }

    @Override
    public org.bukkit.inventory.ItemStack deserializeItem(byte[] a0) {
        return Items.unpack(a0);
    }

    @Override
    public boolean hasDefaultEntityAttributes(org.bukkit.NamespacedKey a0) {
        return false;
    }

    @Override
    public org.bukkit.attribute.Attributable getDefaultEntityAttributes(org.bukkit.NamespacedKey a0) {
        return null;
    }

    @Override
    public java.lang.String getStatisticCriteriaKey(org.bukkit.Statistic a0) {
        return "";
    }

    @Override
    @SuppressWarnings("unchecked")
    public io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager<org.bukkit.plugin.Plugin> createPluginLifecycleEventManager(org.bukkit.plugin.java.JavaPlugin a0, java.util.function.BooleanSupplier a1) {
        return Lifecycle.manager(() -> a0);
    }

    @Override
    public org.bukkit.inventory.ItemStack createEmptyStack() {
        return Items.stack(org.bukkit.Material.AIR, 0);
    }

    @Override
    public net.kyori.adventure.text.Component resolveWithContext(net.kyori.adventure.text.Component a0, org.bukkit.command.CommandSender a1, org.bukkit.entity.Entity a2, boolean a3) throws java.io.IOException {
        return null;
    }

    @Override
    public net.kyori.adventure.text.flattener.ComponentFlattener componentFlattener() {
        return null;
    }

    @Override
    public <C> io.papermc.paper.persistence.PersistentDataKey<C> createPersistentDataKey(net.kyori.adventure.key.Key a0, org.bukkit.persistence.PersistentDataType<?, C> a1) {
        return null;
    }

    @Override
    public org.bukkit.enchantments.EnchantmentOffer[] rollEnchantmentOffers(org.bukkit.inventory.ItemStack a0, int a1, int a2, int a3) {
        return null;
    }

    @Override
    public java.util.function.Predicate<io.papermc.paper.command.brigadier.CommandSourceStack> hasPermission(java.lang.String a0) {
        return null;
    }

    @Override
    public com.destroystokyo.paper.util.VersionFetcher getVersionFetcher() { return new Version(); }

    /** What plugins are told when they ask what version of the server they are on. */
    private static final class Version implements com.destroystokyo.paper.util.VersionFetcher {
        @Override public long getCacheTime() { return -1L; }
        @Override public net.kyori.adventure.text.Component getVersionMessage() {
            return net.kyori.adventure.text.Component.text("Titan " + Host.backend.setting("version") + " (Minecraft " + Host.backend.setting("minecraft") + ")");
        }
    }
}
