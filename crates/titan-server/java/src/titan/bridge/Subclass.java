package titan.bridge;

import java.lang.classfile.ClassFile;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.TypeKind;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * {@link Stub} for the game's abstract classes, which nothing but a real subclass can stand in
 * for: one is made (once for each class) whose every abstract method hands the call on to
 * {@link #call}, and so to the object behind it as a stub's would be.
 */
public final class Subclass {
    private static final Map<Class<?>, Class<?>> MADE = new ConcurrentHashMap<>();
    private static final Map<String, Method> METHODS = new ConcurrentHashMap<>();
    /** The field of every made class that holds where its calls go. */
    private static final String FIELD = "titan$behind";

    private Subclass() { }

    @SuppressWarnings("unchecked")
    public static <T> T of(Class<T> type, Object target) {
        try {
            Class<?> made = MADE.computeIfAbsent(type, t -> make(null, t, !Modifier.isAbstract(t.getModifiers())));
            Object one = made.getDeclaredConstructor().newInstance();
            one.getClass().getField(FIELD).set(one, Stub.over(target, type.getSimpleName()));
            return (T) one;
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Titan could not stand in for " + type.getName(), e);
        }
    }

    /**
     * A stand-in for an interface under a class name of Titan's choosing. Plugins tell what kind
     * of server they are on (and which version of the game) from the name of the server's class,
     * so that one has to be the name they know.
     */
    @SuppressWarnings("unchecked")
    public static <T> T named(String name, Class<T> type, Object target) {
        try {
            Object one = make(name, type, false).getDeclaredConstructor().newInstance();
            one.getClass().getField(FIELD).set(one, Stub.over(target, type.getSimpleName()));
            return (T) one;
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Titan could not stand in for " + type.getName(), e);
        }
    }

    /**
     * The bytes of a stand-in for an interface that somebody else will define and make (a plugin
     * that looks for a class by name and makes one itself): what it is made over is found by the
     * class's name when it is made, so it has to be told of first with {@link #expect}.
     */
    static byte[] shape(String name, Class<?> type) {
        return bytes(name, type, false, true);
    }

    private static final Map<String, Object> EXPECTED = new ConcurrentHashMap<>();

    static void expect(String name, Object target) {
        EXPECTED.put(name, target);
    }

    /** What a class made by somebody else is made over; called as it is made. */
    public static Object expected(String name) {
        Object target = EXPECTED.get(name);
        return target == null ? null : Stub.over(target, name.substring(name.lastIndexOf('.') + 1));
    }

    /** Has a class defined elsewhere counted as a stand-in. */
    static void mine(Class<?> made) {
        MINE.add(made);
    }

    /** Defines classes in packages that are not the bridge's own. */
    private static final class Definer extends ClassLoader {
        Definer() {
            super(Subclass.class.getClassLoader());
        }

        Class<?> define(String name, byte[] bytes) {
            return defineClass(name, bytes, 0, bytes.length);
        }
    }

    /** What a stand-in was made over. */
    static Object behind(Object one) {
        if (one == null || !MINE.contains(one.getClass())) {
            return one;
        }
        try {
            return Stub.behind(one.getClass().getField(FIELD).get(one));
        } catch (ReflectiveOperationException e) {
            return one;
        }
    }

    private static final java.util.Set<Class<?>> MINE = ConcurrentHashMap.newKeySet();

    /** What every method of a made class calls, with where its calls go. */
    public static Object call(Object self, Object behind, String key, Object[] args) throws Throwable {
        Method method = METHODS.get(key);
        if (!(behind instanceof Stub stub) || method == null) {
            return Stub.nothing(method == null ? Object.class : method.getReturnType());
        }
        return stub.invoke(self, method, args == null ? new Object[0] : args);
    }

    /**
     * The subclass of a class: of an abstract one, with every method still abstract filled in; of
     * one that is whole already (`whole`), with every method that can be taken over, since what
     * the class does itself is ask a server that is not there.
     */
    /**
     * The package the server's own classes are in, as plugins know it. Paper shows plugins a
     * package with the game's version in it, and older plugins (EssentialsX among them) read
     * the version from there and stop if it is missing.
     */
    static final String CRAFT = "org.bukkit.craftbukkit.v26_4_R1";
    private static final String HUMAN = CRAFT + ".entity.CraftHumanEntity";
    private static final Definer PLAYERS = new Definer();
    private static Class<?> playerClass;
    private static java.lang.reflect.Field permField;

    /**
     * A player, as plugins that manage permissions expect to find one: an instance of a class
     * called CraftHumanEntity that keeps what decides its permissions in a field called
     * {@code perm}, which such a plugin swaps for its own.
     */
    /** Classes plugins look for by name to tell that the server is Paper (or Spigot): there is nothing in them. */
    private static final java.util.Set<String> MARKS = java.util.Set.of("com.destroystokyo.paper.PaperConfig", "io.papermc.paper.configuration.Configuration", "org.spigotmc.SpigotConfig");
    private static final Map<String, Class<?>> MARKED = new ConcurrentHashMap<>();

    static Class<?> mark(String name) {
        if (!MARKS.contains(name)) {
            return null;
        }
        return MARKED.computeIfAbsent(name, n -> PLAYERS.define(n, ClassFile.of().build(ClassDesc.of(n), cb -> {
            cb.withFlags(ClassFile.ACC_PUBLIC | ClassFile.ACC_SUPER).withSuperclass(ConstantDescs.CD_Object);
            cb.withMethodBody(ConstantDescs.INIT_NAME, ConstantDescs.MTD_void, ClassFile.ACC_PUBLIC, code -> code.aload(0).invokespecial(ConstantDescs.CD_Object, ConstantDescs.INIT_NAME, ConstantDescs.MTD_void).return_());
        })));
    }

    /** One of the classes a player is made of, by name, for plugins that look for them; null for any other. */
    static synchronized Class<?> craft(String name) {
        try {
            shapePlayers();
            return name.equals(HUMAN) ? permField.getDeclaringClass() : name.equals(playerClass.getName()) ? playerClass : null;
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    private static void shapePlayers() throws ReflectiveOperationException {
        {
            if (playerClass == null) {
                ClassDesc human = ClassDesc.of(HUMAN);
                byte[] base = ClassFile.of().build(human, cb -> {
                    cb.withFlags(ClassFile.ACC_PUBLIC | ClassFile.ACC_ABSTRACT | ClassFile.ACC_SUPER).withSuperclass(ConstantDescs.CD_Object);
                    cb.withField("perm", ClassDesc.of("org.bukkit.permissions.PermissibleBase"), ClassFile.ACC_PROTECTED);
                    cb.withMethodBody(ConstantDescs.INIT_NAME, ConstantDescs.MTD_void, ClassFile.ACC_PUBLIC, code -> code.aload(0).invokespecial(ConstantDescs.CD_Object, ConstantDescs.INIT_NAME, ConstantDescs.MTD_void).return_());
                });
                Class<?> humanClass = PLAYERS.define(HUMAN, base);
                permField = humanClass.getDeclaredField("perm");
                permField.setAccessible(true);
                playerClass = PLAYERS.define(CRAFT + ".entity.CraftPlayer", bytes(CRAFT + ".entity.CraftPlayer", Handles.CraftPlayer.class, false, false, human, TitanPlayer.class));
                MINE.add(playerClass);
            }
        }
    }

    static synchronized org.bukkit.entity.Player player(Object target, org.bukkit.permissions.PermissibleBase perm) {
        try {
            shapePlayers();
            Object one = playerClass.getDeclaredConstructor().newInstance();
            one.getClass().getField(FIELD).set(one, Stub.over(target, "Player"));
            permField.set(one, perm);
            return (org.bukkit.entity.Player) one;
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Titan could not make a player for plugins", e);
        }
    }

    /** What decides a player's permissions now: Titan's own, or what a plugin put in its place. */
    static org.bukkit.permissions.PermissibleBase perm(Object player) {
        try {
            return (org.bukkit.permissions.PermissibleBase) permField.get(player);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    private static Class<?> make(String named, Class<?> type, boolean whole) {
        byte[] bytes = bytes(named, type, whole, false);
        if (named != null) {
            Class<?> made = new Definer().define(named, bytes);
            MINE.add(made);
            return made;
        }
        try {
            Class<?> made = MethodHandles.lookup().defineClass(bytes);
            MINE.add(made);
            return made;
        } catch (IllegalAccessException e) {
            throw new IllegalStateException(e);
        }
    }

    private static byte[] bytes(String named, Class<?> type, boolean whole, boolean findsItsOwn) {
        return bytes(named, type, whole, findsItsOwn, null, null);
    }

    private static byte[] bytes(String named, Class<?> type, boolean whole, boolean findsItsOwn, ClassDesc over, Class<?> behind) {
        Map<String, Method> todo = new LinkedHashMap<>();
        java.util.Set<String> done = new java.util.HashSet<>();
        for (Class<?> c = type; c != null && c != Object.class; c = c.getSuperclass()) {
            for (Method m : c.getDeclaredMethods()) {
                String sign = m.getName() + MethodTypeDesc.ofDescriptor(descriptor(m)).descriptorString();
                boolean open = (Modifier.isPublic(m.getModifiers()) || Modifier.isProtected(m.getModifiers())) && !Modifier.isFinal(m.getModifiers()) && !Modifier.isStatic(m.getModifiers()) && !m.isSynthetic();
                if (Modifier.isAbstract(m.getModifiers()) || (whole && open)) {
                    if (!done.contains(sign)) {
                        todo.putIfAbsent(sign, m);
                    }
                } else if (!Modifier.isStatic(m.getModifiers())) {
                    done.add(sign);
                }
            }
        }
        // (What an interface does for itself by default is left to it.)
        // (Unless what stands behind has a way of its own: sending a message, say, which the interface alone would drop.)
        for (Method m : type.getMethods()) {
            if (m.isDefault()) {
                boolean own = false;
                if (behind != null) {
                    try {
                        own = Modifier.isPublic(behind.getMethod(m.getName(), m.getParameterTypes()).getModifiers());
                    } catch (NoSuchMethodException e) {
                        own = false;
                    }
                }
                if (own) {
                    todo.putIfAbsent(m.getName() + descriptor(m), m);
                } else {
                    done.add(m.getName() + descriptor(m));
                }
            }
        }
        for (Method m : type.getMethods()) {
            String sign = m.getName() + descriptor(m);
            if (Modifier.isAbstract(m.getModifiers()) && !done.contains(sign)) {
                todo.putIfAbsent(sign, m);
            }
        }
        // toString, equals and hashCode are the object's behind it, too.
        try {
            for (Method m : new Method[] {Object.class.getMethod("toString"), Object.class.getMethod("hashCode"), Object.class.getMethod("equals", Object.class)}) {
                todo.putIfAbsent(m.getName() + descriptor(m), m);
            }
        } catch (NoSuchMethodException e) {
            throw new IllegalStateException(e);
        }
        ClassDesc parent = over != null ? over : type.isInterface() ? ConstantDescs.CD_Object : type.describeConstable().orElseThrow();
        ClassDesc mine = ClassDesc.of(named != null ? named : "titan.bridge.Made$" + type.getName().replace('.', '_').replace('$', '_'));
        ClassDesc here = ClassDesc.of("titan.bridge.Subclass");
        byte[] bytes = ClassFile.of().build(mine, cb -> {
            cb.withFlags(ClassFile.ACC_PUBLIC | ClassFile.ACC_FINAL | ClassFile.ACC_SUPER).withSuperclass(parent);
            if (type.isInterface()) {
                cb.withInterfaceSymbols(type.describeConstable().orElseThrow());
            }
            // (Kept in a config file, a stack goes by the API's name for one and not by this class's.)
            if (type == org.bukkit.inventory.ItemStack.class) {
                cb.with(java.lang.classfile.attribute.RuntimeVisibleAnnotationsAttribute.of(java.lang.classfile.Annotation.of(ClassDesc.of("org.bukkit.configuration.serialization.DelegateDeserialization"),
                    java.lang.classfile.AnnotationElement.of("value", java.lang.classfile.AnnotationValue.ofClass(ClassDesc.of("org.bukkit.inventory.ItemStack"))))));
            }
            cb.withField(FIELD, ConstantDescs.CD_Object, ClassFile.ACC_PUBLIC);
            cb.withMethodBody(ConstantDescs.INIT_NAME, ConstantDescs.MTD_void, ClassFile.ACC_PUBLIC, code -> {
                code.aload(0).invokespecial(parent, ConstantDescs.INIT_NAME, ConstantDescs.MTD_void);
                if (findsItsOwn) {
                    code.aload(0).ldc(named).invokestatic(here, "expected", MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_String)).putfield(mine, FIELD, ConstantDescs.CD_Object);
                }
                code.return_();
            });
            for (Map.Entry<String, Method> e : todo.entrySet()) {
                Method m = e.getValue();
                String key = type.getName() + "#" + e.getKey();
                METHODS.put(key, m);
                MethodTypeDesc desc = MethodTypeDesc.ofDescriptor(descriptor(m));
                cb.withMethodBody(m.getName(), desc, ClassFile.ACC_PUBLIC, code -> {
                    code.aload(0).aload(0).getfield(mine, FIELD, ConstantDescs.CD_Object).ldc(key);
                    Class<?>[] params = m.getParameterTypes();
                    code.loadConstant(params.length).anewarray(ConstantDescs.CD_Object);
                    int slot = 1;
                    for (int i = 0; i < params.length; i++) {
                        code.dup().loadConstant(i);
                        TypeKind kind = TypeKind.from(params[i]);
                        code.loadLocal(kind, slot);
                        box(code, params[i]);
                        code.aastore();
                        slot += kind.slotSize();
                    }
                    code.invokestatic(here, "call", MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_Object, ConstantDescs.CD_Object, ConstantDescs.CD_String, ConstantDescs.CD_Object.arrayType()));
                    Class<?> back = m.getReturnType();
                    if (back == void.class) {
                        code.pop().return_();
                    } else if (back.isPrimitive()) {
                        unbox(code, back);
                        code.return_(TypeKind.from(back));
                    } else {
                        code.checkcast(back.describeConstable().orElseThrow()).areturn();
                    }
                });
            }
        });
        return bytes;
    }

    private static String descriptor(Method m) {
        StringBuilder out = new StringBuilder("(");
        for (Class<?> p : m.getParameterTypes()) {
            out.append(p.descriptorString());
        }
        return out.append(')').append(m.getReturnType().descriptorString()).toString();
    }

    private static ClassDesc wrapper(Class<?> primitive) {
        return java.lang.invoke.MethodType.methodType(primitive).wrap().returnType().describeConstable().orElseThrow();
    }

    private static void box(CodeBuilder code, Class<?> type) {
        if (type.isPrimitive()) {
            code.invokestatic(wrapper(type), "valueOf", MethodTypeDesc.of(wrapper(type), type.describeConstable().orElseThrow()));
        }
    }

    private static void unbox(CodeBuilder code, Class<?> type) {
        ClassDesc w = wrapper(type);
        code.checkcast(w).invokevirtual(w, type.getName() + "Value", MethodTypeDesc.of(type.describeConstable().orElseThrow()));
    }
}
