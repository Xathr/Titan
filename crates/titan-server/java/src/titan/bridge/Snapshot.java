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

    // ---- Helpers for block entities with positions, identifiers and timers ----

    private static int[] uuidBits(java.util.UUID id) {
        java.nio.ByteBuffer buf = java.nio.ByteBuffer.allocate(16);
        buf.putLong(id.getMostSignificantBits()).putLong(id.getLeastSignificantBits());
        int[] out = new int[4];
        buf.flip().asIntBuffer().get(out);
        return out;
    }

    private static java.util.UUID uuidOf(Object value) {
        if (value instanceof int[] a && a.length == 4) {
            java.nio.ByteBuffer buf = java.nio.ByteBuffer.allocate(16);
            for (int n : a) buf.putInt(n);
            buf.flip();
            return new java.util.UUID(buf.getLong(), buf.getLong());
        }
        if (value instanceof String s) {
            try { return java.util.UUID.fromString(s); } catch (IllegalArgumentException e) { return null; }
        }
        return null;
    }

    private org.bukkit.Location placeAt(Map<String, Object> pos, String xKey, String yKey, String zKey) {
        if (pos == null || pos.isEmpty()) return null;
        return new org.bukkit.Location(getWorld(), Nbt.number(pos.get(xKey), 0), Nbt.number(pos.get(yKey), 0), Nbt.number(pos.get(zKey), 0));
    }

    private List<Object> timers(String key) {
        Object value = get(key);
        List<Object> out = value instanceof int[] a
            ? java.util.Arrays.stream(a).boxed().collect(java.util.stream.Collectors.toList())
            : new ArrayList<>(Nbt.list(value));
        while (out.size() < 4) out.add(0);
        return out;
    }

    // ---- Remaining Paper sub-interface methods ----

    // Sign: who may edit, which side faces the click, and operator features.
    public org.bukkit.entity.Player getAllowedEditor() { java.util.UUID id = getAllowedEditorUniqueId(); return id == null ? null : Host.server.getPlayer(id); }
    public java.util.UUID getAllowedEditorUniqueId() { return uuidOf(get("allowed_editor")); }
    public void setAllowedEditorUniqueId(java.util.UUID to) { put("allowed_editor", to == null ? null : uuidBits(to)); }
    public org.bukkit.block.sign.Side getInteractableSideFor(double x, double y) { return org.bukkit.block.sign.Side.FRONT; }
    public boolean isOperatorFeaturesAllowed() { return number("is_operator_features_allowed", 0) != 0; }
    public void setOperatorFeaturesAllowed(boolean to) { put("is_operator_features_allowed", (byte) (to ? 1 : 0)); }

    // Chests and ender chests: whether a block above stops them opening.
    public boolean isBlocked() { return block != null && block.api.getRelative(org.bukkit.block.BlockFace.UP).getType().isOccluding(); }

    // Jukeboxes: whether a disc is spinning, and getting it back.
    public boolean isPlaying() { return hasRecord() && number("playing", 0) != 0; }
    public boolean startPlaying() { if (!hasRecord()) return false; put("playing", (byte) 1); put("tick_count", 0); return true; }
    public void stopPlaying() { put("playing", null); put("tick_count", null); }
    public boolean eject() {
        if (!hasRecord()) return false;
        ItemStack one = getRecord();
        put("RecordItem", null);
        put("playing", null);
        put("tick_count", null);
        if (block != null && !Slots.nothing(one)) {
            Game.run(block.world.dim, "summon minecraft:item " + (x + 0.5) + " " + (y + 1.2) + " " + (z + 0.5) + " {Item:" + Nbt.write(Items.of(one).text()) + "}");
        }
        return true;
    }

    // Furnaces: cooking speed and the recipes cooked.
    public java.util.Map<org.bukkit.inventory.CookingRecipe<?>, java.lang.Integer> getRecipesUsed() { return java.util.Map.of(); }
    public double getCookSpeedMultiplier() { return Nbt.number(get("cook_speed"), 1.0); }
    public void setCookSpeedMultiplier(double to) { put("cook_speed", (float) to); }
    public int getRecipeUsedCount(org.bukkit.NamespacedKey recipe) { return (int) Nbt.number(Nbt.map(get("RecipesUsed")).get(recipe.toString()), 0); }
    public boolean hasRecipeUsedCount(org.bukkit.NamespacedKey recipe) { return Nbt.map(get("RecipesUsed")).containsKey(recipe.toString()); }
    public void setRecipeUsedCount(org.bukkit.inventory.CookingRecipe<?> recipe, int count) {
        Map<String, Object> all = Nbt.map(get("RecipesUsed"));
        String key = recipe.getKey().toString();
        if (count <= 0) all.remove(key); else all.put(key, count);
        put("RecipesUsed", all.isEmpty() ? null : all);
    }
    public void setRecipesUsed(java.util.Map<org.bukkit.inventory.CookingRecipe<?>, java.lang.Integer> to) {
        Map<String, Object> all = new LinkedHashMap<>();
        if (to != null) to.forEach((recipe, count) -> { if (recipe != null && count != null) all.put(recipe.getKey().toString(), count); });
        put("RecipesUsed", all.isEmpty() ? null : all);
    }

    // Hoppers, droppers, dispensers and brewing stands.
    public int getTransferCooldown() { return number("TransferCooldown", 0); }
    public void setTransferCooldown(int to) { put("TransferCooldown", to); }
    public void drop() { /* Dropping an item needs a live dispenser tick, which a snapshot cannot start. */ }
    public org.bukkit.projectiles.BlockProjectileSource getBlockProjectileSource() { return null; }
    public boolean dispense() { return false; }
    public int getRecipeBrewTime() { return number("RecipeBrewTime", 400); }
    public void setRecipeBrewTime(int to) { put("RecipeBrewTime", to); }

    // Crafters.
    public int getCraftingTicks() { return number("crafting_ticks", 0); }
    public void setCraftingTicks(int to) { put("crafting_ticks", to); }
    public boolean isSlotDisabled(int slot) {
        for (Object one : Nbt.list(get("disabled_slots"))) if (Nbt.number(one, -1) == slot) return true;
        return false;
    }
    public void setSlotDisabled(int slot, boolean to) {
        List<Object> all = new ArrayList<>();
        for (Object one : Nbt.list(get("disabled_slots"))) if (Nbt.number(one, -1) != slot) all.add(one);
        if (to) all.add((byte) slot);
        put("disabled_slots", all.isEmpty() ? null : all);
    }
    public boolean isTriggered() { return number("triggered", 0) != 0; }
    public void setTriggered(boolean to) { put("triggered", (byte) (to ? 1 : 0)); }

    // Beacons.
    public int getTier() { return number("Levels", 0); }
    public java.util.Collection<org.bukkit.entity.LivingEntity> getEntitiesInRange() {
        if (getWorld() == null) return java.util.List.of();
        double range = getEffectRange();
        return getWorld().getNearbyEntities(getLocation(), range, range, range).stream()
            .filter(e -> e instanceof org.bukkit.entity.LivingEntity)
            .map(e -> (org.bukkit.entity.LivingEntity) e).toList();
    }
    private org.bukkit.potion.PotionEffect potion(String key) {
        String name = Nbt.readString(get(key), null);
        org.bukkit.potion.PotionEffectType type = name == null ? null : org.bukkit.potion.PotionEffectType.getByName(name.substring(name.lastIndexOf(':') + 1));
        return type == null ? null : new org.bukkit.potion.PotionEffect(type, 200, 0);
    }
    private void potion(String key, org.bukkit.potion.PotionEffectType to) { put(key, to == null ? null : to.getKey().toString()); }
    public org.bukkit.potion.PotionEffect getPrimaryEffect() { return potion("Primary"); }
    public void setPrimaryEffect(org.bukkit.potion.PotionEffectType to) { potion("Primary", to); }
    public org.bukkit.potion.PotionEffect getSecondaryEffect() { return potion("Secondary"); }
    public void setSecondaryEffect(org.bukkit.potion.PotionEffectType to) { potion("Secondary", to); }
    public double getEffectRange() { return Nbt.number(get("effect_range"), (getTier() + 1) * 10.0); }
    public void setEffectRange(double to) { put("effect_range", to); }
    public void resetEffectRange() { put("effect_range", null); }

    // Command blocks.
    public Component name() { return customName(); }
    public void name(Component to) { customName(to); }

    // Beehives.
    public org.bukkit.Location getFlower() { return placeAt(Nbt.map(get("FlowerPos")), "x", "y", "z"); }
    public void setFlower(org.bukkit.Location to) {
        put("FlowerPos", to == null ? null : new LinkedHashMap<>(Map.of("x", to.getBlockX(), "y", to.getBlockY(), "z", to.getBlockZ())));
    }
    public boolean isSedated() { return number("sedated_ticks", 0) != 0; }

    // Bells.
    public boolean ring(org.bukkit.entity.Entity by, org.bukkit.block.BlockFace face) { put("ticks", 60); put("resonating_ticks", 120); return true; }
    public int getShakingTicks() { return number("ticks", 0); }
    public boolean isShaking() { return getShakingTicks() > 0; }
    public int getResonatingTicks() { return number("resonating_ticks", 0); }
    public boolean isResonating() { return getResonatingTicks() > 0; }

    // Campfires: four slots, their items and cooking timers.
    private Map<String, Object> campfireItem(int slot) {
        for (Object one : Nbt.list(get("Items"))) {
            Map<String, Object> m = Nbt.map(one);
            if (Nbt.getInt(m, "Slot", -1) == slot) return m;
        }
        return null;
    }
    public int getSize() { return 4; }
    public org.bukkit.inventory.ItemStack getItem(int slot) { ItemStack one = Items.api(Items.read(campfireItem(slot))); return one == null ? Items.stack(Material.AIR, 0) : one; }
    public void setItem(int slot, org.bukkit.inventory.ItemStack to) {
        List<Object> all = new ArrayList<>();
        for (Object one : Nbt.list(get("Items"))) {
            Map<String, Object> m = Nbt.map(one);
            if (Nbt.getInt(m, "Slot", -1) != slot) all.add(m);
        }
        if (!Slots.nothing(to)) {
            Map<String, Object> m = Nbt.map(Nbt.read(Items.of(to).text()));
            m.put("Slot", (byte) slot);
            all.add(m);
        }
        put("Items", all.isEmpty() ? null : all);
    }
    private int cookTimer(String key, int slot) {
        List<Object> all = timers(key);
        return slot >= 0 && slot < all.size() ? (int) Nbt.number(all.get(slot), 0) : 0;
    }
    private void cookTimer(String key, int slot, int to) {
        List<Object> all = timers(key);
        all.set(slot, to);
        int[] out = new int[all.size()];
        for (int i = 0; i < all.size(); i++) out[i] = (int) Nbt.number(all.get(i), 0);
        put(key, out);
    }
    public int getCookTime(int slot) { return cookTimer("CookingTimes", slot); }
    public void setCookTime(int slot, int to) { cookTimer("CookingTimes", slot, to); }
    public int getCookTimeTotal(int slot) { return cookTimer("CookingTotalTimes", slot); }
    public void setCookTimeTotal(int slot, int to) { cookTimer("CookingTotalTimes", slot, to); }
    public void stopCooking() { for (int i = 0; i < 4; i++) stopCooking(i); }
    public void startCooking() { for (int i = 0; i < 4; i++) startCooking(i); }
    public boolean stopCooking(int slot) {
        if (slot < 0 || slot >= 4) return false;
        boolean was = getCookTimeTotal(slot) > 0 && getCookTime(slot) >= 0;
        setCookTime(slot, -1);
        return was;
    }
    public boolean startCooking(int slot) {
        if (slot < 0 || slot >= 4 || Slots.nothing(getItem(slot))) return false;
        if (getCookTimeTotal(slot) <= 0) setCookTimeTotal(slot, 600);
        setCookTime(slot, 0);
        return true;
    }
    public boolean isCookingDisabled(int slot) { return getCookTime(slot) < 0; }

    // Conduits: the frame of prismarine around it, and its target.
    public java.util.Collection<org.bukkit.block.Block> getFrameBlocks() {
        if (block == null) return java.util.List.of();
        List<org.bukkit.block.Block> out = new ArrayList<>();
        for (int dx = -2; dx <= 2; dx++) for (int dy = -2; dy <= 2; dy++) for (int dz = -2; dz <= 2; dz++) {
            if (Math.max(Math.abs(dx), Math.max(Math.abs(dy), Math.abs(dz))) != 2) continue;
            org.bukkit.block.Block one = block.api.getRelative(dx, dy, dz);
            String name = one.getType().name();
            if (name.contains("PRISMARINE") || name.equals("SEA_LANTERN")) out.add(one);
        }
        return out;
    }
    public int getFrameBlockCount() { return getFrameBlocks().size(); }
    public int getRange() { int n = getFrameBlockCount(); return n >= 42 ? 16 : n >= 28 ? 12 : n >= 18 ? 8 : 0; }
    public boolean isActive() { return block != null && getFrameBlockCount() >= 18; }
    public boolean isHunting() { return hasTarget(); }
    public boolean setTarget(org.bukkit.entity.LivingEntity to) { put("target_uuid", to == null ? null : uuidBits(to.getUniqueId())); return to != null; }
    public org.bukkit.entity.LivingEntity getTarget() {
        org.bukkit.entity.Entity one = Host.server.getEntity(uuidOf(get("target_uuid")));
        return one instanceof org.bukkit.entity.LivingEntity living ? living : null;
    }
    public boolean hasTarget() { return get("target_uuid") != null; }
    public org.bukkit.util.BoundingBox getHuntingArea() {
        double r = getRange();
        return new org.bukkit.util.BoundingBox(x - r, y - r, z - r, x + r, y + r, z + r);
    }

    // Decorated pots: which sherds are on each of its four sides.
    public org.bukkit.Material getSherd(org.bukkit.block.DecoratedPot.Side side) {
        int i = side == null ? -1 : side.ordinal();
        List<Object> all = Nbt.list(get("sherds"));
        if (i < 0 || i >= all.size()) return null;
        String name = String.valueOf(all.get(i));
        return name.isEmpty() ? null : States.named(name.substring(name.lastIndexOf(':') + 1));
    }
    public void setSherd(org.bukkit.block.DecoratedPot.Side side, org.bukkit.Material to) {
        if (side == null) return;
        List<Object> all = timers("sherds");
        while (all.size() <= side.ordinal()) all.add("");
        all.set(side.ordinal(), to == null || to == Material.AIR ? "" : to.getKey().toString());
        put("sherds", all);
    }
    public java.util.Map<org.bukkit.block.DecoratedPot.Side, org.bukkit.Material> getSherds() {
        Map<org.bukkit.block.DecoratedPot.Side, org.bukkit.Material> out = new LinkedHashMap<>();
        for (org.bukkit.block.DecoratedPot.Side side : org.bukkit.block.DecoratedPot.Side.values()) {
            org.bukkit.Material sherd = getSherd(side);
            if (sherd != null) out.put(side, sherd);
        }
        return out;
    }
    public java.util.List<org.bukkit.Material> getShards() { return new ArrayList<>(getSherds().values()); }
    public void startWobble(org.bukkit.block.DecoratedPot.WobbleStyle style) { /* Wobbling needs a live entity tick. */ }

    // Chiseled bookshelves: the last slot used, and where a vector lands.
    public int getLastInteractedSlot() { return number("last_interacted_slot", 0); }
    public void setLastInteractedSlot(int to) { put("last_interacted_slot", to); }
    public int getSlot(org.bukkit.util.Vector at) {
        if (at == null) return -1;
        int row = Math.min(2, Math.max(0, (int) (at.getY() * 3.0)));
        int col = Math.min(1, Math.max(0, (int) (at.getX() * 2.0)));
        return row * 2 + col;
    }

    // Banners.
    public void setBaseColor(DyeColor to) {
        if (to == null) return;
        String suffix = getType().name().endsWith("WALL_BANNER") ? "WALL_BANNER" : "BANNER";
        Material target = Material.matchMaterial((to.name() + "_" + suffix).toLowerCase(java.util.Locale.ROOT));
        if (target != null) setType(target);
    }
    public org.bukkit.block.banner.Pattern removePattern(int n) {
        var all = getPatterns();
        if (n < 0 || n >= all.size()) return null;
        org.bukkit.block.banner.Pattern gone = all.remove(n);
        setPatterns(all);
        return gone;
    }
    public void setPattern(int n, org.bukkit.block.banner.Pattern one) { var all = getPatterns(); all.set(n, one); setPatterns(all); }

    // Heads: profiles, notes, rotation and type.
    public io.papermc.paper.datacomponent.item.ResolvableProfile getProfile() {
        com.destroystokyo.paper.profile.PlayerProfile p = getPlayerProfile();
        return p == null ? null : io.papermc.paper.datacomponent.item.ResolvableProfile.resolvableProfile(p);
    }
    public void setProfile(io.papermc.paper.datacomponent.item.ResolvableProfile to) { put("profile", to == null ? null : new Profile(to.uuid(), to.name()).write()); }
    public org.bukkit.NamespacedKey getNoteBlockSound() {
        String name = Nbt.readString(get("note_block_sound"), null);
        return name == null ? null : org.bukkit.NamespacedKey.fromString(name);
    }
    public void setNoteBlockSound(org.bukkit.NamespacedKey to) { put("note_block_sound", to == null ? null : to.toString()); }
    public org.bukkit.block.BlockFace getRotation() { return data instanceof org.bukkit.block.data.Directional d ? d.getFacing() : org.bukkit.block.BlockFace.NORTH; }
    public void setRotation(org.bukkit.block.BlockFace to) { if (data instanceof org.bukkit.block.data.Directional d && to != null) { d.setFacing(to); data = d; } }
    public org.bukkit.SkullType getSkullType() {
        String name = getType().name();
        if (name.contains("WITHER")) return org.bukkit.SkullType.WITHER;
        if (name.contains("ZOMBIE")) return org.bukkit.SkullType.ZOMBIE;
        if (name.contains("CREEPER")) return org.bukkit.SkullType.CREEPER;
        if (name.contains("DRAGON")) return org.bukkit.SkullType.DRAGON;
        if (name.contains("PIGLIN")) return org.bukkit.SkullType.PIGLIN;
        if (name.contains("PLAYER")) return org.bukkit.SkullType.PLAYER;
        return org.bukkit.SkullType.SKELETON;
    }
    public void setSkullType(org.bukkit.SkullType to) {
        if (to == null) return;
        String name = switch (to) {
            case WITHER -> "WITHER_SKELETON_SKULL";
            case ZOMBIE -> "ZOMBIE_HEAD";
            case CREEPER -> "CREEPER_HEAD";
            case DRAGON -> "DRAGON_HEAD";
            case PIGLIN -> "PIGLIN_HEAD";
            case PLAYER -> "PLAYER_HEAD";
            case SKELETON -> "SKELETON_SKULL";
        };
        Material target = Material.matchMaterial((getType().name().startsWith("WALL_") ? "WALL_" : "") + name);
        if (target != null) setType(target);
    }

    // End gateways.
    public org.bukkit.Location getExitLocation() { return placeAt(Nbt.map(get("ExitPortal")), "X", "Y", "Z"); }
    public void setExitLocation(org.bukkit.Location to) {
        put("ExitPortal", to == null ? null : new LinkedHashMap<>(Map.of("X", to.getBlockX(), "Y", to.getBlockY(), "Z", to.getBlockZ())));
    }
    public boolean isExactTeleport() { return number("ExactTeleport", 0) != 0; }
    public void setExactTeleport(boolean to) { put("ExactTeleport", (byte) (to ? 1 : 0)); }
    public long getAge() { return (long) Nbt.number(get("Age"), 0); }
    public void setAge(long to) { put("Age", to); }

    @Override public boolean equals(Object other) { return other instanceof Snapshot s && java.util.Objects.equals(s.block, block) && s.data.equals(data); }
    @Override public int hashCode() { return (x * 31 + y) * 31 + z; }
    @Override public String toString() { return "BlockState{" + x + "," + y + "," + z + " " + data.getAsString() + "}"; }
}
