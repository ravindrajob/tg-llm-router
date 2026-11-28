use crate::config::{AppConfig, ProviderAdapter, ProviderConfig};
use crate::json::{json_escape, parse_json, JsonValue};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct ChatTurn {
    pub role: String, // "user" | "assistant"
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct CompletionResult {
    pub reply: String,
    pub provider_id: String,
    pub model: String,
    pub latency_ms: u64,
    pub failover_count: u64,
}

pub fn sanitize_curl_config_value(value: &str) -> Result<String, String> {
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err("control character rejected in curl config value".to_string());
    }
    let mut out = String::with_capacity(value.len() + 8);
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    Ok(out)
}

pub fn curl_request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout_secs: u64,
    allow_local_http: bool,
) -> Result<(u16, String), String> {
    crate::config::validate_provider_url(url, allow_local_http)?;

    let mut cfg = String::new();
    cfg.push_str("silent\n");
    cfg.push_str("show-error\n");
    cfg.push_str(&format!("max-time = {}\n", timeout_secs.clamp(3, 120)));
    cfg.push_str("connect-timeout = 8\n");
    cfg.push_str("max-filesize = 4194304\n");
    if allow_local_http {
        cfg.push_str("proto = \"=http,https\"\n");
    } else {
        cfg.push_str("proto = \"=https\"\n");
    }
    cfg.push_str("proto-redir = \"=https\"\n");
    cfg.push_str(&format!(
        "request = \"{}\"\n",
        sanitize_curl_config_value(method)?
    ));
    cfg.push_str(&format!("url = \"{}\"\n", sanitize_curl_config_value(url)?));
    for (k, v) in headers {
        let line = format!("{}: {}", k, v);
        cfg.push_str(&format!(
            "header = \"{}\"\n",
            sanitize_curl_config_value(&line)?
        ));
    }
    if let Some(payload) = body {
        cfg.push_str(&format!(
            "data-raw = \"{}\"\n",
            sanitize_curl_config_value(payload)?
        ));
    }
    cfg.push_str("write-out = \"\\n%{http_code}\"\n");

    let mut child = Command::new("curl")
        .arg("-K")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn curl: {}", e))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(cfg.as_bytes())
            .map_err(|e| format!("failed to write curl stdin: {}", e))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("curl wait error: {}", e))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("curl transport error: {}", err));
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let Some((resp_body, code_str)) = raw.rsplit_once('\n') else {
        return Err("missing http status footer from curl".to_string());
    };
    let status: u16 = code_str
        .trim()
        .parse()
        .map_err(|_| format!("invalid http status '{}'", code_str.trim()))?;
    Ok((status, resp_body.to_string()))
}

fn call_openai_compat(
    provider: &ProviderConfig,
    api_key: &str,
    system_prompt: &str,
    history: &[ChatTurn],
    user_message: &str,
) -> Result<String, String> {
    let url = format!("{}/chat/completions", provider.base_url.trim_end_matches('/'));
    let mut messages = String::from("[");
    messages.push_str(&format!(
        "{{\"role\":\"system\",\"content\":\"{}\"}}",
        json_escape(system_prompt)
    ));
    for turn in history {
        messages.push_str(&format!(
            ",{{\"role\":\"{}\",\"content\":\"{}\"}}",
            json_escape(&turn.role),
            json_escape(&turn.content)
        ));
    }
    messages.push_str(&format!(
        ",{{\"role\":\"user\",\"content\":\"{}\"}}]",
        json_escape(user_message)
    ));

    let body = format!(
        "{{\"model\":\"{}\",\"max_tokens\":{},\"messages\":{}}}",
        json_escape(&provider.model),
        provider.max_tokens,
        messages
    );

    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if !api_key.is_empty() {
        headers.push(("Authorization".to_string(), format!("Bearer {}", api_key)));
    }

    let (status, resp) = curl_request(
        "POST",
        &url,
        &headers,
        Some(&body),
        provider.timeout_secs,
        provider.allow_insecure_local_http,
    )?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {} from {}", status, provider.id));
    }
    let parsed = parse_json(&resp)?;
    let content = parsed
        .get("choices")
        .and_then(JsonValue::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get_path(&["message", "content"]))
        .and_then(JsonValue::as_str)
        .ok_or_else(|| format!("unexpected openai_compat response from {}", provider.id))?;
    Ok(content.trim().to_string())
}

fn call_anthropic(
    provider: &ProviderConfig,
    api_key: &str,
    system_prompt: &str,
    history: &[ChatTurn],
    user_message: &str,
) -> Result<String, String> {
    let url = format!("{}/messages", provider.base_url.trim_end_matches('/'));
    let mut messages = String::from("[");
    let mut first = true;
    for turn in history {
        if !first {
            messages.push(',');
        }
        first = false;
        messages.push_str(&format!(
            "{{\"role\":\"{}\",\"content\":\"{}\"}}",
            json_escape(&turn.role),
            json_escape(&turn.content)
        ));
    }
    if !first {
        messages.push(',');
    }
    messages.push_str(&format!(
        "{{\"role\":\"user\",\"content\":\"{}\"}}]",
        json_escape(user_message)
    ));

    let body = format!(
        "{{\"model\":\"{}\",\"max_tokens\":{},\"system\":\"{}\",\"messages\":{}}}",
        json_escape(&provider.model),
        provider.max_tokens,
        json_escape(system_prompt),
        messages
    );

    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("x-api-key".to_string(), api_key.to_string()),
        ("anthropic-version".to_string(), "2023-06-01".to_string()),
    ];

    let (status, resp) = curl_request(
        "POST",
        &url,
        &headers,
        Some(&body),
        provider.timeout_secs,
        provider.allow_insecure_local_http,
    )?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {} from {}", status, provider.id));
    }
    let parsed = parse_json(&resp)?;
    let blocks = parsed
        .get("content")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| format!("unexpected anthropic response from {}", provider.id))?;
    let mut text = String::new();
    for blk in blocks {
        if blk.get("type").and_then(JsonValue::as_str) == Some("text") {
            if let Some(t) = blk.get("text").and_then(JsonValue::as_str) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(t);
            }
        }
    }
    if text.trim().is_empty() {
        return Err(format!("empty anthropic text from {}", provider.id));
    }
    Ok(text.trim().to_string())
}

fn call_gemini(
    provider: &ProviderConfig,
    api_key: &str,
    system_prompt: &str,
    history: &[ChatTurn],
    user_message: &str,
) -> Result<String, String> {
    let url = format!(
        "{}/models/{}:generateContent",
        provider.base_url.trim_end_matches('/'),
        provider.model
    );
    let mut contents = String::from("[");
    let mut first = true;
    for turn in history {
        if !first {
            contents.push(',');
        }
        first = false;
        let role = if turn.role == "assistant" {
            "model"
        } else {
            "user"
        };
        contents.push_str(&format!(
            "{{\"role\":\"{}\",\"parts\":[{{\"text\":\"{}\"}}]}}",
            role,
            json_escape(&turn.content)
        ));
    }
    if !first {
        contents.push(',');
    }
    contents.push_str(&format!(
        "{{\"role\":\"user\",\"parts\":[{{\"text\":\"{}\"}}]}}]}}",
        json_escape(user_message)
    ));

    let body = format!(
        "{{\"system_instruction\":{{\"parts\":[{{\"text\":\"{}\"}}]}},\"generationConfig\":{{\"maxOutputTokens\":{}}},\"contents\":{}",
        json_escape(system_prompt),
        provider.max_tokens,
        contents
    );

    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("x-goog-api-key".to_string(), api_key.to_string()),
    ];

    let (status, resp) = curl_request(
        "POST",
        &url,
        &headers,
        Some(&body),
        provider.timeout_secs,
        provider.allow_insecure_local_http,
    )?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {} from {}", status, provider.id));
    }
    let parsed = parse_json(&resp)?;
    let parts = parsed
        .get("candidates")
        .and_then(JsonValue::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get_path(&["content", "parts"]))
        .and_then(JsonValue::as_array)
        .ok_or_else(|| format!("unexpected gemini response from {}", provider.id))?;
    let mut text = String::new();
    for p in parts {
        if let Some(t) = p.get("text").and_then(JsonValue::as_str) {
            text.push_str(t);
        }
    }
    if text.trim().is_empty() {
        return Err(format!("empty gemini text from {}", provider.id));
    }
    Ok(text.trim().to_string())
}

pub fn build_attempt_chain(
    cfg: &AppConfig,
    preferred: Option<&str>,
) -> Vec<String> {
    let mut chain = Vec::new();
    if let Some(pref) = preferred {
        if cfg.providers.contains_key(pref) {
            chain.push(pref.to_string());
        }
    }
    for name in &cfg.defaults.failover_order {
        if cfg.providers.contains_key(name) && !chain.contains(name) {
            chain.push(name.clone());
        }
    }
    chain
}

pub fn route_completion<F>(
    cfg: &AppConfig,
    preferred: Option<&str>,
    system_prompt: &str,
    history: &[ChatTurn],
    user_message: &str,
    mut on_provider_outcome: F,
) -> Result<CompletionResult, String>
where
    F: FnMut(&str, bool),
{
    let chain = build_attempt_chain(cfg, preferred);
    let mut errors = Vec::new();
    let mut attempts_made = 0u64;

    for provider_id in chain {
        let Some(provider) = cfg.providers.get(&provider_id) else {
            continue;
        };
        let api_key = if provider.api_key_env.is_empty() {
            String::new()
        } else {
            std::env::var(&provider.api_key_env).unwrap_or_default()
        };
        if api_key.is_empty() && !provider.allow_insecure_local_http {
            errors.push(format!(
                "{}: env {} not set",
                provider.id, provider.api_key_env
            ));
            continue;
        }

        let t0 = Instant::now();
        let res = match provider.adapter {
            ProviderAdapter::OpenAiCompat => {
                call_openai_compat(provider, &api_key, system_prompt, history, user_message)
            }
            ProviderAdapter::Anthropic => {
                call_anthropic(provider, &api_key, system_prompt, history, user_message)
            }
            ProviderAdapter::Gemini => {
                call_gemini(provider, &api_key, system_prompt, history, user_message)
            }
        };
        let elapsed = t0.elapsed().as_millis() as u64;

        match res {
            Ok(reply) => {
                on_provider_outcome(&provider.id, true);
                return Ok(CompletionResult {
                    reply,
                    provider_id: provider.id.clone(),
                    model: provider.model.clone(),
                    latency_ms: elapsed,
                    failover_count: attempts_made,
                });
            }
            Err(e) => {
                on_provider_outcome(&provider.id, false);
                errors.push(format!("{}: {}", provider.id, e));
                attempts_made += 1;
            }
        }
    }

    Err(format!("all providers failed ({})", errors.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn rejects_curl_config_newline_injection() {
        assert!(sanitize_curl_config_value("Bearer ok_token").is_ok());
        assert!(sanitize_curl_config_value("bad\nurl = \"file:///etc/passwd\"").is_err());
        assert!(sanitize_curl_config_value("bad\rheader = \"X: Y\"").is_err());
        assert!(sanitize_curl_config_value("bad\0null").is_err());
    }

    #[test]
    fn curl_stdin_roundtrips_json_safely() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
            req
        });

        let payload = "{\"text\":\"hello \\\"quoted\\\"\\nline2\\\\slash\"}";
        let (code, body) = curl_request(
            "POST",
            &format!("http://127.0.0.1:{}/v1/chat/completions", port),
            &[("Content-Type".to_string(), "application/json".to_string())],
            Some(payload),
            5,
            true,
        )
        .expect("curl should succeed against local test server");

        let received = handle.join().unwrap();
        assert_eq!(code, 200);
        assert!(body.contains("\"ok\""));
        assert!(received.ends_with(payload));
    }
}
