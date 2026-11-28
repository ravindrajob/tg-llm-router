pub mod config;
pub mod json;
pub mod providers;
pub mod rag;

use config::{AppConfig, HotConfig};
use providers::{build_attempt_chain, route_completion, ChatTurn};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Default)]
struct ProviderCounters {
    ok: u64,
    err: u64,
}

pub struct Metrics {
    pub requests_authorized: AtomicU64,
    pub intrusions_blocked: AtomicU64,
    pub rate_limited: AtomicU64,
    pub failovers_total: AtomicU64,
    pub rag_hits_total: AtomicU64,
    pub last_latency_ms: AtomicU64,
    providers: Mutex<BTreeMap<String, ProviderCounters>>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            requests_authorized: AtomicU64::new(0),
            intrusions_blocked: AtomicU64::new(0),
            rate_limited: AtomicU64::new(0),
            failovers_total: AtomicU64::new(0),
            rag_hits_total: AtomicU64::new(0),
            last_latency_ms: AtomicU64::new(0),
            providers: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn record_provider(&self, provider: &str, ok: bool) {
        if let Ok(mut map) = self.providers.lock() {
            let entry = map.entry(provider.to_string()).or_default();
            if ok {
                entry.ok += 1;
            } else {
                entry.err += 1;
            }
        }
    }

    pub fn render_prometheus(&self, config_reloads: u64, active_providers: usize) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("# HELP tg_llm_router_up Service health indicator (1 = up).\n");
        out.push_str("# TYPE tg_llm_router_up gauge\n");
        out.push_str("tg_llm_router_up 1\n");

        out.push_str("# HELP tg_llm_router_providers_configured Number of configured LLM providers.\n");
        out.push_str("# TYPE tg_llm_router_providers_configured gauge\n");
        out.push_str(&format!("tg_llm_router_providers_configured {}\n", active_providers));

        out.push_str("# HELP tg_llm_router_requests_authorized_total Total authorized messages handled.\n");
        out.push_str("# TYPE tg_llm_router_requests_authorized_total counter\n");
        out.push_str(&format!(
            "tg_llm_router_requests_authorized_total {}\n",
            self.requests_authorized.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP tg_llm_router_intrusions_blocked_total Unauthorized webhook or user attempts blocked.\n");
        out.push_str("# TYPE tg_llm_router_intrusions_blocked_total counter\n");
        out.push_str(&format!(
            "tg_llm_router_intrusions_blocked_total {}\n",
            self.intrusions_blocked.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP tg_llm_router_rate_limited_total Messages rejected by per-user rate limit.\n");
        out.push_str("# TYPE tg_llm_router_rate_limited_total counter\n");
        out.push_str(&format!(
            "tg_llm_router_rate_limited_total {}\n",
            self.rate_limited.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP tg_llm_router_failovers_total Provider failover transitions performed.\n");
        out.push_str("# TYPE tg_llm_router_failovers_total counter\n");
        out.push_str(&format!(
            "tg_llm_router_failovers_total {}\n",
            self.failovers_total.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP tg_llm_router_rag_hits_total Prompts enriched by local Markdown RAG snippets.\n");
        out.push_str("# TYPE tg_llm_router_rag_hits_total counter\n");
        out.push_str(&format!(
            "tg_llm_router_rag_hits_total {}\n",
            self.rag_hits_total.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP tg_llm_router_last_latency_ms Last upstream LLM completion latency in milliseconds.\n");
        out.push_str("# TYPE tg_llm_router_last_latency_ms gauge\n");
        out.push_str(&format!(
            "tg_llm_router_last_latency_ms {}\n",
            self.last_latency_ms.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP tg_llm_router_config_reloads_total Hot-reload count of config.yaml.\n");
        out.push_str("# TYPE tg_llm_router_config_reloads_total counter\n");
        out.push_str(&format!("tg_llm_router_config_reloads_total {}\n", config_reloads));

        out.push_str("# HELP tg_llm_router_rss_bytes Resident set size in bytes from /proc/self/statm.\n");
        out.push_str("# TYPE tg_llm_router_rss_bytes gauge\n");
        out.push_str(&format!("tg_llm_router_rss_bytes {}\n", read_rss_bytes()));

        out.push_str("# HELP tg_llm_router_provider_calls_total Upstream calls per provider and outcome.\n");
        out.push_str("# TYPE tg_llm_router_provider_calls_total counter\n");
        if let Ok(map) = self.providers.lock() {
            for (provider, cnt) in map.iter() {
                let safe_p = provider.replace('"', "");
                out.push_str(&format!(
                    "tg_llm_router_provider_calls_total{{provider=\"{}\",status=\"ok\"}} {}\n",
                    safe_p, cnt.ok
                ));
                out.push_str(&format!(
                    "tg_llm_router_provider_calls_total{{provider=\"{}\",status=\"error\"}} {}\n",
                    safe_p, cnt.err
                ));
            }
        }
        out
    }
}

pub fn read_rss_bytes() -> u64 {
    let Ok(statm) = std::fs::read_to_string("/proc/self/statm") else {
        return 0;
    };
    let pages: u64 = statm
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    pages.saturating_mul(4096)
}

#[derive(Default)]
struct UserSession {
    preferred_provider: Option<String>,
    active_profile: Option<String>,
    history: Vec<ChatTurn>,
    recent_requests: VecDeque<Instant>,
}

pub struct RouterEngine {
    pub hot_config: HotConfig,
    pub metrics: Metrics,
    pub demo_mode: bool,
    sessions: Mutex<HashMap<i64, UserSession>>,
}

#[derive(Debug, Clone)]
pub struct RouteResponse {
    pub allowed: bool,
    pub reply: String,
    pub provider_used: Option<String>,
    pub profile_used: Option<String>,
    pub rag_sources: Vec<String>,
    pub latency_ms: u64,
}

impl RouterEngine {
    pub fn new(hot_config: HotConfig, demo_mode: bool) -> Self {
        Self {
            hot_config,
            metrics: Metrics::new(),
            demo_mode,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn handle_message(&self, user_id: i64, raw_text: &str) -> RouteResponse {
        let (cfg, _reloaded) = self.hot_config.current();
        let text = raw_text.trim();

        // 1. Fail-closed user whitelist check
        let Some(policy) = cfg.allowed_users.get(&user_id) else {
            self.metrics
                .intrusions_blocked
                .fetch_add(1, Ordering::Relaxed);
            return RouteResponse {
                allowed: false,
                reply: "Access denied. Add your Telegram user ID to allowed_users in config.yaml."
                    .to_string(),
                provider_used: None,
                profile_used: None,
                rag_sources: Vec::new(),
                latency_ms: 0,
            };
        };

        // 2. Per-user sliding window rate limiter
        let limit = policy
            .rate_limit_per_min
            .unwrap_or(cfg.defaults.rate_limit_per_min)
            .max(1);
        {
            let mut sessions = self.sessions.lock().unwrap();
            let sess = sessions.entry(user_id).or_default();
            let now = Instant::now();
            let window = Duration::from_secs(60);
            while let Some(&front) = sess.recent_requests.front() {
                if now.duration_since(front) > window {
                    sess.recent_requests.pop_front();
                } else {
                    break;
                }
            }
            if sess.recent_requests.len() >= limit as usize {
                self.metrics.rate_limited.fetch_add(1, Ordering::Relaxed);
                return RouteResponse {
                    allowed: true,
                    reply: format!(
                        "Rate limit reached ({} messages / minute). Please wait a few seconds.",
                        limit
                    ),
                    provider_used: None,
                    profile_used: None,
                    rag_sources: Vec::new(),
                    latency_ms: 0,
                };
            }
            sess.recent_requests.push_back(now);
        }

        self.metrics
            .requests_authorized
            .fetch_add(1, Ordering::Relaxed);

        if text.is_empty() {
            return RouteResponse {
                allowed: true,
                reply: "Send a question or /help to list commands.".to_string(),
                provider_used: None,
                profile_used: None,
                rag_sources: Vec::new(),
                latency_ms: 0,
            };
        }

        // 3. Built-in slash commands
        if text.starts_with('/') {
            return self.handle_command(&cfg, user_id, text);
        }

        // 4. Resolve active profile, provider preference & conversation history
        let (profile_id, user_pref_provider, history) = {
            let sessions = self.sessions.lock().unwrap();
            let sess = sessions.get(&user_id);
            let prof = sess
                .and_then(|s| s.active_profile.clone())
                .or_else(|| policy.default_profile.clone())
                .filter(|p| cfg.profiles.contains_key(p))
                .unwrap_or_else(|| cfg.defaults.default_profile.clone());
            let pref = sess.and_then(|s| s.preferred_provider.clone());
            let hist = sess.map(|s| s.history.clone()).unwrap_or_default();
            (prof, pref, hist)
        };

        let profile = cfg.profiles.get(&profile_id).cloned().unwrap_or_else(|| {
            cfg.profiles.values().next().cloned().unwrap()
        });

        let effective_pref = user_pref_provider
            .as_deref()
            .or(profile.preferred_provider.as_deref());

        // 5. Optional local Markdown RAG retrieval
        let mut system_prompt = profile.system_prompt.clone();
        let mut rag_sources = Vec::new();
        if let Some(dir) = &profile.knowledge_dir {
            if let Some(rag_res) =
                rag::retrieve_context(dir, text, profile.rag_top_k, profile.rag_max_chars)
            {
                self.metrics.rag_hits_total.fetch_add(1, Ordering::Relaxed);
                rag_sources = rag_res.sources;
                system_prompt.push_str("\n\nRelevant local knowledge excerpts:\n");
                system_prompt.push_str(&rag_res.formatted);
            }
        }

        // 6. Demo synthetic router OR live multi-LLM completion with failover
        let result = if self.demo_mode {
            self.run_demo_completion(&cfg, effective_pref, &profile.id, text, &rag_sources)
        } else {
            route_completion(
                &cfg,
                effective_pref,
                &system_prompt,
                &history,
                text,
                |prov, ok| self.metrics.record_provider(prov, ok),
            )
        };

        match result {
            Ok(comp) => {
                if comp.failover_count > 0 {
                    self.metrics
                        .failovers_total
                        .fetch_add(comp.failover_count, Ordering::Relaxed);
                }
                self.metrics
                    .last_latency_ms
                    .store(comp.latency_ms, Ordering::Relaxed);

                // Save turn to bounded history
                let mut sessions = self.sessions.lock().unwrap();
                let sess = sessions.entry(user_id).or_default();
                sess.history.push(ChatTurn {
                    role: "user".to_string(),
                    content: text.to_string(),
                });
                sess.history.push(ChatTurn {
                    role: "assistant".to_string(),
                    content: comp.reply.clone(),
                });
                let max_msgs = cfg.defaults.max_history_turns.saturating_mul(2);
                if sess.history.len() > max_msgs {
                    let excess = sess.history.len() - max_msgs;
                    sess.history.drain(0..excess);
                }

                let mut final_reply = truncate_utf8(&comp.reply, cfg.defaults.max_reply_chars);
                if !rag_sources.is_empty() {
                    final_reply.push_str(&format!("\n\nSources: {}", rag_sources.join(", ")));
                }

                RouteResponse {
                    allowed: true,
                    reply: final_reply,
                    provider_used: Some(comp.provider_id),
                    profile_used: Some(profile.id),
                    rag_sources,
                    latency_ms: comp.latency_ms,
                }
            }
            Err(err) => RouteResponse {
                allowed: true,
                reply: format!("All configured LLM providers failed: {}", err),
                provider_used: None,
                profile_used: Some(profile.id),
                rag_sources,
                latency_ms: 0,
            },
        }
    }

    fn run_demo_completion(
        &self,
        cfg: &AppConfig,
        preferred: Option<&str>,
        profile_id: &str,
        prompt: &str,
        rag_sources: &[String],
    ) -> Result<providers::CompletionResult, String> {
        let chain = build_attempt_chain(cfg, preferred);
        let simulate_failover = prompt.contains("[simulate-failover]") && chain.len() > 1;
        let chosen_id = if simulate_failover {
            self.metrics.record_provider(&chain[0], false);
            chain[1].clone()
        } else {
            chain.first().cloned().unwrap_or_else(|| "demo".to_string())
        };
        let model = cfg
            .providers
            .get(&chosen_id)
            .map(|p| p.model.clone())
            .unwrap_or_else(|| "demo-model".to_string());
        self.metrics.record_provider(&chosen_id, true);

        let failover_note = if simulate_failover {
            format!(" (failover from '{}' -> '{}')", chain[0], chosen_id)
        } else {
            String::new()
        };
        let rag_note = if rag_sources.is_empty() {
            "none".to_string()
        } else {
            rag_sources.join(", ")
        };

        Ok(providers::CompletionResult {
            reply: format!(
                "[DEMO MODE] Routed via provider='{}' model='{}' profile='{}'{}.\nLocal RAG matches: {}.\nEchoed prompt: \"{}\"",
                chosen_id, model, profile_id, failover_note, rag_note, prompt
            ),
            provider_id: chosen_id,
            model,
            latency_ms: 4,
            failover_count: if simulate_failover { 1 } else { 0 },
        })
    }

    fn handle_command(&self, cfg: &AppConfig, user_id: i64, text: &str) -> RouteResponse {
        let mut parts = text.split_whitespace();
        let cmd_raw = parts.next().unwrap_or("");
        let cmd = cmd_raw.split('@').next().unwrap_or(cmd_raw).to_ascii_lowercase();
        let arg = parts.next();

        let reply = match cmd.as_str() {
            "/start" | "/help" => [
                "tg-llm-router commands:",
                "/models - list configured LLM providers & failover order",
                "/model <name|auto> - switch active LLM provider",
                "/profiles - list agent/RAG profiles",
                "/profile <name> - switch active profile",
                "/reset - clear conversation history",
                "/status - show active configuration & metrics",
            ]
            .join("\n"),
            "/models" => {
                let current = self
                    .sessions
                    .lock()
                    .unwrap()
                    .get(&user_id)
                    .and_then(|s| s.preferred_provider.clone())
                    .unwrap_or_else(|| "auto".to_string());
                let mut lines = vec![format!("Active selection: {}", current)];
                lines.push(format!(
                    "Failover order: {}",
                    cfg.defaults.failover_order.join(" -> ")
                ));
                for p in cfg.providers.values() {
                    lines.push(format!("- {} ({:?} · {})", p.id, p.adapter, p.model));
                }
                lines.join("\n")
            }
            "/model" => match arg {
                Some("auto") => {
                    self.sessions
                        .lock()
                        .unwrap()
                        .entry(user_id)
                        .or_default()
                        .preferred_provider = None;
                    format!(
                        "Provider reset to automatic failover ({}).",
                        cfg.defaults.failover_order.join(" -> ")
                    )
                }
                Some(name) if cfg.providers.contains_key(name) => {
                    self.sessions
                        .lock()
                        .unwrap()
                        .entry(user_id)
                        .or_default()
                        .preferred_provider = Some(name.to_string());
                    format!(
                        "Active provider set to '{}' (model: {}).",
                        name, cfg.providers[name].model
                    )
                }
                Some(other) => format!(
                    "Unknown provider '{}'. Use /models to see available names.",
                    other
                ),
                None => "Usage: /model <provider_name|auto>".to_string(),
            },
            "/profiles" => {
                let mut lines = vec!["Configured profiles:".to_string()];
                for prof in cfg.profiles.values() {
                    let rag_tag = if prof.knowledge_dir.is_some() {
                        " [RAG enabled]"
                    } else {
                        ""
                    };
                    lines.push(format!("- {}{}: {}", prof.id, rag_tag, prof.description));
                }
                lines.join("\n")
            }
            "/profile" => match arg {
                Some(name) if cfg.profiles.contains_key(name) => {
                    let mut sessions = self.sessions.lock().unwrap();
                    let sess = sessions.entry(user_id).or_default();
                    sess.active_profile = Some(name.to_string());
                    sess.history.clear();
                    format!("Switched profile to '{}' (history cleared).", name)
                }
                Some(other) => format!(
                    "Unknown profile '{}'. Use /profiles to list available options.",
                    other
                ),
                None => "Usage: /profile <profile_name>".to_string(),
            },
            "/reset" => {
                if let Some(sess) = self.sessions.lock().unwrap().get_mut(&user_id) {
                    sess.history.clear();
                }
                "Conversation history cleared.".to_string()
            }
            "/status" => {
                let sessions = self.sessions.lock().unwrap();
                let sess = sessions.get(&user_id);
                let active_prof = sess
                    .and_then(|s| s.active_profile.clone())
                    .or_else(|| {
                        cfg.allowed_users
                            .get(&user_id)
                            .and_then(|u| u.default_profile.clone())
                    })
                    .unwrap_or_else(|| cfg.defaults.default_profile.clone());
                let active_mod = sess
                    .and_then(|s| s.preferred_provider.clone())
                    .unwrap_or_else(|| "auto".to_string());
                let rss_kb = read_rss_bytes() / 1024;
                format!(
                    "Mode: {:?} (demo={})\nProfile: {}\nProvider: {}\nFailover: {}\nAuthorized requests: {}\nFailovers: {}\nRAG hits: {}\nConfig reloads: {}\nRSS: {} KiB",
                    cfg.telegram.mode,
                    self.demo_mode,
                    active_prof,
                    active_mod,
                    cfg.defaults.failover_order.join(" -> "),
                    self.metrics.requests_authorized.load(Ordering::Relaxed),
                    self.metrics.failovers_total.load(Ordering::Relaxed),
                    self.metrics.rag_hits_total.load(Ordering::Relaxed),
                    self.hot_config.reload_count(),
                    rss_kb
                )
            }
            _ => "Unknown command. Send /help to see available commands.".to_string(),
        };

        RouteResponse {
            allowed: true,
            reply,
            provider_used: None,
            profile_used: None,
            rag_sources: Vec::new(),
            latency_ms: 0,
        }
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes.saturating_sub(3);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"secret-token-123", b"secret-token-123"));
        assert!(!constant_time_eq(b"secret-token-123", b"secret-token-124"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn router_enforces_whitelist_model_switch_and_failover_in_demo() {
        let engine = RouterEngine::new(HotConfig::static_demo(AppConfig::demo_default()), true);

        // Unauthorized user blocked
        let denied = engine.handle_message(999999, "hello");
        assert!(!denied.allowed);
        assert_eq!(engine.metrics.intrusions_blocked.load(Ordering::Relaxed), 1);

        // Model switch command
        let sw = engine.handle_message(1001, "/model grok");
        assert!(sw.allowed);
        assert!(sw.reply.contains("grok"));

        // Prompt routed to grok
        let ans = engine.handle_message(1001, "Explain TCP handshake");
        assert_eq!(ans.provider_used.as_deref(), Some("grok"));

        // Simulated failover increments metric
        let fo = engine.handle_message(1001, "[simulate-failover] test backup");
        assert_eq!(fo.provider_used.as_deref(), Some("gemini"));
        assert_eq!(engine.metrics.failovers_total.load(Ordering::Relaxed), 1);

        // Prometheus metrics export contains expected counters
        let prom = engine.metrics.render_prometheus(0, 5);
        assert!(prom.contains("tg_llm_router_intrusions_blocked_total 1"));
        assert!(prom.contains("tg_llm_router_failovers_total 1"));
    }
}
