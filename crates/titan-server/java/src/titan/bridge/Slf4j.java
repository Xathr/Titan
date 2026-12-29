package titan.bridge;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import org.slf4j.ILoggerFactory;
import org.slf4j.IMarkerFactory;
import org.slf4j.Logger;
import org.slf4j.Marker;
import org.slf4j.event.Level;
import org.slf4j.helpers.BasicMarkerFactory;
import org.slf4j.helpers.LegacyAbstractLogger;
import org.slf4j.helpers.MessageFormatter;
import org.slf4j.helpers.NOPMDCAdapter;
import org.slf4j.spi.MDCAdapter;
import org.slf4j.spi.SLF4JServiceProvider;

/**
 * Where what plugins log through SLF4J goes: Titan's own log, under the logger's name.
 * Without it such lines go nowhere at all.
 */
public final class Slf4j implements SLF4JServiceProvider {
    private final Map<String, Logger> loggers = new ConcurrentHashMap<>();
    private final IMarkerFactory markers = new BasicMarkerFactory();
    private final MDCAdapter context = new NOPMDCAdapter();

    @Override public ILoggerFactory getLoggerFactory() { return name -> loggers.computeIfAbsent(name, Line::new); }
    @Override public IMarkerFactory getMarkerFactory() { return markers; }
    @Override public MDCAdapter getMDCAdapter() { return context; }
    @Override public String getRequestedApiVersion() { return "2.0.99"; }
    @Override public void initialize() { }

    private static final class Line extends LegacyAbstractLogger {
        private static final long serialVersionUID = 1L;
        private final String shown;

        Line(String name) {
            this.name = name;
            // (A class's name is shown without its package.)
            this.shown = name.substring(name.lastIndexOf('.') + 1);
        }

        @Override public boolean isTraceEnabled() { return false; }
        @Override public boolean isDebugEnabled() { return false; }
        @Override public boolean isInfoEnabled() { return true; }
        @Override public boolean isWarnEnabled() { return true; }
        @Override public boolean isErrorEnabled() { return true; }
        @Override protected String getFullyQualifiedCallerName() { return null; }

        @Override
        protected void handleNormalizedLoggingCall(Level level, Marker marker, String message, Object[] arguments, Throwable thrown) {
            if (Host.backend == null) {
                return;
            }
            String text = "[" + shown + "] " + MessageFormatter.basicArrayFormat(message, arguments);
            if (thrown != null) {
                text = text + ": " + thrown + Host.trace(thrown);
            }
            Host.backend.log(level == Level.ERROR ? 2 : level == Level.WARN ? 1 : 0, text);
        }
    }
}
