#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod artwork_accent;
mod config_notice;
mod i18n;
mod platform;
mod render;
mod settings_view;
mod sources;

fn main() -> windows::core::Result<()> {
    platform::crash_log::install();
    app::run()
}
