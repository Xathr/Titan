package titan.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.entity.Player;

/** One of the three dimensions, as plugins see it: a world of its own, named as Paper names them. */
public final class TitanWorld {
    /** 0 the overworld, 1 the nether, 2 the end. */
    final int dim;
    final World api = Stub.of(World.class, this);
    private final UUID id;

    TitanWorld(int dim) {
        this.dim = dim;
        this.id = UUID.nameUUIDFromBytes(("titan:" + getKey().getKey()).getBytes(java.nio.charset.StandardCharsets.UTF_8));
    }

    public String getName() { return dim == 1 ? "world_nether" : dim == 2 ? "world_the_end" : "world"; }
    public UUID getUID() { return id; }
    public World.Environment getEnvironment() { return dim == 1 ? World.Environment.NETHER : dim == 2 ? World.Environment.THE_END : World.Environment.NORMAL; }
    public int getMinHeight() { return dim == 0 ? -64 : 0; }
    public int getMaxHeight() { return dim == 0 ? 320 : 256; }
    public List<Player> getPlayers() {
        List<Player> here = new ArrayList<>();
        for (TitanPlayer one : Host.players.values()) {
            if (one.world() == this) {
                here.add(one.api);
            }
        }
        return here;
    }

    /** The creatures about: those within a few chunks of any player, which are the ones Titan keeps moving. */
    private List<Creature> creatures() {
        java.util.Map<Integer, Creature> all = new java.util.LinkedHashMap<>();
        for (Player one : getPlayers()) {
            Location at = one.getLocation();
            for (Creature c : Creature.near(at.getX(), at.getY(), at.getZ(), 160)) {
                all.putIfAbsent(c.id, c);
            }
        }
        return new ArrayList<>(all.values());
    }

    public List<org.bukkit.entity.Entity> getEntities() {
        List<org.bukkit.entity.Entity> out = new ArrayList<>(getPlayers());
        creatures().forEach(c -> out.add(c.api));
        return out;
    }

    public List<org.bukkit.entity.LivingEntity> getLivingEntities() {
        List<org.bukkit.entity.LivingEntity> out = new ArrayList<>(getPlayers());
        creatures().forEach(c -> { if (c.api instanceof org.bukkit.entity.LivingEntity l) out.add(l); });
        return out;
    }

    @SuppressWarnings("unchecked")
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getEntitiesByClass(Class<T> kind) {
        List<T> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getEntities()) {
            if (kind.isInstance(one)) {
                out.add((T) one);
            }
        }
        return out;
    }

    public java.util.Collection<org.bukkit.entity.Entity> getEntitiesByClasses(Class<?>... kinds) {
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getEntities()) {
            for (Class<?> kind : kinds) {
                if (kind.isInstance(one)) {
                    out.add(one);
                    break;
                }
            }
        }
        return out;
    }

    public java.util.Collection<org.bukkit.entity.Entity> getNearbyEntities(Location at, double dx, double dy, double dz) {
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (Creature c : Creature.near(at.getX(), at.getY(), at.getZ(), Math.max(dx, Math.max(dy, dz)))) {
            out.add(c.api);
        }
        for (Player one : getPlayers()) {
            Location p = one.getLocation();
            if (Math.abs(p.getX() - at.getX()) <= dx && Math.abs(p.getY() - at.getY()) <= dy && Math.abs(p.getZ() - at.getZ()) <= dz) {
                out.add(one);
            }
        }
        return out;
    }

    public int getEntityCount() { return getEntities().size(); }

    public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type) {
        String kind = type.getKey().getKey();
        int id = Host.backend.spawnEntity(kind, at.getX(), at.getY(), at.getZ());
        if (id < 0) {
            throw new IllegalArgumentException("Titan cannot make a " + kind);
        }
        return new Creature(id, kind, at.getX(), at.getY(), at.getZ()).api;
    }

    public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type, boolean randomize) { return spawnEntity(at, type); }

    @SuppressWarnings("unchecked")
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind) {
        for (org.bukkit.entity.EntityType type : org.bukkit.entity.EntityType.values()) {
            if (type.getEntityClass() == kind) {
                return (T) spawnEntity(at, type);
            }
        }
        throw new IllegalArgumentException("Titan cannot make a " + kind.getSimpleName());
    }

    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind, java.util.function.Consumer<? super T> first) {
        T made = spawn(at, kind);
        if (first != null) {
            first.accept(made);
        }
        return made;
    }
    /** What a plugin made the nether's or the end's spawn, till the server stops: the game keeps one for the overworld only. */
    private Location spawn;

    /** Where players new to the world appear (the overworld's, where a plugin has not said otherwise for the other two). */
    public Location getSpawnLocation() {
        if (spawn != null) {
            return spawn.clone();
        }
        String[] at = ask("spawn", "").split(" ");
        try {
            return at.length == 3 ? new Location(api, Double.parseDouble(at[0]), Double.parseDouble(at[1]), Double.parseDouble(at[2])) : new Location(api, 0, 64, 0);
        } catch (NumberFormatException e) {
            return new Location(api, 0, 64, 0);
        }
    }
    public org.bukkit.block.Block getBlockAt(int x, int y, int z) { return new TitanBlock(this, x, y, z).api; }
    public org.bukkit.block.Block getBlockAt(Location at) { return getBlockAt(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public org.bukkit.Material getType(int x, int y, int z) { return new TitanBlock(this, x, y, z).getType(); }
    public org.bukkit.Material getType(Location at) { return getType(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public void setType(int x, int y, int z, org.bukkit.Material to) { Host.backend.setBlock(dim, x, y, z, to.getKey().toString()); }
    public void setType(Location at, org.bukkit.Material to) { setType(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    public org.bukkit.block.data.BlockData getBlockData(int x, int y, int z) { return new TitanBlock(this, x, y, z).getBlockData(); }
    public org.bukkit.block.data.BlockData getBlockData(Location at) { return getBlockData(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public void setBlockData(int x, int y, int z, org.bukkit.block.data.BlockData to) { Host.backend.setBlock(dim, x, y, z, to.getAsString()); }
    public void setBlockData(Location at, org.bukkit.block.data.BlockData to) { setBlockData(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    /** The edge of the world: the game's own, as wide as the world goes, about the middle. */
    public final class Border {
        public Location getCenter() { return new Location(api, 0, 0, 0); }
        public double getSize() { return 59999968; }
        public double getMaxSize() { return 59999968; }
        public double getMaxCenterCoordinate() { return 29999984; }
        public boolean isInside(Location at) { return Math.abs(at.getX()) < 29999984 && Math.abs(at.getZ()) < 29999984; }
        public double getDamageAmount() { return 0.2; }
        public double getDamageBuffer() { return 5; }
        public int getWarningDistance() { return 5; }
        public int getWarningTime() { return 15; }
        public World getWorld() { return api; }
    }

    public org.bukkit.NamespacedKey getKey() { return org.bukkit.NamespacedKey.minecraft(dim == 1 ? "the_nether" : dim == 2 ? "the_end" : "overworld"); }
    public net.kyori.adventure.key.Key key() { return getKey(); }

    private final org.bukkit.WorldBorder border = Stub.of(org.bukkit.WorldBorder.class, new Border());
    public org.bukkit.WorldBorder getWorldBorder() { return border; }

    /** A chunk, which to a plugin here is little more than where it is. */
    public final class TitanChunk {
        final int x, z;
        TitanChunk(int x, int z) { this.x = x; this.z = z; }
        public int getX() { return x; }
        public int getZ() { return z; }
        public World getWorld() { return api; }
        public boolean isLoaded() { return true; }
        public boolean isGenerated() { return true; }
        public boolean load() { return true; }
        public boolean load(boolean generate) { return true; }
        public org.bukkit.block.Block getBlock(int bx, int y, int bz) { return new TitanBlock(TitanWorld.this, x * 16 + bx, y, z * 16 + bz).api; }
        public long getChunkKey() { return (long) x & 0xffffffffL | ((long) z & 0xffffffffL) << 32; }
        @Override public boolean equals(Object other) { return other instanceof TitanChunk c && c.x == x && c.z == z; }
        @Override public int hashCode() { return x * 31 + z; }
    }

    public org.bukkit.Chunk getChunkAt(int x, int z) { return Stub.of(org.bukkit.Chunk.class, new TitanChunk(x, z)); }
    public org.bukkit.Chunk getChunkAt(int x, int z, boolean generate) { return getChunkAt(x, z); }
    public org.bukkit.Chunk getChunkAt(Location at) { return getChunkAt(at.getBlockX() >> 4, at.getBlockZ() >> 4); }
    public org.bukkit.Chunk getChunkAt(org.bukkit.block.Block block) { return getChunkAt(block.getX() >> 4, block.getZ() >> 4); }
    // Titan makes a chunk when it is first wanted and has no queue to wait in: one asked for is there at once.
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(int x, int z) { return java.util.concurrent.CompletableFuture.completedFuture(getChunkAt(x, z)); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(int x, int z, boolean generate) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(int x, int z, boolean generate, boolean urgent) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at) { return getChunkAtAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at, boolean generate) { return getChunkAtAsync(at); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(int x, int z) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(Location at) { return getChunkAtAsync(at); }
    public boolean isChunkLoaded(int x, int z) { return true; }
    public boolean isChunkGenerated(int x, int z) { return true; }
    public boolean loadChunk(int x, int z, boolean generate) { return true; }
    public void loadChunk(int x, int z) { }
    public boolean refreshChunk(int x, int z) { return true; }
    public long getTime() { return Host.backend.time(); }
    public long getFullTime() { return Host.backend.time(); }
    public void setTime(long to) { Host.backend.command("time set " + Math.floorMod(to, 24000L)); }
    public int getSeaLevel() { return 63; }
    /** The folder this dimension's files are kept in. */
    public java.io.File getWorldFolder() { return new java.io.File(Host.backend.setting(dim == 0 ? "world_dir" : "world_dir_" + dim)).getAbsoluteFile(); }
    public java.nio.file.Path getWorldPath() { return getWorldFolder().toPath(); }
    public boolean setSpawnLocation(int x, int y, int z) {
        if (dim == 0) {
            Host.backend.command("setworldspawn " + x + " " + y + " " + z);
        } else {
            spawn = new Location(api, x + 0.5, y, z + 0.5);
        }
        return true;
    }
    public boolean setSpawnLocation(Location at) { return setSpawnLocation(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public boolean setSpawnLocation(int x, int y, int z, float angle) { return setSpawnLocation(x, y, z); }
    public void save() { Host.backend.command("save-all"); }
    public void save(boolean flush) { Host.backend.command(flush ? "save-all flush" : "save-all"); }

    public void playEffect(Location at, org.bukkit.Effect effect, int data) { shown(at, effect, String.valueOf(data), 64); }
    public void playEffect(Location at, org.bukkit.Effect effect, int data, int reach) { shown(at, effect, String.valueOf(data), reach); }
    public <T> void playEffect(Location at, org.bukkit.Effect effect, T data) { shown(at, effect, TitanPlayer.said(data), 64); }
    public <T> void playEffect(Location at, org.bukkit.Effect effect, T data, int reach) { shown(at, effect, TitanPlayer.said(data), reach); }

    private void shown(Location at, org.bukkit.Effect effect, String data, int reach) {
        for (org.bukkit.entity.Player one : api.getPlayers()) {
            if (Stub.behind(one) instanceof TitanPlayer player && one.getLocation().distanceSquared(at) <= (double) reach * reach) {
                player.shown(at, effect, data);
            }
        }
    }

    private static String ask(String what, String about) { String got = Host.backend.ask(what, about, ""); return got == null ? "" : got; }
    public long getSeed() { try { return Long.parseLong(ask("seed", "")); } catch (NumberFormatException e) { return 0; } }

    public org.bukkit.Difficulty getDifficulty() {
        return switch (ask("difficulty", "")) {
            case "peaceful" -> org.bukkit.Difficulty.PEACEFUL;
            case "easy" -> org.bukkit.Difficulty.EASY;
            case "hard" -> org.bukkit.Difficulty.HARD;
            default -> org.bukkit.Difficulty.NORMAL;
        };
    }

    public void setDifficulty(org.bukkit.Difficulty to) { Host.backend.command("difficulty " + to.name().toLowerCase(java.util.Locale.ROOT)); }

    /** 0 clear, 1 rain, 2 thunder. Only the overworld has weather. */
    private int weather() {
        try { return dim == 0 ? Integer.parseInt(ask("weather", "")) : 0; } catch (NumberFormatException e) { return 0; }
    }

    public boolean hasStorm() { return weather() > 0; }
    public boolean isThundering() { return weather() > 1; }
    public boolean isClearWeather() { return weather() == 0; }
    public void setStorm(boolean storm) { if (dim == 0 && storm != hasStorm()) Host.backend.command(storm ? "weather rain" : "weather clear"); }
    public void setThundering(boolean thunder) { if (dim == 0 && thunder != isThundering()) Host.backend.command(thunder ? "weather thunder" : "weather rain"); }

    /** Rules whose old names are not the new ones in other letters. */
    private static final java.util.Map<String, String> RENAMED = java.util.Map.ofEntries(
        java.util.Map.entry("doDaylightCycle", "advance_time"), java.util.Map.entry("doWeatherCycle", "advance_weather"),
        java.util.Map.entry("doMobSpawning", "spawn_mobs"), java.util.Map.entry("doPatrolSpawning", "spawn_patrols"),
        java.util.Map.entry("doInsomnia", "spawn_phantoms"), java.util.Map.entry("doTraderSpawning", "spawn_wandering_traders"),
        java.util.Map.entry("doWardenSpawning", "spawn_wardens"), java.util.Map.entry("doMobLoot", "mob_drops"),
        java.util.Map.entry("doTileDrops", "block_drops"), java.util.Map.entry("doEntityDrops", "entity_drops"),
        java.util.Map.entry("naturalRegeneration", "natural_health_regeneration"), java.util.Map.entry("doImmediateRespawn", "immediate_respawn"),
        java.util.Map.entry("doLimitedCrafting", "limited_crafting"), java.util.Map.entry("doVinesSpread", "spread_vines"),
        java.util.Map.entry("announceAdvancements", "show_advancement_messages"), java.util.Map.entry("spawnRadius", "respawn_radius"),
        java.util.Map.entry("playersSleepingPercentage", "players_sleeping_percentage"),
        java.util.Map.entry("tntExplodes", "tnt_explodes"), java.util.Map.entry("commandBlockOutput", "command_block_output"),
        java.util.Map.entry("logAdminCommands", "log_admin_commands"), java.util.Map.entry("snowAccumulationHeight", "max_snow_accumulation_height"),
        java.util.Map.entry("maxCommandChainLength", "max_command_sequence_length"), java.util.Map.entry("maxCommandForkCount", "max_command_forks"),
        java.util.Map.entry("commandModificationBlockLimit", "max_block_modifications"), java.util.Map.entry("enderPearlsVanishOnDeath", "ender_pearls_vanish_on_death"));

    /** A game rule by a name a plugin gave: its name here and what it is set to. Older names ("keepInventory") are understood where they are the new one in other letters. */
    private static String[] rule(String given) {
        if (given == null) {
            return null;
        }
        String name = given.startsWith("minecraft:") ? given.substring(10) : given;
        String snake = name.replaceAll("([a-z0-9])([A-Z])", "$1_$2").toLowerCase(java.util.Locale.ROOT);
        for (String tried : new String[] {name, snake, RENAMED.getOrDefault(name, snake), snake.startsWith("do_") ? snake.substring(3) : snake}) {
            String value = ask("rule", tried);
            if (!value.isEmpty()) {
                return new String[] {tried, value};
            }
        }
        return null;
    }

    public String getGameRuleValue(String name) { String[] found = rule(name); return found == null ? null : found[1]; }
    public String[] getGameRules() {
        List<String> out = new ArrayList<>();
        for (org.bukkit.GameRule<?> one : org.bukkit.GameRule.values()) {
            if (rule(one) != null) {
                out.add(one.getName());
            }
        }
        return out.toArray(new String[0]);
    }
    public boolean canGenerateStructures() { return true; }
    public boolean isGameRule(String name) { return rule(name) != null; }

    public boolean setGameRuleValue(String name, String value) {
        String[] found = rule(name);
        if (found != null) {
            Host.backend.command("gamerule " + found[0] + " " + value);
        }
        return found != null;
    }

    private static String[] rule(org.bukkit.GameRule<?> wanted) {
        String[] found = rule(wanted.getKey().getKey());
        return found != null ? found : rule(wanted.getName());
    }

    @SuppressWarnings("unchecked")
    public <T> T getGameRuleValue(org.bukkit.GameRule<T> wanted) {
        String[] found = rule(wanted);
        if (found == null) {
            return null;
        }
        // (A rule is either a yes or no, or a number.)
        if (found[1].equals("true") || found[1].equals("false")) {
            return (T) Boolean.valueOf(found[1]);
        }
        try { return (T) Integer.valueOf(found[1]); } catch (NumberFormatException e) { return null; }
    }

    public <T> boolean setGameRule(org.bukkit.GameRule<T> wanted, T value) {
        String[] found = rule(wanted);
        if (found != null) {
            Host.backend.command("gamerule " + found[0] + " " + value);
        }
        return found != null;
    }

    public boolean getPVP() { String[] found = rule("pvp"); return found == null || "true".equals(found[1]); }
    public void setPVP(boolean pvp) { setGameRuleValue("pvp", String.valueOf(pvp)); }

    /** The chunks the server keeps going: those about the players. */
    public org.bukkit.Chunk[] getLoadedChunks() {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        for (String line : ask("chunks", String.valueOf(dim)).split("\n")) {
            String[] w = line.split(" ");
            if (w.length == 2) {
                out.add(getChunkAt(Integer.parseInt(w[0]), Integer.parseInt(w[1])));
            }
        }
        return out.toArray(new org.bukkit.Chunk[0]);
    }

    public int getChunkCount() { return getLoadedChunks().length; }
    // (Nothing in place of the game's own way of making land.)
    public org.bukkit.generator.ChunkGenerator getGenerator() { return null; }
    public org.bukkit.generator.BiomeProvider getBiomeProvider() { return null; }
    public org.bukkit.WorldType getWorldType() { return org.bukkit.WorldType.NORMAL; }
    public int getLogicalHeight() { return dim == 0 ? 384 : dim == 1 ? 128 : 256; }
    public double getCoordinateScale() { return dim == 1 ? 8 : 1; }
    public int getViewDistance() { return Host.serverImpl.getViewDistance(); }
    public int getSimulationDistance() { return Host.serverImpl.getSimulationDistance(); }
    public int getHighestBlockYAt(Location at) { return getHighestBlockYAt(at.getBlockX(), at.getBlockZ()); }

    /** The biome at a block, where the land there is in memory (plains where it is not). */
    public org.bukkit.block.Biome getBiome(int x, int y, int z) {
        String name = ask("biome", dim + " " + x + " " + y + " " + z);
        org.bukkit.NamespacedKey key = name.isEmpty() ? null : org.bukkit.NamespacedKey.fromString(name.contains(":") ? name : "minecraft:" + name);
        // (The biomes' own names are made first: looking one up while they are being made goes round in a ring.)
        org.bukkit.block.Biome plains = org.bukkit.block.Biome.PLAINS;
        org.bukkit.block.Biome found = key == null ? null : org.bukkit.Registry.BIOME.get(key);
        return found == null ? plains : found;
    }

    public org.bukkit.block.Biome getBiome(Location at) { return getBiome(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public org.bukkit.block.Biome getBiome(int x, int z) { return getBiome(x, 64, z); }

    public int getHighestBlockYAt(int x, int z) {
        for (int y = getMaxHeight() - 1; y >= getMinHeight(); y--) {
            String here = Host.backend.block(dim, x, y, z);
            if (here != null && !here.endsWith(":air")) {
                return y;
            }
        }
        return getMinHeight();
    }

    public org.bukkit.block.Block getHighestBlockAt(int x, int z) { return getBlockAt(x, getHighestBlockYAt(x, z), z); }
    public org.bukkit.block.Block getHighestBlockAt(Location at) { return getHighestBlockAt(at.getBlockX(), at.getBlockZ()); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count) { Host.backend.particle(particle.getKey().toString(), at.getX(), at.getY(), at.getZ(), count); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count) { Host.backend.particle(particle.getKey().toString(), x, y, z, count); }
    public void playSound(Location at, org.bukkit.Sound sound, float volume, float pitch) { for (Player p : getPlayers()) p.playSound(at, sound, volume, pitch); }
    public void playSound(Location at, String sound, float volume, float pitch) { for (Player p : getPlayers()) p.playSound(at, sound, volume, pitch); }
    @Override public boolean equals(Object other) { return other == this; }
    @Override public int hashCode() { return id.hashCode(); }
    @Override public String toString() { return "TitanWorld{world}"; }
}
