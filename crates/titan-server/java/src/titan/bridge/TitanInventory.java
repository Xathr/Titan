package titan.bridge;

import java.util.HashMap;
import java.util.ListIterator;
import org.bukkit.Material;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.PlayerInventory;

/** What a player carries, as plugins see it. Slots are the game's own: 0 to 8 the hotbar, 9 to 35 the rest. */
public final class TitanInventory extends Slots {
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
    final TitanPlayer owner;
    final PlayerInventory api = Stub.of(PlayerInventory.class, this);

    TitanInventory(TitanPlayer owner) {
        this.owner = owner;
    }

    @Override public int getSize() { return 41; }
    @Override int store() { return 36; }
    @Override public org.bukkit.entity.HumanEntity getHolder() { return owner.api; }
    @Override public org.bukkit.event.inventory.InventoryType getType() { return org.bukkit.event.inventory.InventoryType.PLAYER; }
    @Override public org.bukkit.Location getLocation() { return owner.getLocation(); }

    @Override Items.Stack read(int slot) { String got = Game.ask("carried", owner.name, String.valueOf(slot)); return got.isEmpty() ? null : Items.read(got); }
    @Override void write(int slot, Items.Stack stack) { Host.backend.setSlot(owner.name, slot, stack == null ? "" : stack.text(), stack == null ? 0 : stack.amount); }

    @Override Items.Stack[] readAll() {
        Items.Stack[] out = new Items.Stack[41];
        for (String line : Host.backend.inventory(owner.name)) {
            int cut = line.indexOf(' '), slot = Integer.parseInt(line.substring(0, cut));
            if (slot >= 0 && slot < out.length) {
                out[slot] = Items.read(line.substring(cut + 1));
            }
        }
        return out;
    }

    public int getHeldItemSlot() {
        double[] state = Host.backend.state(owner.name);
        return state == null || state.length < 10 ? 0 : (int) state[9];
    }
    public void setHeldItemSlot(int to) { if (to < 0 || to > 8) throw new IllegalArgumentException("Slot is not between 0 and 8 inclusive"); Game.ask("hold", owner.name, String.valueOf(to)); }

    private ItemStack some(int slot) { ItemStack held = getItem(slot); return held == null ? Items.stack(Material.AIR, 0) : held; }
    public ItemStack getItemInMainHand() { return some(getHeldItemSlot()); }
    public ItemStack getItemInHand() { return getItemInMainHand(); }
    public void setItemInMainHand(ItemStack stack) { setItem(getHeldItemSlot(), stack); }
    public void setItemInHand(ItemStack stack) { setItemInMainHand(stack); }
    public ItemStack getItemInOffHand() { return some(40); }
    public void setItemInOffHand(ItemStack stack) { setItem(40, stack); }
    public ItemStack getHelmet() { return getItem(39); }
    public ItemStack getChestplate() { return getItem(38); }
    public ItemStack getLeggings() { return getItem(37); }
    public ItemStack getBoots() { return getItem(36); }
    public void setHelmet(ItemStack stack) { setItem(39, stack); }
    public void setChestplate(ItemStack stack) { setItem(38, stack); }
    public void setLeggings(ItemStack stack) { setItem(37, stack); }
    public void setBoots(ItemStack stack) { setItem(36, stack); }
    /** Boots, leggings, chestplate, helmet. */
    public ItemStack[] getArmorContents() { return part(36, 40); }
    public void setArmorContents(ItemStack[] stacks) { put(36, 40, stacks); }
    public ItemStack[] getExtraContents() { return part(40, 41); }
    public void setExtraContents(ItemStack[] stacks) { put(40, 41, stacks); }

    private int number(org.bukkit.inventory.EquipmentSlot slot) {
        return switch (slot) {
            case OFF_HAND -> 40;
            case HEAD -> 39;
            case CHEST -> 38;
            case LEGS -> 37;
            case FEET -> 36;
            default -> getHeldItemSlot();
        };
    }
    public void setItem(org.bukkit.inventory.EquipmentSlot slot, ItemStack stack) { setItem(number(slot), stack); }
    public ItemStack getItem(org.bukkit.inventory.EquipmentSlot slot) { return some(number(slot)); }
    @Override public boolean equals(Object other) { return other instanceof TitanInventory i && i.owner.equals(owner); }
    @Override public int hashCode() { return owner.hashCode(); }
    @Override public String toString() { return "TitanInventory{" + owner.name + "}"; }
}
