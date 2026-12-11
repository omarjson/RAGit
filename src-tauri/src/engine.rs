use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::Manager;

use crate::AppState;

fn server_bin_name() -> &'static str {
    if std::env::consts::OS == "windows" {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// Pinned llama.cpp release. Bump the tag and the digests below together.
const LLAMA_TAG: &str = "b10066";

/// Release archive for this platform, named as the llama.cpp release publishes it.
fn platform_asset() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("win-cpu-x64.zip"),
        ("windows", "aarch64") => Ok("win-cpu-arm64.zip"),
        ("linux", "x86_64") => Ok("ubuntu-x64.tar.gz"),
        ("linux", "aarch64") => Ok("ubuntu-arm64.tar.gz"),
        ("macos", "aarch64") => Ok("macos-arm64.tar.gz"),
        ("macos", "x86_64") => Ok("macos-x64.tar.gz"),
        (os, arch) => Err(format!("no llama.cpp build for {os}/{arch}")),
    }
}

/// SHA-256 of each pinned release archive (GitHub release asset digests).
/// An archive without a digest here is refused rather than run unverified.
fn expected_sha256(asset: &str) -> Option<&'static str> {
    match asset {
        "win-cpu-x64.zip" => Some("c4edaaf7f06652e57dd5cf302e719bbc761117e823b6bb3fa34b89945fb32b5f"),
        "win-cpu-arm64.zip" => Some("e31261bae601f814ab50fb3b6ce02eb1f85872645b7bbe7fc19e466c1a5212dd"),
        "ubuntu-x64.tar.gz" => Some("8387ddb55db54ea0b12e38182b73284df6b0d1b847f3d53e6111c2102c5da331"),
        "ubuntu-arm64.tar.gz" => Some("bb049c4cd03ebcd4fb3c86a8e48152abc717a9a9dfe7d9da35f814d136075b0b"),
        "macos-arm64.tar.gz" => Some("52db287b6f39dfab93cc0dd1953c13d2108ca12c2817431c79a169ed3da57597"),
        "macos-x64.tar.gz" => Some("2cd0c72e8ecc42bcb7190eaacaaf60d32037d6ee8bfb63ebcab820c5f4dec73d"),
        _ => None,
    }
}

/// Extract every file of a zip into `dir`, flattened to its file name, so the
/// server binary and the shared libraries it loads land side by side.
fn extract_zip(data: &[u8], dir: &std::path::Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let Some(name) = std::path::Path::new(f.name()).file_name().map(|n| n.to_owned()) else {
            continue;
        };
        let mut out = std::fs::File::create(dir.join(name)).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Extract every regular file and symlink of a .tar.gz into `dir`, flattened to
/// file names. Symlinks matter: the shared libraries are versioned links.
fn extract_tar_gz(data: &[u8], dir: &std::path::Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.header().entry_type();
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        let Some(name) = path.file_name().map(|n| n.to_owned()) else {
            continue;
        };
        let dest = dir.join(&name);
        if kind.is_file() {
            let mut out = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        } else if kind.is_symlink() {
            let target = entry
                .link_name()
                .map_err(|e| e.to_string())?
                .and_then(|t| t.file_name().map(|n| n.to_owned()));
            if let Some(target) = target {
                make_symlink(&target, &dest).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn make_symlink(target: &std::ffi::OsStr, dest: &std::path::Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(dest);
    std::os::unix::fs::symlink(target, dest)
}

#[cfg(not(unix))]
fn make_symlink(_target: &std::ffi::OsStr, _dest: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn make_executable(_path: &std::path::Path) -> Result<(), String> {
    Ok(())
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub running: bool,
    pub model_path: Option<String>,
    pub port: Option<u16>,
    pub measured_tps: Option<f64>,
    pub backend: Option<String>,
    pub embed_model: Option<String>,
    pub embed_port: Option<u16>,
}

pub struct EngineState {
    pub child: Mutex<Option<Child>>,
    pub status: Mutex<EngineStatus>,
    pub embed_child: Mutex<Option<Child>>,
    pub start_in_progress: AtomicBool,
    pub embed_dim: Mutex<Option<usize>>,
}

fn engine_dir() -> std::path::PathBuf {
    let mut dir = dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    dir.push("ragit");
    dir.push("engine");
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn server_bin() -> std::path::PathBuf {
    engine_dir().join(server_bin_name())
}

fn models_dir() -> std::path::PathBuf {
    let mut dir = dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    dir.push("ragit");
    dir.push("models");
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn resolve_model(path: &str) -> std::path::PathBuf {
    let name = std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path);
    models_dir().join(name)
}

fn pick_free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .map(|l| l.local_addr().map(|a| a.port()).unwrap_or(11435))
        .unwrap_or(11435)
}

pub fn ensure_binary() -> Result<(), String> {
    if server_bin().exists() {
        return Ok(());
    }
    let asset = platform_asset()?;
    let expected = expected_sha256(asset).ok_or("no pinned checksum for this llama.cpp build")?;
    let url = format!(
        "https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_TAG}/llama-{LLAMA_TAG}-bin-{asset}"
    );
    let client = reqwest::blocking::ClientBuilder::new()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let bytes = client
        .get(&url)
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.bytes())
        .map_err(|e| e.to_string())?;

    // The archive is about to be executed: refuse it unless it matches the pinned digest.
    let actual = format!("{:x}", Sha256::digest(&bytes));
    if actual != expected {
        return Err(format!("llama.cpp archive checksum mismatch (got {actual})"));
    }

    let dir = engine_dir();
    if asset.ends_with(".zip") {
        extract_zip(&bytes, &dir)?;
    } else {
        extract_tar_gz(&bytes, &dir)?;
    }
    if !server_bin().exists() {
        return Err(format!("{} not found in archive", server_bin_name()));
    }
    make_executable(&server_bin())
}

fn is_listening(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &([127, 0, 0, 1], port).into(),
        Duration::from_secs(2),
    )
    .is_ok()
}

fn measure_speed(app: &tauri::AppHandle, port: u16) -> Option<f64> {
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
    let client = reqwest::blocking::ClientBuilder::new()
        .timeout(Duration::from_secs(30))
        .build()
        .ok()?;
    let body = serde_json::json!({
        "model": "ragit-model",
        "messages": [{"role": "user", "content": "Say hello in one word."}],
        "max_tokens": 8,
        "temperature": 0.0,
    });
    let start = std::time::Instant::now();
    let resp = client.post(&url).json(&body).send().ok()?;
    let json: serde_json::Value = resp.json().ok()?;
    let elapsed = start.elapsed().as_secs_f64();
    // llama-server reports exact generation speed in `timings`. Estimate from the
    // output length only when that field is missing.
    let tps = json
        .pointer("/timings/predicted_per_second")
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| {
            let chars = json
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .map_or(0, |s| s.len());
            let est = chars as f64 / 4.0;
            if elapsed > 0.0 { est / elapsed } else { est }
        });
    let est = app.state::<Arc<AppState>>();
    let mut st = est.engine.status.lock().ok()?;
    st.measured_tps = Some(tps);
    st.backend = Some("llama.cpp".into());
    Some(tps)
}

pub fn probe_embed_dim(port: u16) -> Result<usize, String> {
    let url = format!("http://127.0.0.1:{port}/v1/embeddings");
    let client = reqwest::blocking::ClientBuilder::new()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let body = serde_json::json!({
        "model": "ragit-model",
        "input": ["probe"],
        "encoding_format": "base64",
    });
    let resp = client.post(&url).json(&body).send().map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("dimension probe HTTP {}", resp.status()));
    }
    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    let b64 = json
        .pointer("/data/0/embedding")
        .and_then(|v| v.as_str())
        .ok_or("no embedding in probe response")?;
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    let bytes = STANDARD.decode(b64).map_err(|e| e.to_string())?;
    if bytes.len() % 4 != 0 {
        return Err("probe embedding bytes not aligned to f32".into());
    }
    Ok(bytes.len() / 4)
}

#[tauri::command(async)]
pub fn start_engine(
    app: tauri::AppHandle,
    model_path: String,
    port: Option<u16>,
    gpu_layers: Option<i32>,
    embed_model_path: Option<String>,
    embed_port: Option<u16>,
    context_size: Option<usize>,
) -> Result<EngineStatus, String> {
    let state = app.state::<Arc<AppState>>();
    let engine = &state.engine;

    {
        let st = engine.status.lock().map_err(|e| e.to_string())?;
        if st.running {
            return Ok(st.clone());
        }
    }

    if engine.start_in_progress.swap(true, Ordering::SeqCst) {
        return Err("Engine start already in progress".into());
    }

    let result = (|| -> Result<EngineStatus, String> {
        // Honour the context size chosen in Settings instead of a fixed 8192.
        let ctx = context_size.unwrap_or(8192).clamp(512, 262_144);
        let requested = port.unwrap_or_else(pick_free_port);
        // The chat server must not run in --embedding mode: that restricts it to embeddings.
        let (child, actual_port) = spawn_server(&model_path, requested, gpu_layers.unwrap_or(-1), "ragit-model", false, ctx)?;

        let dim = probe_embed_dim(actual_port).ok();

        {
            let mut st = engine.status.lock().map_err(|e| e.to_string())?;
            st.running = true;
            st.model_path = Some(model_path.clone());
            st.port = Some(actual_port);
        }
        *engine.child.lock().map_err(|e| e.to_string())? = Some(child);
        if let Some(d) = dim {
            *engine.embed_dim.lock().map_err(|e| e.to_string())? = Some(d);
        }

        if let Some(emb) = embed_model_path {
            let eport = embed_port.unwrap_or_else(pick_free_port);
            match spawn_server(&emb, eport, gpu_layers.unwrap_or(-1), "ragit-embed", true, 8192) {
                Ok((echild, actual_ep)) => {
                    let edim = probe_embed_dim(actual_ep).ok();
                    {
                        let mut st = engine.status.lock().map_err(|e| e.to_string())?;
                        st.embed_model = Some(emb);
                        st.embed_port = Some(actual_ep);
                    }
                    if let Some(d) = edim {
                        *engine.embed_dim.lock().map_err(|e| e.to_string())? = Some(d);
                    }
                    *engine.embed_child.lock().map_err(|e| e.to_string())? = Some(echild);
                }
                Err(e) => {
                    let mut st = engine.status.lock().map_err(|e| e.to_string())?;
                    st.backend = Some(format!("chat up; embed failed: {e}"));
                }
            }
        }

        // Measure speed in background (after brief warm-up).
        let app2 = app.clone();
        let p = actual_port;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(800));
            let _ = measure_speed(&app2, p);
        });

        // Health probe — checks every 3s; kills state if engine disappears.
        let app3 = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            loop {
                std::thread::sleep(Duration::from_secs(3));
                let state = app3.state::<Arc<AppState>>();
                let dead = {
                    let mut st = match state.engine.status.lock() {
                        Ok(s) => s,
                        Err(_) => { eprintln!("engine mutex poisoned"); break; }
                    };
                    if !st.running {
                        true
                    } else if let Some(p) = st.port {
                        if !is_listening(p) {
                            st.running = false;
                            st.port = None;
                            st.measured_tps = None;
                            st.backend = Some("engine crashed".into());
                            let _ = state.engine.child.lock().ok().and_then(|mut c| c.take());
                            let _ = state.engine.embed_child.lock().ok().and_then(|mut c| c.take());
                            true
                        } else {
                            false
                        }
                    } else {
                        true
                    }
                };
                if dead {
                    break;
                }
            }
        });

        let st = engine.status.lock().map_err(|e| e.to_string())?;
        Ok(st.clone())
    })();

    engine.start_in_progress.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
pub fn stop_engine(app: tauri::AppHandle) -> Result<(), String> {
    let state = app.state::<Arc<AppState>>();
    let engine = &state.engine;
    if let Some(mut child) = engine.child.lock().ok().and_then(|mut c| c.take()) {
        let _ = child.kill();
        let _ = child.wait();
    }
    if let Some(mut child) = engine.embed_child.lock().ok().and_then(|mut c| c.take()) {
        let _ = child.kill();
        let _ = child.wait();
    }
    let mut st = engine.status.lock().map_err(|e| e.to_string())?;
    st.running = false;
    st.port = None;
    st.model_path = None;
    st.measured_tps = None;
    st.backend = None;
    st.embed_model = None;
    st.embed_port = None;
    Ok(())
}

#[tauri::command]
pub fn engine_status(app: tauri::AppHandle) -> EngineStatus {
    let state = app.state::<Arc<AppState>>();
    state.engine.status.lock().ok().map(|s| s.clone()).unwrap_or(EngineStatus {
        running: false, model_path: None, port: None,
        measured_tps: None, backend: None, embed_model: None, embed_port: None,
    })
}

pub fn with_port_from(state: &crate::AppState) -> Result<u16, String> {
    let st = state.engine.status.lock().map_err(|e| e.to_string())?;
    st.port.ok_or("engine not running".into())
}

pub fn embed_port_from(state: &crate::AppState) -> Option<u16> {
    let st = state.engine.status.lock().ok()?;
    st.embed_port
}

pub fn embed_dim_from(state: &crate::AppState) -> Option<usize> {
    let d = state.engine.embed_dim.lock().ok()?;
    *d
}

/// Run a closure with the current engine port. Errors if engine not running.
pub fn with_port<F, T>(f: F) -> Result<T, String>
where
    F: FnOnce(u16) -> Result<T, String>,
{
    use crate::APP_STATE;
    let state = APP_STATE.get().ok_or("app not initialized")?;
    let port = with_port_from(state)?;
    f(port)
}

/// Port of the dedicated embedding engine (no fallback to chat model).
pub fn embed_port() -> Option<u16> {
    let state = crate::APP_STATE.get()?;
    embed_port_from(state)
}

/// Stored embedding dimension, probed on engine start.
pub fn embed_dim() -> Option<usize> {
    let state = crate::APP_STATE.get()?;
    embed_dim_from(state)
}

/// Forward a child's output to our stderr. Without a reader the pipe fills up
/// and the child blocks forever once llama-server logs enough.
fn drain_pipe<R: std::io::Read + Send + 'static>(pipe: R) {
    use std::io::BufRead;
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(pipe);
        let mut line = String::new();
        while reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
            eprintln!("llama-server: {}", line.trim_end());
            line.clear();
        }
    });
}

/// Spawn a llama-server instance; retries nearby ports on conflict.
fn spawn_server(
    model_path: &str,
    port: u16,
    gpu_layers: i32,
    alias: &str,
    embedding: bool,
    ctx: usize,
) -> Result<(Child, u16), String> {
    ensure_binary()?;
    let bin = server_bin();
    let resolved = resolve_model(model_path);
    if !resolved.exists() {
        return Err(format!("model not found: {}", resolved.display()));
    }

    for attempt in 0..10 {
        let p = port.saturating_add(attempt as u16);
        let mut command = Command::new(&bin);
        command
            .arg("-m").arg(&resolved)
            .arg("--port").arg(p.to_string())
            .arg("--host").arg("127.0.0.1")
            .arg("-ngl").arg(gpu_layers.to_string())
            .arg("-c").arg(ctx.to_string())
            .arg("--alias").arg(alias);
        if embedding {
            command.arg("--embedding");
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());

        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                if attempt < 9 {
                    continue;
                }
                return Err(format!("failed to start engine: {e}"));
            }
        };
        if let Some(stdout) = child.stdout.take() {
            drain_pipe(stdout);
        }
        if let Some(stderr) = child.stderr.take() {
            drain_pipe(stderr);
        }

        for _ in 0..40 {
            if is_listening(p) {
                return Ok((child, p));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        // Didn't start in time on this port; kill and try next.
        let _ = child.kill();
        let _ = child.wait();
    }
    Err("engine did not listen on any port within time".into())
}

pub fn init_state() -> EngineState {
    EngineState {
        child: Mutex::new(None),
        embed_child: Mutex::new(None),
        status: Mutex::new(EngineStatus {
            running: false,
            model_path: None,
            port: None,
            measured_tps: None,
            backend: None,
            embed_model: None,
            embed_port: None,
        }),
        start_in_progress: AtomicBool::new(false),
        embed_dim: Mutex::new(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASSETS: [&str; 6] = [
        "win-cpu-x64.zip",
        "win-cpu-arm64.zip",
        "ubuntu-x64.tar.gz",
        "ubuntu-arm64.tar.gz",
        "macos-arm64.tar.gz",
        "macos-x64.tar.gz",
    ];

    /// Every archive the downloader can pick must carry a pinned digest, otherwise
    /// an unverified binary would be unpacked and executed.
    #[test]
    fn every_supported_asset_is_pinned() {
        for asset in ASSETS {
            let digest = expected_sha256(asset).expect(asset);
            assert_eq!(digest.len(), 64, "{asset} digest is not a SHA-256");
            assert!(
                digest.chars().all(|c| c.is_ascii_hexdigit()),
                "{asset} digest is not hex"
            );
        }
    }

    #[test]
    fn this_platform_has_a_downloadable_asset() {
        match platform_asset() {
            Ok(asset) => assert!(expected_sha256(asset).is_some(), "{asset} is not pinned"),
            // Unsupported platforms are reported, not silently mis-downloaded.
            Err(e) => assert!(e.contains("no llama.cpp build"), "{e}"),
        }
    }

    #[test]
    fn asset_names_match_the_pinned_release_scheme() {
        for asset in ASSETS {
            let url = format!(
                "https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_TAG}/llama-{LLAMA_TAG}-bin-{asset}"
            );
            assert!(url.ends_with(asset), "{url}");
            assert!(asset.ends_with(".zip") || asset.ends_with(".tar.gz"));
        }
    }
}
