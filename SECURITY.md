# Security Policy

## Security Model

`tg-llm-router` is designed for self-hosted, Zero-Trust deployments:

1. **Secrets Separation:** Never place API keys or Telegram tokens inside `config.yaml`. Keep secrets in `.env` (`chmod 600`) or your container orchestrator's secret store.
2. **Process Argument Hygiene:** Outbound HTTPS calls are piped via `curl -K -` (`stdin`), keeping API keys and headers out of process command lines (`/proc/<pid>/cmdline`). Control characters (`\r`, `\n`, `\0`) are strictly rejected to prevent curl config directive injection.
3. **SSRF & Scheme Enforcement:** Provider URLs must use `https://`. Plaintext `http://` requires explicit `allow_insecure_local_http: true` AND is restricted to loopback, RFC1918 private IPs, or single-label Docker service names (intended for local Ollama/vLLM). Userinfo (`@`) and non-HTTP schemes (`file://`, `gopher://`, etc.) are rejected.
4. **Fail-Closed Authorization:** Telegram user access requires explicit numeric ID membership in `allowed_users`. Webhook mode validates `X-Telegram-Bot-Api-Secret-Token` using constant-time comparison.
5. **Local RAG Containment:** Files under `knowledge_dir` are canonicalized and verified to stay inside the configured directory (symlink escape blocked), hidden files are ignored, and file size is capped at 512 KiB.
6. **Container Hardening:** Runs non-root (`1000:1000`), `read_only: true`, `cap_drop: [ALL]`, `no-new-privileges:true`, strict memory/PID limits, and loopback-only metrics binding.

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories on `ravindrajob/tg-llm-router` before public disclosure.
