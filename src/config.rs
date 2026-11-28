use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramMode {
    Polling,
    Webhook,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderAdapter {
    OpenAiCompat,
    Anthropic,
    Gemini,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind: String,
    pub metrics_bind: String,
    pub webhook_path: String,
}

#[derive(Debug, Clone)]
pub struct TelegramConfig {
    pub mode: TelegramMode,
    pub bot_token_env: String,
    pub webhook_secret_env: String,
    pub poll_timeout_secs: u64,
    pub api_base: String,
}

#[derive(Debug, Clone)]
pub struct DefaultsConfig {
    pub failover_order: Vec<String>,
    pub rate_limit_per_min: u32,
    pub max_history_turns: usize,
    pub timeout_secs: u64,
    pub default_profile: String,
    pub max_reply_chars: usize,
}

#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub id: String,
    pub adapter: ProviderAdapter,
    pub base_url: String,
    pub model: String,
    pub api_key_env: String,
    pub timeout_secs: u64,
    pub allow_insecure_local_http: bool,
    pub max_tokens: u32,
}

#[derive(Debug, Clone)]
pub struct ProfileConfig {
    pub id: String,
    pub description: String,
    pub system_prompt: String,
    pub knowledge_dir: Option<String>,
    pub preferred_provider: Option<String>,
    pub rag_top_k: usize,
    pub rag_max_chars: usize,
}

#[derive(Debug, Clone)]
pub struct UserPolicy {
    pub user_id: i64,
    pub role: String,
    pub default_profile: Option<String>,
    pub rate_limit_per_min: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub telegram: TelegramConfig,
    pub defaults: DefaultsConfig,
    pub providers: BTreeMap<String, ProviderConfig>,
    pub profiles: BTreeMap<String, ProfileConfig>,
    pub allowed_users: BTreeMap<i64, UserPolicy>,
}

impl AppConfig {
    pub fn demo_default() -> Self {
        let mut providers = BTreeMap::new();
        providers.insert(
            "gemini".to_string(),
            ProviderConfig {
                id: "gemini".to_string(),
                adapter: ProviderAdapter::Gemini,
                base_url: "https://generativelanguage.googleapis.com/v1beta".to_string(),
                model: "gemini-2.5-flash".to_string(),
                api_key_env: "GEMINI_API_KEY".to_string(),
                timeout_secs: 25,
                allow_insecure_local_http: false,
                max_tokens: 1024,
            },
        );
        providers.insert(
            "claude".to_string(),
            ProviderConfig {
                id: "claude".to_string(),
                adapter: ProviderAdapter::Anthropic,
                base_url: "https://api.anthropic.com/v1".to_string(),
                model: "claude-sonnet-4-20250514".to_string(),
                api_key_env: "ANTHROPIC_API_KEY".to_string(),
                timeout_secs: 25,
                allow_insecure_local_http: false,
                max_tokens: 1024,
            },
        );
        providers.insert(
            "openai".to_string(),
            ProviderConfig {
                id: "openai".to_string(),
                adapter: ProviderAdapter::OpenAiCompat,
                base_url: "https://api.openai.com/v1".to_string(),
                model: "gpt-4.1-mini".to_string(),
                api_key_env: "OPENAI_API_KEY".to_string(),
                timeout_secs: 25,
                allow_insecure_local_http: false,
                max_tokens: 1024,
            },
        );
        providers.insert(
            "grok".to_string(),
            ProviderConfig {
                id: "grok".to_string(),
                adapter: ProviderAdapter::OpenAiCompat,
                base_url: "https://api.x.ai/v1".to_string(),
                model: "grok-3-mini".to_string(),
                api_key_env: "XAI_API_KEY".to_string(),
                timeout_secs: 25,
                allow_insecure_local_http: false,
                max_tokens: 1024,
            },
        );
        providers.insert(
            "ollama".to_string(),
            ProviderConfig {
                id: "ollama".to_string(),
                adapter: ProviderAdapter::OpenAiCompat,
                base_url: "http://127.0.0.1:11434/v1".to_string(),
                model: "llama3.2".to_string(),
                api_key_env: "OLLAMA_API_KEY".to_string(),
                timeout_secs: 45,
                allow_insecure_local_http: true,
                max_tokens: 1024,
            },
        );

        let mut profiles = BTreeMap::new();
        profiles.insert(
            "assistant".to_string(),
            ProfileConfig {
                id: "assistant".to_string(),
                description: "General-purpose concise AI assistant".to_string(),
                system_prompt: "You are a concise, accurate technical assistant.".to_string(),
                knowledge_dir: None,
                preferred_provider: None,
                rag_top_k: 3,
                rag_max_chars: 3000,
            },
        );
        profiles.insert(
            "rag_docs".to_string(),
            ProfileConfig {
                id: "rag_docs".to_string(),
                description: "Local Markdown RAG knowledge-base agent".to_string(),
                system_prompt: "Answer strictly from the provided local knowledge excerpts. Cite sources and state when information is missing.".to_string(),
                knowledge_dir: Some("./knowledge".to_string()),
                preferred_provider: None,
                rag_top_k: 3,
                rag_max_chars: 3500,
            },
        );
        profiles.insert(
            "devops_sre".to_string(),
            ProfileConfig {
                id: "devops_sre".to_string(),
                description: "Ops / SRE triage and incident runbook helper".to_string(),
                system_prompt: "You are a pragmatic SRE. Focus on root causes, rollback safety, and concrete diagnostic commands.".to_string(),
                knowledge_dir: Some("./knowledge".to_string()),
                preferred_provider: Some("claude".to_string()),
                rag_top_k: 3,
                rag_max_chars: 3500,
            },
        );

        let mut allowed_users = BTreeMap::new();
        allowed_users.insert(
            1001,
            UserPolicy {
                user_id: 1001,
                role: "admin".to_string(),
                default_profile: Some("rag_docs".to_string()),
                rate_limit_per_min: Some(30),
            },
        );

        AppConfig {
            server: ServerConfig {
                bind: "127.0.0.1:8080".to_string(),
                metrics_bind: "127.0.0.1:9287".to_string(),
                webhook_path: "/webhook/telegram".to_string(),
            },
            telegram: TelegramConfig {
                mode: TelegramMode::Polling,
                bot_token_env: "TELEGRAM_BOT_TOKEN".to_string(),
                webhook_secret_env: "TELEGRAM_WEBHOOK_SECRET".to_string(),
                poll_timeout_secs: 25,
                api_base: "https://api.telegram.org".to_string(),
            },
            defaults: DefaultsConfig {
                failover_order: vec![
                    "gemini".to_string(),
                    "claude".to_string(),
                    "openai".to_string(),
                    "grok".to_string(),
                    "ollama".to_string(),
                ],
                rate_limit_per_min: 15,
                max_history_turns: 8,
                timeout_secs: 25,
                default_profile: "assistant".to_string(),
                max_reply_chars: 3800,
            },
            providers,
            profiles,
            allowed_users,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.providers.is_empty() {
            return Err("config must define at least one provider".to_string());
        }
        if self.defaults.failover_order.is_empty() {
            return Err("defaults.failover_order cannot be empty".to_string());
        }
        for name in &self.defaults.failover_order {
            if !self.providers.contains_key(name) {
                return Err(format!(
                    "defaults.failover_order references unknown provider '{}'",
                    name
                ));
            }
        }
        if !self.profiles.contains_key(&self.defaults.default_profile) {
            return Err(format!(
                "defaults.default_profile '{}' does not exist in profiles",
                self.defaults.default_profile
            ));
        }
        for (id, p) in &self.providers {
            validate_provider_url(&p.base_url, p.allow_insecure_local_http)
                .map_err(|e| format!("provider '{}': {}", id, e))?;
            if p.model.trim().is_empty() {
                return Err(format!("provider '{}': model cannot be empty", id));
            }
        }
        if !self.telegram.api_base.starts_with("https://") {
            return Err("telegram.api_base must use https://".to_string());
        }
        if !self.server.webhook_path.starts_with('/') {
            return Err("server.webhook_path must start with '/'".to_string());
        }
        Ok(())
    }
}

pub fn validate_provider_url(url: &str, allow_local_http: bool) -> Result<(), String> {
    if url.is_empty() || url.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("url contains invalid control characters".to_string());
    }
    if url.contains('@') {
        return Err("userinfo ('@') in provider URL is forbidden".to_string());
    }
    if url.starts_with("https://") {
        let host = extract_host(&url["https://".len()..]);
        if host.is_empty() {
            return Err("missing host in https url".to_string());
        }
        return Ok(());
    }
    if url.starts_with("http://") {
        if !allow_local_http {
            return Err(
                "plaintext http:// requires allow_insecure_local_http: true (for local Ollama/vLLM only)"
                    .to_string(),
            );
        }
        let host = extract_host(&url["http://".len()..]);
        if !is_local_or_private_host(host) {
            return Err(format!(
                "plaintext http:// is restricted to loopback/local hosts, got '{}'",
                host
            ));
        }
        return Ok(());
    }
    Err("only https:// (or opt-in local http://) schemes are allowed".to_string())
}

fn extract_host(after_scheme: &str) -> &str {
    let authority = after_scheme.split('/').next().unwrap_or("");
    if authority.starts_with('[') {
        authority.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    }
}

fn is_local_or_private_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    if h == "localhost"
        || h == "127.0.0.1"
        || h == "::1"
        || h == "host.docker.internal"
        || h.ends_with(".local")
        || h.ends_with(".internal")
    {
        return true;
    }
    // Single-label Docker Compose service names (e.g. "ollama", "vllm")
    if !h.is_empty()
        && !h.contains('.')
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private();
    }
    false
}

pub fn load_dotenv_if_present(path: &Path) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let val = unquote(v.trim());
        std::env::set_var(key, val);
    }
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 2 < bytes.len() && bytes[i] == b'$' && bytes[i + 1] == b'{' {
            if let Some(rel_end) = input[i + 2..].find('}') {
                let expr = &input[i + 2..i + 2 + rel_end];
                let (var_name, default_val) = match expr.split_once(":-") {
                    Some((n, d)) => (n.trim(), Some(d)),
                    None => (expr.trim(), None),
                };
                if let Ok(val) = std::env::var(var_name) {
                    out.push_str(&val);
                } else if let Some(def) = default_val {
                    out.push_str(def);
                }
                i += 2 + rel_end + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_inline_comment(s: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_escape = false;
    for (idx, ch) in s.char_indices() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' && in_double {
            prev_escape = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '#' && !in_single && !in_double {
            if idx == 0 || s.as_bytes()[idx - 1].is_ascii_whitespace() {
                return s[..idx].trim_end();
            }
        }
    }
    s.trim_end()
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].replace("''", "'")
    } else {
        s.to_string()
    }
}

fn parse_inline_list(val: &str) -> Vec<String> {
    let trimmed = val.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    inner
        .split(',')
        .map(|item| expand_env_vars(&unquote(item.trim())))
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn parse_yaml_config(yaml: &str) -> Result<AppConfig, String> {
    let mut cfg = AppConfig {
        server: ServerConfig {
            bind: "127.0.0.1:8080".to_string(),
            metrics_bind: "127.0.0.1:9287".to_string(),
            webhook_path: "/webhook/telegram".to_string(),
        },
        telegram: TelegramConfig {
            mode: TelegramMode::Polling,
            bot_token_env: "TELEGRAM_BOT_TOKEN".to_string(),
            webhook_secret_env: "TELEGRAM_WEBHOOK_SECRET".to_string(),
            poll_timeout_secs: 25,
            api_base: "https://api.telegram.org".to_string(),
        },
        defaults: DefaultsConfig {
            failover_order: Vec::new(),
            rate_limit_per_min: 15,
            max_history_turns: 8,
            timeout_secs: 25,
            default_profile: "assistant".to_string(),
            max_reply_chars: 3800,
        },
        providers: BTreeMap::new(),
        profiles: BTreeMap::new(),
        allowed_users: BTreeMap::new(),
    };

    let mut top_section = String::new();
    let mut sub_key = String::new();
    let mut active_list_key = String::new();

    for (line_idx, raw_line) in yaml.lines().enumerate() {
        let cleaned = strip_inline_comment(raw_line);
        if cleaned.trim().is_empty() {
            continue;
        }
        let indent = cleaned.bytes().take_while(|b| *b == b' ').count();
        let trimmed = cleaned.trim();

        if indent == 0 {
            sub_key.clear();
            active_list_key.clear();
            let Some((k, _)) = trimmed.split_once(':') else {
                return Err(format!("yaml syntax error on line {}", line_idx + 1));
            };
            top_section = k.trim().to_string();
            continue;
        }

        if let Some(list_item) = trimmed.strip_prefix("- ") {
            let val = expand_env_vars(&unquote(list_item.trim()));
            if top_section == "defaults" && active_list_key == "failover_order" && !val.is_empty() {
                cfg.defaults.failover_order.push(val);
            }
            continue;
        }

        let Some((k_raw, v_raw)) = trimmed.split_once(':') else {
            return Err(format!("yaml key:value expected on line {}", line_idx + 1));
        };
        let key = unquote(k_raw.trim());
        let val_str = expand_env_vars(&unquote(v_raw.trim()));

        if indent == 2 {
            active_list_key.clear();
            match top_section.as_str() {
                "server" => match key.as_str() {
                    "bind" => cfg.server.bind = val_str,
                    "metrics_bind" => cfg.server.metrics_bind = val_str,
                    "webhook_path" => cfg.server.webhook_path = val_str,
                    _ => {}
                },
                "telegram" => match key.as_str() {
                    "mode" => {
                        cfg.telegram.mode = match val_str.to_ascii_lowercase().as_str() {
                            "polling" => TelegramMode::Polling,
                            "webhook" => TelegramMode::Webhook,
                            other => {
                                return Err(format!("unsupported telegram.mode '{}'", other));
                            }
                        }
                    }
                    "bot_token_env" => cfg.telegram.bot_token_env = val_str,
                    "webhook_secret_env" => cfg.telegram.webhook_secret_env = val_str,
                    "poll_timeout_secs" => {
                        cfg.telegram.poll_timeout_secs = val_str
                            .parse()
                            .map_err(|_| format!("invalid poll_timeout_secs '{}'", val_str))?;
                    }
                    "api_base" => cfg.telegram.api_base = val_str,
                    _ => {}
                },
                "defaults" => match key.as_str() {
                    "failover_order" => {
                        if v_raw.trim().is_empty() {
                            active_list_key = "failover_order".to_string();
                        } else {
                            cfg.defaults.failover_order = parse_inline_list(v_raw);
                        }
                    }
                    "rate_limit_per_min" => {
                        cfg.defaults.rate_limit_per_min = val_str
                            .parse()
                            .map_err(|_| format!("invalid rate_limit_per_min '{}'", val_str))?;
                    }
                    "max_history_turns" => {
                        cfg.defaults.max_history_turns = val_str
                            .parse()
                            .map_err(|_| format!("invalid max_history_turns '{}'", val_str))?;
                    }
                    "timeout_secs" => {
                        cfg.defaults.timeout_secs = val_str
                            .parse()
                            .map_err(|_| format!("invalid timeout_secs '{}'", val_str))?;
                    }
                    "default_profile" => cfg.defaults.default_profile = val_str,
                    "max_reply_chars" => {
                        cfg.defaults.max_reply_chars = val_str
                            .parse()
                            .map_err(|_| format!("invalid max_reply_chars '{}'", val_str))?;
                    }
                    _ => {}
                },
                "providers" => {
                    sub_key = key.clone();
                    cfg.providers.entry(key.clone()).or_insert_with(|| ProviderConfig {
                        id: key,
                        adapter: ProviderAdapter::OpenAiCompat,
                        base_url: String::new(),
                        model: String::new(),
                        api_key_env: String::new(),
                        timeout_secs: cfg.defaults.timeout_secs,
                        allow_insecure_local_http: false,
                        max_tokens: 1024,
                    });
                }
                "profiles" => {
                    sub_key = key.clone();
                    cfg.profiles.entry(key.clone()).or_insert_with(|| ProfileConfig {
                        id: key,
                        description: String::new(),
                        system_prompt: "You are a helpful, concise assistant.".to_string(),
                        knowledge_dir: None,
                        preferred_provider: None,
                        rag_top_k: 3,
                        rag_max_chars: 3000,
                    });
                }
                "allowed_users" => {
                    let uid: i64 = key
                        .parse()
                        .map_err(|_| format!("invalid Telegram user_id '{}'", key))?;
                    sub_key = key;
                    cfg.allowed_users.entry(uid).or_insert_with(|| UserPolicy {
                        user_id: uid,
                        role: "user".to_string(),
                        default_profile: None,
                        rate_limit_per_min: None,
                    });
                }
                _ => {}
            }
        } else if indent >= 4 {
            match top_section.as_str() {
                "providers" => {
                    if let Some(p) = cfg.providers.get_mut(&sub_key) {
                        match key.as_str() {
                            "adapter" => {
                                p.adapter = match val_str.to_ascii_lowercase().as_str() {
                                    "openai_compat" | "openai" => ProviderAdapter::OpenAiCompat,
                                    "anthropic" | "claude" => ProviderAdapter::Anthropic,
                                    "gemini" | "google" => ProviderAdapter::Gemini,
                                    other => {
                                        return Err(format!(
                                            "provider '{}': unknown adapter '{}'",
                                            sub_key, other
                                        ));
                                    }
                                };
                            }
                            "base_url" => p.base_url = val_str.trim_end_matches('/').to_string(),
                            "model" => p.model = val_str,
                            "api_key_env" => p.api_key_env = val_str,
                            "timeout_secs" => {
                                p.timeout_secs = val_str
                                    .parse()
                                    .map_err(|_| format!("invalid timeout_secs '{}'", val_str))?;
                            }
                            "allow_insecure_local_http" => {
                                p.allow_insecure_local_http = val_str.eq_ignore_ascii_case("true");
                            }
                            "max_tokens" => {
                                p.max_tokens = val_str
                                    .parse()
                                    .map_err(|_| format!("invalid max_tokens '{}'", val_str))?;
                            }
                            _ => {}
                        }
                    }
                }
                "profiles" => {
                    if let Some(prof) = cfg.profiles.get_mut(&sub_key) {
                        match key.as_str() {
                            "description" => prof.description = val_str,
                            "system_prompt" => prof.system_prompt = val_str,
                            "knowledge_dir" => {
                                prof.knowledge_dir =
                                    if val_str.is_empty() || val_str == "null" {
                                        None
                                    } else {
                                        Some(val_str)
                                    };
                            }
                            "preferred_provider" => {
                                prof.preferred_provider =
                                    if val_str.is_empty() || val_str == "null" {
                                        None
                                    } else {
                                        Some(val_str)
                                    };
                            }
                            "rag_top_k" => {
                                prof.rag_top_k = val_str
                                    .parse()
                                    .map_err(|_| format!("invalid rag_top_k '{}'", val_str))?;
                            }
                            "rag_max_chars" => {
                                prof.rag_max_chars = val_str
                                    .parse()
                                    .map_err(|_| format!("invalid rag_max_chars '{}'", val_str))?;
                            }
                            _ => {}
                        }
                    }
                }
                "allowed_users" => {
                    if let Ok(uid) = sub_key.parse::<i64>() {
                        if let Some(u) = cfg.allowed_users.get_mut(&uid) {
                            match key.as_str() {
                                "role" => u.role = val_str,
                                "default_profile" => {
                                    u.default_profile = if val_str.is_empty() {
                                        None
                                    } else {
                                        Some(val_str)
                                    };
                                }
                                "rate_limit_per_min" => {
                                    u.rate_limit_per_min = Some(val_str.parse().map_err(|_| {
                                        format!("invalid user rate_limit_per_min '{}'", val_str)
                                    })?);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if cfg.profiles.is_empty() {
        cfg.profiles.insert(
            "assistant".to_string(),
            ProfileConfig {
                id: "assistant".to_string(),
                description: "Default assistant".to_string(),
                system_prompt: "You are a helpful, concise assistant.".to_string(),
                knowledge_dir: None,
                preferred_provider: None,
                rag_top_k: 3,
                rag_max_chars: 3000,
            },
        );
    }

    cfg.validate()?;
    Ok(cfg)
}

pub fn load_config_file(path: &Path) -> Result<AppConfig, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("unable to read '{}': {}", path.display(), e))?;
    parse_yaml_config(&raw)
}

struct HotState {
    config: AppConfig,
    last_mtime: Option<SystemTime>,
    reloads: u64,
}

pub struct HotConfig {
    path: Option<PathBuf>,
    state: RwLock<HotState>,
}

impl HotConfig {
    pub fn from_file(path: PathBuf) -> Result<Self, String> {
        let cfg = load_config_file(&path)?;
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
        Ok(Self {
            path: Some(path),
            state: RwLock::new(HotState {
                config: cfg,
                last_mtime: mtime,
                reloads: 0,
            }),
        })
    }

    pub fn static_demo(cfg: AppConfig) -> Self {
        Self {
            path: None,
            state: RwLock::new(HotState {
                config: cfg,
                last_mtime: None,
                reloads: 0,
            }),
        }
    }

    pub fn current(&self) -> (AppConfig, bool) {
        if let Some(path) = &self.path {
            if let Ok(mtime) = fs::metadata(path).and_then(|m| m.modified()) {
                let needs_reload = self
                    .state
                    .read()
                    .ok()
                    .map(|st| st.last_mtime != Some(mtime))
                    .unwrap_or(false);
                if needs_reload {
                    if let Ok(new_cfg) = load_config_file(path) {
                        if let Ok(mut w) = self.state.write() {
                            w.config = new_cfg.clone();
                            w.last_mtime = Some(mtime);
                            w.reloads += 1;
                            return (new_cfg, true);
                        }
                    }
                }
            }
        }
        let cfg = self
            .state
            .read()
            .map(|st| st.config.clone())
            .unwrap_or_else(|_| AppConfig::demo_default());
        (cfg, false)
    }

    pub fn reload_count(&self) -> u64 {
        self.state.read().map(|s| s.reloads).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_provider_yaml_and_env_expansion() {
        std::env::set_var("TEST_TGR_MODEL", "grok-3-mini");
        let yaml = r#"
server:
  bind: "127.0.0.1:8080"
  metrics_bind: "127.0.0.1:9287"
telegram:
  mode: polling
defaults:
  failover_order: [gemini, claude, grok, ollama]
  default_profile: rag_docs
providers:
  gemini:
    adapter: gemini
    base_url: "https://generativelanguage.googleapis.com/v1beta"
    model: "gemini-2.5-flash"
    api_key_env: "GEMINI_API_KEY"
  claude:
    adapter: anthropic
    base_url: "https://api.anthropic.com/v1"
    model: "claude-sonnet-4-20250514"
    api_key_env: "ANTHROPIC_API_KEY"
  grok:
    adapter: openai_compat
    base_url: "https://api.x.ai/v1"
    model: "${TEST_TGR_MODEL}"
    api_key_env: "XAI_API_KEY"
  ollama:
    adapter: openai_compat
    base_url: "http://127.0.0.1:11434/v1"
    model: "llama3.2"
    allow_insecure_local_http: true
profiles:
  rag_docs:
    description: "RAG Docs"
    system_prompt: "Use context."
    knowledge_dir: "./knowledge"
allowed_users:
  1001:
    role: admin
    default_profile: rag_docs
"#;
        let cfg = parse_yaml_config(yaml).expect("valid yaml");
        assert_eq!(cfg.telegram.mode, TelegramMode::Polling);
        assert_eq!(cfg.providers["grok"].model, "grok-3-mini");
        assert_eq!(cfg.providers["claude"].adapter, ProviderAdapter::Anthropic);
        assert_eq!(cfg.defaults.failover_order.len(), 4);
        assert!(cfg.allowed_users.contains_key(&1001));
    }

    #[test]
    fn blocks_remote_plaintext_http_provider() {
        assert!(validate_provider_url("http://api.example.com/v1", true).is_err());
        assert!(validate_provider_url("http://127.0.0.1:11434/v1", false).is_err());
        assert!(validate_provider_url("http://127.0.0.1:11434/v1", true).is_ok());
        assert!(validate_provider_url("http://ollama:11434/v1", true).is_ok());
        assert!(validate_provider_url("file:///etc/passwd", true).is_err());
        assert!(validate_provider_url("https://user:pass@api.openai.com/v1", false).is_err());
    }
}
