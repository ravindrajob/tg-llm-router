use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tg_llm_router::config::{load_dotenv_if_present, AppConfig, HotConfig, TelegramMode};
use tg_llm_router::json::{json_escape, parse_json, JsonValue};
use tg_llm_router::providers::curl_request;
use tg_llm_router::{constant_time_eq, RouterEngine};

const MAX_HTTP_BODY: usize = 256 * 1024;

struct CliArgs {
    config_path: Option<PathBuf>,
    demo: bool,
    check_config: bool,
    bind_override: Option<String>,
    metrics_bind_override: Option<String>,
}

fn parse_cli() -> Result<CliArgs, String> {
    let mut args = std::env::args().skip(1);
    let mut cli = CliArgs {
        config_path: None,
        demo: false,
        check_config: false,
        bind_override: None,
        metrics_bind_override: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--config requires a path".to_string())?;
                cli.config_path = Some(PathBuf::from(val));
            }
            "--demo" => cli.demo = true,
            "--check-config" => cli.check_config = true,
            "--bind" => {
                cli.bind_override = Some(
                    args.next()
                        .ok_or_else(|| "--bind requires host:port".to_string())?,
                );
            }
            "--metrics-bind" => {
                cli.metrics_bind_override = Some(
                    args.next()
                        .ok_or_else(|| "--metrics-bind requires host:port".to_string())?,
                );
            }
            "--version" | "-V" => {
                println!("tg-llm-router {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "tg-llm-router {} - Zero-dependency Rust Telegram Multi-LLM & RAG router\n\n\
                     USAGE:\n  \
                     tg-llm-router [--config config.yaml] [--demo] [--bind 127.0.0.1:8080] [--metrics-bind 127.0.0.1:9287] [--check-config]\n\n\
                     OPTIONS:\n  \
                     -c, --config <FILE>        Path to config.yaml (hot-reloaded on change)\n  \
                     --demo                     Run synthetic offline sandbox (no API keys or Telegram token required)\n  \
                     --bind <ADDR>              Override webhook/demo bind address\n  \
                     --metrics-bind <ADDR>      Override Prometheus /metrics bind address\n  \
                     --check-config             Validate config.yaml and exit 0/1",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument '{}'", other)),
        }
    }
    Ok(cli)
}

fn read_http_request(stream: &mut TcpStream) -> Result<(String, String, HashMap<String, String>, String), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("empty request".to_string());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos;
            break;
        }
        if buf.len() > 16384 {
            return Err("headers too large".to_string());
        }
    }

    let head_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head_str.lines();
    let req_line = lines.next().ok_or_else(|| "missing request line".to_string())?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_HTTP_BODY {
        return Err("payload too large".to_string());
    }

    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
        if body.len() > MAX_HTTP_BODY {
            return Err("payload overflow".to_string());
        }
    }
    body.truncate(content_len);
    let body_str = String::from_utf8_lossy(&body).to_string();
    Ok((method, path, headers, body_str))
}

fn send_http(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {}\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Referrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'\r\n\
         Connection: close\r\n\r\n{}",
        status,
        content_type,
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn telegram_send_message(api_base: &str, token: &str, chat_id: i64, text: &str) {
    let url = format!("{}/bot{}/sendMessage", api_base.trim_end_matches('/'), token);
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + 3900).min(text.len());
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        let chunk = &text[start..end];
        let payload = format!(
            "{{\"chat_id\":{},\"text\":\"{}\"}}",
            chat_id,
            json_escape(chunk)
        );
        let headers = vec![("Content-Type".to_string(), "application/json".to_string())];
        if let Err(e) = curl_request("POST", &url, &headers, Some(&payload), 15, false) {
            eprintln!("[tg-llm-router] sendMessage error: {}", e);
            break;
        }
        start = end;
    }
}

fn process_telegram_update(engine: &RouterEngine, update: &JsonValue, token: &str, api_base: &str) {
    let Some(msg) = update.get("message") else {
        return;
    };
    let Some(chat_id) = msg.get_path(&["chat", "id"]).and_then(JsonValue::as_i64) else {
        return;
    };
    let Some(user_id) = msg.get_path(&["from", "id"]).and_then(JsonValue::as_i64) else {
        return;
    };
    let text = msg.get("text").and_then(JsonValue::as_str).unwrap_or("");
    if text.is_empty() {
        return;
    }
    let outcome = engine.handle_message(user_id, text);
    if outcome.allowed {
        telegram_send_message(api_base, token, chat_id, &outcome.reply);
    }
}

fn run_polling_loop(engine: Arc<RouterEngine>) {
    let mut offset: i64 = 0;
    let mut backoff_secs = 2u64;
    eprintln!("[tg-llm-router] Telegram transport: Long-Polling (getUpdates)");

    loop {
        let (cfg, _) = engine.hot_config.current();
        let token = std::env::var(&cfg.telegram.bot_token_env).unwrap_or_default();
        if token.is_empty() {
            eprintln!(
                "[tg-llm-router] waiting for env {} to be set...",
                cfg.telegram.bot_token_env
            );
            thread::sleep(Duration::from_secs(10));
            continue;
        }
        let url = format!(
            "{}/bot{}/getUpdates?timeout={}&offset={}",
            cfg.telegram.api_base.trim_end_matches('/'),
            token,
            cfg.telegram.poll_timeout_secs.clamp(5, 50),
            offset
        );
        let http_timeout = cfg.telegram.poll_timeout_secs.clamp(5, 50) + 10;
        match curl_request("GET", &url, &[], None, http_timeout, false) {
            Ok((200, body)) => {
                backoff_secs = 2;
                if let Ok(parsed) = parse_json(&body) {
                    if let Some(updates) = parsed.get("result").and_then(JsonValue::as_array) {
                        for upd in updates {
                            if let Some(uid) = upd.get("update_id").and_then(JsonValue::as_i64) {
                                offset = offset.max(uid + 1);
                            }
                            process_telegram_update(&engine, upd, &token, &cfg.telegram.api_base);
                        }
                    }
                }
            }
            Ok((code, _)) => {
                eprintln!("[tg-llm-router] getUpdates returned HTTP {}, retrying in {}s", code, backoff_secs);
                thread::sleep(Duration::from_secs(backoff_secs));
                backoff_secs = (backoff_secs * 2).min(30);
            }
            Err(e) => {
                eprintln!("[tg-llm-router] getUpdates error: {}, retrying in {}s", e, backoff_secs);
                thread::sleep(Duration::from_secs(backoff_secs));
                backoff_secs = (backoff_secs * 2).min(30);
            }
        }
    }
}

fn render_healthz(engine: &RouterEngine) -> String {
    let (cfg, _) = engine.hot_config.current();
    format!(
        "{{\"status\":\"ok\",\"version\":\"{}\",\"mode\":\"{:?}\",\"demo\":{},\"providers\":{},\"profiles\":{},\"requests_authorized\":{}}}",
        env!("CARGO_PKG_VERSION"),
        cfg.telegram.mode,
        engine.demo_mode,
        cfg.providers.len(),
        cfg.profiles.len(),
        engine.metrics.requests_authorized.load(Ordering::Relaxed)
    )
}

const DEMO_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>tg-llm-router · Offline Demo Sandbox</title>
<style>
body{font-family:system-ui,-apple-system,sans-serif;background:#0f172a;color:#e2e8f0;max-width:780px;margin:2rem auto;padding:0 1rem}
h1{font-size:1.35rem;margin-bottom:.25rem}p{color:#94a3b8;font-size:.9rem}
.card{background:#1e293b;border:1px solid #334155;border-radius:10px;padding:1rem;margin-top:1rem}
input,button{padding:.6rem .8rem;border-radius:8px;border:1px solid #475569;background:#0f172a;color:#f8fafc;font-size:.95rem}
button{background:#2563eb;border-color:#2563eb;cursor:pointer;font-weight:600}
pre{background:#020617;padding:.9rem;border-radius:8px;overflow:auto;white-space:pre-wrap;font-size:.85rem;border:1px solid #1e293b}
.row{display:flex;gap:.5rem;margin-top:.6rem}input[type=text]{flex:1}
.links{display:flex;gap:1rem;font-size:.85rem;margin-top:.5rem}a{color:#60a5fa}
</style></head><body>
<h1>tg-llm-router · Zero-Dependency Rust Multi-LLM &amp; RAG Sandbox</h1>
<p>Try slash commands (<code>/models</code>, <code>/profiles</code>, <code>/model grok</code>, <code>/status</code>), local Markdown RAG queries (e.g. <code>rollback procedure</code>), or <code>[simulate-failover]</code>.</p>
<div class="links"><a href="/healthz">/healthz</a><a href="/metrics">/metrics (Prometheus)</a></div>
<div class="card">
<div class="row"><input id="uid" value="1001" style="width:90px" title="Telegram user_id"><input id="msg" type="text" value="How do I run the rollback procedure?"><button onclick="send()">Send</button></div>
<pre id="out">Ready.</pre>
</div>
<script>
async function send(){
  const r = await fetch('/demo/chat',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({user_id:Number(document.getElementById('uid').value),text:document.getElementById('msg').value})});
  document.getElementById('out').textContent = JSON.stringify(await r.json(), null, 2);
}
</script></body></html>"#;

fn serve_http(bind: String, engine: Arc<RouterEngine>, allow_webhook: bool) {
    let listener = TcpListener::bind(&bind).unwrap_or_else(|e| {
        eprintln!("[tg-llm-router] failed to bind {}: {}", bind, e);
        std::process::exit(1);
    });
    eprintln!(
        "[tg-llm-router] HTTP listener active on http://{} (webhook={}, demo={})",
        bind, allow_webhook, engine.demo_mode
    );

    for incoming in listener.incoming() {
        let Ok(mut stream) = incoming else {
            continue;
        };
        let eng = Arc::clone(&engine);
        thread::spawn(move || {
            let Ok((method, path, headers, body)) = read_http_request(&mut stream) else {
                return;
            };
            let (cfg, _) = eng.hot_config.current();

            if method == "GET" && path == "/healthz" {
                send_http(&mut stream, "200 OK", "application/json", &render_healthz(&eng));
                return;
            }
            if method == "GET" && path == "/metrics" {
                let body = eng
                    .metrics
                    .render_prometheus(eng.hot_config.reload_count(), cfg.providers.len());
                send_http(
                    &mut stream,
                    "200 OK",
                    "text/plain; version=0.0.4; charset=utf-8",
                    &body,
                );
                return;
            }
            if eng.demo_mode && method == "GET" && path == "/" {
                send_http(&mut stream, "200 OK", "text/html; charset=utf-8", DEMO_HTML);
                return;
            }
            if eng.demo_mode && method == "POST" && path == "/demo/chat" {
                let Ok(parsed) = parse_json(&body) else {
                    send_http(&mut stream, "400 Bad Request", "application/json", r#"{"error":"invalid json"}"#);
                    return;
                };
                let user_id = parsed.get("user_id").and_then(JsonValue::as_i64).unwrap_or(1001);
                let text = parsed.get("text").and_then(JsonValue::as_str).unwrap_or("");
                let res = eng.handle_message(user_id, text);
                let sources_json = res
                    .rag_sources
                    .iter()
                    .map(|s| format!("\"{}\"", json_escape(s)))
                    .collect::<Vec<_>>()
                    .join(",");
                let out = format!(
                    "{{\"allowed\":{},\"provider\":\"{}\",\"profile\":\"{}\",\"latency_ms\":{},\"rag_sources\":[{}],\"reply\":\"{}\"}}",
                    res.allowed,
                    json_escape(res.provider_used.as_deref().unwrap_or("")),
                    json_escape(res.profile_used.as_deref().unwrap_or("")),
                    res.latency_ms,
                    sources_json,
                    json_escape(&res.reply)
                );
                let status = if res.allowed { "200 OK" } else { "403 Forbidden" };
                send_http(&mut stream, status, "application/json", &out);
                return;
            }
            if allow_webhook && method == "POST" && path == cfg.server.webhook_path {
                let expected = std::env::var(&cfg.telegram.webhook_secret_env).unwrap_or_default();
                let provided = headers
                    .get("x-telegram-bot-api-secret-token")
                    .map(|s| s.as_str())
                    .unwrap_or("");
                if expected.is_empty() || !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
                    eng.metrics.intrusions_blocked.fetch_add(1, Ordering::Relaxed);
                    send_http(&mut stream, "403 Forbidden", "application/json", r#"{"ok":false}"#);
                    return;
                }
                let token = std::env::var(&cfg.telegram.bot_token_env).unwrap_or_default();
                if let Ok(update) = parse_json(&body) {
                    send_http(&mut stream, "200 OK", "application/json", r#"{"ok":true}"#);
                    let api_base = cfg.telegram.api_base.clone();
                    thread::spawn(move || {
                        process_telegram_update(&eng, &update, &token, &api_base);
                    });
                } else {
                    send_http(&mut stream, "400 Bad Request", "application/json", r#"{"ok":false}"#);
                }
                return;
            }
            send_http(&mut stream, "404 Not Found", "application/json", r#"{"error":"not found"}"#);
        });
    }
}

fn main() {
    let cli = match parse_cli() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {}", e);
            std::process::exit(2);
        }
    };

    load_dotenv_if_present(&PathBuf::from(".env"));

    let hot_cfg = if let Some(path) = cli.config_path {
        match HotConfig::from_file(path) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("config error: {}", e);
                std::process::exit(1);
            }
        }
    } else if cli.demo {
        HotConfig::static_demo(AppConfig::demo_default())
    } else {
        let default_path = PathBuf::from("config.yaml");
        match HotConfig::from_file(default_path) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("config error: {} (tip: pass --config <file> or --demo)", e);
                std::process::exit(1);
            }
        }
    };

    let (cfg, _) = hot_cfg.current();
    if cli.check_config {
        println!(
            "OK: config valid (mode={:?}, providers={}, profiles={}, allowed_users={})",
            cfg.telegram.mode,
            cfg.providers.len(),
            cfg.profiles.len(),
            cfg.allowed_users.len()
        );
        return;
    }

    let bind = cli.bind_override.unwrap_or_else(|| cfg.server.bind.clone());
    let metrics_bind = cli
        .metrics_bind_override
        .unwrap_or_else(|| cfg.server.metrics_bind.clone());

    let engine = Arc::new(RouterEngine::new(hot_cfg, cli.demo));

    if cli.demo {
        serve_http(bind, engine, false);
        return;
    }

    match cfg.telegram.mode {
        TelegramMode::Polling => {
            let eng_metrics = Arc::clone(&engine);
            thread::spawn(move || serve_http(metrics_bind, eng_metrics, false));
            run_polling_loop(engine);
        }
        TelegramMode::Webhook => {
            if metrics_bind != bind {
                let eng_metrics = Arc::clone(&engine);
                thread::spawn(move || serve_http(metrics_bind, eng_metrics, false));
            }
            serve_http(bind, engine, true);
        }
    }
}
