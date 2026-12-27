//! Backup file listing, retention pruning, deletion, and safe container import.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Instant, SystemTime};
use chrono::{DateTime, Local};
use serde::Serialize;

use crate::cron::{read_cron_disk, CronRunResultDto};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFileDto {
    pub filename: String,
    pub full_path: String,
    pub container_name: String,
    pub size_bytes: u64,
    pub modified_at: String,
}

pub fn default_backup_dir() -> String {
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join("backups")
            .join("app_db")
            .display()
            .to_string();
    }
    "/tmp/taqniya-backups/app_db".to_string()
}

pub fn prune_old_backups_sync(dir: &Path, max_keep: usize) -> Result<usize, String> {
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
                        .unwrap_or_else(|| "db_container".to_string());
                    dirs.push((PathBuf::from(trimmed), container));
                }
            }
        }
    }
    let def = PathBuf::from(default_backup_dir());
    if !dirs.iter().any(|(p, _)| p == &def) {
        dirs.push((def, "db_container".to_string()));
    }
    dirs
}

fn is_valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[tauri::command]
pub fn list_backups() -> Result<Vec<BackupFileDto>, String> {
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
pub fn delete_backup_file(full_path: String) -> Result<String, String> {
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
pub fn import_backup_to_container(
    full_path: String,
    container_name: String,
    database_name: Option<String>,
) -> Result<CronRunResultDto, String> {
    let target = PathBuf::from(&full_path);
    if !target.is_file() {
        return Err(format!("ملف النسخة غير موجود: {}", target.display()));
    }
    let clean_container = container_name.trim();
    if !is_valid_identifier(clean_container) {
        return Err("اسم الحاوية غير صالح.".to_string());
    }
    let db_name = database_name
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "يرجى تحديد اسم قاعدة البيانات.".to_string())?;
    if !is_valid_identifier(db_name) {
        return Err("اسم قاعدة البيانات غير صالح.".to_string());
    }

    let started = Instant::now();
    let path_str = target.display().to_string();
    let is_gz = path_str.ends_with(".gz");
    let docker_exe = if cfg!(target_os = "windows") {
        "docker.exe"
    } else {
        "docker"
    };

    let mut docker_cmd = std::process::Command::new(docker_exe);
    docker_cmd
        .args([
            "exec",
            "-i",
            clean_container,
            "sh",
            "-c",
            r#"mysql -u root -p"$MYSQL_ROOT_PASSWORD" "$1""#,
            "_",
            db_name,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        docker_cmd.creation_flags(0x0800_0000);
    }

    let output = if is_gz {
        let mut gzip_cmd = std::process::Command::new("gzip");
        gzip_cmd
            .args(["-dc", "--", &path_str])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut gzip_child = gzip_cmd
            .spawn()
            .map_err(|e| format!("فشل تشغيل gzip لفك ضغط النسخة: {e}"))?;
        let gzip_out = gzip_child
            .stdout
            .take()
            .ok_or_else(|| "فشل قراءة مخرجات gzip.".to_string())?;
        docker_cmd.stdin(gzip_out);
        let docker_out = docker_cmd
            .output()
            .map_err(|e| format!("فشل تنفيذ أمر الاستيراد: {e}"))?;
        let gzip_status = gzip_child
            .wait()
            .map_err(|e| format!("فشل انتظار انتهاء gzip: {e}"))?;
        if !gzip_status.success() && docker_out.status.success() {
            return Err("فشل فك ضغط ملف النسخة الاحتياطية (.gz).".to_string());
        }
        docker_out
    } else {
        let file =
            fs::File::open(&target).map_err(|e| format!("فشل فتح ملف النسخة الاحتياطية: {e}"))?;
        docker_cmd.stdin(file);
        docker_cmd
            .output()
            .map_err(|e| format!("فشل تنفيذ أمر الاستيراد: {e}"))?
    };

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
pub fn import_external_backup_bytes(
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

#[tauri::command]
pub fn detect_container_db_name(container_name: String) -> Result<Option<String>, String> {
    let clean_container = container_name.trim();
    if !is_valid_identifier(clean_container) {
        return Ok(None);
    }

    let docker_exe = if cfg!(target_os = "windows") {
        "docker.exe"
    } else {
        "docker"
    };

    for env_key in ["MYSQL_DATABASE", "MARIADB_DATABASE", "POSTGRES_DB"] {
        let mut cmd = std::process::Command::new(docker_exe);
        cmd.args(["exec", clean_container, "printenv", env_key]);

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }

        if let Ok(output) = cmd.output() {
            if output.status.success() {
                let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !value.is_empty() {
                    return Ok(Some(value));
                }
            }
        }
    }

    Ok(None)
}
