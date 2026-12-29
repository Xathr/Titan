//! The server's functions, as WebAssembly imports from the `titan` module.

#[link(wasm_import_module = "titan")]
unsafe extern "C" {
    pub fn log(text: *const u8, len: usize);
    pub fn broadcast(text: *const u8, len: usize);
    pub fn send_message(player: *const u8, player_len: usize, text: *const u8, len: usize);
    pub fn run_command(line: *const u8, len: usize);
    pub fn kick(player: *const u8, player_len: usize, reason: *const u8, len: usize);
    pub fn set_block(x: i32, y: i32, z: i32, state: *const u8, len: usize);
    pub fn register_command(name: *const u8, name_len: usize, help: *const u8, help_len: usize, op_only: i32);
    pub fn player_count() -> i32;
    pub fn online_players(out: *mut u8, capacity: usize) -> i32;
    pub fn teleport(player: *const u8, player_len: usize, x: f64, y: f64, z: f64);
    pub fn set_game_mode(player: *const u8, player_len: usize, mode: i32);
    pub fn give_item(player: *const u8, player_len: usize, item: *const u8, item_len: usize, count: i32);
    pub fn send_action_bar(player: *const u8, player_len: usize, text: *const u8, len: usize);
    pub fn get_player_position(player: *const u8, player_len: usize, out: *mut f64) -> i32;
    pub fn get_block(x: i32, y: i32, z: i32, out: *mut u8, capacity: usize) -> i32;
    pub fn is_op(player: *const u8, player_len: usize) -> i32;
    pub fn world_time() -> i64;
    pub fn storage_get(key: *const u8, key_len: usize, out: *mut u8, capacity: usize) -> i32;
    pub fn storage_set(key: *const u8, key_len: usize, value: *const u8, value_len: usize);
    pub fn storage_remove(key: *const u8, key_len: usize);
    pub fn schedule(id: i32, delay: i32, period: i32);
    pub fn cancel_timer(id: i32);
    pub fn get_player_dimension(player: *const u8, player_len: usize, out: *mut u8, capacity: usize) -> i32;
    pub fn get_player_uuid(player: *const u8, player_len: usize, out: *mut u8, capacity: usize) -> i32;
    pub fn get_player_rotation(player: *const u8, player_len: usize, out: *mut f32) -> i32;
    pub fn get_game_mode(player: *const u8, player_len: usize) -> i32;
    pub fn get_player_health(player: *const u8, player_len: usize) -> f32;
    pub fn get_player_food(player: *const u8, player_len: usize) -> i32;
    pub fn now_millis() -> i64;
    pub fn random() -> i64;
    pub fn read_config(out: *mut u8, capacity: usize) -> i32;
    pub fn write_default_config(text: *const u8, len: usize);
    pub fn spawn_entity(kind: *const u8, kind_len: usize, x: f64, y: f64, z: f64) -> i32;
    pub fn remove_entity(id: i32);
    pub fn nearby_entities(x: f64, y: f64, z: f64, reach: f64, out: *mut u8, capacity: usize) -> i32;
    pub fn get_inventory(player: *const u8, player_len: usize, out: *mut u8, capacity: usize) -> i32;
    pub fn set_inventory_slot(player: *const u8, player_len: usize, slot: i32, item: *const u8, item_len: usize, count: i32);
    pub fn bossbar_set(id: *const u8, id_len: usize, title: *const u8, title_len: usize, progress: f32, color: i32, style: i32, players: *const u8, players_len: usize);
    pub fn bossbar_remove(id: *const u8, id_len: usize);
    pub fn scoreboard_set(objective: *const u8, objective_len: usize, holder: *const u8, holder_len: usize, score: i32) -> i32;
    pub fn scoreboard_get(objective: *const u8, objective_len: usize, holder: *const u8, holder_len: usize) -> i32;
    pub fn teleport_dimension(player: *const u8, player_len: usize, dimension: *const u8, dimension_len: usize, x: f64, y: f64, z: f64) -> i32;
    pub fn play_sound(player: *const u8, player_len: usize, sound: *const u8, sound_len: usize, volume: f32, pitch: f32);
    pub fn show_title(player: *const u8, player_len: usize, title: *const u8, title_len: usize, subtitle: *const u8, subtitle_len: usize, fade_in: i32, stay: i32, fade_out: i32);
    pub fn spawn_particle(name: *const u8, name_len: usize, x: f64, y: f64, z: f64, count: i32);
    pub fn tcp_connect(host: *const u8, host_len: usize, port: i32) -> i32;
    pub fn tcp_listen(port: i32) -> i32;
    pub fn udp_bind(port: i32) -> i32;
    pub fn socket_send(handle: i32, data: *const u8, len: usize) -> i32;
    pub fn udp_send(handle: i32, address: *const u8, address_len: usize, data: *const u8, len: usize) -> i32;
    pub fn socket_close(handle: i32);
    pub fn http_request(method: *const u8, method_len: usize, url: *const u8, url_len: usize, headers: *const u8, headers_len: usize, body: *const u8, body_len: usize) -> i32;
    pub fn listen(name: *const u8, len: usize) -> i32;
    pub fn answer(text: *const u8, len: usize);
    pub fn ask(what: *const u8, what_len: usize, a: *const u8, a_len: usize, b: *const u8, b_len: usize) -> i32;
    pub fn take_answer(out: *mut u8, capacity: usize) -> i32;
    // Titan Proxy's own.
    pub fn send_to_server(player: *const u8, player_len: usize, server: *const u8, server_len: usize);
    pub fn get_player_server(player: *const u8, player_len: usize, out: *mut u8, capacity: usize) -> i32;
    pub fn server_names(out: *mut u8, capacity: usize) -> i32;
    pub fn server_player_count(server: *const u8, server_len: usize) -> i32;
}
