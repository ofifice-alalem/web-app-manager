//! Scheduled cron jobs persistence and on-demand execution.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use chrono::Local;
use serde::{Deserialize, Serialize};

use crate::backups::{default_backup_dir, prune_old_backups_sync};
use crate::config::resolve_shared_config_dir;

pub const CRON_JOBS_FILENAME: &str = "cron-jobs.json";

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

fn default_cron_jobs() -> Vec<CronJobDto> {
    let backup_dir = default_backup_dir();
    vec![
        CronJobDto {
            id: "backup-db".to_string(),
            name: "نسخ احتياطي لقاعدة البيانات".to_string(),
            kind: "backup".to_string(),
            enabled: false,
            schedule_time: "10:00".to_string(),
            recurrence: "daily".to_string(),
            run_if_missed_today: true,
            container_name: Some("db_container".to_string()),
            backup_dir: Some(backup_dir),
            max_backups: 10,
            command: "docker exec db_container sh -c 'mysqldump -u root -p\"$MYSQL_ROOT_PASSWORD\" app_db' > \"{BACKUP_FILE}\"".to_string(),
            last_run_at: None,
            last_scheduled_at: None,
            last_status: None,
        },
        CronJobDto {
            id: "app-optimize-clear".to_string(),
            name: "تنظيف كاش المنظومة (optimize:clear)".to_string(),
            kind: "command".to_string(),
            enabled: false,
            schedule_time: "16:00".to_string(),
            recurrence: "daily".to_string(),
            run_if_missed_today: false,
            container_name: Some("app_container".to_string()),
            backup_dir: None,
            max_backups: 10,
            command: "docker exec app_container php artisan optimize:clear".to_string(),
            last_run_at: None,
            last_scheduled_at: None,
            last_status: None,
        },
    ]
}

pub fn read_cron_disk() -> Result<Vec<CronJobDto>, String> {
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

pub fn write_cron_disk(jobs: Vec<CronJobDto>) -> Result<String, String> {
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

#[tauri::command]
pub fn load_cron_jobs() -> Result<Vec<CronJobDto>, String> {
    read_cron_disk()
}

#[tauri::command]
pub fn save_cron_jobs(jobs: Vec<CronJobDto>) -> Result<String, String> {
    let saved_path = write_cron_disk(jobs)?;
    Ok(format!("تم حفظ المهام المجدولة في {saved_path}"))
}

#[tauri::command]
pub fn run_cron_job_now(mut job: CronJobDto) -> Result<CronRunResultDto, String> {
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
