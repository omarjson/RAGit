use std::path::Path;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

use crate::engine;

/// Describe an image using a vision-capable model loaded in the engine (mmproj).
pub fn describe_image(path: &Path) -> Result<String, String> {
    let port = engine::with_port(|p| Ok(p))?;
    let bytes = std::fs::read(path).map_err(|e| format!("read image: {e}"))?;
    let b64 = B64.encode(bytes);
    let mime = match path.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "image/png",
    };
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
    let client = reqwest::blocking::Client::new();
    let payload = serde_json::json!({
        "model": "ragit-model",
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": "Describe this image in detail for retrieval. Mention any text, objects, charts, and context." },
                { "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{b64}") } }
            ]
        }],
        "stream": false,
        "max_tokens": 512
    });
    let resp = client.post(&url).json(&payload).send().map_err(|e| format!("vision request: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("vision HTTP {}", resp.status()));
    }
    let json: serde_json::Value = resp.json().map_err(|e| format!("vision JSON: {e}"))?;
    json.pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "vision: no content in response".into())
}

/// Transcribe audio/video using a locally-installed whisper.cpp (`whisper-cli`).
pub fn transcribe_media(path: &Path) -> Result<String, String> {
    let out = std::process::Command::new("whisper-cli")
        .arg("-f")
        .arg(path)
        .arg("--no-prints")
        .arg("-otxt")
        .output()
        .map_err(|e| format!("whisper-cli not found or failed: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(format!("whisper-cli error: {stderr}"))
    }
}

/// Extract frames from a video using ffmpeg (if installed) and describe them.
/// Frames go into a private directory: reading the shared temp dir would
/// describe unrelated files.
pub fn describe_video_frames(path: &Path) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("ragit_frames_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("temp dir: {e}"))?;
    let pattern = dir.join("frame_%04d.png");
    let status = std::process::Command::new("ffmpeg")
        .arg("-y")
        .arg("-i")
        .arg(path)
        .arg("-vf")
        .arg("fps=1/5")
        .arg(&pattern)
        .status()
        .map_err(|e| format!("ffmpeg not found or failed: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err("ffmpeg frame extraction failed".into());
    }
    let mut frames: Vec<std::path::PathBuf> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("png"))
            .collect(),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("temp frames: {e}"));
        }
    };
    frames.sort();
    let mut descriptions = Vec::new();
    for frame in &frames {
        match describe_image(frame) {
            Ok(d) => descriptions.push(d),
            Err(e) => eprintln!("frame describe failed: {e}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    if descriptions.is_empty() {
        Err("no frames could be described".into())
    } else {
        Ok(descriptions.join("\n\n"))
    }
}
