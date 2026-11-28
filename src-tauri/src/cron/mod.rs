//! Scheduled Cron jobs runner, missed-run catch-up, and backup retention management.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::database::{
    LogManager, NewRecoveryEvent, RecoveryEventStatus, RecoveryEventUpdate,
};
use crate::executor::{CommandResult, CommandStatus};

pub const CRON_JOBS_FILENAME: &str = "cron-jobs.json";
const CRON_TICK_INTERVAL: Duration = Duration::from_secs(30);
const STARTUP_CATCHUP_DELAY: Duration = Duration::from_secs(5);
const DEFAULT_CRON_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronJobKind {
    Backup,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronRecurrence {
    Daily,
    Weekly,
    Every6h,
    Hourly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    pub name: String,
    pub kind: CronJobKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Local wall-clock time formatted as "HH:MM" (24-hour).
    pub schedule_time: String,
    #[serde(default = "default_daily")]
    pub recurrence: CronRecurrence,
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
fn default_daily() -> CronRecurrence {
    CronRecurrence::Daily
}
fn default_max_backups() -> usize {
    10
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CronJobsFile {
    #[serde(default)]
    pub jobs: Vec<CronJob>,
}

/// Loads `cron-jobs.json` from `config_dir`. Returns empty list if file does not exist.
pub fn load_cron_jobs(config_dir: &Path) -> Result<CronJobsFile, String> {
    let path = config_dir.join(CRON_JOBS_FILENAME);
    if !path.exists() {
        return Ok(CronJobsFile::default());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
    serde_json::from_str::<CronJobsFile>(&raw)
        .map_err(|e| format!("Failed to parse '{}': {e}", path.display()))
}

/// Persists `cron-jobs.json` to `config_dir`.
pub fn save_cron_jobs(config_dir: &Path, file: &CronJobsFile) -> Result<(), String> {
    fs::create_dir_all(config_dir)
        .map_err(|e| format!("Failed to create '{}': {e}", config_dir.display()))?;
    let path = config_dir.join(CRON_JOBS_FILENAME);
    let pretty =
        serde_json::to_string_pretty(file).map_err(|e| format!("Failed to serialize JSON: {e}"))?;
    fs::write(&path, format!("{pretty}\n"))
        .map_err(|e| format!("Failed to write '{}': {e}", path.display()))
}

/// Spawns the background Cron scheduler loop.
pub fn spawn_cron_scheduler(config_dir: PathBuf, log_manager: LogManager) {
    tokio::spawn(async move {
        tokio::time::sleep(STARTUP_CATCHUP_DELAY).await;
        run_missed_jobs_on_startup(&config_dir, &log_manager).await;

        let mut interval = tokio::time::interval(CRON_TICK_INTERVAL);
        loop {
            interval.tick().await;
            run_due_jobs(&config_dir, &log_manager).await;
        }
    });
}

async fn run_missed_jobs_on_startup(config_dir: &Path, log_manager: &LogManager) {
    let Ok(mut file) = load_cron_jobs(config_dir) else {
        return;
    };
    let now = Local::now();
    let mut changed = false;

    for job in &mut file.jobs {
        if is_missed_today(job, &now) {
            let result = execute_cron_job(job, &now).await;
            record_cron_log(log_manager, job, "cron_missed", &result);
            let ts = now.to_rfc3339();
            job.last_run_at = Some(ts.clone());
            job.last_scheduled_at = Some(ts);
            job.last_status = Some(if result.success {
                "succeeded".to_string()
            } else {
                "failed".to_string()
            });
            changed = true;
        }
    }

    if changed {
        let _ = save_cron_jobs(config_dir, &file);
    }
}

async fn run_due_jobs(config_dir: &Path, log_manager: &LogManager) {
    let Ok(mut file) = load_cron_jobs(config_dir) else {
        return;
    };
    let now = Local::now();
    let mut changed = false;

    for job in &mut file.jobs {
        if is_job_due(job, &now) {
            let result = execute_cron_job(job, &now).await;
            record_cron_log(log_manager, job, "cron_scheduled", &result);
            let ts = now.to_rfc3339();
            job.last_run_at = Some(ts.clone());
            job.last_scheduled_at = Some(ts);
            job.last_status = Some(if result.success {
                "succeeded".to_string()
            } else {
                "failed".to_string()
            });
            changed = true;
        }
    }

    if changed {
        let _ = save_cron_jobs(config_dir, &file);
    }
}

fn parse_hm(schedule_time: &str) -> Option<(u32, u32)> {
    let parsed = NaiveTime::parse_from_str(schedule_time.trim(), "%H:%M").ok()?;
    Some((parsed.hour(), parsed.minute()))
}

fn parse_last_scheduled(job: &CronJob) -> Option<DateTime<Local>> {
    job.last_scheduled_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Local))
}

/// Checks if a job with `run_if_missed_today == true` missed today's scheduled time.
pub fn is_missed_today(job: &CronJob, now: &DateTime<Local>) -> bool {
    if !job.enabled || !job.run_if_missed_today {
        return false;
    }
    let Some((h, m)) = parse_hm(&job.schedule_time) else {
        return false;
    };

    if matches!(job.recurrence, CronRecurrence::Weekly)
        && now.weekday() != chrono::Weekday::Fri
    {
        return false;
    }

    let now_mins = now.hour() * 60 + now.minute();
    let sched_mins = h * 60 + m;
    if now_mins <= sched_mins {
        return false;
    }

    match parse_last_scheduled(job) {
        Some(last) => last.date_naive() < now.date_naive(),
        None => true,
    }
}

/// Checks if a job should execute in the current tick window without duplicating runs.
pub fn is_job_due(job: &CronJob, now: &DateTime<Local>) -> bool {
    if !job.enabled {
        return false;
    }
    let Some((h, m)) = parse_hm(&job.schedule_time) else {
        return false;
    };

    let last = parse_last_scheduled(job);

    match job.recurrence {
        CronRecurrence::Daily => {
            if now.hour() != h || now.minute() != m {
                return false;
            }
            match last {
                Some(dt) => dt.date_naive() < now.date_naive(),
                None => true,
            }
        }
        CronRecurrence::Weekly => {
            if now.weekday() != chrono::Weekday::Fri || now.hour() != h || now.minute() != m {
                return false;
            }
            match last {
                Some(dt) => dt.date_naive() < now.date_naive(),
                None => true,
            }
        }
        CronRecurrence::Every6h => {
            if now.minute() != m || (now.hour() as i32 - h as i32).rem_euclid(6) != 0 {
                return false;
            }
            match last {
                Some(dt) => now.signed_duration_since(dt).num_minutes() >= 55,
                None => true,
            }
        }
        CronRecurrence::Hourly => {
            if now.minute() != m {
                return false;
            }
            match last {
                Some(dt) => now.signed_duration_since(dt).num_minutes() >= 55,
                None => true,
            }
        }
    }
}

/// Executes a Cron job script, handling `{BACKUP_FILE}` substitution and backup retention.
pub async fn execute_cron_job(job: &CronJob, now: &DateTime<Local>) -> CommandResult {
    let started = Instant::now();
    let mut script = job.command.clone();
    let date_str = now.format("%Y-%m-%d_%H-%M-%S").to_string();

    let mut generated_backup_path: Option<PathBuf> = None;
    if let Some(dir_str) = &job.backup_dir {
        let dir = PathBuf::from(dir_str);
        if let Err(e) = fs::create_dir_all(&dir) {
            return CommandResult {
                executable: "cron".to_string(),
                args: vec![job.id.clone()],
                stdout: String::new(),
                stderr: format!("Failed to create backup directory '{}': {e}", dir.display()),
                exit_code: None,
                status: CommandStatus::Failed,
                success: false,
                timed_out: false,
                duration_ms: started.elapsed().as_millis() as u64,
                error_message: Some(e.to_string()),
            };
        }

        let container = job
            .container_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("backup");
        let file_path = dir.join(format!("{container}_{date_str}.sql"));
        script = script.replace("{BACKUP_FILE}", &file_path.display().to_string());
        generated_backup_path = Some(file_path);
    }
    script = script.replace("{DATE}", &date_str);

    let (shell_exe, shell_args) = if cfg!(target_os = "windows") {
        ("cmd".to_string(), vec!["/C".to_string(), script.clone()])
    } else {
        ("sh".to_string(), vec!["-c".to_string(), script.clone()])
    };

    let mut cmd = Command::new(&shell_exe);
    cmd.args(&shell_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let mut result = match cmd.spawn() {
        Ok(mut child) => {
            let mut out_pipe = child.stdout.take();
            let mut err_pipe = child.stderr.take();
            let fut = async {
                let out_fut = async {
                    let mut buf = Vec::new();
                    if let Some(ref mut p) = out_pipe {
                        let _ = p.read_to_end(&mut buf).await;
                    }
                    String::from_utf8_lossy(&buf).into_owned()
                };
                let err_fut = async {
                    let mut buf = Vec::new();
                    if let Some(ref mut p) = err_pipe {
                        let _ = p.read_to_end(&mut buf).await;
                    }
                    String::from_utf8_lossy(&buf).into_owned()
                };
                tokio::join!(out_fut, err_fut, child.wait())
            };

            match tokio::time::timeout(Duration::from_secs(DEFAULT_CRON_TIMEOUT_SECS), fut).await {
                Ok((stdout, stderr, Ok(status))) => {
                    let success = status.success();
                    CommandResult {
                        executable: shell_exe,
                        args: vec![job.name.clone(), script],
                        stdout,
                        stderr,
                        exit_code: status.code(),
                        status: if success {
                            CommandStatus::Succeeded
                        } else {
                            CommandStatus::Failed
                        },
                        success,
                        timed_out: false,
                        duration_ms: started.elapsed().as_millis() as u64,
                        error_message: None,
                    }
                }
                Ok((_, stderr, Err(e))) => CommandResult {
                    executable: shell_exe,
                    args: vec![job.name.clone()],
                    stdout: String::new(),
                    stderr: format!("{stderr}\nProcess wait error: {e}"),
                    exit_code: None,
                    status: CommandStatus::Failed,
                    success: false,
                    timed_out: false,
                    duration_ms: started.elapsed().as_millis() as u64,
                    error_message: Some(e.to_string()),
                },
                Err(_) => {
                    let _ = child.kill().await;
                    CommandResult {
                        executable: shell_exe,
                        args: vec![job.name.clone()],
                        stdout: String::new(),
                        stderr: "Cron job timed out".to_string(),
                        exit_code: None,
                        status: CommandStatus::TimedOut,
                        success: false,
                        timed_out: true,
                        duration_ms: started.elapsed().as_millis() as u64,
                        error_message: Some("Timed out".to_string()),
                    }
                }
            }
        }
        Err(e) => CommandResult {
            executable: shell_exe,
            args: vec![job.name.clone()],
            stdout: String::new(),
            stderr: format!("Failed to spawn command: {e}"),
            exit_code: None,
            status: CommandStatus::Failed,
            success: false,
            timed_out: false,
            duration_ms: started.elapsed().as_millis() as u64,
            error_message: Some(e.to_string()),
        },
    };

    // Enforce retention only after a successful backup.
    if result.success && matches!(job.kind, CronJobKind::Backup) {
        if let Some(dir_str) = &job.backup_dir {
            // Remove empty failed file if any
            if let Some(ref created) = generated_backup_path {
                if let Ok(meta) = fs::metadata(created) {
                    if meta.len() == 0 {
                        let _ = fs::remove_file(created);
                        result.success = false;
                        result.status = CommandStatus::Failed;
                        result.stderr.push_str("\nBackup file was empty (0 bytes) and removed.");
                        return result;
                    }
                }
            }
            if let Ok(deleted) = prune_old_backups(Path::new(dir_str), job.max_backups) {
                if deleted > 0 {
                    result
                        .stdout
                        .push_str(&format!("\nRetention: deleted {deleted} oldest backup(s)."));
                }
            }
        }
    }

    result
}

/// Keeps only the newest `max_keep` files in `dir`, deleting the oldest ones.
pub fn prune_old_backups(dir: &Path, max_keep: usize) -> Result<usize, String> {
    if max_keep == 0 || !dir.is_dir() {
        return Ok(0);
    }

    let mut entries: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_file() {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            entries.push((path, modified));
        }
    }

    if entries.len() <= max_keep {
        return Ok(0);
    }

    // Sort newest first
    entries.sort_by(|a, b| b.1.cmp(&a.1));

    let mut deleted = 0;
    for (old_path, _) in entries.into_iter().skip(max_keep) {
        if fs::remove_file(&old_path).is_ok() {
            deleted += 1;
        }
    }
    Ok(deleted)
}

fn record_cron_log(
    log_manager: &LogManager,
    job: &CronJob,
    trigger_type: &str,
    result: &CommandResult,
) {
    let Ok(event_id) = log_manager.create_recovery_event(NewRecoveryEvent {
        event_type: "cron".to_string(),
        rule_id: Some(job.id.clone()),
        service_id: job.container_name.clone(),
        trigger_type: trigger_type.to_string(),
        trigger_details: job.name.clone(),
        status: RecoveryEventStatus::InProgress,
        attempt_count: 1,
    }) else {
        return;
    };

    let _ = log_manager.record_command_execution(event_id, result);
    let _ = log_manager.update_recovery_event(
        event_id,
        RecoveryEventUpdate {
            status: if result.success {
                RecoveryEventStatus::Succeeded
            } else {
                RecoveryEventStatus::Failed
            },
            attempt_count: 1,
            webview_reloaded: false,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn daily_job_due_only_once_per_day() {
        let mut job = CronJob {
            id: "j1".into(),
            name: "Daily Backup".into(),
            kind: CronJobKind::Backup,
            enabled: true,
            schedule_time: "10:00".into(),
            recurrence: CronRecurrence::Daily,
            run_if_missed_today: true,
            container_name: Some("perfumes_db".into()),
            backup_dir: None,
            max_backups: 10,
            command: "echo ok".into(),
            last_run_at: None,
            last_scheduled_at: None,
            last_status: None,
        };

        let at_10 = Local.with_ymd_and_hms(2026, 11, 28, 10, 0, 15).unwrap();
        assert!(is_job_due(&job, &at_10));

        job.last_scheduled_at = Some(at_10.to_rfc3339());
        assert!(!is_job_due(&job, &at_10));
    }

    #[test]
    fn missed_today_triggers_when_past_schedule_and_not_run_today() {
        let job = CronJob {
            id: "j2".into(),
            name: "Morning Backup".into(),
            kind: CronJobKind::Backup,
            enabled: true,
            schedule_time: "10:00".into(),
            recurrence: CronRecurrence::Daily,
            run_if_missed_today: true,
            container_name: None,
            backup_dir: None,
            max_backups: 10,
            command: "echo ok".into(),
            last_run_at: None,
            last_scheduled_at: Some(
                Local
                    .with_ymd_and_hms(2026, 11, 27, 10, 0, 0)
                    .unwrap()
                    .to_rfc3339(),
            ),
            last_status: Some("succeeded".into()),
        };

        let afternoon = Local.with_ymd_and_hms(2026, 11, 28, 14, 30, 0).unwrap();
        assert!(is_missed_today(&job, &afternoon));

        let morning = Local.with_ymd_and_hms(2026, 11, 28, 9, 0, 0).unwrap();
        assert!(!is_missed_today(&job, &morning));
    }

    #[test]
    fn retention_deletes_oldest_files_beyond_max() {
        let dir = std::env::temp_dir().join(format!(
            "taqniya-cron-ret-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        for i in 1..=5 {
            fs::write(dir.join(format!("b{i}.sql")), "data").unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }

        let deleted = prune_old_backups(&dir, 3).unwrap();
        assert_eq!(deleted, 2);
        assert!(!dir.join("b1.sql").exists());
        assert!(!dir.join("b2.sql").exists());
        assert!(dir.join("b5.sql").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
