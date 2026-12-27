//! Generic Docker container start/stop helper.

#[tauri::command]
pub fn run_containers(action: String, containers: Vec<String>) -> Result<String, String> {
    if action != "start" && action != "stop" {
        return Err("Unsupported action; expected 'start' or 'stop'".to_string());
    }
    if containers.is_empty() {
        return Err("لم يتم تحديد أي حاويات.".to_string());
    }

    let docker_exe = if cfg!(target_os = "windows") {
        "docker.exe"
    } else {
        "docker"
    };

    let mut outputs = Vec::new();
    for raw_name in containers {
        let container = raw_name.trim();
        if container.is_empty()
            || !container
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("اسم الحاوية غير صالح: '{raw_name}'"));
        }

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
