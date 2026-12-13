#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().skip(1).eq(["--refresh-prices"]) {
        if agent_usage_windows_lib::refresh_price_channel().is_err() {
            eprintln!("price_refresh_failed");
            std::process::exit(1);
        }
        return;
    }
    let active = std::env::args().skip(1).eq(["--active-price-check"]);
    if active || std::env::args().skip(1).eq(["--price-check"]) {
        if agent_usage_windows_lib::check_price(active).is_err() {
            std::process::exit(1);
        }
        return;
    }
    agent_usage_windows_lib::run()
}
