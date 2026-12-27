//! Backend entry point for the standalone Desktop Host Settings companion application.

mod backups;
mod config;
mod containers;
mod cron;
mod logs;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            config::load_settings_bundle,
            config::save_config_file,
            config::export_settings_bundle,
            config::import_settings_bundle,
            logs::load_recent_logs,
            logs::load_event_executions,
            logs::clear_all_logs,
            containers::run_containers,
            cron::load_cron_jobs,
            cron::save_cron_jobs,
            cron::run_cron_job_now,
            backups::list_backups,
            backups::delete_backup_file,
            backups::detect_container_db_name,
            backups::import_backup_to_container,
            backups::import_external_backup_bytes,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Desktop Host Settings");
}
