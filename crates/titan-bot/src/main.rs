//! A fake player for testing.
//!
//! Joins a server, then walks in a circle, optionally saying something. It is
//! a minimal client built on the same protocol crate as the server, useful for
//! seeing a second player in the world with only one real client, and for
//! putting load on a server.
//!
//! ```text
//! titan-bot [--host 127.0.0.1] [--port 25565] [--name Bot] [--radius 6]
//!           [--chat "hello"] [--count 1] [--idle] [--seconds N]
//!
//! `--chat "/sethome;/home"` sends several commands, two seconds apart.
//!           [--sneak] [--sprint] [--swing] [--skin 7F] [--left] [--fly 40]
//! ```
//!
//! With `--count 50` fifty bots (Bot1 to Bot50) join from one process;
//! `--idle` keeps them standing still, and `--seconds` stops after a while.
//! `--sneak`, `--sprint` and `--swing` make them do those things, so another
//! player can be seen crouching, running and swinging; `--skin` takes the
//! skin layers to show as hex (default 7F, everything) and `--left` makes
//! them left-handed.

use std::process::ExitCode;
use std::time::Duration;

use titan_protocol::packets::configuration::{
    ClientInformation, FinishConfigurationAck, KnownPacksRequest, KnownPacksResponse,
};
use titan_protocol::packets::handshake::{Handshake, Intent};
use titan_protocol::packets::login::{LoginAcknowledged, LoginStart};
use titan_protocol::packets::play::{KeepAliveResponse, PlayerInput, serverbound};
use titan_protocol::{
    FrameReader, GAME_VERSION, PROTOCOL_VERSION, Packet, Reader, WriteExt, encode_typed,
};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;

/// The writing half, which compresses once the server has asked for it.
type Writer = titan_protocol::FrameWriter<OwnedWriteHalf>;
use tokio::time::{MissedTickBehavior, interval};

// Clientbound packet IDs the bot reacts to (see `reports/packets.json`).
const LOGIN_DISCONNECT: i32 = 0x00;
const LOGIN_SUCCESS: i32 = 0x02;
const LOGIN_COMPRESSION: i32 = 0x03;
const CONFIG_DISCONNECT: i32 = 0x02;
/// A proxy moving the player to another server sends this, and expects the answer below.
const PLAY_START_CONFIGURATION: i32 = 0x79;
/// A line of chat from the server, and the server moving us.
const PLAY_SYSTEM_CHAT: i32 = 125;
const PLAY_PLAYER_POSITION: i32 = 74;
const PLAY_LEVEL_CHUNK: i32 = 47;
const ACCEPT_TELEPORTATION: i32 = 0;
const CONFIGURATION_ACKNOWLEDGED: i32 = 0x10;
const CONFIG_FINISH: i32 = 0x03;
const CONFIG_KNOWN_PACKS: i32 = 0x0F;
// Taken from the protocol crate so they follow the game version.
const PLAY_DISCONNECT: i32 = <titan_protocol::packets::play::PlayDisconnect as titan_protocol::Packet>::ID;
const PLAY_KEEP_ALIVE: i32 = <titan_protocol::packets::play::KeepAlive as titan_protocol::Packet>::ID;
const PLAY_LOGIN: i32 = <titan_protocol::packets::play::LoginPlay as titan_protocol::Packet>::ID;

#[derive(Clone)]
struct Options {
    host: String,
    port: u16,
    name: String,
    radius: f64,
    chat: Option<String>,
    count: usize,
    idle: bool,
    seconds: Option<u64>,
    sneak: bool,
    sprint: bool,
    swing: bool,
    skin: u8,
    left: bool,
    /// Blocks a second to fly east at, counting the chunks that arrive too late.
    fly: Option<f64>,
}

fn parse_args() -> Result<Options, String> {
    let mut o = Options {
        host: "127.0.0.1".into(),
        port: 25565,
        name: "Bot".into(),
        radius: 6.0,
        chat: None,
        count: 1,
        idle: false,
        seconds: None,
        sneak: false,
        sprint: false,
        swing: false,
        skin: 0x7F,
        left: false,
        fly: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--host" => o.host = value()?,
            "--port" => o.port = value()?.parse().map_err(|_| "bad --port")?,
            "--name" => o.name = value()?,
            "--radius" => o.radius = value()?.parse().map_err(|_| "bad --radius")?,
            "--chat" => o.chat = Some(value()?),
            "--count" => o.count = value()?.parse().ok().filter(|n| *n >= 1).ok_or("bad --count")?,
            "--seconds" => o.seconds = Some(value()?.parse().map_err(|_| "bad --seconds")?),
            "--idle" => o.idle = true,
            "--sneak" => o.sneak = true,
            "--sprint" => o.sprint = true,
            "--swing" => o.swing = true,
            "--left" => o.left = true,
            "--fly" => o.fly = Some(value()?.parse().map_err(|_| "bad --fly")?),
            "--skin" => {
                let digits = value()?;
                let digits = digits.trim_start_matches("0x");
                o.skin = u8::from_str_radix(digits, 16).map_err(|_| "bad --skin (hex, like 7F)")?;
            }
            "--help" | "-h" => {
                return Err("usage: titan-bot [--host H] [--port P] [--name N] [--radius R] [--chat TEXT] [--count N] [--idle] [--seconds S] [--sneak] [--sprint] [--swing] [--skin HEX] [--left] [--fly BLOCKS_A_SECOND]".into());
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(o)
}

/// Keeps every packet the server sends, one a line (the state it came in, its number and
/// its body), in the file `TITAN_BOT_RECORD` names: for reading back with the game's own code.
fn record(state: char, packet: &titan_protocol::RawPacket) {
    use std::io::Write;
    static FILE: std::sync::OnceLock<Option<std::sync::Mutex<std::io::BufWriter<std::fs::File>>>> = std::sync::OnceLock::new();
    let file = FILE.get_or_init(|| std::env::var_os("TITAN_BOT_RECORD").and_then(|path| std::fs::File::create(path).ok()).map(|f| std::sync::Mutex::new(std::io::BufWriter::new(f))));
    if let Some(file) = file {
        let mut out = file.lock().unwrap_or_else(|e| e.into_inner());
        let body: String = packet.body.iter().map(|b| format!("{b:02x}")).collect();
        let _ = writeln!(out, "{state} {} {body}", packet.id);
        let _ = out.flush();
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let options = match parse_args() {
        Ok(o) => o,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };

    let (joined_tx, mut joined_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let started = std::time::Instant::now();
    let mut bots = Vec::new();
    for i in 1..=options.count {
        let mut bot = options.clone();
        if options.count > 1 {
            bot.name = format!("{}{i}", options.name);
            // Spread the walkers out so they do not all follow the same circle.
            bot.radius = options.radius + (i % 9) as f64;
        }
        let joined = joined_tx.clone();
        let name = bot.name.clone();
        bots.push(tokio::spawn(async move {
            if let Err(err) = run(bot, joined).await {
                eprintln!("{name} stopped: {err}");
            }
        }));
    }
    drop(joined_tx);

    // Report once everyone is in (or has failed trying).
    let mut joined = 0;
    while joined < options.count {
        tokio::select! {
            Some(()) = joined_rx.recv() => joined += 1,
            () = wait_for_all(&bots) => break,
        }
    }
    if options.count > 1 {
        println!("{joined} of {} bots joined in {:?}", options.count, started.elapsed());
    }

    // Stay until asked to stop, or until the time is up, or every bot has gone.
    let limit = async {
        match options.seconds {
            Some(seconds) => tokio::time::sleep(Duration::from_secs(seconds)).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        () = limit => {}
        _ = tokio::signal::ctrl_c() => {}
        () = wait_for_all(&bots) => {}
    }
    for bot in &bots {
        bot.abort();
    }
    if joined == 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Resolves once every bot task has finished.
async fn wait_for_all(bots: &[tokio::task::JoinHandle<()>]) {
    while bots.iter().any(|b| !b.is_finished()) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

type Error = Box<dyn std::error::Error + Send + Sync>;

async fn send<P: Packet + titan_protocol::Encode>(w: &mut Writer, p: &P) -> Result<(), Error> {
    let mut out = Vec::new();
    encode_typed(&mut out, p)?;
    tokio::io::AsyncWriteExt::write_all(w, &out).await?;
    tokio::io::AsyncWriteExt::flush(w).await?;
    Ok(())
}

async fn send_raw(w: &mut Writer, id: i32, body: &[u8]) -> Result<(), Error> {
    let mut out = Vec::new();
    titan_protocol::encode_frame(&mut out, id, body)?;
    tokio::io::AsyncWriteExt::write_all(w, &out).await?;
    tokio::io::AsyncWriteExt::flush(w).await?;
    Ok(())
}

async fn run(o: Options, joined: tokio::sync::mpsc::UnboundedSender<()>) -> Result<(), Error> {
    let stream = TcpStream::connect((o.host.as_str(), o.port)).await?;
    stream.set_nodelay(true)?;
    let (read, w) = stream.into_split();
    let mut w = Writer::new(w);
    let mut r = FrameReader::new(read);

    // Handshake and login.
    send(
        &mut w,
        &Handshake {
            protocol_version: PROTOCOL_VERSION,
            server_address: o.host.clone(),
            server_port: o.port,
            intent: Intent::Login,
        },
    )
    .await?;
    send(&mut w, &LoginStart { name: o.name.clone(), uuid: uuid::Uuid::nil() }).await?;
    // A server (or a proxy) that compresses says so before letting the player in;
    // it starts once login has been acknowledged.
    let mut threshold = None;
    loop {
        let packet = r.next_packet().await?;
        record('L', &packet);
        match packet.id {
            LOGIN_SUCCESS => {
                if packet.body.last().is_none_or(|options| options & 2 == 0) {
                    threshold = None;
                }
                break;
            }
            LOGIN_COMPRESSION => threshold = Some(Reader::new(&packet.body).read_varint()?),
            LOGIN_DISCONNECT => {
                let reason = Reader::new(&packet.body).read_string(262_144)?;
                return Err(format!("login refused: {reason}").into());
            }
            _ => {}
        }
    }
    send(&mut w, &LoginAcknowledged).await?;
    if let Some(threshold) = threshold {
        w.enable(threshold);
        r.enable_compression(threshold);
    }
    send(
        &mut w,
        &ClientInformation {
            language: "en_us".into(),
            view_distance: 8,
            chat_visibility: 0,
            chat_colors: true,
            skin_parts: o.skin,
            main_hand: i32::from(!o.left),
            text_filtering: false,
            allow_listing: true,
            particles: 0,
        },
    )
    .await?;

    let mut worlds = 0;
    // A proxy moving the player to another server sends them back to configuration from play.
    'configuration: loop {
        // Configuration: accept the server's data packs, then finish.
        loop {
            let packet = r.next_packet().await?;
            record('C', &packet);
            match packet.id {
                CONFIG_KNOWN_PACKS => {
                    let request: KnownPacksRequest = packet.decode()?;
                    send(&mut w, &KnownPacksResponse { packs: request.packs }).await?;
                }
                CONFIG_FINISH => break,
                CONFIG_DISCONNECT => {
                    println!("{} was disconnected while joining", o.name);
                    return Ok(());
                }
                _ => {}
            }
        }
        send(&mut w, &FinishConfigurationAck).await?;
        if o.count == 1 && worlds == 0 {
            println!("{} connected to {}:{} (Minecraft {GAME_VERSION})", o.name, o.host, o.port);
        }

        // Play: answer keep-alives and walk in a circle at 20 steps per second.
        let mut ticker = interval(Duration::from_millis(50));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let (centre_x, centre_z, y) = (0.5, 0.5, -60.0);
        let (mut angle, mut steps) = (0.0f64, 0u32);
        // How far out from the centre it has walked: it walks out to its circle first, since
        // the server puts back a player who goes too far in one move.
        let mut out = 0.0f64;
        // For `--fly`: the chunks that have come, how far it has flown, and how often the
        // chunk it was in, or one of those next to it, had not come yet.
        let mut here: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
        let (mut flown, mut ticks, mut in_nothing, mut near_nothing, mut worst) = (0.0f64, 0u32, 0u32, 0u32, 0u32);
        let (mut from, mut put_back) = ((centre_x, 200.0, centre_z), 0u32);
        let mut chatted = o.chat.is_none();
        let mut in_world = false;
        // For reading back what the server sends when things are opened: the blocks named in
        // the file `TITAN_BOT_USE` (a line each, `x y z`; `dig x y z` to hit one instead, and
        // `hold 0 0 n` to take hotbar slot n in hand, `item yaw pitch 0` to use what is in hand
        // looking that way, `strike 0 0 0` to hit the entity that appeared last,
        // `write x y z` to write on a sign, `move x y z` to stand in the
        // middle of a block, `air x y z` to hang there) are used one after another, and with
        // `TITAN_BOT_INTERACT` set every entity that appears is used once as well. Whatever
        // opens is closed before the next.
        let mut to_do: std::collections::VecDeque<Result<(char, i32, i32, i32), i32>> = std::env::var_os("TITAN_BOT_USE")
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| text.lines().filter_map(|l| { let what = l.trim().chars().next().filter(|c| c.is_alphabetic()).unwrap_or('u'); let mut n = l.split_whitespace().filter_map(|w| w.parse().ok()); Some(Ok((what, n.next()?, n.next()?, n.next()?))) }).collect())
            .unwrap_or_default();
        let interacts = std::env::var_os("TITAN_BOT_INTERACT").is_some();
        let mut open: Option<i32> = None;
        let mut last_seen = 0;

        loop {
            tokio::select! {
                packet = r.next_packet() => {
                    let packet = packet?;
                    record('P', &packet);
                    if packet.id == 1 {
                        if let Ok(id) = Reader::new(&packet.body).read_varint() {
                            last_seen = id;
                            if interacts {
                                to_do.push_back(Err(id));
                            }
                        }
                    }
                    if packet.id == 0x10 && std::env::var_os("TITAN_BOT_SUGGEST").is_some() {
                        let mut r = Reader::new(&packet.body);
                        let (asked, start, length, count) = (r.read_varint()?, r.read_varint()?, r.read_varint()?, r.read_varint()?);
                        let mut words = Vec::new();
                        for _ in 0..count {
                            words.push(r.read_string(32767)?);
                            if r.read_bool()? {
                                break;
                            }
                        }
                        println!("{} was offered (asked {asked}, from {start} for {length}): {}", o.name, words.join(", "));
                    }
                    if packet.id == 61 {
                        open = Reader::new(&packet.body).read_varint().ok();
                        // `TITAN_BOT_CLICK` (slots with commas between) has each of them left-clicked in whatever window opens.
                        if let (Some(window), Some(slots)) = (open, std::env::var("TITAN_BOT_CLICK").ok()) {
                            for place in slots.split(',').filter_map(|w| w.trim().parse::<i16>().ok()) {
                                let mut click = Vec::new();
                                click.write_varint(window);
                                click.write_varint(0); // the state the window is in
                                click.extend_from_slice(&place.to_be_bytes());
                                click.push(0); // the left button
                                click.write_varint(0); // an ordinary click
                                click.write_varint(0); // no slots said to have changed
                                click.push(0); // nothing on the cursor
                                send_raw(&mut w, 0x12, &click).await?;
                            }
                        }
                    }
                    match packet.id {
                        PLAY_START_CONFIGURATION => {
                            send_raw(&mut w, CONFIGURATION_ACKNOWLEDGED, &[]).await?;
                            continue 'configuration;
                        }
                        PLAY_LOGIN => {
                            worlds += 1;
                            if o.count == 1 {
                                println!("{} entered world {worlds}", o.name);
                            }
                            in_world = true;
                            let _ = joined.send(());
                            // The first field of the join packet is our entity ID.
                            let entity = Reader::new(&packet.body).read_i32()?;
                            if o.sneak {
                                send_raw(&mut w, serverbound::PLAYER_INPUT, &[PlayerInput::SHIFT]).await?;
                            }
                            if o.sprint {
                                let mut command = Vec::new();
                                command.write_varint(entity);
                                command.write_varint(1); // start sprinting
                                command.write_varint(0);
                                send_raw(&mut w, serverbound::PLAYER_COMMAND, &command).await?;
                            }
                        }
                        PLAY_KEEP_ALIVE => {
                            let id = Reader::new(&packet.body).read_i64()?;
                            send(&mut w, &KeepAliveResponse { id }).await?;
                        }
                        PLAY_SYSTEM_CHAT if o.count == 1 => {
                            // The words in the text component, colour codes and all, without the tag bytes.
                            let words: String = String::from_utf8_lossy(&packet.body).chars().filter(|c| !c.is_control() && *c != '\u{fffd}').collect();
                            println!("{} got: {}", o.name, words.trim());
                        }
                        PLAY_PLAYER_POSITION => {
                            let mut r = Reader::new(&packet.body);
                            let id = r.read_varint()?;
                            let (x, y, z) = (r.read_f64()?, r.read_f64()?, r.read_f64()?);
                            if o.fly.is_some() {
                                // It flies on from wherever the server has it.
                                (from, flown, put_back) = ((x, y, z), 0.0, put_back + 1);
                            } else if o.count == 1 {
                                println!("{} was moved to {x:.1} {y:.1} {z:.1}", o.name);
                            }
                            let mut body = Vec::new();
                            body.write_varint(id);
                            send_raw(&mut w, ACCEPT_TELEPORTATION, &body).await?;
                        }
                        PLAY_LEVEL_CHUNK => {
                            let mut r = Reader::new(&packet.body);
                            here.insert((r.read_i32()?, r.read_i32()?));
                        }
                        PLAY_DISCONNECT => {
                            println!("kicked from the server");
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                _ = ticker.tick(), if in_world => {
                    steps += 1;
                    if steps > 300 && steps % 12 == 0 {
                        if let Some(window) = open.take() {
                            let mut body = Vec::new();
                            body.write_varint(window);
                            send_raw(&mut w, serverbound::CONTAINER_CLOSE, &body).await?;
                        } else if let Some(next) = to_do.pop_front() {
                            let mut body = Vec::new();
                            match next {
                                Ok(('h', _, _, slot)) => {
                                    body.extend_from_slice(&(slot as i16).to_be_bytes());
                                    send_raw(&mut w, serverbound::SET_CARRIED_ITEM, &body).await?;
                                }
                                Ok(('i', yaw, pitch, _)) => {
                                    body.write_varint(0);
                                    body.write_varint(steps as i32);
                                    body.write_f32(yaw as f32);
                                    body.write_f32(pitch as f32);
                                    send_raw(&mut w, serverbound::USE_ITEM, &body).await?;
                                }
                                Ok((how @ ('m' | 'a'), x, y, z)) => {
                                    for part in [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5] {
                                        body.write_f64(part);
                                    }
                                    body.write_u8(u8::from(how == 'm')); // on the ground
                                    send_raw(&mut w, serverbound::MOVE_PLAYER_POS, &body).await?;
                                }
                                Ok(('w', x, y, z)) => {
                                    body.write_i64(titan_protocol::packets::play::pack_position(x, y, z));
                                    for line in ["hello", "there", "", "end"] {
                                        body.write_string(line);
                                    }
                                    body.write_bool(true);
                                    send_raw(&mut w, serverbound::SIGN_UPDATE, &body).await?;
                                }
                                Ok(('s', ..)) => {
                                    body.write_varint(last_seen);
                                    send_raw(&mut w, serverbound::ATTACK, &body).await?;
                                }
                                Ok(('d', x, y, z)) => {
                                    body.write_varint(0); // starts to break it (in creative mode, breaks it)
                                    body.write_i64(titan_protocol::packets::play::pack_position(x, y, z));
                                    body.write_u8(1); // from above
                                    body.write_varint(steps as i32);
                                    send_raw(&mut w, serverbound::PLAYER_ACTION, &body).await?;
                                }
                                Ok((_, x, y, z)) => {
                                    body.write_varint(0);
                                    body.write_i64(titan_protocol::packets::play::pack_position(x, y, z));
                                    body.write_varint(1);
                                    for part in [0.5f32, 1.0, 0.5] {
                                        body.write_f32(part);
                                    }
                                    body.write_bool(false);
                                    body.write_bool(false);
                                    body.write_varint(steps as i32);
                                    send_raw(&mut w, serverbound::USE_ITEM_ON, &body).await?;
                                }
                                Err(entity) => {
                                    body.write_varint(entity);
                                    body.write_varint(0);
                                    body.write_u8(0);
                                    send_raw(&mut w, serverbound::INTERACT, &body).await?;
                                }
                            }
                        }
                    }
                    if o.swing && steps % 20 == 0 {
                        send_raw(&mut w, serverbound::PUNCH, &[]).await?;
                    }
                    // `TITAN_BOT_SUGGEST` (a line as it stands while typing) asks once what may be typed next.
                    if steps == 50 {
                        if let Ok(typed) = std::env::var("TITAN_BOT_SUGGEST") {
                            let mut body = Vec::new();
                            body.write_varint(7);
                            body.write_string(&typed);
                            send_raw(&mut w, 0x0F, &body).await?;
                        }
                    }
                    // Commands, one every two seconds (several may be given, split by `;`).
                    if let Some(line) = o.chat.as_deref().filter(|c| c.starts_with('/') && c.contains(';')) {
                        chatted = true;
                        let index = steps.checked_sub(60).filter(|s| s % 40 == 0).map(|s| (s / 40) as usize);
                        if let Some(command) = index.and_then(|i| line.split(';').nth(i)) {
                            let mut body = Vec::new();
                            let command = command.trim();
                            match command.strip_prefix('/') {
                                // (Only the slash that makes it a command: some plugins' commands begin with one of their own.)
                                Some(command) => {
                                    body.write_string(command);
                                    send_raw(&mut w, serverbound::CHAT_COMMAND, &body).await?;
                                }
                                // Without one it is said in chat, unsigned.
                                None => {
                                    body.write_string(command);
                                    body.write_i64(0);
                                    body.write_i64(0);
                                    body.write_bool(false);
                                    body.write_varint(0);
                                    body.write_bytes(&[0, 0, 0]);
                                    body.write_u8(0);
                                    send_raw(&mut w, serverbound::CHAT, &body).await?;
                                }
                            }
                        }
                    }
                    if o.idle {
                        if !chatted && steps == 60 && o.chat.as_deref().is_some_and(|c| c.starts_with('/')) {
                            chatted = true;
                            let mut body = Vec::new();
                            body.write_string(o.chat.as_deref().unwrap_or_default().trim_start_matches('/'));
                            send_raw(&mut w, serverbound::CHAT_COMMAND, &body).await?;
                        }
                        continue;
                    }
                    if let Some(speed) = o.fly {
                        // Up above the land first, then straight east, as a player flying in creative mode does.
                        if from.1 < 200.0 {
                            from.1 += 2.0;
                        } else {
                            flown += speed / 20.0;
                        }
                        let (x, y, z) = (from.0 + flown, from.1, from.2);
                        let mut body = Vec::new();
                        body.write_f64(x);
                        body.write_f64(y);
                        body.write_f64(z);
                        body.write_f32(-90.0);
                        body.write_f32(0.0);
                        body.write_u8(0);
                        send_raw(&mut w, serverbound::MOVE_PLAYER_POS_ROT, &body).await?;
                        let chunk = ((x / 16.0).floor() as i32, (z / 16.0).floor() as i32);
                        ticks += 1;
                        in_nothing += u32::from(!here.contains(&chunk));
                        let missing = (-2..=2).flat_map(|dx| (-2..=2).map(move |dz| (chunk.0 + dx, chunk.1 + dz))).filter(|c| !here.contains(c)).count() as u32;
                        near_nothing += u32::from(missing > 0);
                        worst = worst.max(missing);
                        if ticks % 100 == 0 {
                            println!("{} flew {flown:.0} blocks: in a chunk that had not come {in_nothing} ticks of {ticks}, something within 2 chunks missing {near_nothing} ticks, at worst {worst} of 25 missing, {} chunks had, put back {put_back} times", o.name, here.len());
                        }
                        continue;
                    }
                    let (x, z) = if out < o.radius {
                        out = (out + 0.5).min(o.radius);
                        (centre_x + out, centre_z)
                    } else {
                        angle += 0.05;
                        (centre_x + o.radius * angle.cos(), centre_z + o.radius * angle.sin())
                    };
                    // Face the direction of travel; yaw 0 looks along +Z, 90 along -X.
                    let (dx, dz) = (-angle.sin(), angle.cos());
                    let yaw = (-dx.atan2(dz)).to_degrees() as f32;
                    let mut body = Vec::new();
                    body.write_f64(x);
                    body.write_f64(y);
                    body.write_f64(z);
                    body.write_f32(yaw);
                    body.write_f32(0.0);
                    body.write_u8(1); // on ground
                    send_raw(&mut w, serverbound::MOVE_PLAYER_POS_ROT, &body).await?;

                    if !chatted && steps == 60 && o.chat.as_deref().is_some_and(|c| c.starts_with('/')) {
                        // A command: what was typed, without the slash.
                        chatted = true;
                        let mut command = Vec::new();
                        command.write_string(o.chat.as_deref().unwrap_or_default().trim_start_matches('/'));
                        send_raw(&mut w, serverbound::CHAT_COMMAND, &command).await?;
                    }
                    if !chatted && steps == 60 {
                        chatted = true;
                        let mut chat = Vec::new();
                        chat.write_string(o.chat.as_deref().unwrap_or_default());
                        chat.write_i64(0); // timestamp
                        chat.write_i64(0); // salt
                        chat.write_bool(false); // unsigned
                        chat.write_varint(0); // last seen messages
                        chat.write_bytes(&[0, 0, 0]);
                        chat.write_u8(0);
                        send_raw(&mut w, serverbound::CHAT, &chat).await?;
                    }
                }
            }
        }
    }
}
