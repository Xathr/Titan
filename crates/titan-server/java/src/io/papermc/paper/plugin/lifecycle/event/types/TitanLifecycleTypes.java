package io.papermc.paper.plugin.lifecycle.event.types;

import io.papermc.paper.plugin.lifecycle.event.LifecycleEvent;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventOwner;
import titan.bridge.Lifecycle;

/**
 * Hands the API the kinds of thing plugins may ask to be told of. The API keeps the interface
 * this fills to its own package, so this one class has to live there; all it does is pass on
 * to {@link Lifecycle}.
 */
public final class TitanLifecycleTypes implements LifecycleEventTypeProvider {
    @Override
    @SuppressWarnings("unchecked")
    public <O extends LifecycleEventOwner, E extends LifecycleEvent> LifecycleEventType.Monitorable<O, E> monitor(String name, Class<? extends O> owner) {
        return (LifecycleEventType.Monitorable<O, E>) Lifecycle.type(name, false);
    }

    @Override
    @SuppressWarnings("unchecked")
    public <O extends LifecycleEventOwner, E extends LifecycleEvent> LifecycleEventType.Prioritizable<O, E> prioritized(String name, Class<? extends O> owner) {
        return (LifecycleEventType.Prioritizable<O, E>) Lifecycle.type(name, true);
    }

    @Override
    public TagEventTypeProvider tagProvider() {
        return Lifecycle.tags();
    }
}
