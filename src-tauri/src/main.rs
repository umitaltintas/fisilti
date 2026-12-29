// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use fisilti_app_lib::CliArgs;

fn main() {
    let cli_args = CliArgs::parse();

    #[cfg(target_os = "linux")]
    {
        // Sharing GPU buffers crashes WebKitGTK on various GPU/display server
        // configurations (https://github.com/tauri-apps/tauri/issues/9394), so
        // frames go through shared memory. Not WEBKIT_DISABLE_DMABUF_RENDERER:
        // that selects the old drawing path, which leaves everything but the
        // part that just changed blank in transparent windows (2.54).
        // Setting either variable yourself wins.
        if [
            "WEBKIT_DISABLE_DMABUF_RENDERER",
            "WEBKIT_DMABUF_RENDERER_FORCE_SHM",
        ]
        .iter()
        .all(|name| std::env::var_os(name).is_none())
        {
            std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
        }
    }

    fisilti_app_lib::run(cli_args)
}
