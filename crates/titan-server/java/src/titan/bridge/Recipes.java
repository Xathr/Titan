package titan.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.NoSuchElementException;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.inventory.BlastingRecipe;
import org.bukkit.inventory.CampfireRecipe;
import org.bukkit.inventory.CookingRecipe;
import org.bukkit.inventory.CraftingRecipe;
import org.bukkit.inventory.FurnaceRecipe;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.RecipeChoice;
import org.bukkit.inventory.ShapedRecipe;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.inventory.SmithingRecipe;
import org.bukkit.inventory.SmithingTransformRecipe;
import org.bukkit.inventory.SmokingRecipe;
import org.bukkit.inventory.StonecuttingRecipe;

/**
 * Recipes: a plugin's go to the server as a data pack would write them, and the server's are read
 * back one at a time as they are looked at (there are some fifteen hundred).
 */
final class Recipes {
    private Recipes() { }

    /** What may go in a place: any of some items, or only stacks just like some. */
    private static JsonObject choice(RecipeChoice of) {
        JsonObject out = new JsonObject();
        JsonArray list = new JsonArray();
        if (of instanceof RecipeChoice.ExactChoice exact) {
            exact.getChoices().forEach(one -> list.add(Items.of(one).text()));
            out.add("exact", list);
        } else if (of instanceof RecipeChoice.MaterialChoice any) {
            any.getChoices().forEach(one -> list.add(one.getKey().getKey()));
            out.add("any", list);
        } else if (of instanceof RecipeChoice.ItemTypeChoice any) {
            any.itemTypes().forEach(one -> list.add(one.key().value()));
            out.add("any", list);
        }
        return out;
    }

    private static boolean nothing(RecipeChoice of) { return of == null || of == RecipeChoice.empty(); }

    /** Paper's ways of making a recipe ingredient. */
    static RecipeChoice emptyChoice() { return RecipeChoice.empty(); }
    static RecipeChoice exactChoice(ItemStack first, ItemStack... more) { return RecipeChoice.exactChoice(first, more); }
    static RecipeChoice exactChoice(List<ItemStack> all) { return RecipeChoice.exactChoice(all); }
    static RecipeChoice itemType(org.bukkit.inventory.ItemType first, org.bukkit.inventory.ItemType... more) { return RecipeChoice.itemType(first, more); }
    static RecipeChoice predicateChoice(java.util.function.Predicate<? super ItemStack> test, ItemStack param) { return RecipeChoice.predicateChoice(test, param); }

    static boolean add(Recipe recipe) {
        if (!(recipe instanceof Keyed keyed)) {
            return false;
        }
        JsonObject json = new JsonObject();
        ItemStack made = recipe.getResult();
        JsonObject result = new JsonObject();
        result.addProperty("id", made.getType().getKey().getKey());
        json.add("result", result);
        switch (recipe) {
            case ShapedRecipe r -> {
                json.addProperty("type", "crafting_shaped");
                Map<Character, RecipeChoice> marks = r.getChoiceMap();
                JsonArray rows = new JsonArray();
                for (String row : r.getShape()) {
                    StringBuilder kept = new StringBuilder();
                    for (char c : row.toCharArray()) kept.append(nothing(marks.get(c)) ? ' ' : c);
                    rows.add(kept.toString());
                }
                json.add("pattern", rows);
                JsonObject keys = new JsonObject();
                marks.forEach((c, what) -> { if (!nothing(what)) keys.add(String.valueOf(c), choice(what)); });
                json.add("key", keys);
            }
            case ShapelessRecipe r -> {
                json.addProperty("type", "crafting_shapeless");
                JsonArray all = new JsonArray();
                r.getChoiceList().forEach(one -> all.add(choice(one)));
                json.add("ingredients", all);
            }
            case CookingRecipe<?> r -> {
                json.addProperty("type", r instanceof BlastingRecipe ? "blasting" : r instanceof SmokingRecipe ? "smoking" : r instanceof CampfireRecipe ? "campfire_cooking" : "smelting");
                json.add("ingredient", choice(r.getInputChoice()));
                json.addProperty("cookingtime", r.getCookingTime());
                json.addProperty("experience", r.getExperience());
                json.addProperty("group", r.getGroup());
                json.addProperty("category", r.getCategory().name().toLowerCase(java.util.Locale.ROOT));
            }
            case StonecuttingRecipe r -> {
                json.addProperty("type", "stonecutting");
                json.add("ingredient", choice(r.getInputChoice()));
                json.addProperty("group", r.getGroup());
            }
            case SmithingTransformRecipe r -> {
                json.addProperty("type", "smithing_transform");
                if (!nothing(r.getTemplate())) json.add("template", choice(r.getTemplate()));
                json.add("base", choice(r.getBase()));
                if (!nothing(r.getAddition())) json.add("addition", choice(r.getAddition()));
            }
            default -> {
                return false;
            }
        }
        if (recipe instanceof CraftingRecipe r) {
            json.addProperty("group", r.getGroup());
            json.addProperty("category", r.getCategory().name().toLowerCase(java.util.Locale.ROOT));
        }
        boolean ok = "1".equals(Game.ask("recipe", bare(keyed.getKey()), json + "\n" + Items.of(made).text()));
        if (ok && recipe instanceof Live live) live.sent(true);
        return ok;
    }

    /** A recipe that writes its changes back once it has been put on the server. */
    private interface Live {
        boolean sent();
        void sent(boolean yes);
        default void push() { if (sent()) Recipes.add((Recipe) this); }
        static void live(Live one) { one.sent(true); }
    }

    private static final class Shaped extends ShapedRecipe implements Live {
        private boolean sent;
        Shaped(NamespacedKey key, ItemStack made) { super(key, made); }
        @Override public boolean sent() { return sent; }
        @Override public void sent(boolean yes) { sent = yes; }
        @Override public ShapedRecipe shape(String... rows) { ShapedRecipe out = super.shape(rows); push(); return out; }
        @Override public ShapedRecipe setIngredient(char mark, RecipeChoice one) { ShapedRecipe out = super.setIngredient(mark, one); push(); return out; }
        @Override public void setGroup(String group) { super.setGroup(group); push(); }
    }

    private static final class Shapeless extends ShapelessRecipe implements Live {
        private boolean sent;
        Shapeless(NamespacedKey key, ItemStack made) { super(key, made); }
        @Override public boolean sent() { return sent; }
        @Override public void sent(boolean yes) { sent = yes; }
        @Override public ShapelessRecipe addIngredient(RecipeChoice one) { ShapelessRecipe out = super.addIngredient(one); push(); return out; }
        @Override public ShapelessRecipe removeIngredient(RecipeChoice one) { ShapelessRecipe out = super.removeIngredient(one); push(); return out; }
        @Override public void setGroup(String group) { super.setGroup(group); push(); }
    }

    private static final class Furnace extends FurnaceRecipe implements Live {
        private boolean sent;
        Furnace(NamespacedKey key, ItemStack made, RecipeChoice input, float xp, int ticks) {
            super(key, made, input, xp, ticks);
        }
        @Override public boolean sent() { return sent; }
        @Override public void sent(boolean yes) { sent = yes; }
        @Override public FurnaceRecipe setInputChoice(RecipeChoice input) { FurnaceRecipe out = super.setInputChoice(input); push(); return out; }
        @Override public void setCookingTime(int ticks) { super.setCookingTime(ticks); push(); }
        @Override public void setExperience(float xp) { super.setExperience(xp); push(); }
        @Override public void setGroup(String group) { super.setGroup(group); push(); }
    }

    /** As the server names them: the game's own without the {@code minecraft:}. */
    private static String bare(NamespacedKey key) { return key.getNamespace().equals("minecraft") ? key.getKey() : key.toString(); }
    private static NamespacedKey key(String name) { return NamespacedKey.fromString(name.indexOf(':') < 0 ? "minecraft:" + name : name); }

    static boolean remove(NamespacedKey key) { return "1".equals(Game.ask("no_recipe", bare(key), "")); }

    private static RecipeChoice items(String line) {
        List<Material> any = new ArrayList<>();
        for (String name : line.split(",")) {
            Material one = name.isEmpty() ? null : Material.matchMaterial(name);
            if (one != null) {
                any.add(one);
            }
        }
        return any.isEmpty() ? null : new RecipeChoice.MaterialChoice(any);
    }

    /** A recipe by its name, or nothing if there is none (or it is one of the few with no fixed result). */
    static Recipe named(String name) {
        String[] w = Game.ask("recipe_of", name, "").split("\n", -1);
        if (w.length < 8) {
            return null;
        }
        NamespacedKey key = key(name);
        ItemStack made = Items.api(Items.read(w[6]));
        if (key == null || made == null) {
            return null;
        }
        String group = w[1];
        int ticks = Integer.parseInt(w[4]);
        float xp = Float.parseFloat(w[5]);
        RecipeChoice first = items(w[7]);
        switch (w[0]) {
            case "shaped" -> {
                int wide = Integer.parseInt(w[2]);
                int high = Integer.parseInt(w[3]);
                Shaped out = new Shaped(key, made);
                String[] rows = new String[high];
                for (int y = 0; y < high; y++) {
                    StringBuilder row = new StringBuilder();
                    for (int x = 0; x < wide; x++) row.append(w[7 + y * wide + x].isEmpty() ? ' ' : (char) ('a' + y * wide + x));
                    rows[y] = row.toString();
                }
                out.shape(rows);
                for (int i = 0; i < wide * high; i++) {
                    RecipeChoice one = items(w[7 + i]);
                    if (one != null) out.setIngredient((char) ('a' + i), one);
                }
                out.setGroup(group);
                Live.live(out);
                return out;
            }
            case "shapeless" -> {
                Shapeless out = new Shapeless(key, made);
                for (int i = 7; i < w.length - 1; i++) {
                    RecipeChoice one = items(w[i]);
                    if (one != null) out.addIngredient(one);
                }
                out.setGroup(group);
                Live.live(out);
                return out;
            }
            case "smithing" -> {
                return new SmithingTransformRecipe(key, made, first, items(w[8]), items(w[9]));
            }
            default -> {
                if (first == null) {
                    return null;
                }
                Recipe out = switch (w[0]) {
                    case "furnace" -> new Furnace(key, made, first, xp, ticks);
                    case "blasting" -> new BlastingRecipe(key, made, first, xp, ticks);
                    case "smoking" -> new SmokingRecipe(key, made, first, xp, ticks);
                    case "campfire" -> new CampfireRecipe(key, made, first, xp, ticks);
                    default -> new StonecuttingRecipe(key, made, first);
                };
                if (out instanceof CookingRecipe<?> r) r.setGroup(group);
                if (out instanceof StonecuttingRecipe r) r.setGroup(group);
                if (out instanceof Live one) Live.live(one);
                return out;
            }
        }
    }

    static Recipe named(NamespacedKey key) { return named(bare(key)); }

    private static String[] names() { String all = Game.ask("recipes", "", ""); return all.isEmpty() ? new String[0] : all.split("\n"); }

    static Iterator<Recipe> all() {
        String[] names = names();
        return new Iterator<>() {
            private int at;
            private Recipe next;
            private String last;

            @Override public boolean hasNext() {
                while (next == null && at < names.length) next = named(names[at++]);
                return next != null;
            }

            @Override public Recipe next() {
                if (!hasNext()) throw new NoSuchElementException();
                Recipe one = next;
                last = names[at - 1];
                next = null;
                return one;
            }

            @Override public void remove() {
                if (last == null) throw new IllegalStateException("next has not been called");
                Game.ask("no_recipe", last, "");
                last = null;
            }
        };
    }

    static List<Recipe> of(ItemStack what) {
        List<Recipe> out = new ArrayList<>();
        for (Iterator<Recipe> all = all(); all.hasNext(); ) {
            Recipe one = all.next();
            if (one.getResult().getType() == what.getType()) out.add(one);
        }
        return out;
    }

    static List<Recipe> of(org.bukkit.inventory.ItemType what) { return what == null ? List.of() : of(what.createItemStack()); }

    /** What a grid of nine makes: the recipe's name, then the stack; nothing if it makes nothing. */
    private static String[] made(ItemStack[] grid) {
        StringBuilder all = new StringBuilder();
        for (ItemStack one : grid) all.append(Slots.nothing(one) ? "" : Items.of(one).text()).append('\n');
        String got = Game.ask("craft", "", all.substring(0, Math.max(0, all.length() - 1)));
        return got.isEmpty() ? null : got.split("\n", 2);
    }

    static Recipe crafting(ItemStack[] grid) { String[] made = made(grid); return made == null ? null : named(made[0]); }
    static ItemStack craft(ItemStack[] grid) { String[] made = made(grid); return made == null ? Items.stack(Material.AIR, 0) : Items.api(Items.read(made[1])); }

    static void clear() { for (String name : names()) Game.ask("no_recipe", name, ""); }
}
