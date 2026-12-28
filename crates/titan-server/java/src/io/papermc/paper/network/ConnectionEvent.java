package io.papermc.paper.network;

/** What a connection's handlers are told as compression is turned on or off. */
public enum ConnectionEvent {
    COMPRESSION_THRESHOLD_SET,
    COMPRESSION_DISABLED
}
