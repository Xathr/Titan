package titan.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.DyeColor;
import org.bukkit.Keyed;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Horse;
import org.bukkit.entity.Player;
import org.bukkit.entity.TropicalFish;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantRecipe;

/** What sets one breed or kind of creature apart: coats, moods and trades, as the game's data keeps them. */
public abstract class Breed extends Being {
    /** What it is, by the game's name without {@code minecraft:}. */
    abstract String kind();

    private int whole(String path, int otherwise) { return (int) number(path, otherwise); }
    private static <E> E at(E[] all, int n) { return all[Math.max(0, Math.min(all.length - 1, n))]; }

    // ---- Which of its kind it is ----

    /** Where the ones kept as words keep them. */
    private String breedAt() { return kind().equals("salmon") ? "type" : kind().equals("mooshroom") ? "Type" : "variant"; }

    private static <K extends Keyed> K of(Class<K> as, String name) {
        org.bukkit.Registry<K> all = Host.server.getRegistry(as);
        return all == null ? null : all.get(NamespacedKey.fromString(name));
    }

    private <K extends Keyed> K breed(Class<K> as) {
        Object kept = look(breedAt());
        return of(as, kept == null ? "temperate" : String.valueOf(kept));
    }

    public Object getVariant() {
        return switch (kind()) {
            case "axolotl" -> at(org.bukkit.entity.Axolotl.Variant.values(), whole("Variant", 0));
            case "parrot" -> at(org.bukkit.entity.Parrot.Variant.values(), whole("Variant", 0));
            case "mooshroom" -> "brown".equals(look("Type")) ? org.bukkit.entity.MushroomCow.Variant.BROWN : org.bukkit.entity.MushroomCow.Variant.RED;
            case "salmon" -> org.bukkit.entity.Salmon.Variant.valueOf(String.valueOf(look("type") == null ? "medium" : look("type")).toUpperCase(java.util.Locale.ROOT));
            case "wolf" -> breed(org.bukkit.entity.Wolf.Variant.class);
            case "frog" -> breed(org.bukkit.entity.Frog.Variant.class);
            case "cow" -> breed(org.bukkit.entity.Cow.Variant.class);
            case "pig" -> breed(org.bukkit.entity.Pig.Variant.class);
            case "chicken" -> breed(org.bukkit.entity.Chicken.Variant.class);
            case "zombie_nautilus" -> breed(org.bukkit.entity.ZombieNautilus.Variant.class);
            default -> null;
        };
    }

    public void setVariant(Object to) {
        if (to instanceof Horse.Variant) return;
        if (to instanceof Keyed one) put(breedAt(), one.getKey().toString());
        else if (to instanceof Enum<?> one) { if (kind().equals("mooshroom") || kind().equals("salmon")) put(breedAt(), one.name().toLowerCase(java.util.Locale.ROOT)); else put("Variant", one.ordinal()); }
    }

    public org.bukkit.entity.Cat.Type getCatType() { return breed(org.bukkit.entity.Cat.Type.class); }
    public void setCatType(Object to) { if (to instanceof Keyed) setVariant(to); }
    public org.bukkit.entity.Wolf.SoundVariant getSoundVariant() { return of(org.bukkit.entity.Wolf.SoundVariant.class, look("sound_variant") == null ? "classic" : String.valueOf(look("sound_variant"))); }
    public void setSoundVariant(Object to) { if (to instanceof Keyed one) put("sound_variant", one.getKey().toString()); }

    public org.bukkit.entity.Rabbit.Type getRabbitType() { int n = whole("RabbitType", 0); return n == 99 ? org.bukkit.entity.Rabbit.Type.THE_KILLER_BUNNY : at(org.bukkit.entity.Rabbit.Type.values(), n); }
    public void setRabbitType(org.bukkit.entity.Rabbit.Type to) { put("RabbitType", to == org.bukkit.entity.Rabbit.Type.THE_KILLER_BUNNY ? 99 : to.ordinal()); }
    public org.bukkit.entity.Fox.Type getFoxType() { return "snow".equals(look("Type")) ? org.bukkit.entity.Fox.Type.SNOW : org.bukkit.entity.Fox.Type.RED; }
    public void setFoxType(org.bukkit.entity.Fox.Type to) { put("Type", to.name().toLowerCase(java.util.Locale.ROOT)); }

    private org.bukkit.entity.Panda.Gene gene(String at) { return look(at) == null ? org.bukkit.entity.Panda.Gene.NORMAL : org.bukkit.entity.Panda.Gene.valueOf(String.valueOf(look(at)).toUpperCase(java.util.Locale.ROOT)); }
    public org.bukkit.entity.Panda.Gene getMainGene() { return gene("MainGene"); }
    public org.bukkit.entity.Panda.Gene getHiddenGene() { return gene("HiddenGene"); }
    public void setMainGene(org.bukkit.entity.Panda.Gene to) { put("MainGene", to.name().toLowerCase(java.util.Locale.ROOT)); }
    public void setHiddenGene(org.bukkit.entity.Panda.Gene to) { put("HiddenGene", to.name().toLowerCase(java.util.Locale.ROOT)); }

    // Tropical fish: the shape and pattern in the low half, the two colours in the high.
    static final TropicalFish.Pattern[] PATTERNS = TropicalFish.Pattern.values();
    private int fish(int by) { return whole("Variant", 0) >> by & 255; }
    private void fish(int by, int to) { put("Variant", whole("Variant", 0) & ~(255 << by) | to << by); }
    public DyeColor getBodyColor() { return DyeColor.getByWoolData((byte) fish(16)); }
    public DyeColor getPatternColor() { return DyeColor.getByWoolData((byte) fish(24)); }
    public TropicalFish.Pattern getPattern() { return at(PATTERNS, fish(0) * 6 + fish(8)); }
    public void setBodyColor(DyeColor to) { fish(16, to.getWoolData()); }
    public void setPatternColor(DyeColor to) { fish(24, to.getWoolData()); }
    public void setPattern(TropicalFish.Pattern to) { fish(0, to.ordinal() / 6); fish(8, to.ordinal() % 6); }

    // ---- Horses, llamas and what else is ridden ----

    public Horse.Style getStyle() { return at(Horse.Style.values(), whole("Variant", 0) >> 8 & 255); }
    public void setStyle(Horse.Style to) { put("Variant", whole("Variant", 0) & 255 | to.ordinal() << 8); }
    public void setColor(Horse.Color to) { put("Variant", whole("Variant", 0) & ~255 | to.ordinal()); }
    public void setColor(org.bukkit.entity.Llama.Color to) { put("Variant", to.ordinal()); }
    /** (A horse's or llama's coat.) */
    Object coat() { return kind().equals("horse") ? at(Horse.Color.values(), whole("Variant", 0) & 255) : at(org.bukkit.entity.Llama.Color.values(), whole("Variant", 0)); }
    public int getStrength() { return whole("Strength", 3); }
    public void setStrength(int to) { put("Strength", to); }
    public boolean isCarryingChest() { return flag("ChestedHorse"); }
    public void setCarryingChest(boolean to) { flag("ChestedHorse", to); }
    public int getDomestication() { return whole("Temper", 0); }
    public void setDomestication(int to) { put("Temper", to); }
    public int getMaxDomestication() { return 100; }
    public boolean isEatingHaystack() { return flag("EatingHaystack"); }
    public void setEatingHaystack(boolean to) { flag("EatingHaystack", to); }
    private org.bukkit.attribute.AttributeInstance jump() { return getAttribute(org.bukkit.attribute.Attribute.JUMP_STRENGTH); }
    public double getJumpStrength() { return jump() == null ? 0 : jump().getValue(); }
    public void setJumpStrength(double to) { if (jump() != null) jump().setBaseValue(to); }
    public boolean hasSaddle() { return look("equipment.saddle") != null; }
    public void setSaddle(boolean to) { if (to) put("equipment.saddle", new LinkedHashMap<>(Map.of("id", "minecraft:saddle", "count", 1))); else Game.drop(who(), "equipment.saddle"); }

    // ---- What it is about ----

    /** Turned on somebody for a while, or no longer. */
    public boolean isAngry() { return number("anger_end_time", -1) > getWorld().getGameTime() || flag("Angry"); }
    public void setAngry(boolean to) { setAnger(to ? 600 : 0); }
    public int getAnger() { return (int) Math.max(0, number("anger_end_time", 0) - getWorld().getGameTime()); }
    public void setAnger(int ticks) { put("anger_end_time", ticks <= 0 ? -1L : getWorld().getGameTime() + ticks); }
    public boolean hasNectar() { return flag("HasNectar"); }
    public void setHasNectar(boolean to) { flag("HasNectar", to); }
    public boolean hasStung() { return flag("HasStung"); }
    public void setHasStung(boolean to) { flag("HasStung", to); }
    public int getCannotEnterHiveTicks() { return whole("CannotEnterHiveTicks", 0); }
    public void setCannotEnterHiveTicks(int to) { put("CannotEnterHiveTicks", to); }
    public Location getHive() { return look("hive_pos") instanceof int[] n && n.length == 3 ? new Location(getWorld(), n[0], n[1], n[2]) : null; }
    public Location getFlower() { return look("flower_pos") instanceof int[] n && n.length == 3 ? new Location(getWorld(), n[0], n[1], n[2]) : null; }
    public boolean isScreaming() { return flag("IsScreamingGoat"); }
    public void setScreaming(boolean to) { flag("IsScreamingGoat", to); }
    public boolean hasLeftHorn() { return number("HasLeftHorn", 1) != 0; }
    public void setLeftHorn(boolean to) { flag("HasLeftHorn", to); }
    public boolean hasRightHorn() { return number("HasRightHorn", 1) != 0; }
    public void setRightHorn(boolean to) { flag("HasRightHorn", to); }
    public boolean isCrouching() { return flag("Crouching"); }
    public void setCrouching(boolean to) { flag("Crouching", to); }
    public void setSleeping(boolean to) { flag("Sleeping", to); }
    public int getPuffState() { return whole("PuffState", 0); }
    public void setPuffState(int to) { put("PuffState", to); }
    public int getDarkTicksRemaining() { return whole("DarkTicksRemaining", 0); }
    public void setDarkTicksRemaining(int to) { put("DarkTicksRemaining", to); }
    public boolean isAwake() { return (whole("BatFlags", 0) & 1) == 0; }
    public void setAwake(boolean to) { put("BatFlags", (byte) (to ? 0 : 1)); }
    public boolean isPatrolLeader() { return flag("PatrolLeader"); }
    public void setPatrolLeader(boolean to) { flag("PatrolLeader", to); }
    public boolean isCanJoinRaid() { return flag("CanJoinRaid"); }
    public void setCanJoinRaid(boolean to) { flag("CanJoinRaid", to); }
    public boolean isPlayerCreated() { return flag("PlayerCreated"); }
    public void setPlayerCreated(boolean to) { flag("PlayerCreated", to); }
    public boolean isDerp() { return !flag("Pumpkin"); }
    public void setDerp(boolean to) { flag("Pumpkin", !to); }
    public boolean isPlayingDead() { return false; }
    public boolean isImmuneToZombification() { return flag("IsImmuneToZombification"); }
    public void setImmuneToZombification(boolean to) { flag("IsImmuneToZombification", to); }
    public boolean isAbleToBeHunted() { return !flag("CannotBeHunted"); }
    public void setIsAbleToBeHunted(boolean to) { flag("CannotBeHunted", !to); }
    public boolean isAbleToHunt() { return !flag("CannotHunt"); }
    public void setIsAbleToHunt(boolean to) { flag("CannotHunt", !to); }

    /** How far one is through turning into something else: up to a time in the Overworld, or down from one. */
    private String turning() { return switch (kind()) { case "zombie", "husk" -> "DrownedConversionTime"; case "zombie_villager" -> "ConversionTime"; case "skeleton" -> "StrayConversionTime"; default -> "TimeInOverworld"; }; }
    public boolean isConverting() { return turning().equals("TimeInOverworld") ? whole("TimeInOverworld", 0) > 0 : whole(turning(), -1) >= 0; }
    public int getConversionTime() { return turning().equals("TimeInOverworld") ? 300 - whole("TimeInOverworld", 0) : whole(turning(), -1); }
    public void setConversionTime(int to) { put(turning(), turning().equals("TimeInOverworld") ? Math.max(0, 300 - to) : to); }

    public org.bukkit.block.data.BlockData getCarriedBlock() { Object kept = look("carriedBlockState"); return kept == null ? null : new TitanBlockData(Creature.state(kept)).api; }
    public void setCarriedBlock(org.bukkit.block.data.BlockData to) { if (to == null) Game.drop(who(), "carriedBlockState"); else put("carriedBlockState", Creature.state(to)); }
    public boolean isShowingBottom() { return number("ShowBottom", 1) != 0; }
    public void setShowingBottom(boolean to) { flag("ShowBottom", to); }
    public float getYield() { return kind().equals("tnt") ? (float) number("explosion_power", 4) : whole("ExplosionPower", 1); }
    public void setYield(float to) { if (kind().equals("tnt")) put("explosion_power", to); else put("ExplosionPower", (byte) to); }
    public boolean isIncendiary() { return kind().contains("fireball"); }
    public void setIsIncendiary(boolean to) { }
    public String getMinecartCommand() { return String.valueOf(look("Command")); }

    /** What it held, for one told of when it is gone from the world already. */
    org.bukkit.inventory.ItemStack told;

    // What a cloud, an arrow or a potion holds.
    private String brew() { return kind().equals("area_effect_cloud") ? "potion_contents" : (kind().contains("arrow") ? "item" : "Item") + ".components.\"minecraft:potion_contents\""; }
    private org.bukkit.inventory.meta.PotionMeta potion() {
        if (told != null && told.getItemMeta() instanceof org.bukkit.inventory.meta.PotionMeta its) return its;
        ItemStack held = Items.stack(Material.POTION, 1);
        Object kept = look(brew());
        if (kept != null) held = Items.api(Items.read(Nbt.write(new LinkedHashMap<>(Map.of("id", "minecraft:potion", "count", 1, "components", new LinkedHashMap<>(Map.of("minecraft:potion_contents", kept)))))));
        return (org.bukkit.inventory.meta.PotionMeta) held.getItemMeta();
    }
    public org.bukkit.potion.PotionType getBasePotionType() { return potion().getBasePotionType(); }
    public void setBasePotionType(org.bukkit.potion.PotionType to) { put(brew() + ".potion", to.getKey().toString()); }
    public boolean hasCustomEffects() { return potion().hasCustomEffects(); }
    public List<org.bukkit.potion.PotionEffect> getCustomEffects() { return potion().getCustomEffects(); }
    public java.util.Collection<org.bukkit.potion.PotionEffect> getEffects() { List<org.bukkit.potion.PotionEffect> out = new ArrayList<>(potion().getCustomEffects()); if (getBasePotionType() != null) out.addAll(getBasePotionType().getPotionEffects()); return out; }

    // ---- What traders ask and give ----

    private static ItemStack stack(Object of) { ItemStack one = of == null ? null : Items.api(Items.read(Nbt.write(of))); return one == null ? Items.stack(Material.AIR, 0) : one; }

    public List<MerchantRecipe> getRecipes() {
        List<MerchantRecipe> out = new ArrayList<>();
        if (look("Offers.Recipes") instanceof List<?> all) {
            for (Object one : all) {
                Map<String, Object> m = Nbt.map(one);
                MerchantRecipe r = new MerchantRecipe(stack(m.get("sell")), (int) Nbt.number(m.get("uses"), 0), (int) Nbt.number(m.get("maxUses"), 4), Nbt.number(m.get("rewardExp"), 1) != 0,
                    (int) Nbt.number(m.get("xp"), 1), (float) Nbt.number(m.get("priceMultiplier"), 0), (int) Nbt.number(m.get("demand"), 0), (int) Nbt.number(m.get("specialPrice"), 0));
                r.addIngredient(stack(m.get("buy")));
                if (m.get("buyB") != null) r.addIngredient(stack(m.get("buyB")));
                out.add(r);
            }
        }
        return out;
    }

    public void setRecipes(List<MerchantRecipe> to) { put("Offers", offers(to)); }

    /** Offers, as the game writes them. */
    static Map<String, Object> offers(List<MerchantRecipe> to) {
        List<Object> all = new ArrayList<>();
        for (MerchantRecipe r : to) {
            Map<String, Object> m = new LinkedHashMap<>();
            List<ItemStack> asked = r.getIngredients();
            if (asked.isEmpty()) {
                continue;
            }
            m.put("buy", Nbt.read(Items.of(asked.get(0)).text()));
            if (asked.size() > 1 && !Slots.nothing(asked.get(1))) m.put("buyB", Nbt.read(Items.of(asked.get(1)).text()));
            m.put("sell", Nbt.read(Items.of(r.getResult()).text()));
            m.put("uses", r.getUses());
            m.put("maxUses", r.getMaxUses());
            m.put("rewardExp", (byte) (r.hasExperienceReward() ? 1 : 0));
            m.put("xp", r.getVillagerExperience());
            m.put("priceMultiplier", r.getPriceMultiplier());
            m.put("demand", r.getDemand());
            m.put("specialPrice", r.getSpecialPrice());
            all.add(m);
        }
        return new LinkedHashMap<>(Map.of("Recipes", all));
    }

    public MerchantRecipe getRecipe(int n) { return getRecipes().get(n); }
    public void setRecipe(int n, MerchantRecipe to) { List<MerchantRecipe> all = getRecipes(); all.set(n, to); setRecipes(all); }
    public int getRecipeCount() { return getRecipes().size(); }

    // ---- The rest ----

    public Location getOrigin() { return null; }
    public org.bukkit.entity.SpawnCategory getSpawnCategory() {
        Entity me = self();
        return me instanceof org.bukkit.entity.Enemy ? org.bukkit.entity.SpawnCategory.MONSTER : me instanceof org.bukkit.entity.Ambient ? org.bukkit.entity.SpawnCategory.AMBIENT : kind().equals("axolotl") ? org.bukkit.entity.SpawnCategory.AXOLOTL
            : me instanceof org.bukkit.entity.Squid || kind().equals("dolphin") ? org.bukkit.entity.SpawnCategory.WATER_ANIMAL : me instanceof org.bukkit.entity.Fish ? org.bukkit.entity.SpawnCategory.WATER_AMBIENT
            : me instanceof org.bukkit.entity.Animals ? org.bukkit.entity.SpawnCategory.ANIMAL : org.bukkit.entity.SpawnCategory.MISC;
    }
    public Player getTrader() { return null; }
    public boolean isTrading() { return false; }

    // ---- What the kind of creature does and answers to ----

    public java.util.UUID getBreedCause() {
        Object kept = look("BreedCause");
        return kept instanceof int[] n && n.length == 4 ? new java.util.UUID((long) n[0] << 32 | n[1] & 0xffffffffL, (long) n[2] << 32 | n[3] & 0xffffffffL) : null;
    }
    public void setBreedCause(java.util.UUID to) { if (to == null) Game.drop(who(), "BreedCause"); else put("BreedCause", Profile.ints(to)); }
    public boolean isBreedItem(ItemStack to) { return to != null && isBreedItem(to.getType()); }
    public boolean isBreedItem(Material to) {
        if (to == null) return false;
        return switch (kind()) {
            case "cow", "mooshroom", "sheep", "goat" -> to == Material.WHEAT;
            case "pig" -> to == Material.CARROT || to == Material.BEETROOT || to == Material.POTATO;
            case "chicken" -> to.name().endsWith("_SEEDS");
            case "horse", "donkey", "mule" -> to == Material.APPLE || to == Material.GOLDEN_APPLE || to == Material.GOLDEN_CARROT || to == Material.HAY_BLOCK;
            case "llama", "trader_llama" -> to == Material.HAY_BLOCK;
            case "wolf" -> to == Material.BEEF || to == Material.COOKED_BEEF || to == Material.PORKCHOP || to == Material.COOKED_PORKCHOP || to == Material.CHICKEN || to == Material.COOKED_CHICKEN || to == Material.MUTTON || to == Material.COOKED_MUTTON || to == Material.RABBIT || to == Material.COOKED_RABBIT || to == Material.COD || to == Material.COOKED_COD || to == Material.SALMON || to == Material.COOKED_SALMON;
            case "cat", "ocelot" -> to == Material.COD || to == Material.COOKED_COD || to == Material.SALMON || to == Material.COOKED_SALMON;
            case "rabbit" -> to == Material.CARROT || to == Material.GOLDEN_CARROT || to == Material.DANDELION;
            case "bee" -> to.name().endsWith("_FLOWER") || to == Material.DANDELION || to == Material.POPPY || to == Material.SUNFLOWER;
            case "turtle" -> to == Material.SEAGRASS;
            case "panda" -> to == Material.BAMBOO;
            case "camel" -> to == Material.CACTUS;
            case "sniffer" -> to == Material.TORCHFLOWER_SEEDS;
            default -> false;
        };
    }
    public abstract boolean isBaby();
    public int getPossibleExperienceReward() {
        if (isBaby()) return 0;
        return self() instanceof org.bukkit.entity.Monster ? 5 : self() instanceof org.bukkit.entity.Animals ? 2 : 0;
    }
    /** A sound this kind has, or the one given if it has none of that name. */
    org.bukkit.Sound sound(String suffix, org.bukkit.Sound fallback) {
        String upper = kind().toUpperCase(java.util.Locale.ROOT).replace("ZOMBIFIED_PIGLIN", "ZOMBIE_PIGLIN");
        try {
            return org.bukkit.Sound.valueOf("ENTITY_" + upper + "_" + suffix);
        } catch (IllegalArgumentException e) {
            return fallback;
        }
    }
    public org.bukkit.Sound getAmbientSound() { return sound("AMBIENT", null); }
    public org.bukkit.entity.EntityCategory getCategory() {
        return switch (kind()) {
            case "zombie", "husk", "drowned", "zombie_villager", "zombified_piglin", "zombie_horse", "skeleton", "stray", "bogged", "wither_skeleton", "skeleton_horse", "wither" -> org.bukkit.entity.EntityCategory.UNDEAD;
            case "spider", "cave_spider", "silverfish", "endermite", "bee" -> org.bukkit.entity.EntityCategory.ARTHROPOD;
            case "pillager", "vindicator", "evoker", "illusioner", "ravager" -> org.bukkit.entity.EntityCategory.ILLAGER;
            case "cod", "salmon", "tropical_fish", "pufferfish", "dolphin", "squid", "glow_squid", "guardian", "elder_guardian", "axolotl", "nautilus", "zombie_nautilus", "turtle" -> org.bukkit.entity.EntityCategory.WATER;
            default -> org.bukkit.entity.EntityCategory.NONE;
        };
    }
    public boolean canBreatheUnderwater() { return getCategory() == org.bukkit.entity.EntityCategory.WATER; }
}
