//! Shared configuration directory resolution, validation, persistence, and import/export.

use std::fs;
use std::path::{Path, PathBuf};
use chrono::Local;
use serde::{Deserialize, Serialize};
use tauri::Manager;
use url::Url;

use crate::cron::{read_cron_disk, write_cron_disk, CronJobDto};

pub const CONFIG_DIR_ENV: &str = "DESKTOP_HOST_CONFIG_DIR";
pub const HOST_APP_DIR_NAME: &str = "desktop-application-host";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBundleDto {
    pub config_dir: String,
    pub app_json: String,
    pub services_json: String,
    pub rules_json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettingsResultDto {
    pub file_path: String,
    pub json_content: String,
}

pub fn resolve_shared_config_dir() -> Result<PathBuf, String> {
    if let Ok(explicit) = std::env::var(CONFIG_DIR_ENV) {
        return Ok(PathBuf::from(explicit));
    }

    #[cfg(target_os = "windows")]
    if let Ok(program_data) = std::env::var("ProgramData") {
        let prod_dir = PathBuf::from(program_data)
            .join(HOST_APP_DIR_NAME)
            .join("config");
        if prod_dir.is_dir() {
            return Ok(prod_dir);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let prod_dir = PathBuf::from("/etc").join(HOST_APP_DIR_NAME);
        if prod_dir.is_dir() {
            return Ok(prod_dir);
        }
        if let Ok(home) = std::env::var("HOME") {
            let user_dir = PathBuf::from(home).join(".config").join(HOST_APP_DIR_NAME);
            if user_dir.is_dir() {
                return Ok(user_dir);
            }
        }
    }

    for dev_candidate in [PathBuf::from("../config"), PathBuf::from("config")] {
        if dev_candidate.is_dir() {
            if let Ok(metadata) = dev_candidate.metadata() {
                if !metadata.permissions().readonly() {
                    return Ok(dev_candidate);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    if let Ok(program_data) = std::env::var("ProgramData") {
        return Ok(PathBuf::from(program_data)
            .join(HOST_APP_DIR_NAME)
            .join("config"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return Ok(PathBuf::from(home).join(".config").join(HOST_APP_DIR_NAME));
        }
        return Ok(PathBuf::from("/etc").join(HOST_APP_DIR_NAME));
    }

    #[cfg(target_os = "windows")]
    Ok(PathBuf::from("config"))
}

pub fn read_or_default(dir: &Path, filename: &str, default_json: &str) -> Result<String, String> {
    let path = dir.join(filename);
    if !path.exists() {
        return Ok(default_json.to_string());
    }
    fs::read_to_string(&path)
        .map_err(|err| format!("Failed to read '{}': {err}", path.display()))
}

pub const DEFAULT_APP_JSON: &str = r#"{
  "application": {
    "id": "sales-system",
    "name": "Sales System",
    "url": "http://127.0.0.1:8000",
    "startup_timeout_seconds": 60,
    "reload_after_recovery": true
  }
}"#;

pub const DEFAULT_SERVICES_JSON: &str = r#"{
  "services": [
    {
      "id": "main-app",
      "name": "Main Application",
      "required": true,
      "check": {
        "type": "http",
        "url": "http://127.0.0.1:8000",
        "expected_status": [200, 301, 302],
        "timeout_seconds": 5
      },
      "commands": {
        "start": {
          "platform_commands": {
            "windows": { "executable": "docker.exe", "args": ["compose", "up", "-d"], "timeout_seconds": 60 },
            "linux": { "executable": "docker", "args": ["compose", "up", "-d"], "timeout_seconds": 60 }
          }
        },
        "stop": null,
        "restart": {
          "platform_commands": {
            "windows": { "executable": "docker.exe", "args": ["compose", "restart", "app"], "timeout_seconds": 45 },
            "linux": { "executable": "docker", "args": ["compose", "restart", "app"], "timeout_seconds": 45 }
          }
        }
      }
    }
  ]
}"#;

pub const DEFAULT_RULES_JSON: &str = r#"{
  "rules": [
    {
      "id": "main-container-stopped",
      "name": "Main Container Stopped",
      "enabled": true,
      "trigger": {
        "type": "service_status",
        "service_id": "main-app",
        "value": "stopped"
      },
      "actions": [
        { "type": "restart_service", "service_id": "main-app", "timeout_seconds": 45, "continue_on_failure": false },
        { "type": "wait", "seconds": 3 },
        { "type": "check_service", "service_id": "main-app", "timeout_seconds": 30 },
        { "type": "reload_application", "enabled": true }
      ],
      "retry": { "max_attempts": 3, "delay_seconds": 5 },
      "cooldown_seconds": 60
    }
  ]
}"#;

fn validate_app_json(app_val: &serde_json::Value) -> Result<(), String> {
    let app_obj = app_val
        .get("application")
        .ok_or_else(|| "قسم 'app' لا يحتوي على الكائن 'application'.".to_string())?;
    let url_str = app_obj
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "قسم 'application.url' مفقود.".to_string())?;
    let parsed_url = Url::parse(url_str).map_err(|e| format!("رابط غير صالح: {e}"))?;
    if parsed_url.scheme() != "http" && parsed_url.scheme() != "https" {
        return Err("يجب أن يبدأ application.url بـ http أو https.".to_string());
    }
    let timeout = app_obj
        .get("startup_timeout_seconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if timeout == 0 {
        return Err("يجب أن تكون قيمة startup_timeout_seconds أكبر من 0.".to_string());
    }
    Ok(())
}

fn validate_services_json(services_val: &serde_json::Value) -> Result<(), String> {
    if !services_val
        .get("services")
        .map(|v| v.is_array())
        .unwrap_or(false)
    {
        return Err("قسم 'services' يجب أن يحتوي على مصفوفة 'services'.".to_string());
    }
    Ok(())
}

fn validate_rules_json(rules_val: &serde_json::Value) -> Result<(), String> {
    if !rules_val
        .get("rules")
        .map(|v| v.is_array())
        .unwrap_or(false)
    {
        return Err("قسم 'recoveryRules' يجب أن يحتوي على مصفوفة 'rules'.".to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn load_settings_bundle() -> Result<SettingsBundleDto, String> {
    let dir = resolve_shared_config_dir()?;
    let app_json = read_or_default(&dir, "app.json", DEFAULT_APP_JSON)?;
    let services_json = read_or_default(&dir, "services.json", DEFAULT_SERVICES_JSON)?;
    let rules_json = read_or_default(&dir, "recovery-rules.json", DEFAULT_RULES_JSON)?;

    Ok(SettingsBundleDto {
        config_dir: dir.display().to_string(),
        app_json,
        services_json,
        rules_json,
    })
}

#[tauri::command]
pub fn save_config_file(filename: String, content: String) -> Result<String, String> {
    if !matches!(
        filename.as_str(),
        "app.json" | "services.json" | "recovery-rules.json"
    ) {
        return Err("Unsupported configuration filename".to_string());
    }

    let parsed: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| format!("Invalid JSON in {filename}: {e}"))?;

    match filename.as_str() {
        "app.json" => validate_app_json(&parsed)?,
        "services.json" => validate_services_json(&parsed)?,
        "recovery-rules.json" => validate_rules_json(&parsed)?,
        _ => {}
    }

    let dir = resolve_shared_config_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create config directory '{}': {e}", dir.display()))?;

    let pretty = serde_json::to_string_pretty(&parsed)
        .map_err(|e| format!("Failed to format JSON: {e}"))?;
    let target_path = dir.join(&filename);
    fs::write(&target_path, format!("{pretty}\n"))
        .map_err(|e| format!("Failed to save '{}': {e}", target_path.display()))?;

    Ok(format!("Saved {filename} to {}", target_path.display()))
}

#[tauri::command]
pub fn export_settings_bundle(app: tauri::AppHandle) -> Result<ExportSettingsResultDto, String> {
    let dir = resolve_shared_config_dir()?;
    let app_raw = read_or_default(&dir, "app.json", DEFAULT_APP_JSON)?;
    let services_raw = read_or_default(&dir, "services.json", DEFAULT_SERVICES_JSON)?;
    let rules_raw = read_or_default(&dir, "recovery-rules.json", DEFAULT_RULES_JSON)?;
    let cron_jobs = read_cron_disk()?;

    let app_val: serde_json::Value =
        serde_json::from_str(&app_raw).map_err(|e| format!("فشل قراءة app.json: {e}"))?;
    let services_val: serde_json::Value =
        serde_json::from_str(&services_raw).map_err(|e| format!("فشل قراءة services.json: {e}"))?;
    let rules_val: serde_json::Value = serde_json::from_str(&rules_raw)
        .map_err(|e| format!("فشل قراءة recovery-rules.json: {e}"))?;

    let bundle = serde_json::json!({
        "version": 1,
        "exportedAt": Local::now().to_rfc3339(),
        "app": app_val,
        "services": services_val,
        "recoveryRules": rules_val,
        "cronJobs": cron_jobs,
    });

    let pretty = serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("فشل تنسيق ملف التصدير: {e}"))?;

    let export_dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().home_dir())
        .unwrap_or_else(|_| dir.clone());
    fs::create_dir_all(&export_dir)
        .map_err(|e| format!("فشل الوصول إلى مجلد التنزيلات '{}': {e}", export_dir.display()))?;

    let filename = format!(
        "taqniya-settings_{}.json",
        Local::now().format("%Y-%m-%d_%H-%M-%S")
    );
    let target_path = export_dir.join(filename);
    fs::write(&target_path, format!("{pretty}\n"))
        .map_err(|e| format!("فشل حفظ ملف التصدير '{}': {e}", target_path.display()))?;

    Ok(ExportSettingsResultDto {
        file_path: target_path.display().to_string(),
        json_content: pretty,
    })
}

#[tauri::command]
pub fn import_settings_bundle(json_content: String) -> Result<String, String> {
    let bundle: serde_json::Value = serde_json::from_str(&json_content)
        .map_err(|e| format!("ملف الإعدادات غير صالح (JSON Error): {e}"))?;

    let app_val = bundle
        .get("app")
        .ok_or_else(|| "الملف لا يحتوي على قسم 'app'.".to_string())?;
    let services_val = bundle
        .get("services")
        .ok_or_else(|| "الملف لا يحتوي على قسم 'services'.".to_string())?;
    let rules_val = bundle
        .get("recoveryRules")
        .ok_or_else(|| "الملف لا يحتوي على قسم 'recoveryRules'.".to_string())?;

    validate_app_json(app_val)?;
    validate_services_json(services_val)?;
    validate_rules_json(rules_val)?;

    let dir = resolve_shared_config_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| format!("فشل إنشاء مجلد الإعدادات '{}': {e}", dir.display()))?;

    let write_json = |name: &str, val: &serde_json::Value| -> Result<(), String> {
        let pretty = serde_json::to_string_pretty(val)
            .map_err(|e| format!("فشل تنسيق {name}: {e}"))?;
        fs::write(dir.join(name), format!("{pretty}\n"))
            .map_err(|e| format!("فشل كتابة {name}: {e}"))
    };

    write_json("app.json", app_val)?;
    write_json("services.json", services_val)?;
    write_json("recovery-rules.json", rules_val)?;

    if let Some(cron_val) = bundle.get("cronJobs") {
        let mut jobs: Vec<CronJobDto> = serde_json::from_value(cron_val.clone())
            .map_err(|e| format!("تنسيق المهام المجدولة غير صالح: {e}"))?;
        for job in &mut jobs {
            job.last_scheduled_at = None;
        }
        write_cron_disk(jobs)?;
    }

    Ok("تم استيراد جميع الإعدادات (الربط، قواعد الاستعادة، والمهام المجدولة) بنجاح.".to_string())
}
