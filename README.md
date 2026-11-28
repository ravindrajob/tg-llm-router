# tg-llm-router

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust: std-only](https://img.shields.io/badge/Rust-std--only%20(0%20crates)-orange.svg)](Cargo.toml)
[![Blog](https://img.shields.io/badge/Article%20FR-blog.ravindra--job.fr-1d9bf0.svg)](https://blog.ravindra-job.fr/ia/remplacer-n8n-par-bot-rust-multi-ia/)

Zero-dependency Rust (`std`-only, `0` crates, `814 KiB` musl binary, `< 1 MB` RSS) Telegram Multi-LLM & local Markdown RAG router. Route any Telegram bot across OpenAI, Claude, Gemini, xAI Grok, Mistral, DeepSeek, or local Ollama from one hot-reloaded `config.yaml`, with automatic failover, **Long-Polling by default** (no HTTPS reverse-proxy needed), optional Webhook mode, and Prometheus `/metrics`.

![tg-llm-router architecture](assets/architecture.webp)

## 100% Agnostic Use Cases

`tg-llm-router` embeds zero personal workflows. Define `profiles:` in `config.yaml` for any bot:

- **Personal / Team Assistant** — automatic multi-LLM failover (`gemini -> claude -> openai -> grok`) and live `/model <name>` switching.
- **Local Markdown RAG Agent** — attach `knowledge_dir: "./knowledge"` (`.md`/`.txt` runbooks, SOPs, docs, notes) for zero-vector-DB retrieval with source citations.
- **DevOps / SRE ChatOps** — pair incident runbooks with `/profile devops_sre` and Prometheus alerts.
- **100% Private Local Bot** — route strictly to local Ollama, LM Studio, or vLLM (`allow_insecure_local_http: true` restricted to loopback/private hosts).

## Quick Start (Offline Demo in 10s)

No API keys or Telegram token required to test commands, local RAG, failover simulation (`[simulate-failover]`), and `/metrics`:

```bash
docker compose --profile demo up --build
curl -s http://127.0.0.1:8080/healthz
curl -s http://127.0.0.1:8080/metrics | grep tg_llm_router_
curl -s -X POST http://127.0.0.1:8080/demo/chat \
  -H "Content-Type: application/json" \
  -d '{"user_id": 1001, "text": "How do I run the rollback procedure?"}'
```

## Production Setup (Long-Polling Default)

```bash
cp config.yaml.example config.yaml
cp .env.example .env && chmod 600 .env
# 1. Set TELEGRAM_BOT_TOKEN and desired LLM keys in .env
# 2. Add your numeric Telegram ID under allowed_users in config.yaml
docker compose up -d --build
```

For Webhook mode behind Caddy/Nginx/Traefik, set `telegram.mode: "webhook"` and a 256-bit `TELEGRAM_WEBHOOK_SECRET` in `.env`.

## Supported Providers (3 Universal Adapters)

| Adapter | Compatible Backends | Auth Header |
| :--- | :--- | :--- |
| `openai_compat` | OpenAI, xAI Grok, Mistral, DeepSeek, Groq, OpenRouter, Ollama, LM Studio, vLLM, Azure OpenAI | `Authorization: Bearer` (optional for Ollama) |
| `anthropic` | Anthropic Claude, Azure Anthropic | `x-api-key` + `anthropic-version` |
| `gemini` | Google Gemini (AI Studio / Vertex) | `x-goog-api-key` (header only) |

**Telegram commands:** `/models`, `/model <name|auto>`, `/profiles`, `/profile <name>`, `/reset`, `/status`, `/help`.

## Security & Observability

- **Zero crates (`std`-only)** — empty `[dependencies]` in `Cargo.toml`, zero Cargo supply-chain CVEs.
- **Hardened `curl -K -` (`stdin`)** — API keys never appear in `ps`/`/proc`; control bytes (`\r\n\0`) rejected against curl-config injection; HTTPS enforced for remote hosts.
- **Fail-closed & read-only** — allowlisted Telegram IDs, constant-time webhook secret check, per-user rate limiting, symlink-safe RAG traversal, `read_only: true`, non-root `1000:1000`, `cap_drop: [ALL]`, `mem_limit: 32m`.
- **Prometheus & Grafana** — scrape `127.0.0.1:9287/metrics` and import [`monitoring/grafana-dashboard.json`](./monitoring/grafana-dashboard.json) + [`monitoring/prometheus-alerts.yml`](./monitoring/prometheus-alerts.yml).

## Verification

```bash
cargo test --release && PYTHONDONTWRITEBYTECODE=1 pytest -v tests/
```

See [`SECURITY.md`](./SECURITY.md), [`CHANGELOG.md`](./CHANGELOG.md), and [blog.ravindra-job.fr](https://blog.ravindra-job.fr/ia/remplacer-n8n-par-bot-rust-multi-ia/).
