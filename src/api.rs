//! Model providers. Each request returns one picture: SVG or raster.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::time::Duration;

const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta";

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Interactions API with the SVG layering task.
    GeminiSvg,
    /// generateContent, returns a PNG or JPG.
    GeminiRaster,
}

pub struct GeminiModel {
    pub label: &'static str,
    pub id: &'static str,
    pub kind: Kind,
}

pub const GEMINI_MODELS: &[GeminiModel] = &[
    GeminiModel { label: "Nano Banana 3 (SVG)", id: "gemini-nano-banana-3", kind: Kind::GeminiSvg },
    GeminiModel { label: "Nano Banana 3 (Image)", id: "gemini-nano-banana-3", kind: Kind::GeminiRaster },
    GeminiModel { label: "Nano Banana Pro", id: "gemini-3-pro-image", kind: Kind::GeminiRaster },
    GeminiModel { label: "Nano Banana 2", id: "gemini-3.1-flash-image", kind: Kind::GeminiRaster },
    GeminiModel { label: "Nano Banana", id: "gemini-2.5-flash-image", kind: Kind::GeminiRaster },
];

#[derive(Clone)]
pub enum Target {
    Gemini { key: String, model: String, kind: Kind },
    Local { host: String, key: String, model: String },
}

#[derive(Clone)]
pub struct Reference {
    pub name: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct Request {
    pub target: Target,
    pub prompt: String,
    pub aspect: String,
    pub reference: Option<Reference>,
    /// Local models only.
    pub seed: Option<i64>,
    pub size: Option<(u32, u32)>,
}

pub struct Picture {
    pub ext: &'static str,
    pub bytes: Vec<u8>,
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(seconds)))
        .http_status_as_error(false) // so the provider's error message can be read
        .build()
        .into()
}

fn read_reply(mut res: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
    let status = res.status();
    let text = res
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| format!("Could not read the reply: {e}"))?;
    let data: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let msg = data["error"]["message"]
            .as_str()
            .or_else(|| data["error"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(msg);
    }
    if data.is_null() {
        return Err("The reply was not JSON.".into());
    }
    Ok(data)
}

fn picture(mime: &str, bytes: Vec<u8>) -> Picture {
    let ext = if mime.contains("svg") {
        "svg"
    } else if mime.contains("jpeg") || mime.contains("jpg") {
        "jpg"
    } else if mime.contains("webp") {
        "webp"
    } else {
        "png"
    };
    Picture { ext, bytes }
}

fn decode(data: &Value) -> Result<Vec<u8>, String> {
    B64.decode(data.as_str().unwrap_or_default())
        .map_err(|e| format!("Bad image data: {e}"))
}

pub fn generate(req: &Request) -> Result<Picture, String> {
    match &req.target {
        Target::Gemini { key, model, kind: Kind::GeminiSvg } => gemini_svg(req, key, model),
        Target::Gemini { key, model, kind: Kind::GeminiRaster } => gemini_raster(req, key, model),
        Target::Local { host, key, model } => local_svg(req, host, key, model),
    }
}

fn gemini_svg(req: &Request, key: &str, model: &str) -> Result<Picture, String> {
    let input = match &req.reference {
        Some(r) => json!([
            { "type": "text", "text": req.prompt },
            { "type": "image", "mime_type": r.mime, "data": B64.encode(&r.bytes) },
        ]),
        None => json!(req.prompt),
    };
    let body = json!({
        "model": model,
        "input": input,
        "response_modalities": ["text", "image"],
        "generation_config": { "image_config": { "task": "svg_layering" }, "thinking_level": "medium" },
        "response_format": { "type": "image", "aspect_ratio": req.aspect, "image_size": "2K" },
    });
    let res = agent(300)
        .post(format!("{GEMINI}/interactions"))
        .header("x-goog-api-key", key)
        .header("Api-Revision", "2026-05-20")
        .send_json(&body)
        .map_err(|e| format!("Request failed: {e}"))?;
    let data = read_reply(res)?;

    let content: Vec<&Value> = data["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["type"] == "model_output")
        .flat_map(|s| s["content"].as_array().into_iter().flatten())
        .collect();
    let images: Vec<&&Value> = content
        .iter()
        .filter(|c| c["type"] == "image" && c["data"].is_string())
        .collect();
    // Prefer the SVG. The reply also carries a PNG preview, used only if there is no SVG.
    let part = images
        .iter()
        .find(|c| c["mime_type"].as_str().is_some_and(|m| m.contains("svg")))
        .or_else(|| images.first());
    match part {
        Some(p) => Ok(picture(p["mime_type"].as_str().unwrap_or("image/png"), decode(&p["data"])?)),
        None => {
            let text: Vec<&str> = content.iter().filter_map(|c| c["text"].as_str()).collect();
            Err(format!("No image came back. {}", text.join(" ")))
        }
    }
}

fn gemini_raster(req: &Request, key: &str, model: &str) -> Result<Picture, String> {
    let mut parts = vec![json!({ "text": req.prompt })];
    if let Some(r) = &req.reference {
        parts.push(json!({ "inline_data": { "mime_type": r.mime, "data": B64.encode(&r.bytes) } }));
    }
    let body = json!({
        "contents": [{ "parts": parts }],
        "generationConfig": {
            "responseModalities": ["TEXT", "IMAGE"],
            "imageConfig": { "aspectRatio": req.aspect },
        },
    });
    let res = agent(180)
        .post(format!("{GEMINI}/models/{model}:generateContent"))
        .header("x-goog-api-key", key)
        .send_json(&body)
        .map_err(|e| format!("Request failed: {e}"))?;
    let data = read_reply(res)?;

    let parts = data["candidates"][0]["content"]["parts"].as_array();
    let inline = parts.into_iter().flatten().find_map(|p| {
        let i = if p["inlineData"].is_object() { &p["inlineData"] } else { &p["inline_data"] };
        i["data"].is_string().then_some(i)
    });
    match inline {
        Some(i) => {
            let mime = i["mimeType"].as_str().or_else(|| i["mime_type"].as_str()).unwrap_or("image/png");
            Ok(picture(mime, decode(&i["data"])?))
        }
        None => {
            let why = data["promptFeedback"]["blockReason"]
                .as_str()
                .or_else(|| data["candidates"][0]["finishReason"].as_str())
                .unwrap_or("no reason given");
            Err(format!("No image came back ({why})."))
        }
    }
}

/// Local language models can't draw pixels, but they can write SVG.
fn local_svg(req: &Request, host: &str, key: &str, model: &str) -> Result<Picture, String> {
    let (w, h) = req.size.unwrap_or_else(|| {
        let mut n = req.aspect.split(':').filter_map(|v| v.parse::<f32>().ok());
        let (a, b) = (n.next().unwrap_or(1.0), n.next().unwrap_or(1.0));
        let long = 1024.0;
        if a >= b { (long as u32, (long * b / a) as u32) } else { ((long * a / b) as u32, long as u32) }
    });
    let system = format!(
        "You draw SVG artwork. Reply with ONLY one complete <svg>…</svg> document with width=\"{w}\" \
         height=\"{h}\" and viewBox=\"0 0 {w} {h}\". No commentary, no markdown fences, no scripts."
    );
    let mut options = json!({ "num_ctx": 8192 });
    if let Some(seed) = req.seed {
        options["seed"] = json!(seed);
    }
    let body = json!({
        "model": model,
        "stream": false,
        "options": options,
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": req.prompt }],
    });
    let mut post = agent(600).post(format!("{}/api/chat", host.trim_end_matches('/')));
    if !key.is_empty() {
        post = post.header("Authorization", format!("Bearer {key}"));
    }
    let res = post.send_json(&body).map_err(|e| format!("Cannot reach the local server: {e}"))?;
    let data = read_reply(res)?;
    let text = data["message"]["content"].as_str().unwrap_or_default();
    match (text.find("<svg"), text.rfind("</svg>")) {
        (Some(a), Some(b)) if b > a => Ok(picture("image/svg+xml", text[a..b + 6].as_bytes().to_vec())),
        _ => Err("The model did not return an SVG. Try another model or rephrase.".into()),
    }
}

pub fn local_models(host: &str, key: &str) -> Result<Vec<String>, String> {
    let mut get = agent(8).get(format!("{}/api/tags", host.trim_end_matches('/')));
    if !key.is_empty() {
        get = get.header("Authorization", format!("Bearer {key}"));
    }
    let res = get.call().map_err(|e| format!("Cannot reach the local server: {e}"))?;
    let data = read_reply(res)?;
    Ok(data["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_owned))
        .collect())
}

// ── Video ────────────────────────────────────────────────────────────────────

/// (label, model id). Google shut Veo down on the Gemini API; Omni is its replacement.
pub const VIDEO_MODELS: &[(&str, &str)] = &[("Gemini Omni 1.2 Flash", "gemini-omni-1.2-flash")];

pub struct VideoRequest {
    pub key: String,
    pub model: String,
    pub prompt: String,
    pub aspect: String,
    pub resolution: String,
    pub seconds: u32,
    /// A start image (image to video).
    pub image: Option<Reference>,
    /// A clip to edit or extend (15 seconds or less).
    pub video: Option<Reference>,
}

pub fn generate_video(req: &VideoRequest) -> Result<Picture, String> {
    let mut items = Vec::new();
    if let Some(r) = &req.image {
        items.push(json!({ "type": "image", "mime_type": r.mime, "data": B64.encode(&r.bytes) }));
    }
    if let Some(r) = &req.video {
        items.push(json!({ "type": "video", "mime_type": r.mime, "data": B64.encode(&r.bytes) }));
    }
    let input = if items.is_empty() {
        json!(req.prompt)
    } else {
        items.push(json!({ "type": "text", "text": req.prompt }));
        json!(items)
    };
    let mut body = json!({
        "model": req.model,
        "input": input,
        "stream": false,
        "response_format": {
            "type": "video",
            "aspect_ratio": req.aspect,
            "resolution": req.resolution,
            "duration": format!("{}s", req.seconds),
        },
    });
    if req.image.is_some() && req.video.is_none() {
        body["generation_config"] = json!({ "video_config": { "task": "image_to_video" } });
    }
    // The reply arrives when the video is finished, which can take minutes.
    let res = agent(900)
        .post(format!("{GEMINI}/interactions"))
        .header("x-goog-api-key", &req.key)
        .send_json(&body)
        .map_err(|e| format!("Request failed: {e}"))?;
    let data = read_reply(res)?;

    let content: Vec<&Value> = data["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["type"] == "model_output")
        .flat_map(|s| s["content"].as_array().into_iter().flatten())
        .collect();
    let part = content.iter().find(|c| c["type"] == "video");
    match part {
        Some(p) if p["data"].is_string() => Ok(Picture { ext: "mp4", bytes: decode(&p["data"])? }),
        Some(p) if p["uri"].is_string() => {
            // Google-hosted file instead of inline data.
            let mut res = agent(600)
                .get(p["uri"].as_str().unwrap_or_default())
                .header("x-goog-api-key", &req.key)
                .call()
                .map_err(|e| format!("Could not download the video: {e}"))?;
            let bytes = res
                .body_mut()
                .with_config()
                .limit(1024 * 1024 * 1024)
                .read_to_vec()
                .map_err(|e| format!("Could not download the video: {e}"))?;
            Ok(Picture { ext: "mp4", bytes })
        }
        _ => {
            let text: Vec<&str> = content.iter().filter_map(|c| c["text"].as_str()).collect();
            Err(format!("No video came back. {}", text.join(" ")))
        }
    }
}
