use crate::catalog;
use crate::hardware;

#[tauri::command(async)]
pub fn detect_hardware() -> hardware::HardwareInfo {
    hardware::probe()
}

#[tauri::command(async)]
pub fn list_models() -> Vec<catalog::CatalogModel> {
    catalog::load_catalog()
}

#[tauri::command(async)]
pub fn search_hf_models(query: String) -> Vec<catalog::SearchHit> {
    catalog::search_hf(query)
}
