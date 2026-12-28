fn main() {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    gw_play::opening_page();
    if let Err(e) = gw_play::run() {
        eprintln!("Gamewright: {e:#}");
        std::process::exit(1);
    }
}
