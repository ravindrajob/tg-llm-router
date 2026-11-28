import json
from pathlib import Path
import yaml

ROOT = Path(__file__).resolve().parents[1]


def test_zero_external_rust_crates():
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    in_deps = False
    deps = []
    for line in cargo.splitlines():
        s = line.strip()
        if s.startswith("["):
            in_deps = s == "[dependencies]"
            continue
        if in_deps and s and not s.startswith("#"):
            deps.append(s)
    assert deps == [], f"Expected 0 external crates in [dependencies], found: {deps}"


def test_config_example_valid_and_universal():
    cfg = yaml.safe_load((ROOT / "config.yaml.example").read_text(encoding="utf-8"))
    assert cfg["telegram"]["mode"] == "polling"
    adapters = {p["adapter"] for p in cfg["providers"].values()}
    assert {"openai_compat", "anthropic", "gemini"}.issubset(adapters)
    assert "ollama" in cfg["providers"]
    assert "grok" in cfg["providers"]
    assert "claude" in cfg["providers"]
    assert "gemini" in cfg["providers"]
    assert "rag_docs" in cfg["profiles"]
    assert cfg["profiles"]["rag_docs"].get("knowledge_dir") == "./knowledge"


def test_docker_compose_zero_trust_hardened():
    compose = yaml.safe_load((ROOT / "docker-compose.yml").read_text(encoding="utf-8"))
    for name, svc in compose["services"].items():
        assert svc.get("read_only") is True, f"{name} must set read_only: true"
        assert svc.get("user") == "1000:1000", f"{name} must run non-root"
        assert "ALL" in svc.get("cap_drop", []), f"{name} must drop ALL caps"
        assert "no-new-privileges:true" in svc.get("security_opt", []), f"{name} missing no-new-privileges"
        assert svc.get("mem_limit") == "32m"
        assert svc.get("pids_limit") == 64


def test_grafana_stat_panels_have_instant_true():
    dash = json.loads((ROOT / "monitoring" / "grafana-dashboard.json").read_text(encoding="utf-8"))
    stat_panels = [p for p in dash["panels"] if p.get("type") == "stat"]
    assert len(stat_panels) >= 4
    for panel in stat_panels:
        for target in panel.get("targets", []):
            assert target.get("instant") is True, f"Stat panel '{panel['title']}' missing instant: true"


def test_security_invariants_in_rust_sources():
    providers_rs = (ROOT / "src" / "providers.rs").read_text(encoding="utf-8")
    lib_rs = (ROOT / "src" / "lib.rs").read_text(encoding="utf-8")
    config_rs = (ROOT / "src" / "config.rs").read_text(encoding="utf-8")
    rag_rs = (ROOT / "src" / "rag.rs").read_text(encoding="utf-8")

    assert "sanitize_curl_config_value" in providers_rs
    assert 'arg("-K")' in providers_rs
    assert "constant_time_eq" in lib_rs
    assert "validate_provider_url" in config_rs
    assert "canon.starts_with(root)" in rag_rs
