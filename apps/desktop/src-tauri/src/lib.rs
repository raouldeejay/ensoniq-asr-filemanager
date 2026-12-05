mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::zulu_list,
            commands::zulu_create_hd,
            commands::zulu_create_card,
            commands::zulu_place_hd,
            commands::zulu_export,
            commands::vol_ls,
            commands::vol_cp,
            commands::vol_format,
            commands::install_os,
            commands::boot_meta,
            commands::set_slot5,
            commands::open_source,
            commands::capacity_preview,
            commands::host_ls,
            commands::vol_import,
            commands::vol_copy_many,
            commands::vol_sort,
            commands::vol_facts,
            commands::vol_reorder,
            commands::vol_apply_slots,
            commands::vol_remove,
            commands::vol_bank_map,
            commands::vol_fix_bank_labels,
            commands::vol_mkdir,
            commands::vol_move,
            commands::vol_identity,
            commands::vol_set_identity,
            commands::vol_reset_banks,
            commands::vol_bank_labels,
            commands::vol_folder_paths,
            commands::vol_repair_directory,
            commands::vol_layout_health,
            commands::vol_repair_layout,
            commands::vol_set_source,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}