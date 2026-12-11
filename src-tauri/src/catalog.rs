use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::hardware::HardwareInfo;

#[derive(Debug, Clone, Deserialize)]
pub struct QuantFile {
    pub file: String,
    pub size_gb: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    pub repo: String,
    #[serde(default)]
    pub modalities: Vec<String>,
    #[serde(default)]
    pub context: usize,
    #[serde(default)]
    pub embed: bool,
    pub quants: BTreeMap<String, QuantFile>,
}

#[derive(Debug, Clone, Deserialize)]
struct Catalog {
    models: Vec<ModelEntry>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub enum Fitness {
    /// Fits comfortably.
    Fits,
    /// Tight — will run but slowly / may spill to CPU.
    Tight,
    /// Will not fit.
    TooBig,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ModelVariant {
    pub quant: String,
    pub size_gb: f64,
    pub file: String,
    pub fitness: Fitness,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub default_file: String,
    pub modalities: Vec<String>,
    pub context: usize,
    pub embed: bool,
    pub variants: Vec<ModelVariant>,
}

fn classify(size_bytes: u64, hw: &HardwareInfo) -> Fitness {
    let vram = hw.vram_bytes.unwrap_or(0);
    let ram = hw.total_ram_bytes;
    // Reserve 2 GB for the OS / other processes.
    let ram_avail = ram.saturating_sub(2u64 * 1024 * 1024 * 1024);

    if vram > 0 {
        if size_bytes <= vram / 2 {
            Fitness::Fits
        } else if size_bytes <= vram {
            Fitness::Tight
        } else if size_bytes <= ram_avail {
            Fitness::Tight // spills to CPU/RAM
        } else {
            Fitness::TooBig
        }
    } else if size_bytes <= ram_avail / 2 {
        Fitness::Fits
    } else if size_bytes <= ram_avail {
        Fitness::Tight
    } else {
        Fitness::TooBig
    }
}

pub fn load_catalog() -> Vec<CatalogModel> {
    let yaml = include_str!("../../catalog/models.yaml");
    let catalog: Catalog = serde_yaml::from_str(yaml).unwrap_or_else(|e| {
        eprintln!("model catalog is invalid: {e}");
        Catalog { models: vec![] }
    });
    let hw = crate::hardware::probe_cached();
    catalog
        .models
        .into_iter()
        .map(|m| {
            let variants: Vec<ModelVariant> = m
                .quants
                .iter()
                .map(|(quant, q)| {
                    let size_bytes = (q.size_gb * 1024.0 * 1024.0 * 1024.0) as u64;
                    ModelVariant {
                        quant: quant.clone(),
                        size_gb: q.size_gb,
                        file: q.file.clone(),
                        fitness: classify(size_bytes, hw),
                    }
                })
                .collect();
            let default_file = m
                .quants
                .get("Q4_K_M")
                .or_else(|| m.quants.values().next())
                .map(|q| q.file.clone())
                .unwrap_or_default();
            CatalogModel {
                id: m.id,
                name: m.name,
                repo: m.repo,
                default_file,
                modalities: m.modalities,
                context: m.context,
                embed: m.embed,
                variants,
            }
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct HfModel {
    id: String,
    #[serde(default)]
    pipeline_tag: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    downloads: Option<u64>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub id: String,
    pub repo: String,
    pub modalities: Vec<String>,
    pub context: usize,
    pub embed: bool,
    pub size_gb: f64,
    pub fitness: Fitness,
    pub downloads: u64,
}

/// Search HuggingFace for GGUF models by free-text query.
/// Returns best-effort matches with the largest GGUF file as the default.
pub fn search_hf(query: String) -> Vec<SearchHit> {
    let url = format!(
        "https://huggingface.co/api/models?search={}&filter=gguf&limit=25",
        urlencode(&query)
    );
    let client = reqwest::blocking::Client::builder()
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new());
    let resp = match client.get(&url).send() {
        Ok(r) if r.status().is_success() => r,
        _ => return vec![],
    };
    let models: Vec<HfModel> = match resp.json() {
        Ok(m) => m,
        Err(_) => return vec![],
    };
    let hw = crate::hardware::probe_cached();
    models
        .into_iter()
        .map(|m| {
            let repo = m.id.clone();
            let modalities = infer_modalities(&m);
            let embed = m.tags.iter().any(|t| t.to_lowercase().contains("embed"))
                || repo.to_lowercase().contains("embed");
            // GGUF repos usually have a single primary file; we can't know exact
            // size without listing files, so estimate from downloads rank instead.
            let size_gb = estimate_size_gb(&m);
            let fitness = classify((size_gb * 1024.0 * 1024.0 * 1024.0) as u64, hw);
            SearchHit {
                id: repo.clone(),
                repo,
                modalities,
                context: 8192,
                embed,
                size_gb,
                fitness,
                downloads: m.downloads.unwrap_or(0),
            }
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct HfTreeNode {
    path: String,
    #[serde(default)]
    size: Option<u64>,
}

/// Resolve which GGUF file to download for a repo by listing its files.
///
/// The catalog names its files exactly; for arbitrary search results we ask
/// Hugging Face instead of guessing a name (which 404s). The largest
/// single-file GGUF wins, preferring Q4_K_M when several quants ship. Split
/// releases (`…-00001-of-00002.gguf`) and mmproj projectors are skipped.
#[tauri::command(async)]
pub fn resolve_model_file(repo: String) -> Result<String, String> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(&url).send().map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Hugging Face {} for {repo}", resp.status()));
    }
    let files: Vec<HfTreeNode> = resp.json().map_err(|e| e.to_string())?;

    let mut best: Option<(u64, String)> = None;
    let mut shard: Option<String> = None;
    for f in files {
        let name = f.path;
        let lower = name.to_lowercase();
        if !lower.ends_with(".gguf") || lower.contains("mmproj") {
            continue;
        }
        if lower.contains("-of-") {
            shard.get_or_insert(name);
            continue;
        }
        let size = f.size.unwrap_or(0);
        // A Q4_K_M quant is the catalog's default; rank it above the rest.
        let rank = if lower.contains("q4_k_m") {
            size.saturating_add(1u64 << 40)
        } else {
            size
        };
        if best.as_ref().map_or(true, |(b, _)| rank > *b) {
            best = Some((rank, name));
        }
    }
    match best {
        Some((_, name)) => Ok(name),
        None => Err(match shard {
            Some(s) => format!(
                "{repo} only ships split GGUF files (e.g. {s}); a single-file download is not supported"
            ),
            None => format!("{repo} has no GGUF file"),
        }),
    }
}

fn urlencode(s: &str) -> String {    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn infer_modalities(m: &HfModel) -> Vec<String> {
    let mut mods = vec!["text".to_string()];
    let all = format!("{:?}", m.tags);
    if all.to_lowercase().contains("vision") {
        mods.push("vision".to_string());
    }
    if all.to_lowercase().contains("audio") {
        mods.push("audio".to_string());
    }
    mods
}

fn estimate_size_gb(m: &HfModel) -> f64 {
    // Heuristic: smaller models are more common; rank by downloads if present.
    // Without file listing we can't know exactly, so default to a mid size.
    if m.tags.iter().any(|t| t.to_lowercase().contains("embedding")) {
        return 0.5;
    }
    4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped catalog must parse and name files that a single-file download
    /// can actually fetch. Split GGUF repos (…-00001-of-00002.gguf) are not
    /// downloadable by the single-name downloader and must not be listed.
    #[test]
    fn catalog_parses_and_names_single_gguf_files() {
        let yaml = include_str!("../../catalog/models.yaml");
        let catalog: Catalog = serde_yaml::from_str(yaml).expect("catalog parses");
        assert!(!catalog.models.is_empty());

        let mut ids = std::collections::HashSet::new();
        for m in &catalog.models {
            assert!(ids.insert(m.id.clone()), "duplicate model id {}", m.id);
            assert!(!m.repo.is_empty(), "{} has no repo", m.id);
            assert!(!m.quants.is_empty(), "{} has no quants", m.id);
            for (quant, q) in &m.quants {
                assert!(q.file.ends_with(".gguf"), "{}/{} is not a .gguf", m.id, quant);
                assert!(!q.file.contains('/'), "{}/{} has a path separator", m.id, quant);
                assert!(!q.file.contains("-of-"), "{}/{} is a split GGUF shard", m.id, quant);
                assert!(q.size_gb > 0.0, "{}/{} has no size", m.id, quant);
            }
            if m.embed {
                assert!(
                    m.quants.len() >= 1,
                    "embedding model {} needs at least one quant",
                    m.id
                );
            }
        }
    }

    /// Fitness must never claim a model fits when it is far larger than RAM.
    #[test]
    fn oversized_models_are_too_big() {
        let hw = HardwareInfo {
            os: "test".into(),
            arch: "test".into(),
            cpu_cores: 4,
            cpu_brand: "test".into(),
            total_ram_bytes: 8 * 1024 * 1024 * 1024,
            gpu_backend: "unknown".into(),
            gpu_name: None,
            vram_bytes: None,
        };
        let too_big = classify(32 * 1024 * 1024 * 1024, &hw);
        assert!(matches!(too_big, Fitness::TooBig));
        let fits = classify(512 * 1024 * 1024, &hw);
        assert!(matches!(fits, Fitness::Fits));
    }
}
