package titan.bridge;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.block.BlockPhysicsEvent;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.event.entity.EntityRegainHealthEvent;
import org.bukkit.event.player.PlayerFishEvent;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.potion.PotionEffect;

/**
 * The rest of what happens, each by its name in the server's own list (`happen/table.rs`), with
 * what is said about it in that order. Which events a name is for is kept by name alone, so that
 * none of their classes is loaded for plugins that never listen for them.
 */
final class More {
    private More() { }

    private static final String P = "org.bukkit.event.player.", N = "org.bukkit.event.entity.", B = "org.bukkit.event.block.", I = "org.bukkit.event.inventory.", V = "org.bukkit.event.vehicle.", W = "org.bukkit.event.world.", R = "org.bukkit.event.raid.", D = "com.destroystokyo.paper.event.", X = "io.papermc.paper.event.";
    private static final Map<String, String[]> FOR = new LinkedHashMap<>();
    /** The events plugins have come to listen for, by the names of their classes. */
    static final Set<String> HEARD = ConcurrentHashMap.newKeySet();

    private static void on(String name, String... events) { FOR.put(name, events); }

    static {
        on("fish", P + "PlayerFishEvent", X + "entity.FishHookStateChangeEvent");
        on("item_damage", P + "PlayerItemDamageEvent", X + "entity.EntityDamageItemEvent");
        on("item_break", P + "PlayerItemBreakEvent");
        on("experience", P + "PlayerExpChangeEvent", D + "player.PlayerPickupExperienceEvent", D + "entity.ExperienceOrbMergeEvent");
        on("level", P + "PlayerLevelChangeEvent");
        on("fly", P + "PlayerToggleFlightEvent");
        on("glide", N + "EntityToggleGlideEvent");
        on("portal", P + "PlayerPortalEvent", P + "PlayerTeleportEvent", N + "EntityPortalEvent", N + "EntityPortalExitEvent");
        on("jump", D + "player.PlayerJumpEvent", D + "entity.EntityJumpEvent");
        on("item_despawn", N + "ItemDespawnEvent", N + "EntityRemoveEvent", D + "entity.EntityRemoveFromWorldEvent");
        on("transform", N + "EntityTransformEvent", N + "EntityRemoveEvent", D + "entity.EntityRemoveFromWorldEvent");
        on("target", N + "EntityTargetEvent", N + "EntityTargetLivingEntityEvent", D + "entity.SlimeTargetLivingEntityEvent", D + "entity.EndermanAttackPlayerEvent");
        on("vehicle_create", V + "VehicleCreateEvent");
        on("vehicle_destroy", V + "VehicleDestroyEvent", V + "VehicleDamageEvent", N + "EntityRemoveEvent", D + "entity.EntityRemoveFromWorldEvent");
        on("sponge", B + "SpongeAbsorbEvent");
        on("tree_grow", W + "StructureGrowEvent");
        on("respawned", D + "player.PlayerPostRespawnEvent");
        on("totem", N + "EntityResurrectEvent");
        on("shield_disable", "io.papermc.paper.event.player.PlayerShieldDisableEvent");
        on("open_sign", "io.papermc.paper.event.player.PlayerOpenSignEvent");
        on("unknown_command", "org.bukkit.event.command.UnknownCommandEvent");
        on("egg_land", P + "PlayerEggThrowEvent", D + "entity.ThrownEggHatchEvent");
        on("experience_bottle", N + "ExpBottleEvent");
        on("creeper_power", N + "CreeperPowerEvent");
        on("block_experience", B + "BlockExpEvent", D + "block.BlockDestroyEvent", X + "block.BlockBreakBlockEvent");
        on("moisture", B + "MoistureChangeEvent");
        on("potion_linger", N + "LingeringPotionSplashEvent");
        on("shear", P + "PlayerShearEntityEvent");
        on("leash", N + "PlayerLeashEntityEvent");
        on("unleash", P + "PlayerUnleashEntityEvent", N + "EntityUnleashEvent");
        on("swing", P + "PlayerAnimationEvent", "io.papermc.paper.event.player.PlayerArmSwingEvent");
        on("edit_book", P + "PlayerEditBookEvent");
        on("lectern_take", P + "PlayerTakeLecternBookEvent");
        on("recipe_learn", P + "PlayerRecipeDiscoverEvent");
        on("statistic", P + "PlayerStatisticIncrementEvent");
        on("armor_change", D + "player.PlayerArmorChangeEvent", X + "entity.EntityEquipmentChangedEvent");
        on("shoot_bow", N + "EntityShootBowEvent", D + "player.PlayerReadyArrowEvent");
        on("client_settings", P + "PlayerLocaleChangeEvent", D + "player.PlayerClientOptionsChangeEvent");
        on("heal", N + "EntityRegainHealthEvent");
        on("burn", N + "EntityCombustEvent", N + "EntityCombustByBlockEvent", N + "EntityCombustByEntityEvent");
        on("effect", N + "EntityPotionEffectEvent", X + "entity.EntityEffectTickEvent");
        on("potion_splash", N + "PotionSplashEvent", X + "entity.WaterBottleSplashEvent");
        on("tame", N + "EntityTameEvent");
        on("breed", N + "EntityBreedEvent");
        on("love", N + "EntityEnterLoveModeEvent");
        on("mount", N + "EntityMountEvent", V + "VehicleEnterEvent");
        on("dismount", N + "EntityDismountEvent", V + "VehicleExitEvent");
        on("explosion_prime", N + "ExplosionPrimeEvent");
        on("lightning", "org.bukkit.event.weather.LightningStrikeEvent");
        on("item_spawn", N + "ItemSpawnEvent", N + "EntitySpawnEvent", N + "ItemMergeEvent", D + "entity.EntityAddToWorldEvent");
        on("block_change", B + "BlockPhysicsEvent", B + "BlockRedstoneEvent");
        on("dispense", B + "BlockDispenseEvent", X + "block.BlockPreDispenseEvent", X + "block.BlockFailedDispenseEvent", B + "BlockDispenseArmorEvent", B + "BlockDispenseLootEvent");
        on("furnace_burn", I + "FurnaceBurnEvent");
        on("smelt", I + "FurnaceSmeltEvent");
        on("brew", I + "BrewEvent");
        on("fertilize", B + "BlockFertilizeEvent");
        on("note", B + "NotePlayEvent");
        on("bell", B + "BellRingEvent", X + "block.BellRingEvent", B + "BellResonateEvent", X + "block.BellRevealRaiderEvent");
        on("hopper_move", I + "InventoryMoveItemEvent", X + "inventory.PrepareHopperTransferEvent", I + "HopperInventorySearchEvent");
        on("portal_create", W + "PortalCreateEvent", N + "EntityCreatePortalEvent", X + "entity.EntityPortalReadyEvent");
        on("spawn_change", W + "SpawnChangeEvent");
        on("world_save", W + "WorldSaveEvent");
        on("tab_complete", "org.bukkit.event.server.TabCompleteEvent", D + "server.AsyncTabCompleteEvent", D + "brigadier.AsyncPlayerSendSuggestionsEvent");
        on("harvest", P + "PlayerHarvestBlockEvent");
        on("name_creature", X + "player.PlayerNameEntityEvent");
        on("riptide", P + "PlayerRiptideEvent");
        on("elytra_boost", D + "player.PlayerElytraBoostEvent");
        on("mend", P + "PlayerItemMendEvent");
        on("swim", N + "EntityToggleSwimEvent");
        on("beacon_set", X + "player.PlayerChangeBeaconEffectEvent", D + "block.BeaconEffectEvent", X + "block.BeaconActivatedEvent", X + "block.BeaconDeactivatedEvent");
        on("furnace_extract", I + "FurnaceExtractEvent");
        on("set_spawn", D + "player.PlayerSetSpawnEvent", P + "PlayerSpawnChangeEvent");
        on("lectern_put", X + "player.PlayerInsertLecternBookEvent");
        on("lectern_page", X + "player.PlayerLecternPageChangeEvent");
        on("creative_slot", I + "InventoryCreativeEvent", I + "InventoryClickEvent", X + "player.PlayerInventorySlotChangeEvent");
        on("enchant", "org.bukkit.event.enchantment.EnchantItemEvent");
        on("trade", X + "player.PlayerTradeEvent", X + "player.PlayerPurchaseEvent");
        on("slime_split", N + "SlimeSplitEvent");
        on("barter", N + "PiglinBarterEvent");
        on("wool_regrow", N + "SheepRegrowWoolEvent");
        on("creeper_lit", D + "entity.CreeperIgniteEvent", X + "entity.EntityIgniteEvent");
        on("entity_teleport", N + "EntityTeleportEvent", D + "entity.EntityTeleportEndGatewayEvent", D + "player.PlayerTeleportEndGatewayEvent");
        on("firework_burst", N + "FireworkExplodeEvent");
        on("vehicle_move", V + "VehicleMoveEvent", V + "VehicleUpdateEvent", V + "VehicleBlockCollisionEvent", V + "VehicleEntityCollisionEvent");
        on("hopper_pickup", I + "InventoryPickupItemEvent");
        on("compost", X + "block.CompostItemEvent", X + "entity.EntityCompostItemEvent");
        on("cauldron", B + "CauldronLevelChangeEvent", B + "FluidLevelChangeEvent");
        on("campfire_cook", B + "BlockCookEvent", B + "CampfireStartEvent", B + "InventoryBlockStartEvent");
        on("tnt_prime", B + "TNTPrimeEvent", D + "block.TNTPrimeEvent");
        on("crafter", B + "CrafterCraftEvent", X + "inventory.ItemCraftedEvent");
        on("commands_shown", P + "PlayerCommandSendEvent", D + "brigadier.AsyncPlayerSendCommandsEvent");
        on("client_loaded", X + "player.PlayerClientLoadedWorldEvent");
        on("input", P + "PlayerInputEvent");
        on("pick_block", X + "player.PlayerPickBlockEvent");
        on("pick_entity", X + "player.PlayerPickEntityEvent");
        on("trade_select", I + "TradeSelectEvent", X + "inventory.TradeResultUpdateEvent");
        on("recipe_click", D + "player.PlayerRecipeBookClickEvent", P + "PlayerRecipeBookClickEvent", P + "PlayerRecipeBookSettingsChangeEvent");
        on("spectate", D + "player.PlayerStartSpectatingEntityEvent");
        on("spectate_end", D + "player.PlayerStopSpectatingEntityEvent");
        on("wool_dye", N + "SheepDyeWoolEvent", X + "entity.EntityDyeEvent");
        on("cloud_touch", N + "AreaEffectCloudApplyEvent");
        on("frost_walk", B + "EntityBlockFormEvent", B + "BlockFormEvent");
        on("window_open", I + "InventoryOpenEvent");
        on("window_close", I + "InventoryCloseEvent");
        on("window_click", I + "InventoryClickEvent", I + "CraftItemEvent", I + "SmithItemEvent", X + "player.CartographyItemEvent", X + "player.PlayerStonecutterRecipeSelectEvent", X + "player.PlayerLoomPatternSelectEvent", X + "inventory.PlayerBundleItemSelectEvent");
        on("window_drag", I + "InventoryDragEvent");
        on("result_prepare", I + "PrepareItemCraftEvent", I + "PrepareAnvilEvent", I + "PrepareSmithingEvent", I + "PrepareGrindstoneEvent", D + "inventory.PrepareResultEvent", D + "inventory.PrepareGrindstoneEvent", I + "PrepareInventoryResultEvent", "org.bukkit.event.enchantment.PrepareItemEnchantEvent");
        on("brew_fuel", I + "BrewingStandFuelEvent");
        on("time_skip", W + "TimeSkipEvent", W + "ClockTimeSkipEvent");
        on("game_rule", X + "world.WorldGameRuleChangeEvent");
        on("difficulty", X + "world.WorldDifficultyChangeEvent");
        on("border_size", X + "world.border.WorldBorderBoundsChangeEvent", X + "world.border.WorldBorderBoundsChangeFinishEvent");
        on("border_center", X + "world.border.WorldBorderCenterChangeEvent");
        on("whitelist", D + "server.WhitelistToggleEvent", X + "server.WhitelistStateUpdateEvent");
        on("remote_command", "org.bukkit.event.server.RemoteServerCommandEvent", "org.bukkit.event.server.ServerCommandEvent");
        on("tick", D + "server.ServerTickStartEvent", D + "server.ServerTickEndEvent");
        on("craft", I + "CraftItemEvent", X + "inventory.ItemCraftedEvent");
    }

    /** The names of what some plugin listens for, to be told to the server. */
    static String heard() {
        StringBuilder out = new StringBuilder();
        for (var one : FOR.entrySet()) {
            for (String event : one.getValue()) {
                if (HEARD.contains(event)) {
                    out.append(out.isEmpty() ? "" : " ").append(one.getKey());
                    break;
                }
            }
        }
        return out.toString();
    }

    private static boolean wants(String event) { return HEARD.contains(event); }

    private static String out(Event event) {
        Host.plugins.callEvent(event);
        return event instanceof Cancellable c && c.isCancelled() ? "no" : null;
    }

    private static int n(String word) { return Integer.parseInt(word); }
    private static double d(String word) { return Double.parseDouble(word); }
    private static TitanWorld world(String dim) { return Host.worlds[Math.max(0, Math.min(2, n(dim)))]; }
    private static TitanPlayer player(String id) { return id.length() == 36 ? Host.players.get(UUID.fromString(id)) : null; }
    private static Block block(TitanWorld in, String[] w, int i) { return new TitanBlock(in, n(w[i]), n(w[i + 1]), n(w[i + 2])).api; }
    private static ItemStack item(String text) { return text.equals("-") ? new ItemStack(org.bukkit.Material.AIR) : Items.api(Items.read(text)); }
    /** The place in their hands or on them that a slot of a player's window is. */
    private static EquipmentSlot hand(String slot) { return slot.equals("45") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND; }

    /** What is no longer (or not yet) in the world, as far as it can be told of. */
    private static Entity ghost(TitanWorld in, String id, String kind, String[] w, int i) { return ghost(in, id, kind, w, i, null); }

    private static Entity ghost(TitanWorld in, String id, String kind, String[] w, int i, ItemStack held) {
        Creature it = new Creature(n(id), kind, d(w[i]), d(w[i + 1]), d(w[i + 2]));
        it.in = in;
        it.told = held;
        return it.api;
    }

    static String of(String name, String[] w) {
        return switch (name) {
            case "craft", "commands_shown", "client_loaded", "input", "pick_block", "pick_entity", "trade_select", "recipe_click", "spectate", "spectate_end", "wool_dye", "window_open", "window_close", "window_click", "window_drag", "result_prepare", "harvest", "name_creature", "riptide", "elytra_boost", "mend", "swim", "beacon_set", "furnace_extract", "set_spawn", "lectern_put", "lectern_page", "creative_slot", "enchant", "trade", "fish", "item_damage", "item_break", "experience", "level", "fly", "glide", "portal", "shear", "leash", "unleash", "swing", "jump", "edit_book", "lectern_take", "recipe_learn", "statistic", "armor_change", "shoot_bow", "client_settings", "fertilize", "tab_complete", "respawned", "totem", "shield_disable", "open_sign", "egg_land", "block_experience" -> {
                TitanPlayer who = player(w[0]);
                yield who == null ? null : theirs(name, who, who.api, w);
            }
            case "barter", "wool_regrow", "creeper_lit", "entity_teleport", "vehicle_move", "heal", "burn", "effect", "creeper_power", "tame", "breed", "love", "mount", "dismount", "item_spawn", "item_despawn", "transform", "target", "vehicle_create", "vehicle_destroy" -> {
                Entity it = Being.of(w[0]);
                yield it == null ? null : alive(name, it, w);
            }
            case "cloud_touch", "frost_walk", "slime_split", "firework_burst", "hopper_pickup", "compost", "cauldron", "campfire_cook", "tnt_prime", "crafter", "brew_fuel", "potion_splash", "explosion_prime", "lightning", "block_change", "dispense", "furnace_burn", "smelt", "brew", "note", "bell", "hopper_move", "portal_create", "sponge", "tree_grow", "experience_bottle", "moisture", "potion_linger" -> somewhere(name, world(w[0]), w);
            case "spawn_change" -> {
                org.bukkit.World world = Host.worlds[0].api;
                yield out(new org.bukkit.event.world.SpawnChangeEvent(world, new Location(world, d(w[0]), d(w[1]), d(w[2]))));
            }
            case "time_skip" -> out(new org.bukkit.event.world.TimeSkipEvent(Host.worlds[0].api, null, org.bukkit.event.world.ClockTimeSkipEvent.SkipReason.NIGHT_SKIP, Long.parseLong(w[0])));
            case "game_rule" -> {
                var rule = org.bukkit.GameRule.getByName(w[0]);
                if (rule == null) yield null;
                var event = new io.papermc.paper.event.world.WorldGameRuleChangeEvent(Host.worlds[0].api, null, rule, w[1]);
                yield out(event) != null ? "no" : event.getValue().equals(w[1]) ? null : "=" + event.getValue();
            }
            case "difficulty" -> out(new io.papermc.paper.event.world.WorldDifficultyChangeEvent(Host.worlds[0].api, null, org.bukkit.Difficulty.valueOf(w[0].toUpperCase(java.util.Locale.ROOT))));
            case "border_size" -> {
                org.bukkit.World world = Host.worlds[0].api;
                long ticks = Long.parseLong(w[2]);
                if (wants(X + "world.border.WorldBorderBoundsChangeFinishEvent")) out(new io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent(world, world.getWorldBorder(), d(w[0]), d(w[1]), ticks));
                yield out(new io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent(world, world.getWorldBorder(), ticks > 0 ? io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.Type.STARTED_MOVE : io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.Type.INSTANT_MOVE, d(w[0]), d(w[1]), ticks));
            }
            case "border_center" -> {
                org.bukkit.World world = Host.worlds[0].api;
                yield out(new io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent(world, world.getWorldBorder(), world.getWorldBorder().getCenter(), new Location(world, d(w[0]), 0, d(w[1]))));
            }
            case "whitelist" -> {
                if (wants(X + "server.WhitelistStateUpdateEvent") && out(new io.papermc.paper.event.server.WhitelistStateUpdateEvent(null, w[0].equals("true") ? io.papermc.paper.event.server.WhitelistStateUpdateEvent.WhitelistStatus.ADDED : io.papermc.paper.event.server.WhitelistStateUpdateEvent.WhitelistStatus.REMOVED)) != null) yield "no";
                yield out(new com.destroystokyo.paper.event.server.WhitelistToggleEvent(w[0].equals("true")));
            }
            case "remote_command" -> {
                if (wants("org.bukkit.event.server.ServerCommandEvent") && out(new org.bukkit.event.server.ServerCommandEvent(Host.console.api, w[0])) != null) yield "no";
                var event = new org.bukkit.event.server.RemoteServerCommandEvent(Host.console.api, w[0]);
                yield out(event) != null ? "no" : event.getCommand().equals(w[0]) ? null : "=" + event.getCommand();
            }
            case "unknown_command" -> {
                TitanPlayer who = null;
                for (TitanPlayer one : Host.players.values()) if (one.api.getName().equals(w[0])) who = one;
                org.bukkit.command.CommandSender by = who == null ? Host.console.api : who.api;
                Location at = who == null ? Host.worlds[0].api.getSpawnLocation() : who.api.getLocation();
                var from = Stub.of(io.papermc.paper.command.brigadier.CommandSourceStack.class, new Asker(by, at));
                String usual = "Unknown command. Type \"/help\" for help.";
                var event = new org.bukkit.event.command.UnknownCommandEvent(from, w[1], net.kyori.adventure.text.Component.text(usual));
                out(event);
                String said = event.message() == null ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().serialize(event.message());
                yield said == null || said.isEmpty() ? "no" : said.equals(usual) ? null : "=" + said;
            }
            case "world_save" -> {
                for (TitanWorld world : Host.worlds) out(new org.bukkit.event.world.WorldSaveEvent(world.api));
                yield null;
            }
            case "tick" -> {
                if (wants(D + "server.ServerTickEndEvent") && ticks > 0) out(new com.destroystokyo.paper.event.server.ServerTickEndEvent(ticks, d(Game.ask("mspt", "", "")), 0));
                ticks++;
                if (wants(D + "server.ServerTickStartEvent")) out(new com.destroystokyo.paper.event.server.ServerTickStartEvent(ticks));
                yield null;
            }
            default -> null;
        };
    }

    private static int ticks;

    /** The keys a player holds. */
    public record Keys(int all) {
        public boolean isForward() { return (all & 1) != 0; }
        public boolean isBackward() { return (all & 2) != 0; }
        public boolean isLeft() { return (all & 4) != 0; }
        public boolean isRight() { return (all & 8) != 0; }
        public boolean isJump() { return (all & 16) != 0; }
        public boolean isSneak() { return (all & 32) != 0; }
        public boolean isSprint() { return (all & 64) != 0; }
    }

    /** Who a command is from, as Paper's own commands have it. */
    public record Asker(org.bukkit.command.CommandSender getSender, Location getLocation) {
        public Entity getExecutor() { return getSender instanceof Entity e ? e : null; }
    }

    /** What a piece of equipment was and became. */
    private record Worn(ItemStack oldItem, ItemStack newItem) implements io.papermc.paper.event.entity.EntityEquipmentChangedEvent.EquipmentChange { }

    private static String theirs(String name, TitanPlayer who, Player api, String[] w) {
        switch (name) {
            case "craft": {
                ItemStack made = item(w[1]);
                if (wants(X + "inventory.ItemCraftedEvent")) out(new io.papermc.paper.event.inventory.ItemCraftedEvent(api, made));
                var event = new org.bukkit.event.inventory.CraftItemEvent(Recipes.named(made.getType().getKey().getKey()), api.getOpenInventory(), org.bukkit.event.inventory.InventoryType.SlotType.RESULT, 0, org.bukkit.event.inventory.ClickType.LEFT, org.bukkit.event.inventory.InventoryAction.PICKUP_ALL, 1);
                ItemStack result = event.getInventory().getResult();
                return out(event) != null ? "no" : made.equals(result) ? null : "=" + Items.of(result == null ? new ItemStack(Material.AIR) : result).text();
            }
            case "commands_shown": {
                List<String> all = new ArrayList<>(List.of(w[1].split(" ")));
                int before = all.size();
                if (wants(D + "brigadier.AsyncPlayerSendCommandsEvent")) out(new com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent<Object>(api, new com.mojang.brigadier.tree.RootCommandNode<Object>(), false));
                out(new org.bukkit.event.player.PlayerCommandSendEvent(api, all));
                return all.size() == before ? null : all.isEmpty() ? "no" : "=" + String.join(" ", all);
            }
            case "client_loaded": return out(new io.papermc.paper.event.player.PlayerClientLoadedWorldEvent(api, false));
            case "input": return out(new org.bukkit.event.player.PlayerInputEvent(api, Stub.of(org.bukkit.Input.class, new Keys(n(w[1])))));
            case "pick_block": return out(new io.papermc.paper.event.player.PlayerPickBlockEvent(api, block(who.world(), w, 1), new ItemStack(block(who.world(), w, 1).getType().isItem() ? block(who.world(), w, 1).getType() : org.bukkit.Material.AIR), w[4].equals("true"), api.getInventory().getHeldItemSlot(), -1));
            case "pick_entity": return Being.of(w[1]) instanceof Entity it ? out(new io.papermc.paper.event.player.PlayerPickEntityEvent(api, it, new ItemStack(org.bukkit.Material.AIR), w[2].equals("true"), api.getInventory().getHeldItemSlot(), -1)) : null;
            case "trade_select": {
                if (!(Windows.real(who).api instanceof org.bukkit.inventory.view.MerchantView view)) return null;
                int offer = n(w[2]);
                if (wants(X + "inventory.TradeResultUpdateEvent")) {
                    List<org.bukkit.inventory.MerchantRecipe> recipes = view.getMerchant().getRecipes();
                    if (offer >= 0 && offer < recipes.size()) {
                        org.bukkit.inventory.MerchantRecipe recipe = recipes.get(offer);
                        out(new io.papermc.paper.event.inventory.TradeResultUpdateEvent(view, recipe, recipe.getResult()));
                    }
                }
                return out(new org.bukkit.event.inventory.TradeSelectEvent(view, offer));
            }
            case "recipe_click": {
                NamespacedKey key = NamespacedKey.fromString(w[1]);
                if (wants(P + "PlayerRecipeBookClickEvent")) out(new org.bukkit.event.player.PlayerRecipeBookClickEvent(api, key == null ? null : Recipes.named(key), w[2].equals("true")));
                if (wants(P + "PlayerRecipeBookSettingsChangeEvent")) out(new org.bukkit.event.player.PlayerRecipeBookSettingsChangeEvent(api, org.bukkit.event.player.PlayerRecipeBookSettingsChangeEvent.RecipeBookType.CRAFTING, true, w[2].equals("true")));
                return out(new com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent(api, key, w[2].equals("true")));
            }
            case "spectate": return Being.of(w[1]) instanceof Entity it ? out(new com.destroystokyo.paper.event.player.PlayerStartSpectatingEntityEvent(api, api, it)) : null;
            case "spectate_end": return Being.of(w[1]) instanceof Entity it ? out(new com.destroystokyo.paper.event.player.PlayerStopSpectatingEntityEvent(api, it)) : null;
            case "wool_dye": return Being.of(w[1]) instanceof org.bukkit.entity.Sheep sheep ? out(new org.bukkit.event.entity.SheepDyeWoolEvent(sheep, org.bukkit.DyeColor.valueOf(w[2].toUpperCase(java.util.Locale.ROOT)), api)) : null;
            case "window_open": return out(new org.bukkit.event.inventory.InventoryOpenEvent(Windows.real(who).api));
            case "window_close": {
                Windows.Look shut = Windows.real(who);
                String said = out(new org.bukkit.event.inventory.InventoryCloseEvent(shut.api, org.bukkit.event.inventory.InventoryCloseEvent.Reason.PLAYER));
                if (shut.token() != 0) {
                    who.left(shut);
                }
                return said;
            }
            case "window_click": {
                int mode = switch (w[6]) {
                    case "shift_left", "shift_right" -> 1;
                    case "number", "swap_offhand" -> 2;
                    case "middle" -> 3;
                    case "drop", "drop_all" -> 4;
                    case "double" -> 6;
                    default -> 0;
                };
                Windows.Look look = Windows.real(who);
                if (wants(X + "player.PlayerStonecutterRecipeSelectEvent") && w[1].equals("stonecutter") && look.api.getTopInventory() instanceof org.bukkit.inventory.StonecutterInventory stonecutter) {
                    out(new io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent(api, stonecutter, null));
                }
                if (wants(X + "player.PlayerLoomPatternSelectEvent") && w[1].equals("loom") && look.api.getTopInventory() instanceof org.bukkit.inventory.LoomInventory loom) {
                    out(new io.papermc.paper.event.player.PlayerLoomPatternSelectEvent(api, loom, org.bukkit.block.banner.PatternType.BASE));
                }
                if (wants(X + "inventory.PlayerBundleItemSelectEvent") && item(w[8]).getType() == org.bukkit.Material.BUNDLE) {
                    out(new io.papermc.paper.event.inventory.PlayerBundleItemSelectEvent(look.api, item(w[8]), n(w[6]), null, item(w[8]), n(w[6]), n(w[6]), io.papermc.paper.event.inventory.PlayerBundleItemSelectEvent.Direction.UNKNOWN));
                }
                return out(Windows.click(look, n(w[5]), n(w[7]), mode));
            }
            case "window_drag": return out(Windows.drag(Windows.real(who), w[5].equals("right"), w[6]));
            case "result_prepare": {
                if (wants("org.bukkit.event.enchantment.PrepareItemEnchantEvent") && api.getOpenInventory() instanceof org.bukkit.inventory.view.EnchantmentView view && view.getTopInventory() instanceof org.bukkit.inventory.EnchantingInventory enchanting) {
                    out(new org.bukkit.event.enchantment.PrepareItemEnchantEvent(api, view, enchanting.getLocation() == null ? null : enchanting.getLocation().getBlock(), enchanting.getItem(0), view.getOffers(), n(w[3])));
                }
                return Windows.prepared(who, w[2], n(w[3]));
            }
            case "fish": {
                Entity it = Being.of(w[2]);
                PlayerFishEvent.State state = switch (w[1]) {
                    case "cast" -> PlayerFishEvent.State.FISHING;
                    case "caught" -> PlayerFishEvent.State.CAUGHT_FISH;
                    case "hooked" -> PlayerFishEvent.State.CAUGHT_ENTITY;
                    case "ground" -> PlayerFishEvent.State.IN_GROUND;
                    default -> PlayerFishEvent.State.REEL_IN;
                };
                boolean caught = state == PlayerFishEvent.State.CAUGHT_FISH || state == PlayerFishEvent.State.CAUGHT_ENTITY;
                // (Reeled in, the hook is gone from the world by the time it is asked about.)
                org.bukkit.entity.FishHook hook = !caught && it instanceof org.bukkit.entity.FishHook h ? h : (org.bukkit.entity.FishHook) ghost(who.world(), "-1", "fishing_bobber", new String[] {"" + api.getX(), "" + api.getY(), "" + api.getZ()}, 0);
                if (wants(X + "entity.FishHookStateChangeEvent")) {
                    var hookState = state == PlayerFishEvent.State.CAUGHT_ENTITY ? org.bukkit.entity.FishHook.HookState.HOOKED_ENTITY : state == PlayerFishEvent.State.FISHING ? org.bukkit.entity.FishHook.HookState.BOBBING : org.bukkit.entity.FishHook.HookState.UNHOOKED;
                    if (out(new io.papermc.paper.event.entity.FishHookStateChangeEvent(hook, hookState)) != null) return "no";
                }
                return out(new PlayerFishEvent(api, caught ? it : null, hook, EquipmentSlot.HAND, state));
            }
            case "item_damage": {
                int damage = n(w[2]);
                if (wants(X + "entity.EntityDamageItemEvent")) {
                    var paper = new io.papermc.paper.event.entity.EntityDamageItemEvent(api, item(w[3]), damage);
                    if (out(paper) != null) return "no";
                    damage = paper.getDamage();
                }
                var event = new org.bukkit.event.player.PlayerItemDamageEvent(api, item(w[3]), damage);
                return out(event) != null ? "no" : event.getDamage() == n(w[2]) ? null : "=" + event.getDamage();
            }
            case "item_break": return out(new org.bukkit.event.player.PlayerItemBreakEvent(api, item(w[2])));
            case "experience": {
                if (wants(D + "player.PlayerPickupExperienceEvent")) {
                    Location at = api.getLocation();
                    if (ghost(who.world(), "-1", "experience_orb", new String[] {"" + at.getX(), "" + at.getY(), "" + at.getZ()}, 0) instanceof org.bukkit.entity.ExperienceOrb orb) {
                        if (wants(D + "entity.ExperienceOrbMergeEvent") && ghost(who.world(), "-1", "experience_orb", new String[] {"" + at.getX(), "" + at.getY(), "" + at.getZ()}, 0) instanceof org.bukkit.entity.ExperienceOrb other
                            && out(new com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent(orb, other)) != null) return "no";
                        if (out(new com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent(api, orb)) != null) return "no";
                    }
                }
                var event = new org.bukkit.event.player.PlayerExpChangeEvent(api, n(w[1]));
                out(event);
                return event.getAmount() == n(w[1]) ? null : "=" + Math.max(0, event.getAmount());
            }
            case "level": return out(new org.bukkit.event.player.PlayerLevelChangeEvent(api, n(w[1]), n(w[2])));
            case "fly": return out(new org.bukkit.event.player.PlayerToggleFlightEvent(api, w[1].equals("true")));
            case "glide": return out(new org.bukkit.event.entity.EntityToggleGlideEvent(api, w[1].equals("true")));
            case "portal": {
                TitanWorld from = world(w[1]), to = world(w[2]);
                Location at = api.getLocation();
                double scale = w[3].equals("nether_portal") ? from.api.getCoordinateScale() / to.api.getCoordinateScale() : 1;
                Location there = w[3].equals("end_portal") ? to.api.getSpawnLocation() : new Location(to.api, at.getX() * scale, at.getY(), at.getZ() * scale, at.getYaw(), at.getPitch());
                if (wants(N + "EntityPortalEvent") && out(new org.bukkit.event.entity.EntityPortalEvent(api, at, there, 0, false, 0, w[3].equals("end_portal") ? org.bukkit.PortalType.ENDER : org.bukkit.PortalType.NETHER)) != null) return "no";
                if (wants(P + "PlayerTeleportEvent") && out(new PlayerTeleportEvent(api, at, there, PlayerTeleportEvent.TeleportCause.valueOf(w[3].toUpperCase(java.util.Locale.ROOT)))) != null) return "no";
                if (wants(N + "EntityPortalExitEvent") && out(new org.bukkit.event.entity.EntityPortalExitEvent(api, at, there, api.getVelocity(), api.getVelocity())) != null) return "no";
                return out(new org.bukkit.event.player.PlayerPortalEvent(api, at, there, PlayerTeleportEvent.TeleportCause.valueOf(w[3].toUpperCase(java.util.Locale.ROOT))));
            }
            case "shear": {
                Entity it = Being.of(w[1]);
                return it == null ? null : out(new org.bukkit.event.player.PlayerShearEntityEvent(api, it, item(w[2]), EquipmentSlot.HAND, new ArrayList<>()));
            }
            case "leash": {
                Entity it = Being.of(w[1]);
                return it == null ? null : out(new org.bukkit.event.entity.PlayerLeashEntityEvent(it, api, api));
            }
            case "unleash": {
                Entity it = Being.of(w[1]);
                return it == null ? null : out(new org.bukkit.event.player.PlayerUnleashEntityEvent(it, api, EquipmentSlot.HAND));
            }
            case "harvest": return out(new org.bukkit.event.player.PlayerHarvestBlockEvent(api, block(who.world(), w, 1), EquipmentSlot.HAND, new ArrayList<>(List.of(item(w[4])))));
            case "name_creature": {
                if (!(Being.of(w[1]) instanceof LivingEntity it)) return null;
                var words = net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection();
                var event = new io.papermc.paper.event.player.PlayerNameEntityEvent(api, it, words.deserialize(w[2]), true);
                if (out(event) != null) return "no";
                String now = event.getName() == null ? w[2] : words.serialize(event.getName());
                return now.equals(w[2]) ? null : "=" + now;
            }
            case "riptide": return out(new org.bukkit.event.player.PlayerRiptideEvent(api, item(w[1]), api.getVelocity()));
            case "elytra_boost": {
                Location at = api.getLocation();
                Entity rocket = ghost(who.world(), "-1", "firework_rocket", new String[] {"" + at.getX(), "" + at.getY(), "" + at.getZ()}, 0, item(w[1]));
                return rocket instanceof org.bukkit.entity.Firework firework ? out(new com.destroystokyo.paper.event.player.PlayerElytraBoostEvent(api, item(w[1]), firework, EquipmentSlot.HAND)) : null;
            }
            case "mend": {
                EquipmentSlot slot = switch (w[1]) {
                    case "5" -> EquipmentSlot.HEAD;
                    case "6" -> EquipmentSlot.CHEST;
                    case "7" -> EquipmentSlot.LEGS;
                    case "8" -> EquipmentSlot.FEET;
                    default -> hand(w[1]);
                };
                Location at = api.getLocation();
                Entity orb = ghost(who.world(), "-1", "experience_orb", new String[] {"" + at.getX(), "" + at.getY(), "" + at.getZ()}, 0);
                if (!(orb instanceof org.bukkit.entity.ExperienceOrb xp)) return null;
                var event = new org.bukkit.event.player.PlayerItemMendEvent(api, item(w[2]), slot, xp, n(w[3]), Math.max(1, n(w[3]) / 2));
                return out(event) != null ? "no" : event.getRepairAmount() == n(w[3]) ? null : "=" + Math.max(0, event.getRepairAmount());
            }
            case "swim": return out(new org.bukkit.event.entity.EntityToggleSwimEvent(api, w[1].equals("true")));
            case "beacon_set": {
                Block at = block(who.world(), w, 1);
                org.bukkit.potion.PotionEffectType first = effect(w[4]), second = effect(w[5]);
                if (wants(D + "block.BeaconEffectEvent")) {
                    if (first != null && out(new com.destroystokyo.paper.event.block.BeaconEffectEvent(at, new org.bukkit.potion.PotionEffect(first, 0, 0), api, true)) != null) return "no";
                    if (second != null && out(new com.destroystokyo.paper.event.block.BeaconEffectEvent(at, new org.bukkit.potion.PotionEffect(second, 0, 0), api, false)) != null) return "no";
                }
                if (wants(X + "block.BeaconActivatedEvent")) out(new io.papermc.paper.event.block.BeaconActivatedEvent(at));
                if (first == null && second == null && wants(X + "block.BeaconDeactivatedEvent")) out(new io.papermc.paper.event.block.BeaconDeactivatedEvent(at));
                return out(new io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent(api, first, second, at));
            }
            case "furnace_extract": {
                var event = new org.bukkit.event.inventory.FurnaceExtractEvent(api, block(who.world(), w, 1), item(w[4]), n(w[5]), n(w[6]));
                out(event);
                return event.getExpToDrop() == n(w[6]) ? null : "=" + Math.max(0, event.getExpToDrop());
            }
            case "set_spawn": {
                Location at = new Location(world(w[1]).api, d(w[2]), d(w[3]), d(w[4]));
                String why = w[5].toUpperCase(java.util.Locale.ROOT);
                boolean forced = why.equals("COMMAND");
                if (wants(P + "PlayerSpawnChangeEvent") && out(new org.bukkit.event.player.PlayerSpawnChangeEvent(api, at, forced, org.bukkit.event.player.PlayerSpawnChangeEvent.Cause.valueOf(why))) != null) return "no";
                return wants(D + "player.PlayerSetSpawnEvent") ? out(new com.destroystokyo.paper.event.player.PlayerSetSpawnEvent(api, com.destroystokyo.paper.event.player.PlayerSetSpawnEvent.Cause.valueOf(why), at, forced, !forced, null)) : null;
            }
            case "lectern_put": return out(new io.papermc.paper.event.player.PlayerInsertLecternBookEvent(api, block(who.world(), w, 1), item(w[4])));
            case "lectern_page": {
                if (!(block(who.world(), w, 1).getState() instanceof org.bukkit.block.Lectern lectern) || !(lectern.getInventory() instanceof org.bukkit.inventory.LecternInventory held)) return null;
                int from = n(w[4]), to = n(w[5]);
                var way = to < from ? io.papermc.paper.event.player.PlayerLecternPageChangeEvent.PageChangeDirection.LEFT : io.papermc.paper.event.player.PlayerLecternPageChangeEvent.PageChangeDirection.RIGHT;
                var event = new io.papermc.paper.event.player.PlayerLecternPageChangeEvent(api, held, lectern, held.getItem(0), way, from, to);
                return out(event) != null ? "no" : event.getNewPage() == to ? null : "=" + event.getNewPage();
            }
            case "creative_slot": {
                // (Thrown out of the window is a slot below none.)
                int slot = n(w[1]);
                if (wants(X + "player.PlayerInventorySlotChangeEvent")) out(new io.papermc.paper.event.player.PlayerInventorySlotChangeEvent(api, slot, item(w[2]), item(w[2])));
                org.bukkit.inventory.InventoryView view = api.getOpenInventory();
                return view == null ? null : out(new org.bukkit.event.inventory.InventoryCreativeEvent(view, slot < 0 ? org.bukkit.event.inventory.InventoryType.SlotType.OUTSIDE : slot >= 36 && slot < 45 ? org.bukkit.event.inventory.InventoryType.SlotType.QUICKBAR : slot >= 5 && slot < 9 ? org.bukkit.event.inventory.InventoryType.SlotType.ARMOR : org.bukkit.event.inventory.InventoryType.SlotType.CONTAINER, slot < 0 ? -999 : slot, item(w[2])));
            }
            case "enchant": {
                ItemStack made = item(w[6]), plain = made.clone();
                Map<org.bukkit.enchantments.Enchantment, Integer> on = new HashMap<>(made.getItemMeta() instanceof org.bukkit.inventory.meta.EnchantmentStorageMeta book ? book.getStoredEnchants() : made.getEnchantments());
                if (on.isEmpty()) return null;
                for (var one : on.keySet()) plain.removeEnchantment(one);
                var first = on.entrySet().iterator().next();
                return out(new org.bukkit.event.enchantment.EnchantItemEvent(api, api.getOpenInventory(), block(who.world(), w, 1), plain, n(w[4]), on, first.getKey(), first.getValue(), n(w[5]) - 1));
            }
            case "trade": if (n(w[1]) < -1) return who.work != null && who.work.shop != null ? out(new io.papermc.paper.event.player.PlayerPurchaseEvent(api, who.work.shop.api, new org.bukkit.inventory.MerchantRecipe(item(w[2]), 0, 1, true), true, true)) : null;
                return Being.of(w[1]) instanceof org.bukkit.entity.AbstractVillager villager ? out(new io.papermc.paper.event.player.PlayerTradeEvent(api, villager, new org.bukkit.inventory.MerchantRecipe(item(w[2]), 0, 1, true), true, true)) : null;
            case "swing": return out(new io.papermc.paper.event.player.PlayerArmSwingEvent(api, EquipmentSlot.HAND));
            case "jump": {
                if (wants(D + "entity.EntityJumpEvent") && out(new com.destroystokyo.paper.event.entity.EntityJumpEvent(api)) != null) return "no";
                return out(new com.destroystokyo.paper.event.player.PlayerJumpEvent(api, api.getLocation(), api.getLocation()));
            }
            case "respawned": return out(new com.destroystokyo.paper.event.player.PlayerPostRespawnEvent(api, api.getLocation(), false, false, false, org.bukkit.event.player.PlayerRespawnEvent.RespawnReason.DEATH));
            case "totem": return out(new org.bukkit.event.entity.EntityResurrectEvent(api, hand(w[1])));
            case "shield_disable": {
                var event = new io.papermc.paper.event.player.PlayerShieldDisableEvent(api, null, n(w[1]));
                return out(event) != null ? "no" : event.getCooldown() == n(w[1]) ? null : "=" + event.getCooldown();
            }
            case "open_sign": return block(who.world(), w, 1).getState() instanceof org.bukkit.block.Sign sign ? out(new io.papermc.paper.event.player.PlayerOpenSignEvent(api, sign, w[4].equals("true") ? org.bukkit.block.sign.Side.FRONT : org.bukkit.block.sign.Side.BACK, io.papermc.paper.event.player.PlayerOpenSignEvent.Cause.INTERACT)) : null;
            case "egg_land": {
                int chicks = n(w[5]);
                if (!(ghost(who.world(), w[1], "egg", w, 2) instanceof org.bukkit.entity.Egg egg)) return null;
                boolean hatch = chicks > 0;
                byte count = (byte) Math.max(1, chicks);
                org.bukkit.entity.EntityType kind = org.bukkit.entity.EntityType.CHICKEN;
                if (wants(D + "entity.ThrownEggHatchEvent")) {
                    var paper = new com.destroystokyo.paper.event.entity.ThrownEggHatchEvent(egg, hatch, count, kind);
                    if (out(paper) != null) return "no";
                    hatch = paper.isHatching();
                    count = paper.getNumHatches();
                    kind = paper.getHatchingType();
                }
                var event = new org.bukkit.event.player.PlayerEggThrowEvent(api, egg, hatch, count, kind);
                out(event);
                int now = event.isHatching() ? event.getNumHatches() : 0;
                return now == chicks ? null : "=" + Math.max(0, now);
            }
            case "block_experience": {
                Block at = block(who.world(), w, 1);
                int exp = n(w[4]);
                var event = new org.bukkit.event.block.BlockExpEvent(at, exp);
                out(event);
                if (wants(X + "block.BlockBreakBlockEvent")) {
                    var breakBlock = new io.papermc.paper.event.block.BlockBreakBlockEvent(at, at, new ArrayList<>());
                    breakBlock.setExpToDrop(event.getExpToDrop());
                    out(breakBlock);
                    event.setExpToDrop(breakBlock.getExpToDrop());
                }
                if (wants(D + "block.BlockDestroyEvent")) {
                    var destroy = new com.destroystokyo.paper.event.block.BlockDestroyEvent(at, at.getBlockData(), at.getBlockData(), event.getExpToDrop(), true);
                    out(destroy);
                    event.setExpToDrop(destroy.getExpToDrop());
                }
                return event.getExpToDrop() == exp ? null : "=" + Math.max(0, event.getExpToDrop());
            }
            case "edit_book": {
                ItemStack now = item(w[2]), was = w[1].equals("45") ? api.getInventory().getItemInOffHand() : api.getInventory().getItem(n(w[1]) - 36);
                if (!(now.getItemMeta() instanceof org.bukkit.inventory.meta.BookMeta after)) return null;
                org.bukkit.inventory.meta.BookMeta before = was != null && was.getItemMeta() instanceof org.bukkit.inventory.meta.BookMeta m ? m : after;
                return out(new org.bukkit.event.player.PlayerEditBookEvent(api, w[1].equals("45") ? -1 : n(w[1]) - 36, before, after, now.getType() == org.bukkit.Material.WRITTEN_BOOK));
            }
            case "lectern_take": return block(who.world(), w, 1).getState() instanceof org.bukkit.block.Lectern lectern && lectern.getInventory() instanceof org.bukkit.inventory.LecternInventory held ? out(new org.bukkit.event.player.PlayerTakeLecternBookEvent(api, held, lectern)) : null;
            case "recipe_learn": {
                NamespacedKey key = NamespacedKey.fromString(w[1]);
                return key == null ? null : out(new org.bukkit.event.player.PlayerRecipeDiscoverEvent(api, key, false));
            }
            case "statistic": return counted(api, w);
            case "armor_change": {
                String slot = w[1].toUpperCase(java.util.Locale.ROOT);
                if (wants(X + "entity.EntityEquipmentChangedEvent")) {
                    Map<EquipmentSlot, io.papermc.paper.event.entity.EntityEquipmentChangedEvent.EquipmentChange> changed = new HashMap<>();
                    changed.put(EquipmentSlot.valueOf(slot), new Worn(item(w[2]), item(w[3])));
                    out(new io.papermc.paper.event.entity.EntityEquipmentChangedEvent(api, changed));
                }
                return out(new com.destroystokyo.paper.event.player.PlayerArmorChangeEvent(api, com.destroystokyo.paper.event.player.PlayerArmorChangeEvent.SlotType.valueOf(slot), item(w[2]), item(w[3])));
            }
            case "shoot_bow": {
                if (wants(D + "player.PlayerReadyArrowEvent") && out(new com.destroystokyo.paper.event.player.PlayerReadyArrowEvent(api, item(w[2]), new ItemStack(org.bukkit.Material.ARROW))) != null) return "no";
                Location at = api.getEyeLocation();
                Entity arrow = ghost(who.world(), "-1", "arrow", new String[] {"" + at.getX(), "" + at.getY(), "" + at.getZ()}, 0);
                return out(new org.bukkit.event.entity.EntityShootBowEvent(api, item(w[2]), new ItemStack(org.bukkit.Material.ARROW), arrow, EquipmentSlot.HAND, (float) d(w[1]), true));
            }
            case "client_settings": {
                String before = SPOKEN.put(api.getUniqueId(), w[1]);
                if (wants(D + "player.PlayerClientOptionsChangeEvent")) {
                    Map<com.destroystokyo.paper.ClientOption<?>, Object> options = new HashMap<>();
                    options.put(com.destroystokyo.paper.ClientOption.LOCALE, w[1]);
                    out(new com.destroystokyo.paper.event.player.PlayerClientOptionsChangeEvent(api, options));
                }
                return w[1].equals(before) ? null : out(new org.bukkit.event.player.PlayerLocaleChangeEvent(api, w[1]));
            }
            case "fertilize": return out(new org.bukkit.event.block.BlockFertilizeEvent(block(who.world(), w, 1), api, new ArrayList<>()));
            case "tab_complete": {
                List<String> none = new ArrayList<>();
                List<String> found = none;
                if (wants(D + "brigadier.AsyncPlayerSendSuggestionsEvent")) {
                    var event = new com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent(api,
                        new com.mojang.brigadier.suggestion.Suggestions(new com.mojang.brigadier.context.StringRange(0, w[1].length()), new ArrayList<>()), w[1]);
                    if (out(event) != null) return "no";
                    List<String> said = new ArrayList<>();
                    for (var one : event.getSuggestions().getList()) said.add(one.getText());
                    if (!said.isEmpty()) found = said;
                }
                if (found == none && wants(D + "server.AsyncTabCompleteEvent")) {
                    var event = new com.destroystokyo.paper.event.server.AsyncTabCompleteEvent(api, w[1], w[1].startsWith("/"), null);
                    if (out(event) != null) return "no";
                    if (event.isHandled() || !event.getCompletions().isEmpty()) found = event.getCompletions();
                }
                if (found == none && wants("org.bukkit.event.server.TabCompleteEvent")) {
                    var event = new org.bukkit.event.server.TabCompleteEvent(api, w[1], new ArrayList<>(), w[1].startsWith("/"), null);
                    if (out(event) != null) return "no";
                    if (!event.getCompletions().isEmpty()) found = event.getCompletions();
                }
                return found == none ? null : "=" + String.join("\n", found);
            }
            default: return null;
        }
    }

    private static org.bukkit.potion.PotionEffectType effect(String name) {
        NamespacedKey key = name.equals("-") ? null : NamespacedKey.fromString(name);
        return key == null ? null : org.bukkit.Registry.EFFECT.get(key);
    }

    private static final Map<UUID, String> SPOKEN = new ConcurrentHashMap<>();

    /** A statistic by the game's name for it, as "minecraft.mined:minecraft.stone". */
    private static String counted(Player api, String[] w) {
        String[] parts = w[1].replace("minecraft.", "").split(":");
        if (parts.length != 2) return null;
        int from = n(w[2]), to = n(w[3]);
        String about = parts[1];
        for (org.bukkit.Statistic one : org.bukkit.Statistic.values()) {
            String key = one.getKey().getKey();
            if (parts[0].equals("custom") && one.getType() == org.bukkit.Statistic.Type.UNTYPED && key.equals(about)) return out(new org.bukkit.event.player.PlayerStatisticIncrementEvent(api, one, from, to));
            if (parts[0].equals("custom") || !key.equals(parts[0])) continue;
            if (one.getType() == org.bukkit.Statistic.Type.ENTITY) {
                org.bukkit.entity.EntityType kind = org.bukkit.entity.EntityType.fromName(about);
                return kind == null ? null : out(new org.bukkit.event.player.PlayerStatisticIncrementEvent(api, one, from, to, kind));
            }
            org.bukkit.Material of = org.bukkit.Material.matchMaterial(about);
            return of == null ? null : out(new org.bukkit.event.player.PlayerStatisticIncrementEvent(api, one, from, to, of));
        }
        return null;
    }

    private static String alive(String name, Entity it, String[] w) {
        switch (name) {
            case "heal": {
                var event = new EntityRegainHealthEvent(it, d(w[1]), switch (w[2]) {
                    case "satiated" -> EntityRegainHealthEvent.RegainReason.SATIATED;
                    case "peaceful" -> EntityRegainHealthEvent.RegainReason.REGEN;
                    case "magic" -> EntityRegainHealthEvent.RegainReason.MAGIC;
                    default -> EntityRegainHealthEvent.RegainReason.CUSTOM;
                });
                return out(event) != null ? "no" : event.getAmount() == d(w[1]) ? null : "=" + event.getAmount();
            }
            case "barter": return it instanceof org.bukkit.entity.Piglin piglin ? out(new org.bukkit.event.entity.PiglinBarterEvent(piglin, new ItemStack(org.bukkit.Material.GOLD_INGOT), new ArrayList<>(List.of(item(w[1]))))) : null;
            case "wool_regrow": return it instanceof org.bukkit.entity.Sheep sheep ? out(new org.bukkit.event.entity.SheepRegrowWoolEvent(sheep)) : null;
            case "creeper_lit": return it instanceof org.bukkit.entity.Creeper creeper ? out(new com.destroystokyo.paper.event.entity.CreeperIgniteEvent(creeper, true)) : null;
            case "entity_teleport": {
                Location from = new Location(it.getWorld(), d(w[1]), d(w[2]), d(w[3]));
                Location to = new Location(it.getWorld(), d(w[4]), d(w[5]), d(w[6]));
                if (from.getBlock().getState() instanceof org.bukkit.block.EndGateway) {
                    if (it instanceof Player who && wants(D + "player.PlayerTeleportEndGatewayEvent") && out(new com.destroystokyo.paper.event.player.PlayerTeleportEndGatewayEvent(who, from, to, null)) != null) return "no";
                    if (wants(D + "entity.EntityTeleportEndGatewayEvent") && out(new com.destroystokyo.paper.event.entity.EntityTeleportEndGatewayEvent(it, from, to, null)) != null) return "no";
                }
                return out(new org.bukkit.event.entity.EntityTeleportEvent(it, from, to));
            }
            case "vehicle_move": {
                if (!(it instanceof org.bukkit.entity.Vehicle vehicle)) return null;
                if (wants(V + "VehicleUpdateEvent")) out(new org.bukkit.event.vehicle.VehicleUpdateEvent(vehicle));
                if (wants(V + "VehicleBlockCollisionEvent")) out(new org.bukkit.event.vehicle.VehicleBlockCollisionEvent(vehicle, it.getLocation().getBlock()));
                if (wants(V + "VehicleEntityCollisionEvent")) out(new org.bukkit.event.vehicle.VehicleEntityCollisionEvent(vehicle, it));
                if (wants(V + "VehicleMoveEvent")) out(new org.bukkit.event.vehicle.VehicleMoveEvent(vehicle, new Location(it.getWorld(), d(w[1]), d(w[2]), d(w[3])), new Location(it.getWorld(), d(w[4]), d(w[5]), d(w[6]))));
                return null;
            }
            case "burn": {
                float ticks = (float) d(w[1]);
                if (wants(N + "EntityCombustByBlockEvent")) out(new org.bukkit.event.entity.EntityCombustByBlockEvent(it.getLocation().getBlock(), it, ticks));
                if (wants(N + "EntityCombustByEntityEvent")) out(new org.bukkit.event.entity.EntityCombustByEntityEvent(it, it, ticks));
                return out(new org.bukkit.event.entity.EntityCombustEvent(it, ticks));
            }
            case "effect": {
                NamespacedKey key = NamespacedKey.fromString(w[1]);
                var type = key == null ? null : org.bukkit.Registry.EFFECT.get(key);
                if (type == null || !(it instanceof LivingEntity living)) return null;
                if (wants(X + "entity.EntityEffectTickEvent")) out(new io.papermc.paper.event.entity.EntityEffectTickEvent(living, type, n(w[2])));
                return out(new EntityPotionEffectEvent(living, living.getPotionEffect(type), new PotionEffect(type, n(w[3]), n(w[2])), null, EntityPotionEffectEvent.Cause.UNKNOWN, living.hasPotionEffect(type) ? EntityPotionEffectEvent.Action.CHANGED : EntityPotionEffectEvent.Action.ADDED, true));
            }
            case "creeper_power": return it instanceof org.bukkit.entity.Creeper creeper ? out(new org.bukkit.event.entity.CreeperPowerEvent(creeper, org.bukkit.event.entity.CreeperPowerEvent.PowerCause.LIGHTNING)) : null;
            case "tame": {
                TitanPlayer who = player(w[1]);
                return who == null || !(it instanceof LivingEntity living) ? null : out(new org.bukkit.event.entity.EntityTameEvent(living, who.api));
            }
            case "breed": {
                TitanPlayer who = player(w[3]);
                return it instanceof LivingEntity child && Being.of(w[1]) instanceof LivingEntity mother && Being.of(w[2]) instanceof LivingEntity father ? out(new org.bukkit.event.entity.EntityBreedEvent(child, mother, father, who == null ? null : who.api, null, 0)) : null;
            }
            case "love": {
                TitanPlayer who = player(w[1]);
                return it instanceof org.bukkit.entity.Animals animal ? out(new org.bukkit.event.entity.EntityEnterLoveModeEvent(animal, who == null ? null : who.api, 600)) : null;
            }
            case "mount", "dismount": {
                Entity on = Being.of(w[1]);
                if (on == null) return null;
                boolean up = name.equals("mount");
                if (out(up ? new org.bukkit.event.entity.EntityMountEvent(it, on) : new org.bukkit.event.entity.EntityDismountEvent(it, on)) != null) return "no";
                return on instanceof org.bukkit.entity.Vehicle vehicle && it instanceof LivingEntity living ? out(up ? new org.bukkit.event.vehicle.VehicleEnterEvent(vehicle, it) : new org.bukkit.event.vehicle.VehicleExitEvent(vehicle, living)) : null;
            }
            case "item_spawn": {
                if (!(it instanceof org.bukkit.entity.Item item)) return null;
                if (wants(D + "entity.EntityAddToWorldEvent")) out(new com.destroystokyo.paper.event.entity.EntityAddToWorldEvent(item, item.getWorld()));
                if (wants(N + "EntitySpawnEvent") && out(new org.bukkit.event.entity.EntitySpawnEvent(item)) != null) return "no";
                if (wants(N + "ItemMergeEvent")) {
                    Location at = item.getLocation();
                    TitanWorld in = Host.worlds[0].api.equals(it.getWorld()) ? Host.worlds[0] : Host.worlds[1].api.equals(it.getWorld()) ? Host.worlds[1] : Host.worlds[2];
                    if (ghost(in, "-1", "item", new String[] {"" + at.getX(), "" + at.getY(), "" + at.getZ()}, 0, item.getItemStack()) instanceof org.bukkit.entity.Item nearby
                        && out(new org.bukkit.event.entity.ItemMergeEvent(item, nearby)) != null) return "no";
                }
                return out(new org.bukkit.event.entity.ItemSpawnEvent(item));
            }
            case "item_despawn": {
                if (!(it instanceof org.bukkit.entity.Item item)) return null;
                if (wants(N + "EntityRemoveEvent")) out(new org.bukkit.event.entity.EntityRemoveEvent(item, org.bukkit.event.entity.EntityRemoveEvent.Cause.DESPAWN));
                if (wants(D + "entity.EntityRemoveFromWorldEvent")) out(new com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent(item, item.getWorld()));
                return out(new org.bukkit.event.entity.ItemDespawnEvent(item, item.getLocation()));
            }
            case "transform": {
                if (wants(N + "EntityRemoveEvent")) out(new org.bukkit.event.entity.EntityRemoveEvent(it, org.bukkit.event.entity.EntityRemoveEvent.Cause.TRANSFORMATION));
                if (wants(D + "entity.EntityRemoveFromWorldEvent")) out(new com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent(it, it.getWorld()));
                return out(new org.bukkit.event.entity.EntityTransformEvent(it, List.of(it), org.bukkit.event.entity.EntityTransformEvent.TransformReason.valueOf(w[2].toUpperCase(java.util.Locale.ROOT))));
            }
            case "target": {
                TitanPlayer who = player(w[1]);
                if (who == null) return null;
                if (wants(N + "EntityTargetEvent") && out(new org.bukkit.event.entity.EntityTargetEvent(it, who.api, org.bukkit.event.entity.EntityTargetEvent.TargetReason.CLOSEST_PLAYER)) != null) return "no";
                if (wants(D + "entity.EndermanAttackPlayerEvent") && it instanceof org.bukkit.entity.Enderman enderman && out(new com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent(enderman, who.api)) != null) return "no";
                if (wants(D + "entity.SlimeTargetLivingEntityEvent") && it instanceof org.bukkit.entity.AbstractCubeMob cube && out(new com.destroystokyo.paper.event.entity.SlimeTargetLivingEntityEvent(cube, who.api)) != null) return "no";
                return out(new org.bukkit.event.entity.EntityTargetLivingEntityEvent(it, who.api, org.bukkit.event.entity.EntityTargetEvent.TargetReason.CLOSEST_PLAYER));
            }
            case "vehicle_create": return it instanceof org.bukkit.entity.Vehicle vehicle ? out(new org.bukkit.event.vehicle.VehicleCreateEvent(vehicle)) : null;
            case "vehicle_destroy": {
                TitanPlayer who = player(w[1]);
                if (!(it instanceof org.bukkit.entity.Vehicle vehicle)) return null;
                if (wants(N + "EntityRemoveEvent")) out(new org.bukkit.event.entity.EntityRemoveEvent(vehicle, org.bukkit.event.entity.EntityRemoveEvent.Cause.DEATH));
                if (wants(D + "entity.EntityRemoveFromWorldEvent")) out(new com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent(vehicle, vehicle.getWorld()));
                if (wants(V + "VehicleDamageEvent") && out(new org.bukkit.event.vehicle.VehicleDamageEvent(vehicle, null, who == null ? null : who.api, 0)) != null) return "no";
                return out(new org.bukkit.event.vehicle.VehicleDestroyEvent(vehicle, null, who == null ? null : who.api));
            }
            default: return null;
        }
    }

    private static final BlockFace[] FACES = {BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST};

    /** How strongly a block as it is written gives power, for those that say. */
    private static int power(String state) {
        int at = state.indexOf("power=");
        if (at >= 0) {
            int end = at + 6;
            while (end < state.length() && Character.isDigit(state.charAt(end))) end++;
            return n(state.substring(at + 6, end));
        }
        return state.contains("powered=true") || state.contains("lit=true") ? 15 : 0;
    }

    private static String somewhere(String name, TitanWorld in, String[] w) {
        switch (name) {
            case "cloud_touch": {
                if (!(Being.of(w[1]) instanceof org.bukkit.entity.AreaEffectCloud cloud)) return null;
                List<LivingEntity> within = new ArrayList<>();
                for (String id : w[2].split(" ")) if (Being.of(id) instanceof LivingEntity one) within.add(one);
                int before = within.size();
                if (out(new org.bukkit.event.entity.AreaEffectCloudApplyEvent(cloud, within)) != null || within.isEmpty()) return "no";
                if (within.size() == before) return null;
                StringBuilder left = new StringBuilder("=");
                for (LivingEntity one : within) left.append(left.length() > 1 ? " " : "").append(one.getEntityId());
                return left.toString();
            }
            case "frost_walk": {
                Block at = block(in, w, 2);
                return Being.of(w[1]) instanceof Entity it ? out(new org.bukkit.event.block.EntityBlockFormEvent(it, at, TitanBlock.placed(in, at.getX(), at.getY(), at.getZ(), w[5]).getState())) : null;
            }
            case "potion_splash": {
                ItemStack thrown = item(w[5]);
                if (!(ghost(in, w[1], "splash_potion", w, 2, thrown) instanceof org.bukkit.entity.ThrownPotion potion)) return null;
                Map<LivingEntity, Double> hit = new HashMap<>();
                for (String id : w[6].equals("-") ? new String[0] : w[6].split(" ")) if (Being.of(id) instanceof LivingEntity one) hit.put(one, 1.0);
                if (wants(X + "entity.WaterBottleSplashEvent") && thrown.getType() == org.bukkit.Material.SPLASH_POTION || thrown.getType() == org.bukkit.Material.POTION
                    && out(new io.papermc.paper.event.entity.WaterBottleSplashEvent(potion, null, null, null, new HashMap<>(hit), new java.util.HashSet<>(), new java.util.HashSet<>())) != null) return "no";
                return out(new org.bukkit.event.entity.PotionSplashEvent(potion, hit));
            }
            case "slime_split": return ghost(in, w[1], w[2], w, 3) instanceof org.bukkit.entity.AbstractCubeMob cube ? out(new org.bukkit.event.entity.SlimeSplitEvent(cube, n(w[6]))) : null;
            case "firework_burst": return ghost(in, w[1], "firework_rocket", w, 2, item(w[5])) instanceof org.bukkit.entity.Firework firework ? out(new org.bukkit.event.entity.FireworkExplodeEvent(firework)) : null;
            case "hopper_pickup": return block(in, w, 1).getState() instanceof org.bukkit.block.Container into && Being.of(w[4]) instanceof org.bukkit.entity.Item lying ? out(new org.bukkit.event.inventory.InventoryPickupItemEvent(into.getInventory(), lying)) : null;
            case "compost": {
                Block at = block(in, w, 1);
                if (wants(X + "entity.EntityCompostItemEvent") && out(new io.papermc.paper.event.entity.EntityCompostItemEvent(null, at, item(w[4]), n(w[5]))) != null) return "no";
                var event = new io.papermc.paper.event.block.CompostItemEvent(at, item(w[4]), n(w[5]));
                out(event);
                int now = event.willRaiseLevel() ? 1 : 0;
                return now == n(w[5]) ? null : "=" + now;
            }
            case "cauldron": {
                TitanPlayer who = player(w[6]);
                String to = w[4].startsWith("minecraft:") ? w[4] : "minecraft:" + w[4];
                Block at = block(in, w, 1);
                var placed = TitanBlock.placed(in, n(w[1]), n(w[2]), n(w[3]), to);
                if (wants(B + "FluidLevelChangeEvent") && out(new org.bukkit.event.block.FluidLevelChangeEvent(at, placed.getBlockData())) != null) return "no";
                return out(new org.bukkit.event.block.CauldronLevelChangeEvent(at, who == null ? null : who.api, org.bukkit.event.block.CauldronLevelChangeEvent.ChangeReason.valueOf(w[5].toUpperCase(java.util.Locale.ROOT)), placed.getState()));
            }
            case "campfire_cook": {
                ItemStack made = item(w[5]);
                Block at = block(in, w, 1);
                if (wants(B + "CampfireStartEvent")) out(new org.bukkit.event.block.CampfireStartEvent(at, item(w[4]), null));
                else if (wants(B + "InventoryBlockStartEvent")) out(new org.bukkit.event.block.InventoryBlockStartEvent(at, item(w[4])));
                var event = new org.bukkit.event.block.BlockCookEvent(at, item(w[4]), made.clone(), null);
                ItemStack result = event.getInventory().getResult();
                return out(event) != null ? "no" : made.equals(result) ? null : "=" + Items.of(result == null ? new ItemStack(Material.AIR) : result).text();
            }
            case "tnt_prime": {
                Block at = block(in, w, 1);
                String why = w[4].toUpperCase(java.util.Locale.ROOT);
                if (wants(D + "block.TNTPrimeEvent")) {
                    var reason = switch (why) {
                        case "REDSTONE" -> com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.REDSTONE;
                        case "PROJECTILE" -> com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.PROJECTILE;
                        case "EXPLOSION" -> com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.EXPLOSION;
                        case "PLAYER" -> com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.ITEM;
                        default -> com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.FIRE;
                    };
                    if (out(new com.destroystokyo.paper.event.block.TNTPrimeEvent(at, reason, null)) != null) return "no";
                }
                return out(new org.bukkit.event.block.TNTPrimeEvent(at, org.bukkit.event.block.TNTPrimeEvent.PrimeCause.valueOf(why), null, null));
            }
            case "crafter": {
                ItemStack made = item(w[4]);
                if (wants(X + "inventory.ItemCraftedEvent")) out(new io.papermc.paper.event.inventory.ItemCraftedEvent(null, made));
                var event = new org.bukkit.event.block.CrafterCraftEvent(block(in, w, 1), null, made.clone());
                ItemStack result = event.getInventory().getResult();
                return out(event) != null ? "no" : made.equals(result) ? null : "=" + Items.of(result == null ? new ItemStack(Material.AIR) : result).text();
            }
            case "brew_fuel": {
                var event = new org.bukkit.event.inventory.BrewingStandFuelEvent(block(in, w, 1), item(w[4]), n(w[5]));
                return out(event) != null ? "no" : event.getFuelPower() == n(w[5]) ? null : "=" + event.getFuelPower();
            }
            case "potion_linger": return ghost(in, w[1], "lingering_potion", w, 2, item(w[5])) instanceof org.bukkit.entity.ThrownPotion potion && ghost(in, "-1", "area_effect_cloud", w, 2, item(w[5])) instanceof org.bukkit.entity.AreaEffectCloud cloud ? out(new org.bukkit.event.entity.LingeringPotionSplashEvent(potion, cloud)) : null;
            case "experience_bottle": {
                if (!(ghost(in, w[1], "experience_bottle", w, 2) instanceof org.bukkit.entity.ThrownExpBottle bottle)) return null;
                var event = new org.bukkit.event.entity.ExpBottleEvent(bottle, n(w[5]));
                out(event);
                return event.getExperience() == n(w[5]) ? null : "=" + Math.max(0, event.getExperience());
            }
            case "moisture": {
                String of = "minecraft:farmland[moisture=" + w[4] + "]";
                return out(new org.bukkit.event.block.MoistureChangeEvent(block(in, w, 1), TitanBlock.placed(in, n(w[1]), n(w[2]), n(w[3]), of).getState()));
            }
            case "explosion_prime": {
                if (w[1].equals("-") || w[1].isEmpty()) return null;
                var event = new org.bukkit.event.entity.ExplosionPrimeEvent(ghost(in, "-1", w[1], w, 2), (float) d(w[5]), false);
                return out(event) != null ? "no" : event.getRadius() == (float) d(w[5]) ? null : "=" + event.getRadius();
            }
            case "lightning": return ghost(in, "-1", "lightning_bolt", w, 1) instanceof org.bukkit.entity.LightningStrike bolt ? out(new org.bukkit.event.weather.LightningStrikeEvent(in.api, bolt, org.bukkit.event.weather.LightningStrikeEvent.Cause.UNKNOWN)) : null;
            case "block_change": {
                Block at = block(in, w, 1);
                if (wants(B + "BlockRedstoneEvent") && power(w[4]) != power(w[5])) out(new org.bukkit.event.block.BlockRedstoneEvent(at, power(w[4]), power(w[5])));
                if (wants(B + "BlockPhysicsEvent")) out(new BlockPhysicsEvent(at, new TitanBlockData(w[5].startsWith("minecraft:") ? w[5] : "minecraft:" + w[5]).api));
                return null;
            }
            case "dispense": {
                Block at = block(in, w, 1);
                ItemStack was = item(w[4]);
                if (wants(X + "block.BlockPreDispenseEvent") && out(new io.papermc.paper.event.block.BlockPreDispenseEvent(at, was.asOne(), 0)) != null) return "no";
                if (wants(X + "block.BlockFailedDispenseEvent")) out(new io.papermc.paper.event.block.BlockFailedDispenseEvent(at));
                if (wants(B + "BlockDispenseArmorEvent") && out(new org.bukkit.event.block.BlockDispenseArmorEvent(at, was.asOne(), null)) != null) return "no";
                if (wants(B + "BlockDispenseLootEvent") && out(new org.bukkit.event.block.BlockDispenseLootEvent(null, at, new ArrayList<>(List.of(was.asOne())), null)) != null) return "no";
                var event = new org.bukkit.event.block.BlockDispenseEvent(at, was.asOne(), new org.bukkit.util.Vector());
                if (out(event) != null) return "no";
                ItemStack now = event.getItem();
                return now.isSimilar(was) || now.isEmpty() ? null : "=" + Items.of(now).text();
            }
            case "furnace_burn": return out(new org.bukkit.event.inventory.FurnaceBurnEvent(block(in, w, 1), item(w[5]), n(w[4])));
            case "smelt": return out(new org.bukkit.event.inventory.FurnaceSmeltEvent(block(in, w, 1), item(w[4]).asOne(), item(w[5]).asOne(), null));
            case "brew": {
                if (!(block(in, w, 1).getState() instanceof org.bukkit.block.BrewingStand stand)) return null;
                List<ItemStack> made = new ArrayList<>();
                for (int i = 0; i < 3; i++) made.add(stand.getInventory().getItem(i));
                return out(new org.bukkit.event.inventory.BrewEvent(block(in, w, 1), stand.getInventory(), made, stand.getFuelLevel()));
            }
            case "note": {
                org.bukkit.Instrument with = org.bukkit.Instrument.PIANO;
                for (org.bukkit.Instrument one : org.bukkit.Instrument.values()) if (one.name().replace("_", "").equalsIgnoreCase(w[4].replace("_", ""))) with = one;
                var event = new org.bukkit.event.block.NotePlayEvent(block(in, w, 1), with, new org.bukkit.Note(n(w[5])));
                return out(event) != null ? "no" : event.getNote().getId() == n(w[5]) ? null : "=" + event.getNote().getId();
            }
            case "bell": {
                TitanPlayer who = player(w[5]);
                Block at = block(in, w, 1);
                BlockFace face = FACES[Math.max(0, Math.min(5, n(w[4])))];
                if (wants(B + "BellResonateEvent")) out(new org.bukkit.event.block.BellResonateEvent(at, new ArrayList<>()));
                if (wants(X + "block.BellRevealRaiderEvent")) out(new io.papermc.paper.event.block.BellRevealRaiderEvent(at, null));
                if (wants(B + "BellRingEvent") && out(new org.bukkit.event.block.BellRingEvent(at, face, who == null ? null : who.api)) != null) return "no";
                return out(new io.papermc.paper.event.block.BellRingEvent(at, face, who == null ? null : who.api));
            }
            case "hopper_move": {
                if (!(block(in, w, 1).getState() instanceof org.bukkit.block.Container from) || !(block(in, w, 4).getState() instanceof org.bukkit.block.Container to)) return null;
                if (wants(I + "HopperInventorySearchEvent")) out(new org.bukkit.event.inventory.HopperInventorySearchEvent(from.getInventory(), org.bukkit.event.inventory.HopperInventorySearchEvent.ContainerType.SOURCE, from.getBlock(), to.getBlock()));
                if (wants(X + "inventory.PrepareHopperTransferEvent") && out(new io.papermc.paper.event.inventory.PrepareHopperTransferEvent(from.getInventory(), to.getInventory(), true)) != null) return "no";
                return out(new org.bukkit.event.inventory.InventoryMoveItemEvent(from.getInventory(), item(w[7]), to.getInventory(), true));
            }
            case "sponge": return out(new org.bukkit.event.block.SpongeAbsorbEvent(block(in, w, 1), new ArrayList<>()));
            case "tree_grow": return out(new org.bukkit.event.world.StructureGrowEvent(block(in, w, 1).getLocation(), org.bukkit.TreeType.TREE, false, null, new ArrayList<>()));
            case "portal_create": {
                List<org.bukkit.block.BlockState> frames = new ArrayList<>(List.of(block(in, w, 1).getState()));
                if (wants(N + "EntityCreatePortalEvent")) out(new org.bukkit.event.entity.EntityCreatePortalEvent(null, frames, org.bukkit.PortalType.NETHER));
                if (wants(X + "entity.EntityPortalReadyEvent")) out(new io.papermc.paper.event.entity.EntityPortalReadyEvent(null, in.api, org.bukkit.PortalType.NETHER));
                return out(new org.bukkit.event.world.PortalCreateEvent(frames, in.api, null, org.bukkit.event.world.PortalCreateEvent.CreateReason.FIRE));
            }
            default: return null;
        }
    }
}
