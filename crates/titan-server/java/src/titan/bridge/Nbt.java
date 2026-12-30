package titan.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.GZIPInputStream;
import java.util.zip.GZIPOutputStream;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;

/**
 * The game's own data, as Titan writes it ({@code {id:"minecraft:stone",count:3}}): read into maps,
 * lists, numbers, strings and arrays of numbers, and written back.
 */
final class Nbt {
    private final String text;
    private int at;

    private Nbt(String text) { this.text = text; }

    /** What a text says; null for one that says nothing or cannot be read. */
    static Object read(String text) {
        if (text == null || text.isEmpty()) {
            return null;
        }
        try {
            return new Nbt(text).value();
        } catch (RuntimeException e) {
            return null;
        }
    }

    @SuppressWarnings("unchecked")
    static Map<String, Object> map(Object value) { return value instanceof Map<?, ?> m ? (Map<String, Object>) m : new LinkedHashMap<>(); }

    static Map<String, Object> readMap(String text) { return map(read(text)); }

    static double number(Object value, double otherwise) { return value instanceof Number n ? n.doubleValue() : value instanceof Boolean b ? (b ? 1 : 0) : otherwise; }

    // ---- Typed reads of compounds, lists and primitive values ----

    static Map<String, Object> compound(Object value) { return map(value); }
    static Map<String, Object> readCompound(String text) { return readMap(text); }
    static List<Object> list(Object value) { return value instanceof List<?> many ? new ArrayList<>(many) : new ArrayList<>(); }
    static List<Object> readList(String text) { return list(read(text)); }

    static byte readByte(Object value, byte otherwise) { return (byte) number(value, otherwise); }
    static short readShort(Object value, short otherwise) { return (short) number(value, otherwise); }
    static int readInt(Object value, int otherwise) { return (int) number(value, otherwise); }
    static long readLong(Object value, long otherwise) { return (long) number(value, otherwise); }
    static float readFloat(Object value, float otherwise) { return (float) number(value, otherwise); }
    static double readDouble(Object value, double otherwise) { return number(value, otherwise); }
    static boolean readBoolean(Object value, boolean otherwise) { return value == null ? otherwise : number(value, 0) != 0; }
    static String readString(Object value, String otherwise) {
        return value == null || value instanceof Map<?, ?> || value instanceof List<?> ? otherwise : String.valueOf(value);
    }

    static byte getByte(Map<String, Object> from, String key, byte otherwise) { return readByte(from == null ? null : from.get(key), otherwise); }
    static short getShort(Map<String, Object> from, String key, short otherwise) { return readShort(from == null ? null : from.get(key), otherwise); }
    static int getInt(Map<String, Object> from, String key, int otherwise) { return readInt(from == null ? null : from.get(key), otherwise); }
    static long getLong(Map<String, Object> from, String key, long otherwise) { return readLong(from == null ? null : from.get(key), otherwise); }
    static float getFloat(Map<String, Object> from, String key, float otherwise) { return readFloat(from == null ? null : from.get(key), otherwise); }
    static double getDouble(Map<String, Object> from, String key, double otherwise) { return readDouble(from == null ? null : from.get(key), otherwise); }
    static boolean getBoolean(Map<String, Object> from, String key, boolean otherwise) { return readBoolean(from == null ? null : from.get(key), otherwise); }
    static String getString(Map<String, Object> from, String key, String otherwise) { return readString(from == null ? null : from.get(key), otherwise); }
    static List<Object> getList(Map<String, Object> from, String key) { return list(from == null ? null : from.get(key)); }
    static Map<String, Object> getCompound(Map<String, Object> from, String key) { return compound(from == null ? null : from.get(key)); }

    static void put(Map<String, Object> to, String key, Object value) { if (to != null) to.put(key, value); }

    private char peek() {
        while (at < text.length() && text.charAt(at) <= ' ') {
            at++;
        }
        return at < text.length() ? text.charAt(at) : 0;
    }

    private boolean eat(char c) {
        if (peek() == c) {
            at++;
            return true;
        }
        return false;
    }

    private void need(char c) {
        if (!eat(c)) {
            throw new IllegalArgumentException("expected " + c + " at " + at);
        }
    }

    private Object value() {
        char c = peek();
        if (c == '{') {
            at++;
            Map<String, Object> out = new LinkedHashMap<>();
            while (!eat('}')) {
                String key = peek() == '"' || peek() == '\'' ? quoted() : word();
                need(':');
                out.put(key, value());
                if (!eat(',') && peek() != '}') {
                    throw new IllegalArgumentException("expected , at " + at);
                }
            }
            return out;
        }
        if (c == '[') {
            at++;
            if (at + 1 < text.length() && text.charAt(at + 1) == ';') {
                char kind = text.charAt(at);
                at += 2;
                List<Object> all = rest();
                return switch (kind) {
                    case 'B' -> { byte[] out = new byte[all.size()]; for (int i = 0; i < out.length; i++) out[i] = ((Number) all.get(i)).byteValue(); yield out; }
                    case 'L' -> { long[] out = new long[all.size()]; for (int i = 0; i < out.length; i++) out[i] = ((Number) all.get(i)).longValue(); yield out; }
                    default -> { int[] out = new int[all.size()]; for (int i = 0; i < out.length; i++) out[i] = ((Number) all.get(i)).intValue(); yield out; }
                };
            }
            return rest();
        }
        return c == '"' || c == '\'' ? quoted() : scalar(word());
    }

    private List<Object> rest() {
        List<Object> out = new ArrayList<>();
        while (!eat(']')) {
            out.add(value());
            if (!eat(',') && peek() != ']') {
                throw new IllegalArgumentException("expected , at " + at);
            }
        }
        return out;
    }

    private String word() {
        peek();
        int from = at;
        while (at < text.length() && ",:{}[]\"' ;\n".indexOf(text.charAt(at)) < 0) {
            at++;
        }
        if (at == from) {
            throw new IllegalArgumentException("nothing at " + at);
        }
        return text.substring(from, at);
    }

    private String quoted() {
        char quote = text.charAt(at++);
        StringBuilder out = new StringBuilder();
        while (true) {
            char c = text.charAt(at++);
            if (c == quote) {
                return out.toString();
            }
            if (c != '\\') {
                out.append(c);
                continue;
            }
            c = text.charAt(at++);
            switch (c) {
                case 'n' -> out.append('\n');
                case 't' -> out.append('\t');
                case 's' -> out.append(' ');
                case 'u' -> { out.append((char) Integer.parseInt(text.substring(at, at + 4), 16)); at += 4; }
                default -> out.append(c);
            }
        }
    }

    private static Object scalar(String word) {
        if (word.equals("true")) return (byte) 1;
        if (word.equals("false")) return (byte) 0;
        try {
            String bare = word.substring(0, word.length() - 1);
            return switch (word.charAt(word.length() - 1)) {
                case 'b', 'B' -> Byte.valueOf(bare);
                case 's', 'S' -> Short.valueOf(bare);
                case 'l', 'L' -> Long.valueOf(bare);
                case 'f', 'F' -> Float.valueOf(bare);
                case 'd', 'D' -> Double.valueOf(bare);
                default -> word.indexOf('.') >= 0 || word.indexOf('E') > 0 ? (Object) Double.valueOf(word) : (Object) Integer.valueOf(word);
            };
        } catch (NumberFormatException e) {
            return word;
        }
    }

    static String write(Object value) {
        StringBuilder out = new StringBuilder();
        write(value, out);
        return out.toString();
    }

    private static void quote(String s, StringBuilder out) {
        out.append('"');
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '"' || c == '\\') {
                out.append('\\').append(c);
            } else if (c == '\n') {
                out.append("\\n");
            } else {
                out.append(c);
            }
        }
        out.append('"');
    }

    private static void write(Object value, StringBuilder out) {
        switch (value) {
            case null -> out.append("\"\"");
            case Map<?, ?> m -> {
                out.append('{');
                String gap = "";
                for (Map.Entry<?, ?> e : m.entrySet()) {
                    out.append(gap);
                    quote(String.valueOf(e.getKey()), out);
                    out.append(':');
                    write(e.getValue(), out);
                    gap = ",";
                }
                out.append('}');
            }
            case List<?> l -> {
                out.append('[');
                for (int i = 0; i < l.size(); i++) {
                    if (i > 0) out.append(',');
                    write(l.get(i), out);
                }
                out.append(']');
            }
            case byte[] a -> { out.append("[B;"); for (int i = 0; i < a.length; i++) out.append(i > 0 ? "," : "").append(a[i]).append('b'); out.append(']'); }
            case int[] a -> { out.append("[I;"); for (int i = 0; i < a.length; i++) out.append(i > 0 ? "," : "").append(a[i]); out.append(']'); }
            case long[] a -> { out.append("[L;"); for (int i = 0; i < a.length; i++) out.append(i > 0 ? "," : "").append(a[i]).append('L'); out.append(']'); }
            case Boolean b -> out.append(b ? "1b" : "0b");
            case Byte b -> out.append(b).append('b');
            case Short s -> out.append(s).append('s');
            case Long l -> out.append(l).append('L');
            case Float f -> out.append(new java.math.BigDecimal(Float.toString(f)).toPlainString()).append('f');
            case Double d -> out.append(new java.math.BigDecimal(Double.toString(d)).toPlainString()).append('d');
            case Integer i -> out.append(i);
            default -> quote(value.toString(), out);
        }
    }

    // ---- Typed writes back to the game's text form ----

    static String writeCompound(Map<String, Object> value) { return write(value); }
    static String writeList(List<?> value) { return write(value); }
    static String writeByte(byte value) { return write(value); }
    static String writeShort(short value) { return write(value); }
    static String writeInt(int value) { return write(value); }
    static String writeLong(long value) { return write(value); }
    static String writeFloat(float value) { return write(value); }
    static String writeDouble(double value) { return write(value); }
    static String writeString(String value) { return write(value); }

    /** A copy that shares nothing with what it is of. */
    static Object copy(Object value) {
        return switch (value) {
            case Map<?, ?> m -> { Map<String, Object> out = new LinkedHashMap<>(); m.forEach((k, v) -> out.put((String) k, copy(v))); yield out; }
            case List<?> l -> { List<Object> out = new ArrayList<>(l.size()); l.forEach(v -> out.add(copy(v))); yield out; }
            case byte[] a -> a.clone();
            case int[] a -> a.clone();
            case long[] a -> a.clone();
            case null, default -> value;
        };
    }

    // ---- Words: the game keeps them as the same thing, laid out as they are in JSON ----

    private static final java.util.Set<String> FLAGS = java.util.Set.of("bold", "italic", "underlined", "strikethrough", "obfuscated", "interpret");

    private static JsonElement json(String key, Object value) {
        return switch (value) {
            case null -> JsonNull.INSTANCE;
            case Map<?, ?> m -> { JsonObject out = new JsonObject(); m.forEach((k, v) -> out.add((String) k, json((String) k, v))); yield out; }
            case List<?> l -> { JsonArray out = new JsonArray(); l.forEach(v -> out.add(json("", v))); yield out; }
            case int[] a -> { JsonArray out = new JsonArray(); for (int v : a) out.add(v); yield out; }
            case Number n -> FLAGS.contains(key) ? new JsonPrimitive(n.intValue() != 0) : new JsonPrimitive(n);
            case Boolean b -> new JsonPrimitive(b);
            default -> new JsonPrimitive(value.toString());
        };
    }

    static Object of(JsonElement json) {
        if (json instanceof JsonObject o) {
            Map<String, Object> out = new LinkedHashMap<>();
            o.entrySet().forEach(e -> out.put(e.getKey(), of(e.getValue())));
            return out;
        }
        if (json instanceof JsonArray a) {
            List<Object> out = new ArrayList<>();
            a.forEach(v -> out.add(of(v)));
            return out;
        }
        if (json instanceof JsonPrimitive p) {
            if (p.isBoolean()) return (byte) (p.getAsBoolean() ? 1 : 0);
            if (p.isNumber()) { double d = p.getAsDouble(); return d == Math.rint(d) && Math.abs(d) <= Integer.MAX_VALUE ? (Object) (int) d : (Object) d; }
            return p.getAsString();
        }
        return "";
    }

    static Component words(Object value) {
        if (value == null) {
            return null;
        }
        try {
            return GsonComponentSerializer.gson().deserializeFromTree(json("", value));
        } catch (RuntimeException e) {
            return Component.text(String.valueOf(value));
        }
    }

    static Object of(Component words) { return of(GsonComponentSerializer.gson().serializeToTree(words)); }

    /** Words with section-sign codes in them, upright unless they say otherwise. */
    static Component legacy(String text) {
        return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(text).decorationIfAbsent(net.kyori.adventure.text.format.TextDecoration.ITALIC, net.kyori.adventure.text.format.TextDecoration.State.FALSE);
    }

    // ---- As bytes, the way the game's files have it ----

    static byte[] pack(Map<String, Object> root) {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (DataOutputStream out = new DataOutputStream(new GZIPOutputStream(bytes))) {
            out.writeByte(10);
            out.writeUTF("");
            body(root, out);
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
        return bytes.toByteArray();
    }

    static Map<String, Object> unpack(byte[] bytes) throws IOException {
        boolean packed = bytes.length > 1 && bytes[0] == 0x1f && (bytes[1] & 0xff) == 0x8b;
        try (DataInputStream in = new DataInputStream(packed ? new GZIPInputStream(new ByteArrayInputStream(bytes)) : new ByteArrayInputStream(bytes))) {
            if (in.readByte() != 10) {
                throw new IOException("not the game's data");
            }
            in.readUTF();
            return map(body(10, in));
        }
    }

    private static int kind(Object value) {
        return switch (value) {
            case Byte b -> 1;
            case Boolean b -> 1;
            case Short s -> 2;
            case Integer i -> 3;
            case Long l -> 4;
            case Float f -> 5;
            case Double d -> 6;
            case byte[] a -> 7;
            case List<?> l -> 9;
            case Map<?, ?> m -> 10;
            case int[] a -> 11;
            case long[] a -> 12;
            case null, default -> 8;
        };
    }

    private static void body(Object value, DataOutputStream out) throws IOException {
        switch (value) {
            case Boolean b -> out.writeByte(b ? 1 : 0);
            case Byte b -> out.writeByte(b);
            case Short s -> out.writeShort(s);
            case Integer i -> out.writeInt(i);
            case Long l -> out.writeLong(l);
            case Float f -> out.writeFloat(f);
            case Double d -> out.writeDouble(d);
            case byte[] a -> { out.writeInt(a.length); out.write(a); }
            case int[] a -> { out.writeInt(a.length); for (int v : a) out.writeInt(v); }
            case long[] a -> { out.writeInt(a.length); for (long v : a) out.writeLong(v); }
            case List<?> l -> {
                int kind = l.isEmpty() ? 0 : kind(l.get(0));
                boolean mixed = l.stream().anyMatch(v -> kind(v) != kind);
                out.writeByte(mixed ? 10 : kind);
                out.writeInt(l.size());
                // (A list is all of a kind in a file; one that is not has each thing in a wrapper.)
                for (Object v : l) body(mixed && !(v instanceof Map) ? Map.of("", v) : v, out);
            }
            case Map<?, ?> m -> {
                for (Map.Entry<?, ?> e : m.entrySet()) {
                    out.writeByte(kind(e.getValue()));
                    out.writeUTF((String) e.getKey());
                    body(e.getValue(), out);
                }
                out.writeByte(0);
            }
            case null, default -> out.writeUTF(String.valueOf(value));
        }
    }

    private static Object body(int kind, DataInputStream in) throws IOException {
        return switch (kind) {
            case 1 -> in.readByte();
            case 2 -> in.readShort();
            case 3 -> in.readInt();
            case 4 -> in.readLong();
            case 5 -> in.readFloat();
            case 6 -> in.readDouble();
            case 7 -> in.readNBytes(in.readInt());
            case 8 -> in.readUTF();
            case 9 -> {
                int of = in.readByte(), n = in.readInt();
                List<Object> out = new ArrayList<>();
                for (int i = 0; i < n; i++) {
                    Object one = body(of, in);
                    out.add(one instanceof Map<?, ?> m && m.size() == 1 && m.containsKey("") ? m.get("") : one);
                }
                yield out;
            }
            case 10 -> {
                Map<String, Object> out = new LinkedHashMap<>();
                for (int next = in.readByte(); next != 0; next = in.readByte()) {
                    String key = in.readUTF();
                    out.put(key, body(next, in));
                }
                yield out;
            }
            case 11 -> { int[] out = new int[in.readInt()]; for (int i = 0; i < out.length; i++) out[i] = in.readInt(); yield out; }
            case 12 -> { long[] out = new long[in.readInt()]; for (int i = 0; i < out.length; i++) out[i] = in.readLong(); yield out; }
            default -> throw new IOException("not the game's data");
        };
    }
}
