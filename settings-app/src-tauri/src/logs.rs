//! Read-only access to the host application's SQLite recovery & cron logs database.

use std::path::PathBuf;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use tauri::Manager;

pub const HOST_IDENTIFIER: &str = "com.taqniya.client";
pub const LOG_DB_FILENAME: &str = "desktop-host-logs.db";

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

#[tauri::command]
pub fn load_recent_logs(app: tauri::AppHandle, limit: u32) -> Result<Vec<LogEventDto>, String> {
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
pub fn load_event_executions(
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
pub fn clear_all_logs(app: tauri::AppHandle) -> Result<String, String> {
    let Some(db_path) = resolve_host_db_path(&app) else {
        return Ok("سجل العمليات فارغ بالفعل.".to_string());
    };

    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| format!("فشل فتح قاعدة بيانات السجلات: {e}"))?;

    conn.execute("DELETE FROM command_executions", [])
        .map_err(|e| format!("فشل مسح تفاصيل الأوامر: {e}"))?;
    let deleted = conn
        .execute("DELETE FROM recovery_events", [])
        .map_err(|e| format!("فشل مسح أحداث السجل: {e}"))?;

    Ok(format!("تم مسح سجل العمليات بالكامل ({deleted} سجل)."))
}
