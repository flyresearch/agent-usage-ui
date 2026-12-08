#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().skip(1).eq(["--price-check"]) {
        if agent_usage_windows_lib::check_price().is_err() {
            std::process::exit(1);
        }
        return;
    }
    agent_usage_windows_lib::run()
}
