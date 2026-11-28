# Sample Operations Runbook (Local Markdown RAG Demo)

Drop your own `.md` or `.txt` files into `./knowledge/` (SOPs, architecture notes, product docs, FAQ, homelab documentation). Profiles with `knowledge_dir: "./knowledge"` automatically retrieve the top matching sections and inject them into the LLM context with zero external vector database.

## Rollback Procedure
1. Check current container health via `GET /healthz` and Prometheus `/metrics`.
2. Pin the previous known-good image tag in `docker-compose.yml`.
3. Recreate the container with `docker compose up -d --force-recreate`.
4. Verify zero 5xx spikes and confirm `tg_llm_router_up == 1`.

## Incident Triage Checklist
- Confirm whether upstream LLM rate limits (HTTP 429) triggered automatic failover (`tg_llm_router_failovers_total`).
- Verify API key expiration in `.env` without printing secret values.
- Switch temporarily to a local Ollama fallback via `/model ollama` if external APIs are unreachable.

## Hot-Reloading Configuration
Edit `config.yaml` to change system prompts, failover order, rate limits, or allowed users. The daemon checks file `mtime` before routing and applies valid changes in memory with zero downtime.
