//! Local OpenAI-compatible `/v1/audio/transcriptions` bridge for TinyASR.
//!
//! Used by Hex's Labs > Remote dictation > Custom API (`openai-transcriptions`).
//! Listens on loopback only and never sends audio anywhere.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tinyasr::lid;
use tinyasr::{Models, Transcription};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const TARGET_RATE: u32 = 16_000;

struct Config {
    bind: String,
    models: Vec<PathBuf>,
    model_dir: Option<PathBuf>,
    vad: PathBuf,
    tinylid: Option<PathBuf>,
    language: String,
    beam: usize,
    threads: usize,
}

struct LoadedModel {
    name: String,
    models: Models,
    langs: Vec<String>,
}

struct Bridge {
    models: Vec<LoadedModel>,
    tinylid: Option<lid::Model>,
    language: String,
    beam: usize,
}

impl Bridge {
    fn all_langs(&self) -> Vec<&str> {
        let mut langs: Vec<&str> = Vec::new();
        for model in &self.models {
            for lang in &model.langs {
                if !langs.iter().any(|l| l.eq_ignore_ascii_case(lang)) {
                    langs.push(lang.as_str());
                }
            }
        }
        langs
    }

    fn find_model(&self, lang: &str) -> Result<(&LoadedModel, String), String> {
        for model in &self.models {
            if let Some(found) = model.langs.iter().find(|l| language_matches(lang, l)) {
                return Ok((model, found.clone()));
            }
        }
        Err(format!(
            "language `{lang}` is not in any loaded model (has: {})",
            self.all_langs().join(", ")
        ))
    }
}

fn lang_base(s: &str) -> &str {
    s.split(['-', '_']).next().unwrap_or(s)
}

fn language_matches(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || lang_base(a).eq_ignore_ascii_case(b)
        || (lang_base(a).len() == a.len() && a.eq_ignore_ascii_case(lang_base(b)))
}

fn usage() -> ! {
    eprintln!(
        "usage: hex-tinyasr-bridge (--model MODEL.tzf ... | --model-dir DIR) --vad silero_vad.onnx \
         [--tinylid tinylid.bin] [--lang en|auto] [--bind 127.0.0.1:8765] \
         [--beam 4] [--threads 4]"
    );
    std::process::exit(2);
}

fn parse_args() -> Config {
    let mut cfg = Config {
        bind: "127.0.0.1:8765".into(),
        models: Vec::new(),
        model_dir: None,
        vad: PathBuf::new(),
        tinylid: None,
        language: "en".into(),
        beam: tinyasr::DEFAULT_BEAM,
        threads: 4,
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--model" => cfg.models.push(PathBuf::from(value())),
            "--model-dir" => cfg.model_dir = Some(PathBuf::from(value())),
            "--vad" => cfg.vad = PathBuf::from(value()),
            "--tinylid" => cfg.tinylid = Some(PathBuf::from(value())),
            "--lang" => cfg.language = value(),
            "--bind" => cfg.bind = value(),
            "--beam" => cfg.beam = value().parse().unwrap_or_else(|_| usage()),
            "--threads" => cfg.threads = value().parse().unwrap_or_else(|_| usage()),
            "-h" | "--help" => usage(),
            other => {
                eprintln!("unknown argument: {other}");
                usage();
            }
        }
    }
    if (cfg.models.is_empty() && cfg.model_dir.is_none()) || cfg.vad.as_os_str().is_empty() {
        usage();
    }
    cfg
}

fn main() {
    let cfg = parse_args();
    let mut model_paths = cfg.models.clone();
    if let Some(dir) = cfg.model_dir.as_ref() {
        let entries = fs::read_dir(dir).unwrap_or_else(|e| {
            eprintln!("failed to read model directory {}: {e}", dir.display());
            std::process::exit(1);
        });
        let mut found: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                path.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("tzf"))
            })
            .collect();
        found.sort();
        for path in found {
            if !model_paths.contains(&path) {
                model_paths.push(path);
            }
        }
    }
    if model_paths.is_empty() {
        eprintln!("no TinyASR .tzf models found");
        std::process::exit(1);
    }

    let mut loaded_models = Vec::new();
    for path in &model_paths {
        let mut models = Models::load_file(path, &cfg.vad).unwrap_or_else(|e| {
            eprintln!("failed to load TinyASR model {}: {e}", path.display());
            std::process::exit(1);
        });
        models.set_threads(cfg.threads.max(1));
        let langs: Vec<String> = models.langs().into_iter().map(str::to_string).collect();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("tinyasr")
            .to_string();
        eprintln!(
            "loaded TinyASR model {} [{}] (languages: {})",
            path.display(),
            name,
            langs.join(", ")
        );
        loaded_models.push(LoadedModel {
            name,
            models,
            langs,
        });
    }

    let tinylid = match cfg.tinylid.as_ref() {
        Some(path) => {
            let mut lid = lid::Model::from_file(path).unwrap_or_else(|e| {
                eprintln!("failed to load tinylid {}: {e}", path.display());
                std::process::exit(1);
            });
            lid.set_threads(cfg.threads.max(1));
            if let Ok(vad_bytes) = fs::read(&cfg.vad) {
                let _ = lid.set_vad(&vad_bytes);
            }
            Some(lid)
        }
        None => None,
    };
    if cfg.language == "auto" && tinylid.is_none() {
        eprintln!("--lang auto needs --tinylid");
        std::process::exit(2);
    }

    let bridge = Bridge {
        models: loaded_models,
        tinylid,
        language: cfg.language,
        beam: cfg.beam.max(1),
    };

    let listener = TcpListener::bind(&cfg.bind).unwrap_or_else(|e| {
        eprintln!("failed to bind {}: {e}", cfg.bind);
        std::process::exit(1);
    });
    eprintln!("hex-tinyasr-bridge listening on http://{}", cfg.bind);

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
                if let Err(e) = handle(stream, &bridge) {
                    eprintln!("request error: {e}");
                }
            }
            Err(e) => eprintln!("accept error: {e}"),
        }
    }
}

fn handle(mut stream: TcpStream, bridge: &Bridge) -> Result<(), String> {
    let (method, path, headers, body) = read_request(&mut stream)?;
    let path_only = path.split('?').next().unwrap_or(&path);

    if method == "GET" && (path_only == "/health" || path_only == "/v1/health") {
        let langs = bridge.all_langs().join(",");
        let models = bridge
            .models
            .iter()
            .map(|m| format!("\"{}\"", json_escape(&m.name)))
            .collect::<Vec<_>>()
            .join(",");
        let json = format!(
            "{{\"ok\":true,\"model\":\"tinyasr\",\"models\":[{models}],\"languages\":\"{}\",\"language\":\"{}\"}}",
            json_escape(&langs),
            json_escape(&bridge.language)
        );
        return respond(&mut stream, "200 OK", "application/json", &json);
    }

    if method == "POST" && (path_only == "/v1/audio/transcriptions" || path_only == "/audio/transcriptions") {
        let content_type = header(&headers, "content-type").unwrap_or_default();
        let boundary = multipart_boundary(&content_type)
            .ok_or_else(|| "missing multipart boundary".to_string())?;
        let parts = parse_multipart(&boundary, &body)?;
        let audio = parts
            .get("file")
            .ok_or_else(|| "multipart is missing the `file` field".to_string())?;
        let samples = parse_wav(audio)?;
        if samples.is_empty() {
            return respond(&mut stream, "200 OK", "application/json", "{\"text\":\"\"}");
        }

        let text = transcribe(bridge, &samples, &parts)
            .map_err(|e| format!("transcription failed: {e}"))?;
        let json = format!("{{\"text\":\"{}\"}}", json_escape(&text));
        return respond(&mut stream, "200 OK", "application/json", &json);
    }

    respond(
        &mut stream,
        "404 Not Found",
        "application/json",
        "{\"error\":{\"message\":\"not found\"}}",
    )
}

fn transcribe(
    bridge: &Bridge,
    samples: &[f32],
    parts: &HashMap<String, Vec<u8>>,
) -> Result<String, String> {
    let langs = bridge.all_langs();
    let mut lang = bridge.language.clone();
    if let Some(requested) = parts.get("language").and_then(|v| String::from_utf8(v.clone()).ok()) {
        let requested = requested.trim();
        if !requested.is_empty() {
            lang = requested.to_string();
        }
    }
    if lang == "auto" {
        let mut picked = None;
        if let Some(lid) = bridge.tinylid.as_ref() {
            picked = lid.detect(samples, &langs);
        }
        lang = picked
            .map(|(code, _p)| code)
            .or_else(|| {
                if langs.iter().any(|l| l.eq_ignore_ascii_case("en")) {
                    Some("en".to_string())
                } else {
                    langs.first().map(|l| l.to_string())
                }
            })
            .ok_or_else(|| "no language is loaded".to_string())?;
    }

    let (model, model_lang) = bridge.find_model(&lang)?;
    let started = Instant::now();
    let mut transcription = Transcription::new(&model.models, &model_lang, bridge.beam)?;
    if let Some(prompt) = parts.get("prompt").and_then(|v| String::from_utf8(v.clone()).ok()) {
        let phrases: Vec<&str> = prompt
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if !phrases.is_empty() {
            transcription.set_context_phrases(&phrases, 0.0);
        }
    }
    transcription.push(samples);
    transcription.finish();

    let mut text = String::new();
    for words in transcription {
        append_words(&mut text, &words);
    }
    eprintln!(
        "transcribed {:.2}s with model {} (language {}) in {}ms",
        samples.len() as f32 / TARGET_RATE as f32,
        model.name,
        model_lang,
        started.elapsed().as_millis()
    );
    Ok(text.trim().to_string())
}

fn append_words(text: &mut String, words: &[tinyasr::Word]) {
    for word in words {
        let needs_space = !text.is_empty() && !word.join && !text.ends_with(char::is_whitespace);
        if needs_space {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}

fn read_request(stream: &mut TcpStream) -> Result<(String, String, HashMap<String, String>, Vec<u8>), String> {
    let mut buf = Vec::new();
    let mut temp = [0u8; 16 * 1024];
    let header_end = loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err("request headers too large".into());
        }
        let n = stream.read(&mut temp).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("connection closed before headers".into());
        }
        buf.extend_from_slice(&temp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or("missing request line")?;
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts.next().ok_or("missing method")?.to_string();
    let path = request_parts.next().ok_or("missing path")?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let mut body = buf[header_end + 4..].to_vec();
    if header(&headers, "transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        let raw = read_chunked(stream, body)?;
        body = raw;
    } else if let Some(len) = header(&headers, "content-length") {
        let len: usize = len.parse().map_err(|_| "bad content-length")?;
        if len > MAX_BODY_BYTES {
            return Err("request body too large".into());
        }
        while body.len() < len {
            let n = stream.read(&mut temp).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&temp[..n]);
        }
        body.truncate(len);
    }
    Ok((method, path, headers, body))
}

fn read_chunked(stream: &mut TcpStream, mut raw: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut temp = [0u8; 16 * 1024];
    loop {
        let line_end = loop {
            if let Some(rel) = find_subslice(&raw[pos..], b"\r\n") {
                break pos + rel;
            }
            let n = stream.read(&mut temp).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("unexpected EOF in chunked body".into());
            }
            raw.extend_from_slice(&temp[..n]);
        };
        let size_text = String::from_utf8_lossy(&raw[pos..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "bad chunk size")?;
        pos = line_end + 2;
        if size == 0 {
            return Ok(out);
        }
        if out.len() + size > MAX_BODY_BYTES {
            return Err("chunked body too large".into());
        }
        while raw.len() < pos + size + 2 {
            let n = stream.read(&mut temp).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("unexpected EOF in chunk data".into());
            }
            raw.extend_from_slice(&temp[..n]);
        }
        out.extend_from_slice(&raw[pos..pos + size]);
        pos += size + 2;
    }
}

fn header<'a>(headers: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    headers.get(name).map(String::as_str)
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) -> Result<(), String> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(response.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| e.to_string())
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn multipart_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';').skip(1) {
        let part = part.trim();
        if let Some(value) = part.strip_prefix("boundary=") {
            return Some(value.trim_matches('"').to_string());
        }
    }
    None
}

fn parse_multipart(boundary: &str, body: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let marker = format!("--{boundary}");
    let marker_bytes = marker.as_bytes();
    let separator = format!("\r\n--{boundary}");
    let separator_bytes = separator.as_bytes();
    let mut parts = HashMap::new();
    let mut pos = find_subslice(body, marker_bytes).ok_or("multipart boundary not found")?;
    loop {
        pos += marker_bytes.len();
        if body[pos..].starts_with(b"--") {
            break;
        }
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        } else {
            return Err("bad multipart delimiter".into());
        }
        let header_end = find_subslice(&body[pos..], b"\r\n\r\n")
            .ok_or("multipart part missing header terminator")?;
        let headers = String::from_utf8_lossy(&body[pos..pos + header_end]);
        pos += header_end + 4;
        let next = find_subslice(&body[pos..], separator_bytes)
            .ok_or("multipart part missing closing boundary")?;
        let content = body[pos..pos + next].to_vec();
        if let Some(name) = disposition_name(&headers) {
            parts.insert(name, content);
        }
        pos += next + 2;
    }
    Ok(parts)
}

fn disposition_name(headers: &str) -> Option<String> {
    for line in headers.split("\r\n") {
        let lower = line.to_ascii_lowercase();
        if !lower.starts_with("content-disposition:") {
            continue;
        }
        for piece in line.split(';').skip(1) {
            let piece = piece.trim();
            if let Some(rest) = piece.strip_prefix("name=") {
                return Some(rest.trim_matches('"').to_string());
            }
        }
    }
    None
}

fn parse_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("file is not a RIFF/WAVE file".into());
    }
    let mut pos = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let end = pos.saturating_add(size).min(bytes.len());
        if id == b"fmt " && end - pos >= 16 {
            let chunk = &bytes[pos..end];
            let format = u16::from_le_bytes([chunk[0], chunk[1]]);
            let channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            let rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let bits = u16::from_le_bytes([chunk[14], chunk[15]]);
            fmt = Some((format, channels, rate, bits));
        } else if id == b"data" {
            data = Some(&bytes[pos..end]);
        }
        pos = end + (size & 1);
    }
    let (format, channels, rate, bits) = fmt.ok_or("WAV has no fmt chunk")?;
    let data = data.ok_or("WAV has no data chunk")?;
    if channels == 0 || channels > 8 || rate == 0 {
        return Err("unsupported WAV format".into());
    }
    let channels = channels as usize;
    let mut mono = Vec::new();
    match (format, bits) {
        (1 | 0xFFFE, 16) => {
            for frame in data.chunks_exact(2 * channels) {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    let i = c * 2;
                    let s = i16::from_le_bytes([frame[i], frame[i + 1]]);
                    sum += s as f32 / 32768.0;
                }
                mono.push(sum / channels as f32);
            }
        }
        (1, 8) => {
            for frame in data.chunks_exact(channels) {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    sum += (frame[c] as f32 - 128.0) / 128.0;
                }
                mono.push(sum / channels as f32);
            }
        }
        (1, 24) => {
            for frame in data.chunks_exact(3 * channels) {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    let i = c * 3;
                    let v = i32::from_le_bytes([0, frame[i], frame[i + 1], frame[i + 2]]) >> 8;
                    sum += v as f32 / 8_388_608.0;
                }
                mono.push(sum / channels as f32);
            }
        }
        (1, 32) => {
            for frame in data.chunks_exact(4 * channels) {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    let i = c * 4;
                    let s = i32::from_le_bytes([frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]);
                    sum += s as f32 / 2_147_483_648.0;
                }
                mono.push(sum / channels as f32);
            }
        }
        (3, 32) => {
            for frame in data.chunks_exact(4 * channels) {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    let i = c * 4;
                    let s = f32::from_le_bytes([frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]);
                    sum += s;
                }
                mono.push(sum / channels as f32);
            }
        }
        _ => return Err(format!("unsupported WAV encoding (format {format}, {bits} bits)")),
    }
    if rate == TARGET_RATE {
        Ok(mono)
    } else {
        Ok(resample(&mono, rate, TARGET_RATE))
    }
}

fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if input.is_empty() || from == to {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = ((input.len() as f64) / ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input.get(idx).copied().unwrap_or(0.0);
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}
