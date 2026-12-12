//! Android: the desktop updater cannot install bundles here; updates come
//! from the store or a fresh APK, so every check answers "nothing".

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

#[tauri::command]
pub async fn update_check(_app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    Ok(None)
}

#[tauri::command]
pub fn update_cached(_app: AppHandle) -> Option<UpdateInfo> {
    None
}

#[tauri::command]
pub async fn update_install(_app: AppHandle) -> Result<(), String> {
    Err("Updates aren't available in this build; get the new version from the store.".into())
}

pub fn watch(_app: AppHandle) {}
