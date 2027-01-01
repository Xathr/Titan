package titan.bridge;

import java.util.HashMap;
import java.util.List;
import java.util.ListIterator;
import java.util.Map;
import net.kyori.adventure.text.Component;
import org.bukkit.Material;
import org.bukkit.entity.Entity;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.CraftItemEvent;
import org.bukkit.event.inventory.InventoryAction;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.InventoryType.SlotType;
import org.bukkit.event.inventory.SmithItemEvent;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;

/** The windows players look into: the game's own ones here, plugins' in {@link Menu.View}, and what is clicked in either. */
final class Windows {
    private Windows() { }

    /** One player looking into something: that above, their own things below. */
    abstract static class Sight {
        final TitanPlayer player;
        InventoryView api;

        Sight(TitanPlayer player) { this.player = player; }

        /** How many slots come before the player's own. */
        abstract int size();
        public abstract Inventory getTopInventory();
        public abstract InventoryType getType();

        public Inventory getBottomInventory() { return player.inventory.api; }
        public HumanEntity getPlayer() { return player.api; }
        public HumanEntity getViewer() { return player.api; }
        public int countSlots() { return size() + 36; }
        public boolean isInTop(int raw) { return raw >= 0 && raw < size(); }
        public Inventory getInventory(int raw) { return raw < 0 ? null : isInTop(raw) ? getTopInventory() : player.inventory.api; }

        /** Slots are counted through what is above first, then the player's own: three rows, and the hotbar last. */
        public int convertSlot(int raw) {
            int below = raw - size();
            return below < 0 ? raw : below < 27 ? below + 9 : below - 27;
        }

        public SlotType getSlotType(int raw) {
            if (raw < 0) {
                return SlotType.OUTSIDE;
            }
            if (isInTop(raw)) {
                return switch (getType()) {
                    case FURNACE, BLAST_FURNACE, SMOKER -> raw == 2 ? SlotType.RESULT : raw == 1 ? SlotType.FUEL : SlotType.CRAFTING;
                    case BREWING -> raw == 3 ? SlotType.FUEL : SlotType.CRAFTING;
                    case ENCHANTING, BEACON -> SlotType.CRAFTING;
                    case WORKBENCH, CRAFTING -> raw == 0 ? SlotType.RESULT : SlotType.CRAFTING;
                    case ANVIL, SMITHING, CARTOGRAPHY, GRINDSTONE, MERCHANT, STONECUTTER, LOOM -> raw == size() - 1 ? SlotType.RESULT : SlotType.CRAFTING;
                    default -> SlotType.CONTAINER;
                };
            }
            return raw >= size() + 27 ? SlotType.QUICKBAR : SlotType.CONTAINER;
        }
        public ItemStack getItem(int raw) { return raw < 0 ? null : raw < size() ? getTopInventory().getItem(raw) : player.inventory.getItem(convertSlot(raw)); }
        public void setItem(int raw, ItemStack to) { if (raw >= 0 && raw < size()) getTopInventory().setItem(raw, to); else if (raw >= size()) player.inventory.setItem(convertSlot(raw), to); }
        public ItemStack getCursor() { return cursor(player); }
        public void setCursor(ItemStack to) { cursor(player, to); }
        public void close() { player.closeInventory(); }
        public String getTitle() { return TitanPlayer.plain(title()); }
        public String getOriginalTitle() { return TitanPlayer.plain(usual()); }

        /** The title a plugin gave it, null for the usual. */
        Component called;
        /** Who may go on looking, as the plugin that made it has it; null for no matter. */
        java.util.function.Predicate<? super HumanEntity> valid;

        Component usual() { return getType().defaultTitle(); }
        public Component title() { return called != null ? called : usual(); }

        public void setTitle(String to) {
            called = net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(to);
            if (shown()) {
                Host.backend.ask("window_title", player.name, json(called));
            }
        }

        /** The number the server knows it by, for one a plugin opened. */
        long token() { return 0; }
        boolean shown() { return true; }
        public void open() { player.openInventory(api); }
        public org.bukkit.inventory.MenuType getMenuType() { return getType().getMenuType(); }

        /** The state of the inventory above, when it is one of Titan's own; null otherwise. */
        private Slots above() { return Stub.behind(getTopInventory()) instanceof Slots s ? s : null; }

        // Workstation settings, where the window's own inventory keeps them.
        public int getRepairItemCountCost() { Slots s = above(); return s == null ? 0 : s.getRepairItemCountCost(); }
        public void setRepairItemCountCost(int to) { Slots s = above(); if (s != null) s.setRepairItemCountCost(to); }
        public boolean bypassesEnchantmentLevelRestriction() { Slots s = above(); return s != null && s.bypassesEnchantmentLevelRestriction(); }
        public void bypassEnchantmentLevelRestriction(boolean to) { Slots s = above(); if (s != null) s.bypassEnchantmentLevelRestriction(to); }
        public int getSelectedRecipeIndex() { return -1; }
        public int getSelectedPatternIndex() { return -1; }
        public List<org.bukkit.block.banner.PatternType> getSelectablePatterns() {
            List<org.bukkit.block.banner.PatternType> out = new java.util.ArrayList<>();
            org.bukkit.Registry.BANNER_PATTERN.forEach(out::add);
            return out;
        }

        public List<org.bukkit.inventory.StonecuttingRecipe> getRecipes() {
            List<org.bukkit.inventory.StonecuttingRecipe> out = new java.util.ArrayList<>();
            ItemStack laid = getTopInventory().getItem(0);
            if (!Slots.nothing(laid)) {
                Recipes.all().forEachRemaining(r -> { if (r instanceof org.bukkit.inventory.StonecuttingRecipe s && s.getInputChoice().test(laid)) out.add(s); });
            }
            return out;
        }

        public int getRecipeAmount() { return getRecipes().size(); }
        public org.bukkit.inventory.Merchant getMerchant() { return null; }
        public org.bukkit.inventory.MerchantRecipe getSelectedRecipe() {
            org.bukkit.inventory.Merchant of = getMerchant();
            int n = getSelectedRecipeIndex();
            return of == null || n < 0 || n >= of.getRecipeCount() ? null : of.getRecipe(n);
        }
        public void updateRecipes() { }

        /** The numbers beside its slots (how far a furnace is, and such), as plugins have set them. */
        final int[] data = new int[10];

        final void data(int which, int to) {
            data[which] = to;
            Host.backend.ask("window_data", player.uuid.toString(), token() + " " + which + " " + to);
        }

        public boolean setProperty(InventoryView.Property what, int to) {
            if (what.getType() != getType() || what.getId() < 0 || what.getId() >= data.length) {
                return false;
            }
            data(what.getId(), to);
            return true;
        }

        /** The block it is the window of, as it is now. */
        org.bukkit.block.BlockState block() { return null; }

        // A furnace's.
        private int[] burns() {
            if (block() instanceof org.bukkit.block.Furnace f) {
                return new int[] {f.getBurnTime(), 0, f.getCookTime(), f.getCookTimeTotal()};
            }
            return data;
        }

        public float getCookTime() { int[] n = burns(); return n[2] == 0 || n[3] == 0 ? 0 : Math.clamp((float) n[2] / n[3], 0, 1); }
        public float getBurnTime() { int[] n = burns(); return Math.clamp(n[0] / (n[1] == 0 ? 200F : n[1]), 0, 1); }
        public boolean isBurning() { return burns()[0] > 0; }
        public void setCookTime(int done, int of) { data(2, done); data(3, of); }
        public void setBurnTime(int left, int of) { data(0, left); data(1, of); }
        // A brewing stand's.
        private int takes = 400;
        public int getFuelLevel() { return block() instanceof org.bukkit.block.BrewingStand b ? b.getFuelLevel() : data[1]; }
        public int getBrewingTicks() { return block() instanceof org.bukkit.block.BrewingStand b ? b.getBrewingTime() : data[0]; }
        public int getRecipeBrewTime() { return takes; }

        public void setFuelLevel(int to) {
            if (to < 0) throw new IllegalArgumentException("The given fuel level must be greater than 0");
            data(1, to);
        }

        public void setBrewingTicks(int to) {
            if (to < 0) throw new IllegalArgumentException("The given brewing ticks must be greater than 0");
            // (The arrow is as long as the usual four hundred.)
            data(0, (int) (to * 400L / takes));
            data[0] = to;
        }

        public void setRecipeBrewTime(int to) {
            if (to <= 0) throw new IllegalArgumentException("recipeBrewTime must be positive");
            takes = to;
        }

        // A crafter's.
        public boolean isSlotDisabled(int slot) { return block() instanceof org.bukkit.block.Crafter c ? c.isSlotDisabled(slot) : data[slot] != 0; }
        public boolean isPowered() { return block() instanceof org.bukkit.block.Crafter c ? c.isTriggered() : data[9] != 0; }

        public void setSlotDisabled(int slot, boolean to) {
            if (slot < 0 || slot > 8) throw new IllegalArgumentException("Invalid slot index " + slot + " for Crafter");
            if (block() instanceof org.bukkit.block.Crafter c) {
                c.setSlotDisabled(slot, to);
                ((org.bukkit.block.BlockState) c).update();
            }
            data(slot, to ? 1 : 0);
        }

        // A lectern's.
        public int getPage() { return block() instanceof org.bukkit.block.Lectern l ? l.getPage() : data[0]; }

        public void setPage(int to) {
            if (block() instanceof org.bukkit.block.Lectern l) {
                l.setPage(to);
                l.update();
            }
            data(0, to);
        }
    }

    static String json(Component words) { return net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serialize(words); }

    /** What the API has a window of this kind be. */
    static Class<? extends InventoryView> kind(InventoryType type) {
        return switch (type) {
            case ANVIL -> org.bukkit.inventory.view.AnvilView.class;
            case MERCHANT -> org.bukkit.inventory.view.MerchantView.class;
            case STONECUTTER -> org.bukkit.inventory.view.StonecutterView.class;
            case LOOM -> org.bukkit.inventory.view.LoomView.class;
            case ENCHANTING -> org.bukkit.inventory.view.EnchantmentView.class;
            case BEACON -> org.bukkit.inventory.view.BeaconView.class;
            case FURNACE, BLAST_FURNACE, SMOKER -> org.bukkit.inventory.view.FurnaceView.class;
            case BREWING -> org.bukkit.inventory.view.BrewingStandView.class;
            case CRAFTER -> org.bukkit.inventory.view.CrafterView.class;
            case LECTERN -> org.bukkit.inventory.view.LecternView.class;
            case JUKEBOX -> org.bukkit.inventory.view.JukeboxView.class;
            default -> InventoryView.class;
        };
    }

    /** A stand-in for a window, the fuller kind if what is in it is of that kind too. */
    static InventoryView stand(Sight in) {
        Class<? extends InventoryView> kind = kind(in.getType());
        try {
            // (One that asks for a certain kind of thing: an anvil's window an anvil's slots.)
            if (kind != InventoryView.class && !kind.getMethod("getTopInventory").getReturnType().isInstance(in.getTopInventory())) {
                kind = InventoryView.class;
            }
        } catch (NoSuchMethodException e) {
            kind = InventoryView.class;
        }
        return Stub.of(kind, in);
    }

    /** The block a window that works is of, by its kind; null for those that only hold things. */
    static String station(InventoryType type) {
        return switch (type) {
            case ANVIL -> "anvil";
            case WORKBENCH -> "crafting_table";
            case ENCHANTING -> "enchanting_table";
            case GRINDSTONE -> "grindstone";
            case SMITHING -> "smithing_table";
            case LOOM -> "loom";
            case CARTOGRAPHY -> "cartography_table";
            case STONECUTTER -> "stonecutter";
            case BEACON -> "beacon";
            case MERCHANT -> "merchant";
            default -> null;
        };
    }

    /** Every so often, whether those a plugin limits may still look. */
    static void check() {
        for (TitanPlayer who : Host.players.values()) {
            Sight in = who.view != null ? who.view : who.work;
            if (in != null && in.valid != null && !in.valid.test(who.api)) {
                who.closeInventory();
            }
        }
    }

    /** What is on the cursor, then in each slot of the grid of the window a player has open. */
    private static String[] inside(TitanPlayer who) { return Game.ask("window_in", who.uuid.toString(), "").split("\n", -1); }

    static ItemStack cursor(TitanPlayer who) {
        String on = inside(who)[0];
        return on.isEmpty() ? Items.stack(Material.AIR, 0) : Items.api(Items.read(on));
    }

    static void cursor(TitanPlayer who, ItemStack to) { put(who, -1, Slots.nothing(to) ? null : Items.of(to)); }

    static void put(TitanPlayer who, int slot, Items.Stack to) { Host.backend.ask("window_put", who.uuid.toString(), slot + " " + (to == null ? "" : to.text())); }

    /** What a player looks into now: a plugin's menu, a block, a creature, or only their own things. */
    static Sight of(TitanPlayer who) { return who.view != null ? who.view : who.work != null && who.work.waits() ? who.work : real(who); }

    /** The window of the game's own a player has open: the one a plugin opened, if it is that. */
    static Look real(TitanPlayer who) {
        String[] w = Game.ask("window", who.uuid.toString(), "").split("\t", -1);
        Look work = w.length > 9 && !w[9].equals("0") ? who.works.get(Long.parseLong(w[9])) : null;
        if (work != null) {
            work.settle(w);
            return work;
        }
        return new Look(who, w);
    }

    /** A window of the game's own. */
    static final class Look extends Sight {
        @Override public void setItem(int raw, ItemStack to) { super.setItem(raw, to); }
        @Override public ItemStack getItem(int raw) { return super.getItem(raw); }
        @Override public void setCursor(ItemStack to) { super.setCursor(to); }
        @Override public Inventory getInventory(int raw) { return super.getInventory(raw); }
        @Override public boolean setProperty(InventoryView.Property what, int to) { return super.setProperty(what, to); }
        @Override public void setTitle(String to) { super.setTitle(to); }
        private static final java.util.concurrent.atomic.AtomicLong NEXT = new java.util.concurrent.atomic.AtomicLong(1);
        final String name;
        int cost, pick;
        String text, offered = "";
        /** The number a plugin that opened it has it opened under; 0 for one opened in the game. */
        private long token;
        /** Whether it is open: 0 not yet, 1 now, 2 no more. */
        private int state = 1;
        /** When it was asked for. */
        private long since;
        /** What a plugin lays in it before it is open. */
        private final Map<Integer, Items.Stack> early = new HashMap<>();
        /** Set while plugins are asked what it is to make. */
        boolean preparing;
        /** The trader a plugin made that it is of. */
        final Shop shop;
        private final int entity;
        private final InventoryType type;
        private final Inventory top;
        final boolean own;
        private final org.bukkit.Location at;

        /** One a plugin makes, to be opened: at a place, or wherever they are. */
        Look(TitanPlayer who, String name, org.bukkit.Location at, Component title, org.bukkit.inventory.Merchant merchant) {
            super(who);
            this.name = name;
            this.at = at;
            token = NEXT.getAndIncrement();
            state = 2;
            own = false;
            text = "";
            pick = -1;
            shop = merchant != null && Stub.behind(merchant) instanceof Shop s ? s : null;
            entity = shop != null ? shop.id : merchant instanceof Entity e ? e.getEntityId() : -1;
            called = title;
            top = above(who, at);
            type = top.getType();
            api = stand(this);
        }

        Look(TitanPlayer who, String[] w) {
            super(who);
            token = 0;
            shop = null;
            boolean some = w.length > 7;
            name = some ? w[0] : "inventory";
            own = name.equals("inventory");
            entity = some ? Integer.parseInt(w[4]) : -1;
            cost = some ? Integer.parseInt(w[5]) : 0;
            pick = some ? Integer.parseInt(w[6]) : -1;
            text = some && !w[7].equals("-") ? w[7] : "";
            offered = w.length > 10 && !w[10].equals("-") ? w[10] : "";
            at = some && (!w[1].equals("0") || !w[2].equals("0") || !w[3].equals("0")) ? new org.bukkit.Location(who.world().api, Integer.parseInt(w[1]), Integer.parseInt(w[2]), Integer.parseInt(w[3])) : null;
            top = above(who, at);
            // (What it makes, where a plugin has said.)
            if (some && w.length > 8 && w[8].startsWith("=") && Stub.behind(top) instanceof Grid grid) {
                grid.makes(!w[8].equals("=-") ? Items.api(Items.read(w[8].substring(1))) : null);
            }
            InventoryType is = top.getType();
            type = is == null ? InventoryType.CHEST : is;
            api = stand(this);
        }

        @Override long token() { return token; }
        @Override boolean shown() { return token == 0 || state < 2; }

        /** Asked for, and still to open (unless something has come of it: it is not waited for for ever). */
        boolean waits() { return state == 0 && System.nanoTime() - since < 5_000_000_000L; }

        /** It is asked for now. */
        void ask(Component title) {
            // (Each time it is opened counts by itself.)
            if (since != 0) {
                token = NEXT.getAndIncrement();
                early.forEach((slot, one) -> Host.backend.ask("window_early", player.uuid.toString(), token + " " + slot + " " + (one == null ? "" : one.text())));
            }
            player.works.put(token, this);
            state = 0;
            since = System.nanoTime();
            org.bukkit.Location there = at != null ? at : player.getLocation();
            Host.backend.ask("work", player.name, there.getBlockX() + "\t" + there.getBlockY() + "\t" + there.getBlockZ() + "\t" + token + "\t" + (title == null ? "" : json(title)) + "\t" + (name.equals("merchant") ? "merchant " + entity : name));
        }

        /** It is shut, or never was opened. */
        void gone() {
            state = 2;
            early.clear();
            if (shop != null && shop.trader == player) {
                shop.left();
            }
        }

        /** What the server has of it now. */
        private void settle(String[] w) {
            if (preparing) {
                return;
            }
            if (state == 0) {
                state = 1;
                early.clear();
            }
            cost = Integer.parseInt(w[5]);
            pick = Integer.parseInt(w[6]);
            text = w[7].equals("-") ? "" : w[7];
            offered = w.length > 10 && !w[10].equals("-") ? w[10] : "";
            asks = -1;
            if (Stub.behind(top) instanceof Grid grid) {
                grid.said = false;
                if (w[8].startsWith("=")) {
                    grid.makes(!w[8].equals("=-") ? Items.api(Items.read(w[8].substring(1))) : null);
                }
            }
        }

        private void settle() {
            if (token != 0 && state < 2 && !preparing) {
                String[] w = Game.ask("window", player.uuid.toString(), "").split("\t", -1);
                if (w.length > 9 && w[9].equals(String.valueOf(token))) {
                    settle(w);
                } else if (state == 1) {
                    gone();
                }
            }
        }

        /** What is on the cursor, then in each slot of its grid. */
        private String[] inside() {
            settle();
            if (token == 0 || state == 1) {
                return Windows.inside(player);
            }
            String[] out = new String[12];
            for (int i = 0; i < out.length; i++) {
                Items.Stack one = early.get(i - 1);
                out[i] = one == null ? "" : one.text();
            }
            return out;
        }

        /** Something is laid in its grid (the result by the number 99). */
        private void put(int slot, Items.Stack to) {
            if (token == 0) {
                Windows.put(player, slot, to);
                return;
            }
            settle();
            if (state != 1) {
                early.put(slot, to);
            }
            Host.backend.ask("window_early", player.uuid.toString(), token + " " + slot + " " + (to == null ? "" : to.text()));
        }

        @Override org.bukkit.block.BlockState block() { return at == null || token != 0 ? null : at.getBlock().getState(); }

        private Inventory above(TitanPlayer who, org.bukkit.Location at) {
            Grid grid = switch (name) {
                case "inventory" -> new Grid(this, InventoryType.CRAFTING, 5, org.bukkit.inventory.CraftingInventory.class);
                case "crafting_table" -> new Grid(this, InventoryType.WORKBENCH, 10, org.bukkit.inventory.CraftingInventory.class);
                case "anvil" -> new Grid(this, InventoryType.ANVIL, 3, org.bukkit.inventory.AnvilInventory.class);
                case "grindstone" -> new Grid(this, InventoryType.GRINDSTONE, 3, org.bukkit.inventory.GrindstoneInventory.class);
                case "stonecutter" -> new Grid(this, InventoryType.STONECUTTER, 2, org.bukkit.inventory.StonecutterInventory.class);
                case "smithing_table" -> new Grid(this, InventoryType.SMITHING, 4, org.bukkit.inventory.SmithingInventory.class);
                case "loom" -> new Grid(this, InventoryType.LOOM, 4, org.bukkit.inventory.LoomInventory.class);
                case "cartography_table" -> new Grid(this, InventoryType.CARTOGRAPHY, 3, org.bukkit.inventory.CartographyInventory.class);
                case "enchanting_table" -> new Grid(this, InventoryType.ENCHANTING, 2, org.bukkit.inventory.EnchantingInventory.class);
                case "beacon" -> new Grid(this, InventoryType.BEACON, 1, org.bukkit.inventory.BeaconInventory.class);
                case "merchant" -> new Grid(this, InventoryType.MERCHANT, 3, org.bukkit.inventory.MerchantInventory.class);
                default -> null;
            };
            if (grid != null) {
                return grid.api;
            }
            if (name.equals("ender_chest")) {
                return who.getEnderChest();
            }
            Object holds = entity >= 0 ? Being.of(String.valueOf(entity)) : at == null ? null : at.getBlock().getState();
            called = holds instanceof org.bukkit.Nameable named ? named.customName() : null;
            Inventory in = holds instanceof InventoryHolder holder ? holder.getInventory() : null;
            // (Gone in the meantime: an empty one.)
            return in != null ? in : new Menu(null, InventoryType.CHEST, 27, Component.empty()).api;
        }

        @Override int size() { return top.getSize(); }
        @Override public Inventory getTopInventory() { return top; }
        @Override public InventoryType getType() { return type; }
        @Override Component usual() { return shop != null && shop.title != null ? shop.title : type.defaultTitle(); }
        @Override public int countSlots() { return own ? 46 : size() + 36; }

        /** (Their own window has what they wear between the grid and the rest, and the off hand last.) */
        @Override public int convertSlot(int raw) {
            if (!own) {
                return super.convertSlot(raw);
            }
            return raw < 5 ? raw : raw < 9 ? 44 - raw : raw < 36 ? raw : raw < 45 ? raw - 36 : 40;
        }

        @Override public SlotType getSlotType(int raw) {
            if (own && raw >= size()) {
                return raw < 9 ? SlotType.ARMOR : raw > 35 ? SlotType.QUICKBAR : SlotType.CONTAINER;
            }
            return super.getSlotType(raw);
        }

        // An anvil's.
        int asks = -1;
        private int material, dearest = 40;
        private boolean beyond;
        public String getRenameText() { settle(); return text; }
        public int getRepairCost() { settle(); return asks >= 0 ? asks : cost; }

        public void setRepairCost(int to) {
            asks = Math.max(0, to);
            if (!preparing) {
                data(0, asks);
            }
        }

        public int getMaximumRepairCost() { return dearest; }
        public void setMaximumRepairCost(int to) { dearest = to; }
        public int getRepairItemCountCost() { return material; }
        public void setRepairItemCountCost(int to) { material = to; }
        public boolean bypassesEnchantmentLevelRestriction() { return beyond; }
        public void bypassEnchantmentLevelRestriction(boolean to) { beyond = to; }
        // A stonecutter's or loom's choice.
        public int getSelectedRecipeIndex() { settle(); return pick; }
        public int getSelectedPatternIndex() { settle(); return pick; }

        // An enchanting table's.
        public int getEnchantmentSeed() { return data[3]; }
        public void setEnchantmentSeed(int to) { data(3, to); }

        public org.bukkit.enchantments.EnchantmentOffer[] getOffers() {
            settle();
            var out = new org.bukkit.enchantments.EnchantmentOffer[3];
            int i = 0;
            for (String one : offered.split(",")) {
                String[] w = one.split(" ");
                if (w.length > 2) {
                    var which = org.bukkit.Registry.ENCHANTMENT.get(org.bukkit.NamespacedKey.minecraft(w[1]));
                    out[i++] = which == null ? null : new org.bukkit.enchantments.EnchantmentOffer(which, Integer.parseInt(w[2]), Integer.parseInt(w[0]));
                }
            }
            return out;
        }

        /** (Shown so: what comes of a button is still the game's to say.) */
        public void setOffers(org.bukkit.enchantments.EnchantmentOffer[] to) {
            if (to.length != 3) throw new IllegalArgumentException("There must be 3 offers given");
            for (int i = 0; i < 3; i++) {
                String id = to[i] == null ? "" : Game.ask("enchantment_id", to[i].getEnchantment().getKey().getKey(), "");
                data(i, to[i] == null ? 0 : to[i].getCost());
                data(4 + i, id.isEmpty() ? -1 : Integer.parseInt(id));
                data(7 + i, to[i] == null ? -1 : to[i].getEnchantmentLevel());
            }
        }

        // A beacon's.
        private org.bukkit.block.Beacon lit() { return block() instanceof org.bukkit.block.Beacon b ? b : null; }
        private static org.bukkit.potion.PotionEffectType of(org.bukkit.potion.PotionEffect one) { return one == null ? null : one.getType(); }
        public int getTier() { var b = lit(); return b == null ? data[0] : b.getTier(); }
        public org.bukkit.potion.PotionEffectType getPrimaryEffect() { var b = lit(); return b == null ? null : of(b.getPrimaryEffect()); }
        public org.bukkit.potion.PotionEffectType getSecondaryEffect() { var b = lit(); return b == null ? null : of(b.getSecondaryEffect()); }
        public void setPrimaryEffect(org.bukkit.potion.PotionEffectType to) { var b = lit(); if (b != null) { b.setPrimaryEffect(to); b.update(); } }
        public void setSecondaryEffect(org.bukkit.potion.PotionEffectType to) { var b = lit(); if (b != null) { b.setSecondaryEffect(to); b.update(); } }

        // A villager's.
        public void updateRecipes() { Host.backend.ask("window_offers", player.name, ""); }
        public org.bukkit.inventory.Merchant getMerchant() { return shop != null ? shop.api : Being.of(String.valueOf(entity)) instanceof org.bukkit.inventory.Merchant m ? m : null; }
    }

    /** A grid or workstation: what lies in it is its player's, and only while they look. */
    static final class Grid extends Slots {
        @Override public void setMaxStackSize(int to) { super.setMaxStackSize(to); }
        @Override public ItemStack getItem(int slot) { return super.getItem(slot); }
        @Override public void setItem(int slot, ItemStack to) { super.setItem(slot, to); }
        @Override public boolean contains(ItemStack what) { return super.contains(what); }
        @Override public boolean contains(ItemStack what, int stacks) { return super.contains(what, stacks); }
        @Override public boolean containsAtLeast(ItemStack what, int atLeast) { return super.containsAtLeast(what, atLeast); }
        @Override public HashMap<Integer, ItemStack> all(ItemStack what) { return super.all(what); }
        @Override public int first(ItemStack what) { return super.first(what); }
        @Override public void remove(ItemStack what) { super.remove(what); }
        @Override public void clear(int slot) { super.clear(slot); }
        @Override public InventoryHolder getHolder(boolean snapshot) { return super.getHolder(snapshot); }
        @Override public ListIterator<ItemStack> iterator(int from) { return super.iterator(from); }
        private final Look look;
        private final InventoryType type;
        private final int size;
        /** Whether what it makes comes first, and not last. */
        private final boolean crafts;
        final Inventory api;
        /** What it is to make, once somebody has said. */
        boolean said;
        private ItemStack makes;

        Grid(Look look, InventoryType type, int size, Class<? extends Inventory> kind) {
            this.look = look;
            this.type = type;
            this.size = size;
            this.crafts = type == InventoryType.CRAFTING || type == InventoryType.WORKBENCH;
            this.api = Stub.of(kind, this);
        }

        private int result() { return crafts ? 0 : type == InventoryType.ENCHANTING || type == InventoryType.BEACON ? -1 : size - 1; }

        void makes(ItemStack to) {
            said = true;
            makes = to;
        }

        @Override public int getSize() { return size; }

        @Override Items.Stack read(int slot) {
            look.settle();
            if (slot == result() && (said || crafts)) {
                ItemStack made = said ? makes : Recipes.craft(getMatrix());
                return nothing(made) ? null : Items.of(made);
            }
            String[] in = look.inside();
            int at = crafts ? slot : slot + 1;
            return at >= in.length || in[at].isEmpty() ? null : Items.read(in[at]);
        }

        @Override void write(int slot, Items.Stack to) {
            if (slot == result()) {
                makes(to == null ? null : to.api());
                if (!look.preparing) {
                    look.put(99, to);
                }
            } else {
                look.put(crafts ? slot - 1 : slot, to);
            }
        }

        @Override public InventoryType getType() { return type; }
        @Override public org.bukkit.Location getLocation() { return look.at == null ? null : look.at.clone(); }
        @Override public InventoryHolder getHolder() { return type == InventoryType.MERCHANT ? null : look.player.api; }
        public List<HumanEntity> getViewers() { return new java.util.ArrayList<>(List.of(look.player.api)); }

        public ItemStack getResult() { return result() < 0 ? null : getItem(result()); }
        public void setResult(ItemStack to) { if (result() >= 0) setItem(result(), to); }

        public ItemStack[] getMatrix() {
            ItemStack[] out = new ItemStack[size - 1];
            String[] in = look.inside();
            for (int i = 0; i < out.length; i++) {
                out[i] = i + 1 < in.length && !in[i + 1].isEmpty() ? Items.api(Items.read(in[i + 1])) : null;
            }
            return out;
        }

        public void setMatrix(ItemStack[] to) {
            for (int i = 0; i < size - 1; i++) {
                setItem(i + 1, i < to.length ? to[i] : null);
            }
        }

        public Recipe getRecipe() {
            if (crafts) {
                return Recipes.crafting(getMatrix());
            }
            if (type == InventoryType.SMITHING) {
                ItemStack template = getInputTemplate(), base = getInputEquipment(), mineral = getInputMineral();
                if (Slots.nothing(template) || Slots.nothing(base) || Slots.nothing(mineral)) {
                    return null;
                }
                for (java.util.Iterator<Recipe> it = Recipes.all(); it.hasNext();) {
                    Recipe one = it.next();
                    if (one instanceof org.bukkit.inventory.SmithingTransformRecipe s
                            && (s.getTemplate() == null || s.getTemplate().test(template))
                            && (s.getBase() == null || s.getBase().test(base))
                            && (s.getAddition() == null || s.getAddition().test(mineral))) {
                        return s;
                    }
                }
            }
            return null;
        }

        // An anvil's.
        public String getRenameText() { return look.getRenameText(); }
        public int getRepairCost() { return look.getRepairCost(); }
        public void setRepairCost(int to) { look.setRepairCost(to); }
        public int getMaximumRepairCost() { return look.getMaximumRepairCost(); }
        public void setMaximumRepairCost(int to) { look.setMaximumRepairCost(to); }
        public int getRepairItemCountCost() { return look.getRepairItemCountCost(); }
        public void setRepairItemCountCost(int to) { look.setRepairItemCountCost(to); }
        public boolean bypassesEnchantmentLevelRestriction() { return look.bypassesEnchantmentLevelRestriction(); }
        public void bypassEnchantmentLevelRestriction(boolean to) { look.bypassEnchantmentLevelRestriction(to); }
        // A grindstone's.
        public ItemStack getUpperItem() { return getItem(0); }
        public void setUpperItem(ItemStack to) { setItem(0, to); }
        public ItemStack getLowerItem() { return getItem(1); }
        public void setLowerItem(ItemStack to) { setItem(1, to); }
        // A stonecutter's.
        public ItemStack getInputItem() { return getItem(0); }
        public void setInputItem(ItemStack to) { setItem(0, to); }
        // A smithing table's.
        public ItemStack getInputTemplate() { return getItem(0); }
        public void setInputTemplate(ItemStack to) { setItem(0, to); }
        public ItemStack getInputEquipment() { return getItem(1); }
        public void setInputEquipment(ItemStack to) { setItem(1, to); }
        public ItemStack getInputMineral() { return getItem(2); }
        public void setInputMineral(ItemStack to) { setItem(2, to); }
        // An enchanting table's and a beacon's.
        public ItemStack getItem() { return getItem(0); }
        public void setItem(ItemStack to) { setItem(0, to); }
        public ItemStack getSecondary() { return getItem(1); }
        public void setSecondary(ItemStack to) { setItem(1, to); }
        // A villager's.
        public org.bukkit.inventory.Merchant getMerchant() { return look.getMerchant(); }
        public int getSelectedRecipeIndex() { return look.getSelectedRecipeIndex(); }

        public org.bukkit.inventory.MerchantRecipe getSelectedRecipe() { return look.getSelectedRecipe(); }

        @Override public boolean equals(Object other) { return other instanceof Grid g && g.look.player == look.player && g.type == type; }
        @Override public int hashCode() { return look.player.hashCode() + type.hashCode(); }
    }

    /** What would come of a click (as the server tells of them: what was pressed, and the mode it is in), for the plugins to say. */
    static InventoryClickEvent click(Sight in, int slot, int button, int mode) {
        ItemStack there = in.getItem(slot), held = mode == 0 || mode == 3 || mode == 6 ? in.getCursor() : null;
        boolean empty = Slots.nothing(there), free = Slots.nothing(held), left = button == 0;
        SlotType part = in.getSlotType(slot);
        ClickType how = switch (mode) {
            case 0 -> slot < 0 ? (left ? ClickType.WINDOW_BORDER_LEFT : ClickType.WINDOW_BORDER_RIGHT) : left ? ClickType.LEFT : ClickType.RIGHT;
            case 1 -> left ? ClickType.SHIFT_LEFT : ClickType.SHIFT_RIGHT;
            case 2 -> button == 40 ? ClickType.SWAP_OFFHAND : ClickType.NUMBER_KEY;
            case 3 -> ClickType.MIDDLE;
            case 4 -> left ? ClickType.DROP : ClickType.CONTROL_DROP;
            case 6 -> ClickType.DOUBLE_CLICK;
            default -> ClickType.UNKNOWN;
        };
        InventoryAction does = switch (mode) {
            case 0 -> {
                if (slot < 0) {
                    yield free || slot != -999 ? InventoryAction.NOTHING : left ? InventoryAction.DROP_ALL_CURSOR : InventoryAction.DROP_ONE_CURSOR;
                }
                if (empty) {
                    yield free || part == SlotType.RESULT ? InventoryAction.NOTHING : left ? InventoryAction.PLACE_ALL : InventoryAction.PLACE_ONE;
                }
                if (free) {
                    yield left ? InventoryAction.PICKUP_ALL : InventoryAction.PICKUP_HALF;
                }
                if (part == SlotType.RESULT) {
                    yield there.isSimilar(held) && there.getAmount() + held.getAmount() <= held.getMaxStackSize() ? InventoryAction.PICKUP_ALL : InventoryAction.NOTHING;
                }
                if (!there.isSimilar(held)) {
                    yield InventoryAction.SWAP_WITH_CURSOR;
                }
                int most = there.getMaxStackSize() - there.getAmount(), goes = Math.min(left ? held.getAmount() : 1, most);
                yield goes == 1 ? InventoryAction.PLACE_ONE : goes == held.getAmount() ? InventoryAction.PLACE_ALL : goes < 0 ? (goes == -1 ? InventoryAction.PICKUP_ONE : InventoryAction.PICKUP_SOME) : goes > 0 ? InventoryAction.PLACE_SOME : InventoryAction.NOTHING;
            }
            case 1 -> empty || slot < 0 ? InventoryAction.NOTHING : InventoryAction.MOVE_TO_OTHER_INVENTORY;
            case 2 -> {
                ItemStack other = in.player.inventory.getItem(Math.max(0, Math.min(40, button)));
                yield slot < 0 || empty && Slots.nothing(other) ? InventoryAction.NOTHING : InventoryAction.HOTBAR_SWAP;
            }
            case 3 -> empty || !free || in.player.api.getGameMode() != org.bukkit.GameMode.CREATIVE ? InventoryAction.NOTHING : InventoryAction.CLONE_STACK;
            case 4 -> empty || slot < 0 ? InventoryAction.NOTHING : left ? InventoryAction.DROP_ONE_SLOT : InventoryAction.DROP_ALL_SLOT;
            case 6 -> free ? InventoryAction.NOTHING : InventoryAction.COLLECT_TO_CURSOR;
            default -> InventoryAction.UNKNOWN;
        };
        int key = mode == 2 && button < 9 ? button : -1;
        if (slot >= 0 && part == SlotType.RESULT && in instanceof Look look) {
            switch (look.type) {
                case CRAFTING, WORKBENCH -> {
                    Recipe makes = ((org.bukkit.inventory.CraftingInventory) look.top).getRecipe();
                    if (makes != null) return new CraftItemEvent(makes, in.api, part, slot, how, does, key);
                }
                case SMITHING -> { if (!empty) return new SmithItemEvent(in.api, part, slot, how, does, key); }
                case CARTOGRAPHY -> { if (!empty) return new io.papermc.paper.event.player.CartographyItemEvent(in.api, part, slot, how, does, key); }
                default -> { }
            }
        }
        return new InventoryClickEvent(in.api, part, slot, how, does, key);
    }

    /** What would come of a drag over these slots: each with what is to lie there, and what is left on the cursor. */
    static InventoryDragEvent drag(Sight in, boolean oneEach, String slots) {
        ItemStack held = in.getCursor();
        String[] over = slots.split(",");
        int left = held.getAmount(), share = oneEach ? 1 : Math.max(1, held.getAmount() / over.length);
        Map<Integer, ItemStack> out = new HashMap<>();
        for (String one : over) {
            int slot = Integer.parseInt(one);
            ItemStack there = in.getItem(slot);
            int has = Slots.nothing(there) ? 0 : there.getAmount();
            int goes = Math.max(0, Math.min(Math.min(share, left), held.getMaxStackSize() - has));
            left -= goes;
            ItemStack now = held.clone();
            now.setAmount(has + goes);
            out.put(slot, now);
        }
        ItemStack rest = left > 0 ? held.clone() : null;
        if (rest != null) {
            rest.setAmount(left);
        }
        return new InventoryDragEvent(in.api, rest, held, oneEach, out);
    }

    /** What a grid or workstation is about to make: what the plugins have it make instead, null for that. */
    static String prepared(TitanPlayer who, String made, int cost) {
        Look look = real(who);
        if (!(Stub.behind(look.top) instanceof Grid grid)) {
            return null;
        }
        look.preparing = true;
        try {
            return prepared(look, grid, made, cost);
        } finally {
            look.preparing = false;
        }
    }

    private static String prepared(Look look, Grid grid, String made, int cost) {
        ItemStack usual = made.equals("-") ? null : Items.api(Items.read(made));
        look.asks = cost;
        grid.makes(usual);
        String before = made.equals("-") ? "" : Items.of(usual).text();
        ItemStack now;
        if (look.type == InventoryType.CRAFTING || look.type == InventoryType.WORKBENCH) {
            boolean repair = grid.getRecipe() instanceof org.bukkit.Keyed k && k.getKey().getKey().equals("repair_item");
            Host.plugins.callEvent(new org.bukkit.event.inventory.PrepareItemCraftEvent((org.bukkit.inventory.CraftingInventory) grid.api, look.api, repair));
            now = grid.getResult();
        } else {
            var event = switch (look.type) {
                case ANVIL -> new org.bukkit.event.inventory.PrepareAnvilEvent((org.bukkit.inventory.view.AnvilView) look.api, usual);
                case SMITHING -> new org.bukkit.event.inventory.PrepareSmithingEvent(look.api, usual);
                case GRINDSTONE -> new org.bukkit.event.inventory.PrepareGrindstoneEvent(look.api, usual);
                default -> new com.destroystokyo.paper.event.inventory.PrepareResultEvent(look.api, usual);
            };
            Host.plugins.callEvent(event);
            now = event.getResult();
            // (Set on the inventory itself, and not by way of the event.)
            if (now == usual && grid.makes != usual) {
                now = grid.makes;
            }
        }
        String after = Slots.nothing(now) ? "" : Items.of(now).text();
        if (after.equals(before) && look.asks == cost) {
            return null;
        }
        return after.isEmpty() ? "no" : "=" + (look.asks == cost ? "" : look.asks + " ") + after;
    }

    /** A trader a plugin made: only its offers, and who is at them. */
    static final class Shop {
        private static final java.util.concurrent.atomic.AtomicInteger NEXT = new java.util.concurrent.atomic.AtomicInteger(-1000);
        final int id = NEXT.getAndDecrement();
        final Component title;
        private final List<org.bukkit.inventory.MerchantRecipe> recipes = new java.util.ArrayList<>();
        TitanPlayer trader;
        final org.bukkit.inventory.Merchant api = Stub.of(org.bukkit.inventory.Merchant.class, this);

        Shop(Component title) { this.title = title; }

        /** The server is told what it offers now. */
        void offer() { Host.backend.ask("shop", String.valueOf(id), Nbt.write(Breed.offers(recipes))); }

        /** How often each was taken since, as the server counts. */
        private void count() {
            if (trader != null) {
                String[] uses = Game.ask("shop_uses", String.valueOf(id), "").split(" ");
                for (int i = 0; i < uses.length && i < recipes.size() && !uses[i].isEmpty(); i++) {
                    recipes.get(i).setUses(Integer.parseInt(uses[i]));
                }
            }
        }

        void left() {
            count();
            trader = null;
            Host.backend.ask("shop", String.valueOf(id), "");
        }

        public List<org.bukkit.inventory.MerchantRecipe> getRecipes() { count(); return java.util.Collections.unmodifiableList(new java.util.ArrayList<>(recipes)); }
        public void setRecipes(List<org.bukkit.inventory.MerchantRecipe> to) { List<org.bukkit.inventory.MerchantRecipe> now = List.copyOf(to); recipes.clear(); recipes.addAll(now); if (trader != null) offer(); }
        public org.bukkit.inventory.MerchantRecipe getRecipe(int n) { count(); return recipes.get(n); }
        public void setRecipe(int n, org.bukkit.inventory.MerchantRecipe to) { count(); recipes.set(n, to); if (trader != null) offer(); }
        public int getRecipeCount() { return recipes.size(); }
        public boolean isTrading() { return trader != null; }
        public HumanEntity getTrader() { return trader == null ? null : trader.api; }
    }

    /** A kind of window, as the API has plugins make them of it. */
    static final class MenuKind extends Registries.Entry {
        /** All of them, in the order the game counts them. */
        static final List<String> ALL = List.of("generic_9x1", "generic_9x2", "generic_9x3", "generic_9x4", "generic_9x5", "generic_9x6", "generic_3x3", "crafter_3x3", "jukebox", "anvil", "beacon", "blast_furnace", "brewing_stand", "crafting", "enchantment", "furnace", "grindstone", "hopper", "lectern", "loom", "merchant", "shulker_box", "smithing", "smoker", "cartography_table", "stonecutter");
        final org.bukkit.inventory.MenuType.Typed<?, ?> api = Stub.of(org.bukkit.inventory.MenuType.Typed.class, this);

        MenuKind(org.bukkit.NamespacedKey key, Class<?> kind, int order) { super(key, kind, order); }

        private InventoryType type() {
            String name = key.getKey();
            return switch (name) {
                case "generic_3x3" -> InventoryType.DISPENSER;
                case "crafter_3x3" -> InventoryType.CRAFTER;
                case "brewing_stand" -> InventoryType.BREWING;
                case "crafting" -> InventoryType.WORKBENCH;
                case "enchantment" -> InventoryType.ENCHANTING;
                case "cartography_table" -> InventoryType.CARTOGRAPHY;
                default -> name.startsWith("generic") ? InventoryType.CHEST : InventoryType.valueOf(name.toUpperCase(java.util.Locale.ROOT));
            };
        }

        InventoryView make(HumanEntity who, Component title, org.bukkit.Location at, org.bukkit.inventory.Merchant merchant) {
            if (!(Subclass.behind(who) instanceof TitanPlayer player)) {
                throw new IllegalArgumentException("The given player must be a player");
            }
            InventoryType type = type();
            String station = station(type);
            if (station != null) {
                return new Look(player, station, at, title, type != InventoryType.MERCHANT ? null : merchant != null ? merchant : new Shop(null).api).api;
            }
            // (At a block that has such a window: that block's own.)
            Menu menu = null;
            if (at != null && at.getBlock().getState() instanceof InventoryHolder holder && holder.getInventory().getType() == type && Stub.behind(holder.getInventory()) instanceof Slots there) {
                menu = Menu.onto(there, holder.getInventory());
            }
            if (menu == null) {
                int rows = key.getKey().startsWith("generic_9x") ? key.getKey().charAt(10) - '0' : 0;
                menu = new Menu(null, type, rows > 0 ? rows * 9 : type == InventoryType.JUKEBOX ? 27 : type.getDefaultSize(), type.defaultTitle());
            }
            Menu.View view = new Menu.View(menu, player);
            view.called = title;
            return view.api;
        }

        public InventoryView create(HumanEntity who) { return make(who, null, null, null); }
        public InventoryView create(HumanEntity who, String title) { return make(who, title == null ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(title), null, null); }
        public InventoryView create(HumanEntity who, Component title) { return make(who, title, null, null); }
        public Object typed() { return api; }

        public Object typed(Class<?> as) {
            if (!as.isAssignableFrom(getInventoryViewClass())) {
                throw new IllegalArgumentException("Cannot type InventoryView " + getInventoryViewClass().getSimpleName() + " to InventoryView type " + as.getSimpleName());
            }
            return api;
        }

        public Class<? extends InventoryView> getInventoryViewClass() { return kind(type()); }
        public Object builder() { return new Builder(this).api; }
    }

    /** How a plugin says what window it would have. */
    static final class Builder {
        private final MenuKind of;
        private Component title;
        private org.bukkit.Location at;
        private boolean near;
        private org.bukkit.inventory.Merchant merchant;
        private java.util.function.Predicate<? super HumanEntity> valid;
        final Object api;

        Builder(MenuKind of) {
            this.of = of;
            Class<?> kind = of.type() == InventoryType.MERCHANT ? org.bukkit.inventory.view.builder.MerchantInventoryViewBuilder.class : org.bukkit.inventory.view.builder.LocationInventoryViewBuilder.class;
            this.api = Stub.of(kind, this);
        }

        public Object copy() {
            Builder out = new Builder(of);
            out.title = title;
            out.at = at;
            out.near = near;
            out.merchant = merchant;
            out.valid = valid;
            return out.api;
        }

        public Object title(Component to) { title = to; return api; }
        public Object validator(java.util.function.Predicate<? super HumanEntity> to) { valid = to; return api; }
        public Object checkReachable(boolean to) { near = to; return api; }
        public Object location(org.bukkit.Location to) { at = to.clone(); return api; }
        public Object merchant(org.bukkit.inventory.Merchant to) { merchant = to; return api; }

        public InventoryView build(HumanEntity who) {
            InventoryView out = of.make(who, title, at, merchant);
            java.util.function.Predicate<HumanEntity> fits = valid == null ? null : valid::test;
            if (near && at != null) {
                org.bukkit.Location there = at.clone().add(0.5, 0.5, 0.5);
                Material was = at.getBlock().getType();
                java.util.function.Predicate<HumanEntity> reach = h -> h.getWorld().equals(there.getWorld()) && h.getEyeLocation().distanceSquared(there) <= 81 && there.getBlock().getType() == was;
                fits = fits == null ? reach : reach.and(fits);
            }
            ((Sight) Stub.behind(out)).valid = fits;
            return out;
        }
    }
}
