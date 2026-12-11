use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct ExportChunk {
    file_name: String,
    chunk_index: i64,
    level: i64,
    content: String,
}

#[derive(Serialize, Deserialize)]
struct ExportFile {
    path: String,
    file_name: String,
    content_hash: String,
    status: String,
    level: i64,
    chunks: Vec<ExportChunk>,
}

#[derive(Serialize, Deserialize)]
struct ExportLibrary {
    library_id: String,
    version: u32,
    files: Vec<ExportFile>,
}

#[tauri::command(async)]
pub fn export_library(path: String, library_id: Option<String>) -> Result<String, String> {
    let lib = library_id.unwrap_or_else(|| "default".to_string());
    let store = &crate::APP_STATE.get()
        .ok_or("app not initialized")?
        .store;
    let files = store.get_files(&lib).map_err(|e| e.to_string())?;
    let mut out_files = Vec::new();
    for f in files {
        let fname = f.file_name.clone();
        let chunks = store
            .get_chunks_for_file(f.id)
            .map_err(|e| e.to_string())?;
        out_files.push(ExportFile {
            path: f.path,
            file_name: fname.clone(),
            content_hash: f.content_hash,
            status: f.status,
            level: f.level,
            chunks: chunks
                .into_iter()
                .map(|(idx, level, content)| ExportChunk {
                    file_name: fname.clone(),
                    chunk_index: idx,
                    level,
                    content,
                })
                .collect(),
        });
    }
    let export = ExportLibrary {
        library_id: lib.clone(),
        version: 1,
        files: out_files,
    };
    let json = serde_json::to_string_pretty(&export).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(format!("Exported library '{lib}' to {path}"))
}

#[tauri::command(async)]
pub fn import_library(path: String, library_id: Option<String>) -> Result<String, String> {
    let lib = library_id.unwrap_or_else(|| "default".to_string());
    let store = &crate::APP_STATE.get()
        .ok_or("app not initialized")?
        .store;
    store.add_library(&lib, &lib).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(Path::new(&path)).map_err(|e| e.to_string())?;
    let export: ExportLibrary = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let embed_port = crate::engine::embed_port();
    let mut file_count = 0usize;
    let mut chunk_count = 0usize;
    for f in export.files {
        let file_id = store
            .upsert_file(&lib, &f.path, &f.file_name, &f.content_hash)
            .map_err(|e| e.to_string())?;
        // Keep the exported chunk order; chunk_index is the persisted order.
        let mut ordered = f.chunks;
        ordered.sort_by_key(|c| c.chunk_index);
        let texts: Vec<String> = ordered.into_iter().map(|c| c.content).collect();
        let refs: Vec<&str> = texts.iter().map(|t| t.as_str()).collect();
        // Rebuild the vectors with the running embed model so imported chunks are
        // searchable through the vector index, not only stored as text.
        let embeddings: Vec<Option<Vec<f32>>> = match embed_port {
            Some(port) if !refs.is_empty() => match crate::rag::embed::embed_batch(port, &refs) {
                Ok(vecs) => vecs.into_iter().map(Some).collect(),
                Err(e) => {
                    eprintln!("import embed failed for {}: {e}", f.file_name);
                    vec![None; texts.len()]
                }
            },
            _ => vec![None; texts.len()],
        };
        let level = f.level.clamp(1, 5) as u8;
        chunk_count += crate::rag::indexer::persist_chunks(
            store, &lib, file_id, &f.file_name, 4, level, &texts, &embeddings,
        )?;
        file_count += 1;
    }
    Ok(format!(
        "Imported {file_count} files, {chunk_count} chunks into '{lib}'{}",
        if embed_port.is_some() {
            " (embedded)"
        } else {
            " (no embed model running: stored without vectors)"
        }
    ))
}
