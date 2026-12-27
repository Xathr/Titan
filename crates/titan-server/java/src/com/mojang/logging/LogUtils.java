package com.mojang.logging;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Some plugins get their logger the way the game's own code does, through a class of this
 * name that is the game's and not the API's. Titan has no game code, so this stands where
 * that class would be and does the one thing plugins ask of it: a logger named after
 * whoever asks.
 */
public final class LogUtils {
    private LogUtils() { }

    public static Logger getLogger() {
        Class<?> asker = StackWalker.getInstance(StackWalker.Option.RETAIN_CLASS_REFERENCE).getCallerClass();
        return LoggerFactory.getLogger(asker);
    }
}
