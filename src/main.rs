#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    app_lib::configure_linux_runtime_env();

    app_lib::run();
}
