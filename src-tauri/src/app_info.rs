use serde::Serialize;
use specta::Type;

/// Сведения о приложении для проверки IPC.
#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub os: String,
}

fn build_info(version: &str) -> AppInfo {
    AppInfo {
        version: version.to_string(),
        os: std::env::consts::OS.to_string(),
    }
}

#[tauri::command]
pub fn app_info(app: tauri::AppHandle) -> AppInfo {
    build_info(&app.package_info().version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_info_fills_fields() {
        let info = build_info("1.2.3");
        assert_eq!(info.version, "1.2.3");
        assert_eq!(info.os, std::env::consts::OS);
    }
}
