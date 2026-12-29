package titan.bridge;

import java.util.HashMap;
import java.util.List;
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
        public abstract Component title();

        public Inventory getBottomInventory() { return player.inventory.api; }
        public HumanEntity getPlayer() { return player.api; }
        public int countSlots() { return size() + 36; }
        public Inventory getInventory(int raw) { return raw < 0 ? null : raw < size() ? getTopInventory() : player.inventory.api; }

        /** Slots are counted through what is above first, then the player's own: three rows, and the hotbar last. */
        public int convertSlot(int raw) {
            int below = raw - size();
            return below < 0 ? raw : below < 27 ? below + 9 : below - 27;
        }

        public SlotType getSlotType(int raw) { return raw < 0 ? SlotType.OUTSIDE : raw >= size() + 27 ? SlotType.QUICKBAR : SlotType.CONTAINER; }
        public ItemStack getItem(int raw) { return raw < 0 ? null : raw < size() ? getTopInventory().getItem(raw) : player.inventory.getItem(convertSlot(raw)); }
        public void setItem(int raw, ItemStack to) { if (raw >= 0 && raw < size()) getTopInventory().setItem(raw, to); else if (raw >= size()) player.inventory.setItem(convertSlot(raw), to); }
        public ItemStack getCursor() { return cursor(player); }
        public void setCursor(ItemStack to) { cursor(player, to); }
        public void close() { player.closeInventory(); }
        public String getTitle() { return TitanPlayer.plain(title()); }
        public String getOriginalTitle() { return getTitle(); }
        public void setTitle(String to) { }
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
    static Sight of(TitanPlayer who) { return who.view != null ? who.view : new Look(who); }

    /** A window of the game's own. */
    static final class Look extends Sight {
        final String name;
        final int cost, pick;
        final String text;
        private final int entity;
        private final InventoryType type;
        private final Inventory top;
        final boolean own;
        private final org.bukkit.Location at;
        private Component called;

        Look(TitanPlayer who) {
            super(who);
            String[] w = Game.ask("window", who.uuid.toString(), "").split("\t", -1);
            boolean some = w.length > 7;
            name = some ? w[0] : "inventory";
            own = name.equals("inventory");
            entity = some ? Integer.parseInt(w[4]) : -1;
            cost = some ? Integer.parseInt(w[5]) : 0;
            pick = some ? Integer.parseInt(w[6]) : -1;
            text = some && !w[7].equals("-") ? w[7] : "";
            at = some && (!w[1].equals("0") || !w[2].equals("0") || !w[3].equals("0")) ? new org.bukkit.Location(who.world().api, Integer.parseInt(w[1]), Integer.parseInt(w[2]), Integer.parseInt(w[3])) : null;
            top = above(who, at);
            // (What it makes, where a plugin has said.)
            if (some && w.length > 8 && w[8].startsWith("=") && Stub.behind(top) instanceof Grid grid) {
                grid.makes(!w[8].equals("=-") ? Items.api(Items.read(w[8].substring(1))) : null);
            }
            InventoryType is = top.getType();
            type = is == null ? InventoryType.CHEST : is;
            Class<? extends InventoryView> kind = switch (type) {
                case ANVIL -> org.bukkit.inventory.view.AnvilView.class;
                case MERCHANT -> org.bukkit.inventory.view.MerchantView.class;
                case STONECUTTER -> org.bukkit.inventory.view.StonecutterView.class;
                case LOOM -> org.bukkit.inventory.view.LoomView.class;
                case ENCHANTING -> org.bukkit.inventory.view.EnchantmentView.class;
                default -> InventoryView.class;
            };
            api = Stub.of(kind, this);
        }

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
        @Override public Component title() { return called != null ? called : type.defaultTitle(); }
        @Override public int countSlots() { return own ? 46 : size() + 36; }

        /** (Their own window has what they wear between the grid and the rest, and the off hand last.) */
        @Override public int convertSlot(int raw) {
            if (!own) {
                return super.convertSlot(raw);
            }
            return raw < 5 ? raw : raw < 9 ? 44 - raw : raw < 36 ? raw : raw < 45 ? raw - 36 : 40;
        }

        @Override public SlotType getSlotType(int raw) {
            if (raw < 0) {
                return SlotType.OUTSIDE;
            }
            if (raw < size()) {
                return switch (type) {
                    case FURNACE, BLAST_FURNACE, SMOKER -> raw == 2 ? SlotType.RESULT : raw == 1 ? SlotType.FUEL : SlotType.CRAFTING;
                    case BREWING -> raw == 3 ? SlotType.FUEL : SlotType.CRAFTING;
                    case ENCHANTING, BEACON -> SlotType.CRAFTING;
                    case WORKBENCH, CRAFTING -> raw == 0 ? SlotType.RESULT : SlotType.CRAFTING;
                    case ANVIL, SMITHING, CARTOGRAPHY, GRINDSTONE, MERCHANT, STONECUTTER, LOOM -> raw == size() - 1 ? SlotType.RESULT : SlotType.CRAFTING;
                    default -> SlotType.CONTAINER;
                };
            }
            if (own) {
                return raw < 9 ? SlotType.ARMOR : raw > 35 ? SlotType.QUICKBAR : SlotType.CONTAINER;
            }
            return super.getSlotType(raw);
        }

        // An anvil's.
        int asks = -1;
        public String getRenameText() { return text; }
        public int getRepairCost() { return asks >= 0 ? asks : cost; }
        public void setRepairCost(int to) { asks = Math.max(0, to); }
        public int getMaximumRepairCost() { return 40; }
        // A stonecutter's or loom's choice.
        public int getSelectedRecipeIndex() { return pick; }
        public int getSelectedPatternIndex() { return pick; }
        // A villager's.
        public org.bukkit.inventory.Merchant getMerchant() { return Being.of(String.valueOf(entity)) instanceof org.bukkit.inventory.Merchant m ? m : null; }
    }

    /** A grid or workstation: what lies in it is its player's, and only while they look. */
    static final class Grid extends Slots {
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
            if (slot == result() && (said || crafts)) {
                ItemStack made = said ? makes : Recipes.craft(getMatrix());
                return nothing(made) ? null : Items.of(made);
            }
            String[] in = inside(look.player);
            int at = crafts ? slot : slot + 1;
            return at >= in.length || in[at].isEmpty() ? null : Items.read(in[at]);
        }

        @Override void write(int slot, Items.Stack to) {
            if (slot == result()) {
                makes(to == null ? null : to.api());
            } else {
                Windows.put(look.player, crafts ? slot - 1 : slot, to);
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
            String[] in = inside(look.player);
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

        public Recipe getRecipe() { return crafts ? Recipes.crafting(getMatrix()) : null; }

        // An anvil's.
        public String getRenameText() { return look.getRenameText(); }
        public int getRepairCost() { return look.getRepairCost(); }
        public void setRepairCost(int to) { look.setRepairCost(to); }
        public int getMaximumRepairCost() { return look.getMaximumRepairCost(); }
        // An enchanting table's and a beacon's.
        public ItemStack getItem() { return getItem(0); }
        public void setItem(ItemStack to) { setItem(0, to); }
        public ItemStack getSecondary() { return getItem(1); }
        public void setSecondary(ItemStack to) { setItem(1, to); }
        // A villager's.
        public org.bukkit.inventory.Merchant getMerchant() { return look.getMerchant(); }
        public int getSelectedRecipeIndex() { return look.pick; }

        public org.bukkit.inventory.MerchantRecipe getSelectedRecipe() {
            org.bukkit.inventory.Merchant of = getMerchant();
            return of == null || look.pick < 0 || look.pick >= of.getRecipeCount() ? null : of.getRecipe(look.pick);
        }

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
        Look look = new Look(who);
        if (!(Stub.behind(look.top) instanceof Grid grid)) {
            return null;
        }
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
}
