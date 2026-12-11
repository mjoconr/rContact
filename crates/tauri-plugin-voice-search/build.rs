// The plugin has no JS-facing commands of its own: the app wraps it in its own
// `voice_search_*` commands. `ios_path` makes the iOS build compile and link the
// Swift package in `ios/` (desktop builds skip it entirely).
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).ios_path("ios").build();
}
