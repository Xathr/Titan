package titan.bridge;

final class MoreB {
    private MoreB() { }

    static void register() {
        More.on("swing",
                "com.destroystokyo.paper.event.player.PlayerAttackEntityCooldownResetEvent");
        More.on("pick_entity",
                "com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent");
        More.on("client_loaded",
                "com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent",
                "com.destroystokyo.paper.event.player.PlayerHandshakeEvent",
                "com.destroystokyo.paper.event.profile.FillProfileEvent",
                "com.destroystokyo.paper.event.profile.LookupProfileEvent",
                "com.destroystokyo.paper.event.profile.PreFillProfileEvent",
                "com.destroystokyo.paper.event.profile.PreLookupProfileEvent");
        More.on("whitelist",
                "com.destroystokyo.paper.event.profile.ProfileWhitelistVerifyEvent",
                "io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent");
        More.on("client_settings",
                "io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent",
                "io.papermc.paper.event.connection.configuration.PlayerCodeOfConductSendEvent",
                "io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent",
                "io.papermc.paper.event.connection.configuration.PlayerConnectionReconfigureEvent");
        More.on("remote_command",
                "com.destroystokyo.paper.event.server.GS4QueryEvent");
        More.on("tick",
                "com.destroystokyo.paper.event.server.ServerExceptionEvent");
        More.on("block_change",
                "io.papermc.paper.event.block.BlockBreakProgressUpdateEvent",
                "io.papermc.paper.event.block.DragonEggFormEvent",
                "io.papermc.paper.event.block.TargetHitEvent",
                "io.papermc.paper.event.block.VaultChangeStateEvent");
        More.on("window_open",
                "io.papermc.paper.event.block.BlockLockCheckEvent");
        More.on("note",
                "io.papermc.paper.event.block.JukeboxPlaylistAdvanceEvent");
        More.on("target",
                "io.papermc.paper.event.entity.ElderGuardianAppearanceEvent",
                "io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent",
                "io.papermc.paper.event.entity.EntityAttemptSpinAttackEvent");
    }
}
