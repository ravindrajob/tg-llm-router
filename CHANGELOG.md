# Changelog

## [1.0.0] - 2026-11-24
### Added
- Initial 100% agnostic open-source release of `tg-llm-router` in pure Rust `std` (`0` external crates).
- 3 universal LLM adapters via hot-reloaded `config.yaml`: `openai_compat` (OpenAI, xAI Grok, Mistral, DeepSeek, Groq, OpenRouter, Ollama, LM Studio, vLLM, Azure OpenAI), `anthropic` (Claude), and `gemini` (Google Gemini).
- Dual Telegram transport: Long-Polling (`getUpdates`) by default + constant-time authenticated Webhook mode.
- Multi-provider failover chain, runtime `/model` and `/profile` switching, per-user fail-closed allowlist, and sliding-window rate limiting.
- Zero-dependency local Markdown RAG retriever (`knowledge_dir`) with symlink containment and source citations.
- Native Prometheus `/metrics` & `/healthz`, Grafana dashboard, Prometheus alerts, hardened read-only Docker setup, and offline `--demo` sandbox.
