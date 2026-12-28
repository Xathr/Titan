package titan.bridge;

import org.apache.logging.log4j.Level;
import org.apache.logging.log4j.core.LogEvent;
import org.apache.logging.log4j.core.LoggerContext;
import org.apache.logging.log4j.core.appender.AbstractAppender;
import org.apache.logging.log4j.core.config.AbstractConfiguration;
import org.apache.logging.log4j.core.config.Configuration;
import org.apache.logging.log4j.core.config.ConfigurationFactory;
import org.apache.logging.log4j.core.config.ConfigurationSource;
import org.apache.logging.log4j.core.config.Property;

/** How Log4j is set up, for plugins that log through it: what they say goes to the server's log. */
public final class Log4j extends ConfigurationFactory {
    @Override protected String[] getSupportedTypes() { return new String[] {"*"}; }

    @Override public Configuration getConfiguration(LoggerContext context, ConfigurationSource source) { return new Setup(context); }

    @Override public Configuration getConfiguration(LoggerContext context, String name, java.net.URI place) { return new Setup(context); }

    @Override public Configuration getConfiguration(LoggerContext context, String name, java.net.URI place, ClassLoader loader) { return new Setup(context); }

    private static final class Setup extends AbstractConfiguration {
        Setup(LoggerContext context) { super(context, ConfigurationSource.NULL_SOURCE); }

        @Override protected void doConfigure() {
            Lines lines = new Lines();
            lines.start();
            addAppender(lines);
            getRootLogger().setLevel(Level.INFO);
            getRootLogger().addAppender(lines, null, null);
        }
    }

    private static final class Lines extends AbstractAppender {
        Lines() { super("Titan", null, null, true, Property.EMPTY_ARRAY); }

        @Override public void append(LogEvent event) {
            Level level = event.getLevel();
            String from = event.getLoggerName() == null || event.getLoggerName().isEmpty() ? "" : "[" + event.getLoggerName().substring(event.getLoggerName().lastIndexOf('.') + 1) + "] ";
            Throwable thrown = event.getThrown();
            Host.backend.log(level.isMoreSpecificThan(Level.ERROR) ? 2 : level.isMoreSpecificThan(Level.WARN) ? 1 : 0, from + event.getMessage().getFormattedMessage() + (thrown == null ? "" : ": " + thrown + Host.trace(thrown)));
        }
    }
}
