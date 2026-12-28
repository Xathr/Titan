package titan.bridge;

import java.util.HashMap;
import org.bukkit.Material;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.PlayerInventory;

/** What a player carries, as plugins see it. Slots are the game's own: 0 to 8 the hotbar, 9 to 35 the rest. */
public final class TitanInventory {
    final TitanPlayer owner;
    final PlayerInventory api = Stub.of(PlayerInventory.class, this);

    TitanInventory(TitanPlayer owner) {
        this.owner = owner;
    }

    public int getSize() { return 41; }
    public org.bukkit.inventory.InventoryHolder getHolder() { return owner.api; }
    public org.bukkit.event.inventory.InventoryType getType() { return org.bukkit.event.inventory.InventoryType.PLAYER; }

    public ItemStack[] getContents() {
        ItemStack[] out = new ItemStack[41];
        for (String line : Host.backend.inventory(owner.name)) {
            String[] parts = line.split(" ");
            int slot = Integer.parseInt(parts[0]);
            if (slot >= 0 && slot < out.length) {
                out[slot] = Items.stack(Material.matchMaterial(parts[1]), Integer.parseInt(parts[2]));
            }
        }
        return out;
    }

    public ItemStack[] getStorageContents() { return java.util.Arrays.copyOf(getContents(), 36); }
    public ItemStack getItem(int slot) { ItemStack[] all = getContents(); return slot >= 0 && slot < all.length ? all[slot] : null; }

    public void setItem(int slot, ItemStack stack) {
        Items.Stack s = Items.of(stack);
        Host.backend.setSlot(owner.name, slot, s == null || s.isEmpty() ? "" : s.type.getKey().toString(), s == null ? 0 : s.amount);
    }

    public HashMap<Integer, ItemStack> addItem(ItemStack... stacks) {
        for (ItemStack stack : stacks) {
            Items.Stack s = Items.of(stack);
            if (s != null && !s.isEmpty()) {
                Host.backend.give(owner.name, s.type.getKey().toString(), s.amount);
            }
        }
        return new HashMap<>();
    }

    public boolean contains(Material type) {
        for (ItemStack s : getContents()) {
            if (s != null && s.getType() == type) {
                return true;
            }
        }
        return false;
    }

    public boolean contains(Material type, int atLeast) {
        int have = 0;
        for (ItemStack s : getContents()) {
            if (s != null && s.getType() == type) {
                have += s.getAmount();
            }
        }
        return have >= atLeast;
    }

    public int firstEmpty() {
        ItemStack[] all = getContents();
        for (int i = 0; i < 36; i++) {
            if (all[i] == null) {
                return i;
            }
        }
        return -1;
    }

    public boolean isEmpty() { for (ItemStack s : getContents()) { if (s != null) return false; } return true; }
    public void clear() { Host.backend.command("clear " + owner.name); }
    public void clear(int slot) { Host.backend.setSlot(owner.name, slot, "", 0); }
    public java.util.List<org.bukkit.entity.HumanEntity> getViewers() { return new java.util.ArrayList<>(); }

    public int getHeldItemSlot() {
        double[] state = Host.backend.state(owner.name);
        return state == null || state.length < 10 ? 0 : (int) state[9];
    }

    public ItemStack getItemInMainHand() { ItemStack held = getItem(getHeldItemSlot()); return held == null ? Items.stack(Material.AIR, 0) : held; }
    public ItemStack getItemInHand() { return getItemInMainHand(); }
    public void setItemInMainHand(ItemStack stack) { setItem(getHeldItemSlot(), stack); }
    public void setItemInHand(ItemStack stack) { setItemInMainHand(stack); }
    public void setItemInOffHand(ItemStack stack) { setItem(40, stack); }
    public void setHelmet(ItemStack stack) { setItem(39, stack); }
    public void setChestplate(ItemStack stack) { setItem(38, stack); }
    public void setLeggings(ItemStack stack) { setItem(37, stack); }
    public void setBoots(ItemStack stack) { setItem(36, stack); }
    /** Boots, leggings, chestplate, helmet. */
    public ItemStack[] getArmorContents() { return new ItemStack[] {getItem(36), getItem(37), getItem(38), getItem(39)}; }
    public void setArmorContents(ItemStack[] stacks) { for (int i = 0; i < 4; i++) setItem(36 + i, stacks != null && i < stacks.length ? stacks[i] : null); }
    public ItemStack[] getExtraContents() { return new ItemStack[] {getItem(40)}; }
    public void setContents(ItemStack[] stacks) { for (int i = 0; i < getSize(); i++) setItem(i, stacks != null && i < stacks.length ? stacks[i] : null); }
    public void setStorageContents(ItemStack[] stacks) { for (int i = 0; i < 36; i++) setItem(i, stacks != null && i < stacks.length ? stacks[i] : null); }
    public org.bukkit.inventory.InventoryHolder getHolder(boolean snapshot) { return getHolder(); }
    public int getMaxStackSize() { return 99; }

    public void setItem(org.bukkit.inventory.EquipmentSlot slot, ItemStack stack) {
        switch (slot) {
            case OFF_HAND -> setItem(40, stack);
            case HEAD -> setItem(39, stack);
            case CHEST -> setItem(38, stack);
            case LEGS -> setItem(37, stack);
            case FEET -> setItem(36, stack);
            case HAND -> setItemInMainHand(stack);
            default -> { }
        }
    }
    public ItemStack getItem(org.bukkit.inventory.EquipmentSlot slot) {
        return switch (slot) {
            case OFF_HAND -> getItemInOffHand();
            case HEAD -> getItem(39);
            case CHEST -> getItem(38);
            case LEGS -> getItem(37);
            case FEET -> getItem(36);
            default -> getItemInMainHand();
        };
    }
    public ItemStack getItemInOffHand() { ItemStack held = getItem(40); return held == null ? Items.stack(Material.AIR, 0) : held; }
    public ItemStack getHelmet() { return getItem(39); }
    public ItemStack getChestplate() { return getItem(38); }
    public ItemStack getLeggings() { return getItem(37); }
    public ItemStack getBoots() { return getItem(36); }
    @Override public String toString() { return "TitanInventory{" + owner.name + "}"; }
}
