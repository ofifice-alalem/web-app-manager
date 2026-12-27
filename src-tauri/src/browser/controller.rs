//! Tauri WebView window lifecycle and navigation control.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tokio::sync::Notify;

use super::policy::{BrowserError, NavigationPolicy};

pub const MAIN_WINDOW_LABEL: &str = "main";
const DEFAULT_WINDOW_TITLE: &str = "taqniya";
const DEFAULT_WINDOW_WIDTH: f64 = 1280.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 800.0;
const MIN_WINDOW_WIDTH: f64 = 800.0;
const MIN_WINDOW_HEIGHT: f64 = 600.0;

#[cfg(target_os = "linux")]
const LINUX_SCROLL_PERF_SCRIPT: &str = r#"
(() => {
  const injectPerfStyles = () => {
    if (document.getElementById('taqniya-webkit-scroll-opt')) return;
    const style = document.createElement('style');
    style.id = 'taqniya-webkit-scroll-opt';
    style.textContent = `
      html, body, aside, nav, [class*="sidebar"], [class*="overflow-y-auto"], [class*="overflow-auto"] {
        scroll-behavior: auto !important;
      }
      aside, nav, [class*="sidebar"], [class*="overflow-y-auto"], [class*="overflow-auto"] {
        will-change: scroll-position;
      }
      * {
        backdrop-filter: none !important;
        -webkit-backdrop-filter: none !important;
      }
    `;
    (document.head || document.documentElement).appendChild(style);
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', injectPerfStyles, { once: true });
  } else {
    injectPerfStyles();
  }
})();
"#;

/// Manages the main desktop window and its embedded WebView.
pub struct BrowserController;

impl BrowserController {
    /// Creates the primary client window with navigation interception attached.
    pub fn create_main_window(
        app: &AppHandle,
        policy: Arc<RwLock<NavigationPolicy>>,
        error_notify: Arc<Notify>,
        showing_shell: Arc<AtomicBool>,
    ) -> Result<WebviewWindow, BrowserError> {
        let nav_policy = Arc::clone(&policy);
        let new_window_policy = Arc::clone(&policy);
        let app_for_new_window = app.clone();
        let pending_external_open = Arc::new(Mutex::new(HashSet::<String>::new()));
        let pending_for_new_window = Arc::clone(&pending_external_open);
        let pending_for_download = Arc::clone(&pending_external_open);

        let mut builder = WebviewWindowBuilder::new(
            app,
            MAIN_WINDOW_LABEL,
            WebviewUrl::App("index.html".into()),
        )
            .title(DEFAULT_WINDOW_TITLE)
            .inner_size(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
            .min_inner_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
            .resizable(true)
            .maximized(true)
            .center();

        #[cfg(target_os = "linux")]
        {
            builder = builder.initialization_script(LINUX_SCROLL_PERF_SCRIPT);
        }

        let window = builder
            .on_navigation(move |url| {
                let allowed = nav_policy
                    .read()
                    .map(|guard| guard.is_navigation_allowed(&url))
                    .unwrap_or(false);

                if !allowed {
                    return false;
                }

                let scheme = url.scheme().to_ascii_lowercase();
                if (scheme == "http" || scheme == "https")
                    && url.path().to_ascii_lowercase().ends_with(".pdf")
                {
                    open_target_externally(url.as_str());
                    return false;
                }

                true
            })
            .on_page_load(move |window, payload| {
                if payload.url().scheme() == "chrome-error" {
                    let _ = payload.event() == PageLoadEvent::Started
                        || payload.event() == PageLoadEvent::Finished;
                    showing_shell.store(true, Ordering::SeqCst);
                    let shell_url = if cfg!(debug_assertions) {
                        "http://localhost:1420/index.html"
                    } else if cfg!(target_os = "windows") {
                        "http://tauri.localhost/index.html"
                    } else {
                        "tauri://localhost/index.html"
                    };
                    if let Ok(parsed) = tauri::Url::parse(shell_url) {
                        let _ = window.navigate(parsed);
                    }
                    error_notify.notify_one();
                }
            })
            .on_new_window(move |url, _features| {
                let allowed = new_window_policy
                    .read()
                    .map(|guard| guard.is_navigation_allowed(&url))
                    .unwrap_or(false);

                if !allowed {
                    return NewWindowResponse::Deny;
                }

                let scheme = url.scheme().to_ascii_lowercase();
                if scheme == "http" || scheme == "https" {
                    open_target_externally(url.as_str());
                    return NewWindowResponse::Deny;
                }

                // `blob:` and `data:` URLs cannot be opened directly by an external browser,
                // so download them via the main WebView and open the saved file externally.
                if scheme == "blob" || scheme == "data" {
                    if let Ok(mut pending) = pending_for_new_window.lock() {
                        pending.insert(url.as_str().to_string());
                    }
                    if let Some(window) = app_for_new_window.get_webview_window(MAIN_WINDOW_LABEL) {
                        if let Ok(quoted_url) = serde_json::to_string(url.as_str()) {
                            let script = format!(
                                "(() => {{ const a = document.createElement('a'); a.href = {quoted_url}; a.download = 'document.pdf'; a.style.display = 'none'; document.body.appendChild(a); a.click(); a.remove(); }})();"
                            );
                            let _ = window.eval(&script);
                        }
                    }
                }

                NewWindowResponse::Deny
            })
            .on_download(move |_webview, event| match event {
                DownloadEvent::Requested {
                    url: _,
                    destination,
                } => {
                    if let Some(parent) = destination.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    true
                }
                DownloadEvent::Finished { url, path, success } => {
                    let should_open_externally = pending_for_download
                        .lock()
                        .map(|mut pending| pending.remove(url.as_str()))
                        .unwrap_or(false);

                    if success {
                        if should_open_externally {
                            if let Some(file_path) = path.as_deref() {
                                open_target_externally(&file_path.to_string_lossy());
                            }
                        }
                    } else {
                        eprintln!(
                            "WebView download failed for {url} (destination: {:?})",
                            path
                        );
                    }
                    true
                }
                _ => true,
            })
            .build()
            .map_err(|err| BrowserError::WebViewOperation(err.to_string()))?;

        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::glib::Cast;
            use webkit2gtk::{
                PermissionRequestExt, SettingsExt, UserMediaPermissionRequest,
                UserMediaPermissionRequestExt, WebViewExt,
            };
            let _ = window.with_webview(|webview| {
                let inner = webview.inner();
                if let Some(settings) = inner.settings() {
                    settings.set_enable_smooth_scrolling(false);
                    settings.set_enable_media_stream(true);
                    settings.set_enable_media_capabilities(true);
                }
                inner.connect_permission_request(|_wv, request| {
                    if let Some(media_req) = request.downcast_ref::<UserMediaPermissionRequest>() {
                        if media_req.is_for_audio_device() && !media_req.is_for_video_device() {
                            request.allow();
                            return true;
                        }
                    }
                    false
                });
            });
        }

        Ok(window)
    }

    /// Validates `target_url`, updates the navigation policy, and navigates the main WebView.
    pub fn navigate_to_target(
        app: &AppHandle,
        policy: &Arc<RwLock<NavigationPolicy>>,
        target_url: &str,
    ) -> Result<(), BrowserError> {
        let parsed_url = {
            let mut guard = policy
                .write()
                .map_err(|_| BrowserError::WebViewOperation("Navigation policy lock poisoned".to_string()))?;
            guard.set_target_url(target_url)?
        };

        let window = Self::get_main_window(app)?;
        window
            .navigate(parsed_url)
            .map_err(|err| BrowserError::WebViewOperation(err.to_string()))
    }

    /// Reloads the current page inside the main WebView.
    pub fn reload_webview(app: &AppHandle) -> Result<(), BrowserError> {
        let window = Self::get_main_window(app)?;
        window
            .reload()
            .map_err(|err| BrowserError::WebViewOperation(err.to_string()))
    }

    /// Navigates the main WebView back to the local shell UI (`index.html`)
    /// so loading/recovering/error overlays are shown instead of browser error pages.
    pub fn show_shell_view(app: &AppHandle) -> Result<(), BrowserError> {
        let window = Self::get_main_window(app)?;
        let shell_url = if cfg!(debug_assertions) {
            "http://localhost:1420/index.html"
        } else if cfg!(target_os = "windows") {
            "http://tauri.localhost/index.html"
        } else {
            "tauri://localhost/index.html"
        };
        let parsed = tauri::Url::parse(shell_url)
            .map_err(|err| BrowserError::WebViewOperation(err.to_string()))?;
        window
            .navigate(parsed)
            .map_err(|err| BrowserError::WebViewOperation(err.to_string()))
    }

    fn get_main_window(app: &AppHandle) -> Result<WebviewWindow, BrowserError> {
        app.get_webview_window(MAIN_WINDOW_LABEL)
            .ok_or_else(|| BrowserError::WindowNotFound(MAIN_WINDOW_LABEL.to_string()))
    }
}

/// Opens a URL or local file path using the system's default external handler.
fn open_target_externally(target: &str) {
    #[cfg(target_os = "linux")]
    let result = std::process::Command::new("xdg-open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", target])
        .spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(target).spawn();

    if let Err(err) = result {
        eprintln!("Failed to open '{target}' externally: {err}");
    }
}
