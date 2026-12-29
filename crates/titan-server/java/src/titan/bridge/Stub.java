package titan.bridge;

import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.Collections;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Stands in for one of the game's large interfaces. A call goes to the method of the same name and
 * parameters on the object given, if it has one; else to the interface's own default; else it gives
 * back nothing (false, 0, an empty list), and says so once in the log. A plugin that only uses what
 * Titan has then runs, where one written against every method of every interface could not be met.
 */
public final class Stub implements InvocationHandler {
    private static final Set<String> SAID = ConcurrentHashMap.newKeySet();
    static final Object NONE = new Object();

    /** One that answers calls it has no method for by what they are called; {@link #NONE} for those it does not know. */
    interface Any {
        Object any(Method call, Object[] args);
    }

    private final Object target;
    private final String name;
    /** Where each call goes, worked out once for each kind of object stood in for. */
    private static final ClassValue<Map<Method, Object>> FOUND = new ClassValue<>() {
        @Override protected Map<Method, Object> computeValue(Class<?> kind) { return new ConcurrentHashMap<>(); }
    };
    private static final ClassValue<java.lang.reflect.Constructor<?>> MAKERS = new ClassValue<>() {
        @Override protected java.lang.reflect.Constructor<?> computeValue(Class<?> type) {
            try {
                InvocationHandler none = (proxy, method, args) -> null;
                return Proxy.newProxyInstance(Stub.class.getClassLoader(), new Class<?>[] {type}, none).getClass().getConstructor(InvocationHandler.class);
            } catch (NoSuchMethodException e) {
                throw new IllegalStateException(e);
            }
        }
    };
    private final Map<Method, Object> found;

    private Stub(Object target, String name) {
        this.target = target;
        this.name = name;
        this.found = FOUND.get(target.getClass());
    }

    @SuppressWarnings("unchecked")
    public static <T> T of(Class<T> type, Object target) {
        try {
            return (T) MAKERS.get(type).newInstance(new Stub(target, type.getSimpleName()));
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Titan could not stand in for " + type.getName(), e);
        }
    }

    /** What a stub was made over, or the object itself. */
    public static Object behind(Object proxy) {
        if (proxy != null && Proxy.isProxyClass(proxy.getClass()) && Proxy.getInvocationHandler(proxy) instanceof Stub stub) {
            return stub.target;
        }
        if (proxy instanceof Stub stub) {
            return stub.target;
        }
        return proxy;
    }

    /** Where a call on a stand-in goes, for the kinds of stand-in that are not made here. */
    static Stub over(Object target, String name) {
        return new Stub(target, name);
    }

    @Override
    public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
        Object own = found.get(method);
        if (own == null) {
            own = found.computeIfAbsent(method, m -> {
            try {
                Method mine = target.getClass().getMethod(m.getName(), m.getParameterTypes());
                mine.setAccessible(true);
                return mine;
            } catch (NoSuchMethodException e) {
                // One written to take anything of the kind (for types that are a plugin's own, and not here to name).
                for (Method mine : target.getClass().getMethods()) {
                    if (mine.getName().equals(m.getName()) && mine.getParameterCount() == m.getParameterCount() && mine.getDeclaringClass() != Object.class) {
                        boolean fits = true;
                        for (int i = 0; i < m.getParameterCount(); i++) {
                            fits &= mine.getParameterTypes()[i].isAssignableFrom(m.getParameterTypes()[i]);
                        }
                        if (fits) {
                            mine.setAccessible(true);
                            return mine;
                        }
                    }
                }
                return NONE;
            }
            });
        }
        if (method.getName().equals("equals") && method.getParameterCount() == 1 && args != null) {
            // (Two stand-ins are the same thing if what is behind them is.)
            return proxy == args[0] || target.equals(Subclass.behind(behind(args[0])));
        }
        if (own instanceof Method mine) {
            try {
                return mine.invoke(target, args);
            } catch (InvocationTargetException e) {
                throw e.getCause();
            }
        }
        if (target instanceof Any loose && !method.isDefault()) {
            Object got = loose.any(method, args == null ? new Object[0] : args);
            if (got != NONE) {
                return got;
            }
        }
        switch (method.getName()) {
            case "equals":
                if (method.getParameterCount() == 1) {
                    return proxy == args[0] || (args[0] != null && target.equals(behind(args[0])));
                }
                break;
            case "hashCode":
                if (method.getParameterCount() == 0) {
                    return target.hashCode();
                }
                break;
            case "toString":
                if (method.getParameterCount() == 0) {
                    return target.toString();
                }
                break;
            default:
        }
        if (method.isDefault() && Proxy.isProxyClass(proxy.getClass())) {
            return InvocationHandler.invokeDefault(proxy, method, args);
        }
        if (SAID.add(name + "." + method.getName())) {
            Host.backend.log(1, "A Java plugin used " + name + "." + method.getName() + ", which Titan does not have yet");
        }
        return nothing(method.getReturnType());
    }

    static Object nothing(Class<?> type) {
        if (type == boolean.class) return false;
        if (type == int.class) return 0;
        if (type == long.class) return 0L;
        if (type == double.class) return 0.0;
        if (type == float.class) return 0f;
        if (type == short.class) return (short) 0;
        if (type == byte.class) return (byte) 0;
        if (type == char.class) return (char) 0;
        if (type == java.util.List.class || type == java.util.Collection.class || type == Iterable.class) return Collections.emptyList();
        if (type == java.util.Set.class) return Collections.emptySet();
        if (type == java.util.Map.class) return Collections.emptyMap();
        if (type == Optional.class) return Optional.empty();
        if (type == String.class) return "";
        return null;
    }
}
