//! Backend for the standalone Desktop Host Settings companion application.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use chrono::{DateTime, Local};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use tauri::Manager;
use url::Url;

const CONFIG_DIR_ENV: &str = "DESKTOP_HOST_CONFIG_DIR";
const HOST_APP_DIR_NAME: &str = "desktop-application-host";
const HOST_IDENTIFIER: &str = "com.desktophost.client";
const LOG_DB_FILENAME: &str = "desktop-host-logs.db";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBundleDto {
    pub config_dir: String,
    pub app_json: String,
    pub services_json: String,
    pub rules_json: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEventDto {
    pub id: i64,
    pub event_type: String,
    pub rule_id: Option<String>,
    pub service_id: Option<String>,
    pub trigger_type: String,
    pub trigger_details: String,
    pub status: String,
    pub attempt_count: u32,
    pub webview_reloaded: bool,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandExecutionDto {
    pub id: i64,
    pub executable: String,
    pub arguments: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub status: String,
    pub duration_ms: i64,
    pub executed_at: String,
}

fn resolve_shared_config_dir() -> Result<PathBuf, String> {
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
            // If in AppImage, current dir might be inside the read-only squashfs mount.
            // Check if directory is writable:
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

fn read_or_default(dir: &Path, filename: &str, default_json: &str) -> Result<String, String> {
    let path = dir.join(filename);
    if !path.exists() {
        return Ok(default_json.to_string());
    }
    fs::read_to_string(&path)
        .map_err(|err| format!("Failed to read '{}': {err}", path.display()))
}

fn resolve_host_db_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    let data_dir = app.path().app_data_dir().ok()?;
    let parent = data_dir.parent()?;
    let db_path = parent.join(HOST_IDENTIFIER).join(LOG_DB_FILENAME);
    if db_path.is_file() {
        Some(db_path)
    } else {
        None
    }
}

const DEFAULT_APP_JSON: &str = r#"{
  "application": {
    "id": "sales-system",
    "name": "Sales System",
    "url": "http://127.0.0.1:8000",
    "startup_timeout_seconds": 60,
    "reload_after_recovery": true
  }
}"#;

const DEFAULT_SERVICES_JSON: &str = r#"{
  "services": [
    {
      "id": "sales-app",
      "name": "Sales Application",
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
    },
    {
      "id": "print-server",
      "name": "Print Server",
      "required": true,
      "check": {
        "type": "http",
        "url": "http://127.0.0.1:9124/health",
        "expected_status": [200],
        "timeout_seconds": 5
      },
      "commands": { "start": null, "stop": null, "restart": null }
    }
  ]
}"#;

const DEFAULT_RULES_JSON: &str = r#"{
  "rules": [
    {
      "id": "sales-container-stopped",
      "name": "Sales Container Stopped",
      "enabled": true,
      "trigger": {
        "type": "service_status",
        "service_id": "sales-app",
        "value": "stopped"
      },
      "actions": [
        { "type": "restart_service", "service_id": "sales-app", "timeout_seconds": 45, "continue_on_failure": false },
        { "type": "wait", "seconds": 3 },
        { "type": "check_service", "service_id": "sales-app", "timeout_seconds": 30 },
        { "type": "reload_application", "enabled": true }
      ],
      "retry": { "max_attempts": 3, "delay_seconds": 5 },
      "cooldown_seconds": 60
    }
  ]
}"#;

#[tauri::command]
fn load_settings_bundle() -> Result<SettingsBundleDto, String> {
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
fn save_config_file(filename: String, content: String) -> Result<String, String> {
    if !matches!(
        filename.as_str(),
        "app.json" | "services.json" | "recovery-rules.json"
    ) {
        return Err("Unsupported configuration filename".to_string());
    }

    let parsed: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| format!("Invalid JSON in {filename}: {e}"))?;

    if filename == "app.json" {
        let app_obj = parsed
            .get("application")
            .ok_or("Missing 'application' root object")?;
        let url_str = app_obj
            .get("url")
            .and_then(|v| v.as_str())
            .ok_or("Missing 'application.url'")?;
        let parsed_url = Url::parse(url_str).map_err(|e| format!("Invalid URL: {e}"))?;
        if parsed_url.scheme() != "http" && parsed_url.scheme() != "https" {
            return Err("application.url must use http or https".to_string());
        }
        let timeout = app_obj
            .get("startup_timeout_seconds")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if timeout == 0 {
            return Err("startup_timeout_seconds must be greater than 0".to_string());
        }
    } else if filename == "services.json" {
        if !parsed.get("services").map(|v| v.is_array()).unwrap_or(false) {
            return Err("services.json must contain a 'services' array".to_string());
        }
    } else if filename == "recovery-rules.json"
        && !parsed.get("rules").map(|v| v.is_array()).unwrap_or(false)
    {
        return Err("recovery-rules.json must contain a 'rules' array".to_string());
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
fn load_recent_logs(app: tauri::AppHandle, limit: u32) -> Result<Vec<LogEventDto>, String> {
    let Some(db_path) = resolve_host_db_path(&app) else {
        return Ok(Vec::new());
    };

    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Failed to open logs database: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT id, event_type, rule_id, service_id, trigger_type, trigger_details,
                    status, attempt_count, webview_reloaded, started_at, finished_at
             FROM recovery_events
             ORDER BY id DESC
             LIMIT ?1",
        )
        .map_err(|e| format!("Failed to query recovery_events: {e}"))?;

    let rows = stmt
        .query_map([limit as i64], |row| {
            let reloaded: i32 = row.get(8)?;
            Ok(LogEventDto {
                id: row.get(0)?,
                event_type: row.get(1)?,
                rule_id: row.get(2)?,
                service_id: row.get(3)?,
                trigger_type: row.get(4)?,
                trigger_details: row.get(5)?,
                status: row.get(6)?,
                attempt_count: row.get(7)?,
                webview_reloaded: reloaded != 0,
                started_at: row.get(9)?,
                finished_at: row.get(10)?,
            })
        })
        .map_err(|e| format!("Failed to read rows: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to map log rows: {e}"))
}

#[tauri::command]
fn load_event_executions(
    app: tauri::AppHandle,
    event_id: i64,
) -> Result<Vec<CommandExecutionDto>, String> {
    let Some(db_path) = resolve_host_db_path(&app) else {
        return Ok(Vec::new());
    };

    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Failed to open logs database: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT id, executable, arguments, stdout, stderr, exit_code, status, duration_ms, executed_at
             FROM command_executions
             WHERE recovery_event_id = ?1
             ORDER BY id ASC",
        )
        .map_err(|e| format!("Failed to query command_executions: {e}"))?;

    let rows = stmt
        .query_map([event_id], |row| {
            Ok(CommandExecutionDto {
                id: row.get(0)?,
                executable: row.get(1)?,
                arguments: row.get(2)?,
                stdout: row.get(3)?,
                stderr: row.get(4)?,
                exit_code: row.get(5)?,
                status: row.get(6)?,
                duration_ms: row.get(7)?,
                executed_at: row.get(8)?,
            })
        })
        .map_err(|e| format!("Failed to read execution rows: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to map execution rows: {e}"))
}

#[tauri::command]
fn run_perfumes_containers(action: String) -> Result<String, String> {
    if action != "start" && action != "stop" {
        return Err("Unsupported action; expected 'start' or 'stop'".to_string());
    }

    let docker_exe = if cfg!(target_os = "windows") {
        "docker.exe"
    } else {
        "docker"
    };

    let containers = ["perfumes_app", "perfumes_db"];
    let mut outputs = Vec::new();

    for container in containers {
        let mut cmd = std::process::Command::new(docker_exe);
        cmd.args([action.as_str(), container]);

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }

        let output = cmd
            .output()
            .map_err(|e| format!("فشل تشغيل {docker_exe} {action} {container}: {e}"))?;

        if !output.status.success() {
            let err_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "فشل {action} للحاوية {container}: {}",
                if err_text.is_empty() {
                    format!("exit code {:?}", output.status.code())
                } else {
                    err_text
                }
            ));
        }

        let ok_text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        outputs.push(if ok_text.is_empty() {
            container.to_string()
        } else {
            ok_text
        });
    }

    let label = if action == "start" {
        "تم تشغيل"
    } else {
        "تم إيقاف"
    };
    Ok(format!("{label}: {}", outputs.join("، ")))
}

const CRON_JOBS_FILENAME: &str = "cron-jobs.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJobDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub schedule_time: String,
    #[serde(default = "default_daily")]
    pub recurrence: String,
    #[serde(default)]
    pub run_if_missed_today: bool,
    #[serde(default)]
    pub container_name: Option<String>,
    #[serde(default)]
    pub backup_dir: Option<String>,
    #[serde(default = "default_max_backups")]
    pub max_backups: usize,
    pub command: String,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_scheduled_at: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
}

fn default_true() -> bool {
    true
}
fn default_daily() -> String {
    "daily".to_string()
}
fn default_max_backups() -> usize {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronJobsDiskFile {
    #[serde(default)]
    pub jobs: Vec<CronJobDiskEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronJobDiskEntry {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub schedule_time: String,
    #[serde(default = "default_daily")]
    pub recurrence: String,
    #[serde(default)]
    pub run_if_missed_today: bool,
    #[serde(default)]
    pub container_name: Option<String>,
    #[serde(default)]
    pub backup_dir: Option<String>,
    #[serde(default = "default_max_backups")]
    pub max_backups: usize,
    pub command: String,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_scheduled_at: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
}

impl From<CronJobDiskEntry> for CronJobDto {
    fn from(v: CronJobDiskEntry) -> Self {
        Self {
            id: v.id,
            name: v.name,
            kind: v.kind,
            enabled: v.enabled,
            schedule_time: v.schedule_time,
            recurrence: v.recurrence,
            run_if_missed_today: v.run_if_missed_today,
            container_name: v.container_name,
            backup_dir: v.backup_dir,
            max_backups: v.max_backups,
            command: v.command,
            last_run_at: v.last_run_at,
            last_scheduled_at: v.last_scheduled_at,
            last_status: v.last_status,
        }
    }
}

impl From<CronJobDto> for CronJobDiskEntry {
    fn from(v: CronJobDto) -> Self {
        Self {
            id: v.id,
            name: v.name,
            kind: v.kind,
            enabled: v.enabled,
            schedule_time: v.schedule_time,
            recurrence: v.recurrence,
            run_if_missed_today: v.run_if_missed_today,
            container_name: v.container_name,
            backup_dir: v.backup_dir,
            max_backups: v.max_backups,
            command: v.command,
            last_run_at: v.last_run_at,
            last_scheduled_at: v.last_scheduled_at,
            last_status: v.last_status,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CronRunResultDto {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub backup_file: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFileDto {
    pub filename: String,
    pub full_path: String,
    pub container_name: String,
    pub size_bytes: u64,
    pub modified_at: String,
}

fn default_backup_dir() -> String {
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join("backups")
            .join("perfumes_db")
            .display()
            .to_string();
    }
    "/tmp/taqniya-backups/perfumes_db".to_string()
}

fn default_cron_jobs() -> Vec<CronJobDto> {
    let backup_dir = default_backup_dir();
    vec![
        CronJobDto {
            id: "backup-perfumes-db".to_string(),
            name: "نسخ احتياطي لقاعدة البيانات (perfumes_db)".to_string(),
            kind: "backup".to_string(),
            enabled: true,
            schedule_time: "10:00".to_string(),
            recurrence: "daily".to_string(),
            run_if_missed_today: true,
            container_name: Some("perfumes_db".to_string()),
            backup_dir: Some(backup_dir),
            max_backups: 10,
            command: "docker exec perfumes_db sh -c 'mysqldump -u root -p\"$MYSQL_ROOT_PASSWORD\" perfumes' > \"{BACKUP_FILE}\"".to_string(),
            last_run_at: None,
            last_scheduled_at: None,
            last_status: None,
        },
        CronJobDto {
            id: "artisan-optimize-clear".to_string(),
            name: "تنظيف كاش المنظومة (php artisan optimize:clear)".to_string(),
            kind: "command".to_string(),
            enabled: true,
            schedule_time: "16:00".to_string(),
            recurrence: "daily".to_string(),
            run_if_missed_today: false,
            container_name: Some("perfumes_app".to_string()),
            backup_dir: None,
            max_backups: 10,
            command: "docker exec perfumes_app php artisan optimize:clear".to_string(),
            last_run_at: None,
            last_scheduled_at: None,
            last_status: None,
        },
    ]
}

fn read_cron_disk() -> Result<Vec<CronJobDto>, String> {
    let dir = resolve_shared_config_dir()?;
    let path = dir.join(CRON_JOBS_FILENAME);
    if !path.exists() {
        return Ok(default_cron_jobs());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("فشل قراءة '{}': {e}", path.display()))?;
    let parsed: CronJobsDiskFile = serde_json::from_str(&raw)
        .map_err(|e| format!("فشل تحليل '{}': {e}", path.display()))?;
    Ok(parsed.jobs.into_iter().map(CronJobDto::from).collect())
}

fn write_cron_disk(jobs: Vec<CronJobDto>) -> Result<String, String> {
    let dir = resolve_shared_config_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| format!("فشل إنشاء مجلد الإعدادات '{}': {e}", dir.display()))?;
    let path = dir.join(CRON_JOBS_FILENAME);
    let disk = CronJobsDiskFile {
        jobs: jobs.into_iter().map(CronJobDiskEntry::from).collect(),
    };
    let pretty = serde_json::to_string_pretty(&disk)
        .map_err(|e| format!("فشل تنسيق JSON: {e}"))?;
    fs::write(&path, format!("{pretty}\n"))
        .map_err(|e| format!("فشل حفظ '{}': {e}", path.display()))?;
    Ok(path.display().to_string())
}

fn prune_old_backups_sync(dir: &Path, max_keep: usize) -> Result<usize, String> {
    if max_keep == 0 || !dir.is_dir() {
        return Ok(0);
    }
    let mut entries: Vec<(PathBuf, SystemTime)> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_file() {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            entries.push((path, modified));
        }
    }
    if entries.len() <= max_keep {
        return Ok(0);
    }
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    let mut deleted = 0;
    for (old, _) in entries.into_iter().skip(max_keep) {
        if fs::remove_file(&old).is_ok() {
            deleted += 1;
        }
    }
    Ok(deleted)
}

#[tauri::command]
fn load_cron_jobs() -> Result<Vec<CronJobDto>, String> {
    read_cron_disk()
}

#[tauri::command]
fn save_cron_jobs(jobs: Vec<CronJobDto>) -> Result<String, String> {
    let saved_path = write_cron_disk(jobs)?;
    Ok(format!("تم حفظ المهام المجدولة في {saved_path}"))
}

#[tauri::command]
fn run_cron_job_now(mut job: CronJobDto) -> Result<CronRunResultDto, String> {
    let started = Instant::now();
    let now = Local::now();
    let date_str = now.format("%Y-%m-%d_%H-%M-%S").to_string();
    let mut script = job.command.clone();
    let mut generated_backup_path: Option<PathBuf> = None;

    if let Some(ref dir_str) = job.backup_dir {
        let trimmed = dir_str.trim();
        if !trimmed.is_empty() {
            let dir = PathBuf::from(trimmed);
            fs::create_dir_all(&dir)
                .map_err(|e| format!("فشل إنشاء مجلد النسخ الاحتياطي '{}': {e}", dir.display()))?;
            let container = job
                .container_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("backup");
            let file_path = dir.join(format!("{container}_{date_str}.sql"));
            script = script.replace("{BACKUP_FILE}", &file_path.display().to_string());
            generated_backup_path = Some(file_path);
        }
    }
    script = script.replace("{DATE}", &date_str);

    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", &script]);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", &script]);
        c
    };

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("فشل تشغيل الأمر: {e}"))?;

    let mut success = output.status.success();
    let mut stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    if success && job.kind == "backup" {
        if let Some(ref created) = generated_backup_path {
            if let Ok(meta) = fs::metadata(created) {
                if meta.len() == 0 {
                    let _ = fs::remove_file(created);
                    success = false;
                    stderr.push_str("\nتم حذف ملف النسخة لأنه فارغ (0 bytes).");
                }
            }
        }
        if success {
            if let Some(ref dir_str) = job.backup_dir {
                if let Ok(deleted) = prune_old_backups_sync(Path::new(dir_str), job.max_backups) {
                    if deleted > 0 {
                        stdout.push_str(&format!("\nالتدوير التلقائي: تم حذف {deleted} نسخة أقدم."));
                    }
                }
            }
        }
    }

    job.last_run_at = Some(now.to_rfc3339());
    job.last_status = Some(if success { "succeeded" } else { "failed" }.to_string());

    if let Ok(mut existing) = read_cron_disk() {
        if let Some(found) = existing.iter_mut().find(|j| j.id == job.id) {
            found.last_run_at = job.last_run_at.clone();
            found.last_status = job.last_status.clone();
            let _ = write_cron_disk(existing);
        }
    }

    Ok(CronRunResultDto {
        success,
        stdout,
        stderr,
        exit_code: output.status.code(),
        duration_ms: started.elapsed().as_millis() as u64,
        backup_file: generated_backup_path.map(|p| p.display().to_string()),
    })
}

fn collect_allowed_backup_dirs() -> Vec<(PathBuf, String)> {
    let mut dirs = Vec::new();
    if let Ok(jobs) = read_cron_disk() {
        for job in jobs {
            if let Some(dir) = job.backup_dir {
                let trimmed = dir.trim();
                if !trimmed.is_empty() {
                    let container = job
                        .container_name
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "perfumes_db".to_string());
                    dirs.push((PathBuf::from(trimmed), container));
                }
            }
        }
    }
    let def = PathBuf::from(default_backup_dir());
    if !dirs.iter().any(|(p, _)| p == &def) {
        dirs.push((def, "perfumes_db".to_string()));
    }
    dirs
}

#[tauri::command]
fn list_backups() -> Result<Vec<BackupFileDto>, String> {
    let dirs = collect_allowed_backup_dirs();
    let mut results: Vec<(SystemTime, BackupFileDto)> = Vec::new();

    for (dir, container_name) in dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let dt: DateTime<Local> = modified.into();
            let filename = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            results.push((
                modified,
                BackupFileDto {
                    filename,
                    full_path: path.display().to_string(),
                    container_name: container_name.clone(),
                    size_bytes: meta.len(),
                    modified_at: dt.format("%Y-%m-%d %H:%M:%S").to_string(),
                },
            ));
        }
    }

    results.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(results.into_iter().map(|(_, dto)| dto).collect())
}

#[tauri::command]
fn delete_backup_file(full_path: String) -> Result<String, String> {
    let target = PathBuf::from(&full_path);
    let dirs = collect_allowed_backup_dirs();
    let canonical_target = target
        .canonicalize()
        .map_err(|e| format!("الملف غير موجود: {e}"))?;

    let is_allowed = dirs.iter().any(|(d, _)| {
        d.canonicalize()
            .map(|cd| canonical_target.starts_with(cd))
            .unwrap_or(false)
    });

    if !is_allowed {
        return Err("غير مسموح بحذف ملف خارج مجلدات النسخ الاحتياطي المحددة.".to_string());
    }

    fs::remove_file(&canonical_target).map_err(|e| format!("فشل حذف الملف: {e}"))?;
    Ok("تم حذف ملف النسخة الاحتياطية بنجاح.".to_string())
}

#[tauri::command]
fn import_backup_to_container(
    full_path: String,
    container_name: String,
    database_name: Option<String>,
) -> Result<CronRunResultDto, String> {
    let target = PathBuf::from(&full_path);
    if !target.is_file() {
        return Err(format!("ملف النسخة غير موجود: {}", target.display()));
    }
    let clean_container = container_name.trim();
    if clean_container.is_empty()
        || !clean_container
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("اسم الحاوية غير صالح.".to_string());
    }
    let db_name = database_name
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("perfumes");

    let started = Instant::now();
    let path_str = target.display().to_string();
    let is_gz = path_str.ends_with(".gz");

    let script = if is_gz {
        format!(
            "gzip -dc \"{path_str}\" | docker exec -i {clean_container} sh -c 'mysql -u root -p\"$MYSQL_ROOT_PASSWORD\" {db_name}'"
        )
    } else {
        format!(
            "docker exec -i {clean_container} sh -c 'mysql -u root -p\"$MYSQL_ROOT_PASSWORD\" {db_name}' < \"{path_str}\""
        )
    };

    let output = if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", &script])
            .output()
    } else {
        std::process::Command::new("sh")
            .args(["-c", &script])
            .output()
    }
    .map_err(|e| format!("فشل تنفيذ أمر الاستيراد: {e}"))?;

    Ok(CronRunResultDto {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        exit_code: output.status.code(),
        duration_ms: started.elapsed().as_millis() as u64,
        backup_file: Some(path_str),
    })
}

#[tauri::command]
fn import_external_backup_bytes(
    filename: String,
    bytes: Vec<u8>,
    container_name: String,
    database_name: Option<String>,
) -> Result<CronRunResultDto, String> {
    let dir = PathBuf::from(default_backup_dir());
    fs::create_dir_all(&dir)
        .map_err(|e| format!("فشل إنشاء مجلد النسخ '{}': {e}", dir.display()))?;
    let safe_name = Path::new(&filename)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "imported_backup.sql".to_string());
    let dest = dir.join(format!(
        "imported_{}_{}",
        Local::now().format("%Y-%m-%d_%H-%M-%S"),
        safe_name
    ));
    fs::write(&dest, bytes).map_err(|e| format!("فشل حفظ الملف المؤقت: {e}"))?;
    import_backup_to_container(dest.display().to_string(), container_name, database_name)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettingsResultDto {
    pub file_path: String,
    pub json_content: String,
}

#[tauri::command]
fn export_settings_bundle(app: tauri::AppHandle) -> Result<ExportSettingsResultDto, String> {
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
fn import_settings_bundle(json_content: String) -> Result<String, String> {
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            load_settings_bundle,
            save_config_file,
            load_recent_logs,
            load_event_executions,
            run_perfumes_containers,
            load_cron_jobs,
            save_cron_jobs,
            run_cron_job_now,
            list_backups,
            delete_backup_file,
            import_backup_to_container,
            import_external_backup_bytes,
            export_settings_bundle,
            import_settings_bundle
        ])
        .run(tauri::generate_context!())
        .expect("error while running Desktop Host Settings");
}
