package titan.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataContainer;

/**
 * A block as it was at one moment (its "state"): a plugin may change the copy, and put it back
 * with `update`. What a block keeps besides (a sign's words, a spawner's creature) goes with it;
 * what is in a chest is the chest's own, and changes there at once.
 */
public final class Snapshot {
    /** Null for one that is nowhere: on an item, or made of nothing but its kind. */
    final TitanBlock block;
    private final int x, y, z;
    private BlockData data;
    /** What the block keeps, in the game's words, once asked for; and what of it was changed. */
    private Map<String, Object> kept;
    private final Set<String> changed = new LinkedHashSet<>();
    private Meta item;
    final BlockState api;

    Snapshot(TitanBlock block) { this(block, block.getBlockData()); }

    Snapshot(TitanBlockData data) { this(null, data.api); }

    private Snapshot(TitanBlock block, BlockData data) {
        this.block = block;
        this.data = data;
        this.x = block == null ? 0 : block.x;
        this.y = block == null ? 0 : block.y;
        this.z = block == null ? 0 : block.z;
        this.api = Stub.of(kind(data.getMaterial()), this);
    }

    static BlockState onItem(Meta item) {
        Snapshot out = new Snapshot(null, Host.server.createBlockData(item.type));
        out.item = item;
        out.kept = Nbt.map(Nbt.copy(item.parts.get("minecraft:block_entity_data")));
        return out.api;
    }

    void onto(Meta to) {
        if (item != null && item != to && item.parts.containsKey("minecraft:container")) {
            to.parts.put("minecraft:container", Nbt.copy(item.parts.get("minecraft:container")));
        }
        if (!kept().isEmpty()) {
            Map<String, Object> all = Nbt.map(Nbt.copy(kept()));
            all.putIfAbsent("id", "minecraft:" + entity(to.type.getKey().getKey()));
            to.parts.put("minecraft:block_entity_data", all);
        }
    }

    private static String entity(String name) { return name.endsWith("shulker_box") ? "shulker_box" : name.endsWith("_hanging_sign") ? "hanging_sign" : name.endsWith("_sign") ? "sign" : name.endsWith("_banner") ? "banner" : name.endsWith("spawner") && !name.startsWith("trial") ? "mob_spawner" : name; }

    /** What such a block's state is held as. */
    private static Class<? extends BlockState> kind(Material type) {
        String name = type.name();
        return switch (type) {
            case CHEST, TRAPPED_CHEST -> org.bukkit.block.Chest.class;
            case BARREL -> org.bukkit.block.Barrel.class;
            case FURNACE -> org.bukkit.block.Furnace.class;
            case BLAST_FURNACE -> org.bukkit.block.BlastFurnace.class;
            case SMOKER -> org.bukkit.block.Smoker.class;
            case HOPPER -> org.bukkit.block.Hopper.class;
            case DROPPER -> org.bukkit.block.Dropper.class;
            case DISPENSER -> org.bukkit.block.Dispenser.class;
            case BREWING_STAND -> org.bukkit.block.BrewingStand.class;
            case CRAFTER -> org.bukkit.block.Crafter.class;
            case SPAWNER -> org.bukkit.block.CreatureSpawner.class;
            case ENDER_CHEST -> org.bukkit.block.EnderChest.class;
            case BEACON -> org.bukkit.block.Beacon.class;
            case JUKEBOX -> org.bukkit.block.Jukebox.class;
            case LECTERN -> org.bukkit.block.Lectern.class;
            case CAMPFIRE, SOUL_CAMPFIRE -> org.bukkit.block.Campfire.class;
            case COMMAND_BLOCK, CHAIN_COMMAND_BLOCK, REPEATING_COMMAND_BLOCK -> org.bukkit.block.CommandBlock.class;
            case ENCHANTING_TABLE -> org.bukkit.block.EnchantingTable.class;
            case BEEHIVE, BEE_NEST -> org.bukkit.block.Beehive.class;
            case BELL -> org.bukkit.block.Bell.class;
            case CONDUIT -> org.bukkit.block.Conduit.class;
            case COMPARATOR -> org.bukkit.block.Comparator.class;
            case DAYLIGHT_DETECTOR -> org.bukkit.block.DaylightDetector.class;
            case DECORATED_POT -> org.bukkit.block.DecoratedPot.class;
            case CHISELED_BOOKSHELF -> org.bukkit.block.ChiseledBookshelf.class;
            case PISTON_HEAD -> BlockState.class;
            default -> name.endsWith("COPPER_CHEST") ? org.bukkit.block.Chest.class
                : name.endsWith("SHULKER_BOX") ? org.bukkit.block.ShulkerBox.class
                : name.endsWith("_HANGING_SIGN") ? org.bukkit.block.HangingSign.class
                : name.endsWith("_SIGN") ? org.bukkit.block.Sign.class
                : name.endsWith("_BANNER") ? org.bukkit.block.Banner.class
                : name.endsWith("_BED") ? org.bukkit.block.Bed.class
                : name.endsWith("_SKULL") || name.endsWith("_HEAD") ? org.bukkit.block.Skull.class : BlockState.class;
        };
    }

    private String place() { return Game.place(block.world.dim, x, y, z); }

    private Map<String, Object> kept() {
        if (kept == null) {
            kept = block == null || kind(data.getMaterial()) == BlockState.class ? new LinkedHashMap<>() : Nbt.readMap(Game.ask("look_block", place(), ""));
        }
        return kept;
    }

    private Object get(String key) { return kept().get(key); }
    private void put(String key, Object value) { if (value == null) kept().remove(key); else kept().put(key, value); changed.add(key); }
    private int number(String key, int otherwise) { return (int) Nbt.number(get(key), otherwise); }

    public Block getBlock() { if (block == null) throw new IllegalStateException("The blockState must be placed to call this method"); return block.api; }
    public BlockData getBlockData() { return data.clone(); }
    public Material getType() { return data.getMaterial(); }
    public World getWorld() { return block == null ? null : block.getWorld(); }
    public int getX() { return x; }
    public int getY() { return y; }
    public int getZ() { return z; }
    public Location getLocation() { return new Location(getWorld(), x, y, z); }
    public Location getLocation(Location into) { if (into != null) { into.setWorld(getWorld()); into.setX(x); into.setY(y); into.setZ(z); into.setYaw(0); into.setPitch(0); } return into; }
    public org.bukkit.Chunk getChunk() { return getBlock().getChunk(); }
    public byte getLightLevel() { return block == null ? 0 : block.getLightLevel(); }
    public void setBlockData(BlockData to) { data = to.clone(); }
    public void setType(Material to) { data = to.createBlockData(); }
    public boolean isPlaced() { return block != null; }
    public boolean isSnapshot() { return true; }
    public byte getRawData() { return 0; }
    public org.bukkit.material.MaterialData getData() { return new org.bukkit.material.MaterialData(getType()); }
    public void setData(org.bukkit.material.MaterialData to) { setType(to == null ? Material.AIR : to.getItemType()); }
    public void setRawData(byte to) { /* Legacy block data has no separate raw byte here. */ }
    public boolean isCollidable() { return getType().isCollidable(); }
    public boolean isSuffocating() { return getType().isOccluding(); }
    public java.util.Collection<ItemStack> getDrops() { return getBlock().getDrops(); }
    public java.util.Collection<ItemStack> getDrops(ItemStack tool) { return getDrops(tool, null); }
    public java.util.Collection<ItemStack> getDrops(ItemStack tool, org.bukkit.entity.Entity by) { return block == null ? java.util.List.of() : block.getDrops(tool, by); }
    public boolean isBlockPowered() { return block != null && "1".equals(Game.ask("powered", place(), "")); }
    public boolean isBlockIndirectlyPowered() { return isBlockPowered(); }
    public int getBlockPower() { return isBlockPowered() ? 15 : 0; }

    private Snapshot again(TitanBlock at) { Snapshot other = new Snapshot(at, data.clone()); other.kept = Nbt.map(Nbt.copy(kept())); other.changed.addAll(at == block ? changed : kept.keySet()); other.item = item; return other; }
    public BlockState copy() { return again(block).api; }
    public BlockState copy(Location at) { return again((TitanBlock) Stub.behind(at.getBlock())).api; }
    public boolean update() { return update(false, true); }
    public boolean update(boolean force) { return update(force, true); }

    /** Puts the copy back. Unless forced, only where the block is still the kind it was. */
    public boolean update(boolean force, boolean physics) {
        if (block == null || !force && block.getType() != data.getMaterial()) {
            return block == null;
        }
        if (!block.getBlockData().equals(data)) {
            block.setBlockData(data, physics);
        }
        String at = "block " + x + " " + y + " " + z;
        Map<String, Object> now = new LinkedHashMap<>();
        for (String key : changed) {
            if (kept.get(key) != null) now.put(key, kept.get(key)); else Game.run(block.world.dim, "data remove " + at + " " + key);
        }
        if (!now.isEmpty()) {
            Game.run(block.world.dim, "data merge " + at + " " + Nbt.write(now));
        }
        changed.clear();
        if (plugins != null) {
            Map<String, Object> all = new LinkedHashMap<>();
            if (!plugins.isEmpty()) {
                all.put("block", getType().name());
                all.put("kept", plugins);
            }
            Game.storage(pinned(), all);
        }
        return true;
    }

    // ---- What plugins keep on it ----

    private Kept meta;
    private Kept meta() { if (meta == null) meta = new Kept(); return meta; }
    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) { if (block != null) getBlock().setMetadata(key, value); else meta().set(key, value); }
    public java.util.List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { return block == null ? meta().get(key) : getBlock().getMetadata(key); }
    public boolean hasMetadata(String key) { return block == null ? meta().has(key) : getBlock().hasMetadata(key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin plugin) { if (block != null) getBlock().removeMetadata(key, plugin); else meta().remove(key, plugin); }

    private Map<String, Object> plugins;
    private String pinned() { return "\"block " + place() + "\""; }

    public PersistentDataContainer getPersistentDataContainer() {
        if (plugins == null && block != null) {
            Map<String, Object> all = Nbt.readMap(Game.storage(pinned()));
            // (Another block stands there now: what was kept went with the old one.)
            plugins = getType().name().equals(all.get("block")) ? Nbt.map(all.get("kept")) : new LinkedHashMap<>();
        }
        if (block == null) {
            return new Pdc(Nbt.map(get("PublicBukkitValues")), now -> put("PublicBukkitValues", now)).api;
        }
        return new Pdc(plugins, now -> plugins = now).api;
    }

    // ---- Names and locks ----

    public Component customName() { return Nbt.words(get("CustomName")); }
    public void customName(Component to) { put("CustomName", to == null ? null : Nbt.of(to)); }
    public String getCustomName() { return customName() == null ? null : Meta.legacy(customName()); }
    public void setCustomName(String to) { customName(Meta.words(to)); }
    public boolean isLocked() { return get("lock") != null; }
    public String getLock() { return ""; }
    public void setLock(String to) { if (to == null || to.isEmpty()) put("lock", null); else put("lock", new LinkedHashMap<>(Map.of("components", new LinkedHashMap<>(Map.of("minecraft:custom_name", to))))); }
    public boolean hasLootTable() { return get("LootTable") != null; }

    // ---- What it holds ----

    private int size() {
        return switch (data.getMaterial()) {
            case FURNACE, BLAST_FURNACE, SMOKER -> 3;
            case HOPPER, BREWING_STAND -> 5;
            case DROPPER, DISPENSER, CRAFTER -> 9;
            case JUKEBOX, LECTERN, DECORATED_POT -> 1;
            case CHISELED_BOOKSHELF -> 6;
            default -> 27;
        };
    }

    private InventoryType holds() {
        return switch (data.getMaterial()) {
            case FURNACE -> InventoryType.FURNACE;
            case BLAST_FURNACE -> InventoryType.BLAST_FURNACE;
            case SMOKER -> InventoryType.SMOKER;
            case HOPPER -> InventoryType.HOPPER;
            case BREWING_STAND -> InventoryType.BREWING;
            case DROPPER -> InventoryType.DROPPER;
            case DISPENSER -> InventoryType.DISPENSER;
            case CRAFTER -> InventoryType.CRAFTER;
            case BARREL -> InventoryType.BARREL;
            case JUKEBOX -> InventoryType.JUKEBOX;
            case LECTERN -> InventoryType.LECTERN;
            case DECORATED_POT -> InventoryType.DECORATED_POT;
            case CHISELED_BOOKSHELF -> InventoryType.CHISELED_BOOKSHELF;
            default -> data.getMaterial().name().endsWith("SHULKER_BOX") ? InventoryType.SHULKER_BOX : InventoryType.CHEST;
        };
    }

    private InventoryHolder holder() { return api instanceof InventoryHolder h ? h : null; }

    /** The half alone, of a chest that is one of two. */
    public Inventory getBlockInventory() { return block == null ? getSnapshotInventory() : new Slots.Held(place(), 0, size(), holds(), holder(), getLocation()).api; }

    public Inventory getInventory() {
        if (block != null && data instanceof org.bukkit.block.data.type.Chest chest && chest.getType() != org.bukkit.block.data.type.Chest.Type.SINGLE) {
            // (The other half is to the right of the way it faces for a left one, as seen from in front.)
            boolean right = chest.getType() == org.bukkit.block.data.type.Chest.Type.RIGHT;
            List<org.bukkit.block.BlockFace> round = List.of(org.bukkit.block.BlockFace.NORTH, org.bukkit.block.BlockFace.EAST, org.bukkit.block.BlockFace.SOUTH, org.bukkit.block.BlockFace.WEST);
            Block other = block.api.getRelative(round.get((round.indexOf(chest.getFacing()) + (right ? 3 : 1)) & 3));
            if (other.getType() == getType() && Stub.behind(other.getState()) instanceof Snapshot half) {
                return new Slots.Pair(right ? this : half, right ? half : this).api;
            }
        }
        return getBlockInventory();
    }

    /** A copy of what it holds; on an item, what the item holds. */
    public Inventory getSnapshotInventory() {
        if (item != null) {
            return new Slots.OfItem(item, size(), holds(), holder()).api;
        }
        Menu copy = new Menu(holder(), holds(), size(), Component.empty());
        if (block != null) {
            copy.api.setContents(getBlockInventory().getContents());
        }
        return copy.api;
    }

    // ---- Signs ----

    /** One side of a sign: its four lines, their colour and whether they glow. */
    public final class Face {
        private final String key;
        final org.bukkit.block.sign.SignSide api = Stub.of(org.bukkit.block.sign.SignSide.class, this);
        Face(String key) { this.key = key; }
        private Map<String, Object> all() { return Nbt.map(get(key)); }
        private void with(String what, Object to) { Map<String, Object> m = all(); m.put(what, to); m.putIfAbsent("messages", new ArrayList<Object>(List.of("", "", "", ""))); put(key, m); }
        public List<Component> lines() { List<Component> out = new ArrayList<>(); List<?> all = all().get("messages") instanceof List<?> l ? l : List.of(); for (int i = 0; i < 4; i++) out.add(i < all.size() ? Nbt.words(all.get(i)) : Component.empty()); return out; }
        public Component line(int n) { return lines().get(n); }
        public void line(int n, Component to) { List<Object> out = new ArrayList<>(); List<Component> all = lines(); all.set(n, to == null ? Component.empty() : to); all.forEach(l -> out.add(Nbt.of(l))); with("messages", out); }
        public String[] getLines() { return lines().stream().map(Meta::legacy).toArray(String[]::new); }
        public String getLine(int n) { return getLines()[n]; }
        public void setLine(int n, String to) { line(n, to == null ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(to)); }
        public boolean isGlowingText() { return Nbt.number(all().get("has_glowing_text"), 0) != 0; }
        public void setGlowingText(boolean to) { with("has_glowing_text", (byte) (to ? 1 : 0)); }
        public DyeColor getColor() { return DyeColor.valueOf(String.valueOf(all().getOrDefault("color", "black")).toUpperCase(java.util.Locale.ROOT)); }
        public void setColor(DyeColor to) { with("color", to.name().toLowerCase(java.util.Locale.ROOT)); }
    }

    private final Map<String, Face> faces = new java.util.HashMap<>();
    private Face front() { return faces.computeIfAbsent("front_text", Face::new); }
    public org.bukkit.block.sign.SignSide getSide(org.bukkit.block.sign.Side side) { return (side == org.bukkit.block.sign.Side.FRONT ? front() : faces.computeIfAbsent("back_text", Face::new)).api; }
    public org.bukkit.block.sign.SignSide getTargetSide(org.bukkit.entity.Player by) { return getSide(org.bukkit.block.sign.Side.FRONT); }
    public List<Component> lines() { return front().lines(); }
    public Component line(int n) { return front().line(n); }
    public void line(int n, Component to) { front().line(n, to); }
    public String[] getLines() { return front().getLines(); }
    public String getLine(int n) { return front().getLine(n); }
    public void setLine(int n, String to) { front().setLine(n, to); }
    public boolean isGlowingText() { return front().isGlowingText(); }
    public void setGlowingText(boolean to) { front().setGlowingText(to); }
    public boolean isWaxed() { return number("is_waxed", 0) != 0; }
    public void setWaxed(boolean to) { put("is_waxed", (byte) (to ? 1 : 0)); }
    public boolean isEditable() { return !isWaxed(); }
    public void setEditable(boolean to) { setWaxed(!to); }
    /** (A sign's words, or a bed, which is of the colour it is named for.) */
    public DyeColor getColor() { return getType().name().endsWith("SIGN") ? front().getColor() : colour(); }
    public void setColor(DyeColor to) { if (getType().name().endsWith("SIGN")) front().setColor(to); }
    private DyeColor colour() { for (DyeColor c : DyeColor.values()) if (getType().name().startsWith(c.name() + "_")) return c; return null; }

    // ---- Heads ----

    public boolean hasOwner() { return get("profile") != null; }
    public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return hasOwner() ? Profile.read(get("profile")).api : null; }
    public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile to) { put("profile", to == null ? null : ((Profile) Stub.behind(to)).write()); }
    public org.bukkit.profile.PlayerProfile getOwnerProfile() { return getPlayerProfile(); }
    public void setOwnerProfile(org.bukkit.profile.PlayerProfile to) { setPlayerProfile((com.destroystokyo.paper.profile.PlayerProfile) to); }
    public String getOwner() { return hasOwner() ? Profile.read(get("profile")).name : null; }
    public boolean setOwner(String name) { put("profile", name == null ? null : new Profile(null, name).write()); return true; }
    public org.bukkit.OfflinePlayer getOwningPlayer() { if (!hasOwner()) return null; Profile p = Profile.read(get("profile")); return p.id != null ? Host.server.getOfflinePlayer(p.id) : p.name != null ? Host.server.getOfflinePlayer(p.name) : null; }
    public void setOwningPlayer(org.bukkit.OfflinePlayer to) { setPlayerProfile(to == null ? null : Profile.of(to.getUniqueId(), to.getName())); }

    // ---- Spawners ----

    public org.bukkit.entity.EntityType getSpawnedType() { Object id = Nbt.map(Nbt.map(get("SpawnData")).get("entity")).get("id"); return id == null ? null : org.bukkit.entity.EntityType.fromName(String.valueOf(id).replace("minecraft:", "")); }
    public void setSpawnedType(org.bukkit.entity.EntityType to) { put("SpawnPotentials", new ArrayList<>()); Map<String, Object> what = new LinkedHashMap<>(); if (to != null) what.put("id", to.getKey().toString()); put("SpawnData", new LinkedHashMap<>(Map.of("entity", what))); }
    public String getCreatureTypeName() { org.bukkit.entity.EntityType is = getSpawnedType(); return is == null ? null : is.getName(); }
    public void setCreatureTypeByName(String to) { setSpawnedType(org.bukkit.entity.EntityType.fromName(to)); }
    public int getDelay() { return number("Delay", 20); }
    public void setDelay(int to) { put("Delay", (short) to); }
    public int getMinSpawnDelay() { return number("MinSpawnDelay", 200); }
    public void setMinSpawnDelay(int to) { put("MinSpawnDelay", (short) to); }
    public int getMaxSpawnDelay() { return number("MaxSpawnDelay", 800); }
    public void setMaxSpawnDelay(int to) { put("MaxSpawnDelay", (short) to); }
    public int getSpawnCount() { return number("SpawnCount", 4); }
    public void setSpawnCount(int to) { put("SpawnCount", (short) to); }
    public int getMaxNearbyEntities() { return number("MaxNearbyEntities", 6); }
    public void setMaxNearbyEntities(int to) { put("MaxNearbyEntities", (short) to); }
    public int getRequiredPlayerRange() { return number("RequiredPlayerRange", 16); }
    public void setRequiredPlayerRange(int to) { put("RequiredPlayerRange", (short) to); }
    public int getSpawnRange() { return number("SpawnRange", 4); }
    public void setSpawnRange(int to) { put("SpawnRange", (short) to); }

    // ---- Furnaces, jukeboxes, banners, command blocks ----

    public short getBurnTime() { return (short) number("lit_time_remaining", 0); }
    public void setBurnTime(short to) { put("lit_time_remaining", to); }
    public short getCookTime() { return (short) number("cooking_time_spent", 0); }
    public void setCookTime(short to) { put("cooking_time_spent", to); }
    public int getCookTimeTotal() { return number("cooking_total_time", 200); }
    public void setCookTimeTotal(int to) { put("cooking_total_time", (short) to); }
    public int getBrewingTime() { return number("BrewTime", 0); }
    public void setBrewingTime(int to) { put("BrewTime", (short) to); }
    public int getFuelLevel() { return number("Fuel", 0); }
    public void setFuelLevel(int to) { put("Fuel", (byte) to); }
    public ItemStack getRecord() { ItemStack one = Items.api(Items.read(get("RecordItem"))); return one == null ? Items.stack(Material.AIR, 0) : one; }
    public void setRecord(ItemStack to) { put("RecordItem", Slots.nothing(to) ? null : Nbt.read(Items.of(to).text())); }
    public boolean hasRecord() { return get("RecordItem") != null; }
    public Material getPlaying() { return getRecord().getType(); }
    public void setPlaying(Material to) { setRecord(to == null ? null : Items.stack(to, 1)); }
    public DyeColor getBaseColor() { return colour(); }
    private Meta patterns() { Meta m = Meta.of(Material.WHITE_BANNER, new LinkedHashMap<>()); if (get("patterns") != null) m.parts.put("minecraft:banner_patterns", get("patterns")); return m; }
    public List<org.bukkit.block.banner.Pattern> getPatterns() { return patterns().getPatterns(); }
    public void setPatterns(List<org.bukkit.block.banner.Pattern> to) { Meta m = patterns(); m.setPatterns(to); put("patterns", m.parts.get("minecraft:banner_patterns")); }
    public void addPattern(org.bukkit.block.banner.Pattern one) { var all = getPatterns(); all.add(one); setPatterns(all); }
    public int numberOfPatterns() { return getPatterns().size(); }
    public org.bukkit.block.banner.Pattern getPattern(int n) { return getPatterns().get(n); }
    public String getCommand() { Object c = get("Command"); return c == null ? "" : String.valueOf(c); }
    public void setCommand(String to) { put("Command", to == null ? "" : to); }
    public String getName() { return getCustomName() == null ? "@" : getCustomName(); }
    public void setName(String to) { setCustomName(to); }
    public int getPage() { return number("Page", 0); }
    public void setPage(int to) { put("Page", to); }

    @Override public boolean equals(Object other) { return other instanceof Snapshot s && java.util.Objects.equals(s.block, block) && s.data.equals(data); }
    @Override public int hashCode() { return (x * 31 + y) * 31 + z; }
    @Override public String toString() { return "BlockState{" + x + "," + y + "," + z + " " + data.getAsString() + "}"; }
}
