mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::zulu_list,
            commands::zulu_create_hd,
            commands::zulu_export,
            commands::vol_ls,
            commands::vol_cp,
            commands::vol_format,
            commands::install_os,
            commands::boot_meta,
            commands::set_slot5,
            commands::open_source,
            commands::capacity_preview,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}