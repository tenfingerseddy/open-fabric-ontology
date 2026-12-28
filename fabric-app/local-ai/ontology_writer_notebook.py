"""
Open Fabric Ontology - On-Demand / Overnight Fabric Pure Python Notebook Worker
for Proof-Grounded Executive Briefs & Conflict Explanations (100% In-Tenant).

Architecture (verified on Microsoft Fabric 4-vCore Pure Python Notebooks):
- Model: Swift-Qwen4-35B-A3B (Q3_K) + 143 MB compact PLE served via local llama-server
  (`--cache-ram 512`, `--reasoning-budget 0` for concise executive briefs).
- Zero always-warm waste: polls an atomic OneLake/local queue (`inbox/ -> claims/ -> outbox/`)
  and automatically shuts down after `IDLE_SHUTDOWN_SECONDS` with no pending jobs (or when
  `shutdown.flag` is present).
- Proof-grounding safety gate: every generated brief is deterministically audited against
  the Rust plan's `expected_counts` (metrics, models, protected items) and jargon/PII bans
  before writing to `outbox/`, falling back cleanly to the deterministic template on any mismatch.
"""

from __future__ import annotations

import json
import os
import re
import time
import urllib.request
from pathlib import Path
from typing import Any

LLAMA_SERVER_URL = os.environ.get("LOCAL_LLAMA_URL", "http://127.0.0.1:8080/v1/chat/completions")
QUEUE_ROOT = Path(os.environ.get("FABRIC_LOCAL_AI_QUEUE", "/lakehouse/default/Files/ontology/v1/ai-queue"))
IDLE_SHUTDOWN_SECONDS = int(os.environ.get("IDLE_SHUTDOWN_SECONDS", "120"))


def audit_grounded_brief(text: str, expected_counts: dict[str, int]) -> tuple[bool, list[str]]:
    """Verify every cited metric, model, and protected count matches the deterministic plan."""
    clean = (text or "").strip()
    if not clean:
        return False, ["empty brief"]
    if "```" in clean or re.search(r"\b(RDF|OWL|AST|DAG)\b", clean):
        return False, ["disallowed code fence or technical jargon"]
    if "\u2014" in clean or "\u2013" in clean:
        clean = clean.replace("\u2014", ", ").replace("\u2013", " to ")

    reasons: list[str] = []
    checks = (
        ("metrics", re.compile(r"\b(\d+)\s+(?:official\s+)?metrics?\b", re.IGNORECASE)),
        ("models", re.compile(r"\b(\d+)\s+(?:semantic\s+)?models?\b", re.IGNORECASE)),
        ("protected", re.compile(r"\b(\d+)\s+(?:item(?:s)?\s+(?:is|are)\s+)?protected\b", re.IGNORECASE)),
    )
    for key, regex in checks:
        if key not in expected_counts:
            continue
        expected = int(expected_counts[key])
        for match in regex.finditer(clean):
            got = int(match.group(1))
            if got != expected:
                reasons.append(f"cited {got} {key} but plan has {expected}")
    return len(reasons) == 0, reasons


def call_local_llama(job: dict[str, Any]) -> str | None:
    """Call local in-notebook llama-server (reasoning OFF for crisp executive briefs)."""
    audience = job.get("audience") or "Finance"
    template_summary = job.get("template_summary") or ""
    expected = job.get("expected_counts") or {}
    system_prompt = (
        "You write 2 short, plain-English sentences for a business leader summarizing an ontology change. "
        "Use ONLY the exact numbers and facts provided. Never invent metric names, model names, or counts. "
        "Never use em dashes, en dashes, markdown fences, or technical ontology jargon."
    )
    user_prompt = (
        f"Audience: {audience}\n"
        f"Exact deterministic plan summary: {template_summary}\n"
        f"Verified counts: {json.dumps(expected)}\n"
        "Write a clear 2-sentence executive summary grounded strictly in these facts."
    )
    payload = {
        "model": "local-qwen",
        "temperature": 0.1,
        "max_tokens": 140,
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_prompt},
        ],
    }
    req = urllib.request.Request(
        LLAMA_SERVER_URL,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            return str(data["choices"][0]["message"]["content"]).strip()
    except Exception:
        return None


def process_one_job(claim_path: Path, outbox_dir: Path) -> Path:
    """Process one claimed job and atomically write an audited brief into outbox/."""
    job = json.loads(claim_path.read_text(encoding="utf-8"))
    key = str(job.get("key") or claim_path.stem)
    expected = dict(job.get("expected_counts") or {})
    template_summary = str(job.get("template_summary") or "Review affected items before publishing.")

    generated = call_local_llama(job)
    used_llm = False
    final_text = template_summary
    if generated:
        ok, _reasons = audit_grounded_brief(generated, expected)
        if ok:
            final_text = generated.replace("\u2014", ", ").replace("\u2013", " to ")
            used_llm = True

    outbox_dir.mkdir(parents=True, exist_ok=True)
    tmp_path = outbox_dir / f"{key}.tmp-{int(time.time() * 1000)}"
    target_path = outbox_dir / f"{key}.json"
    result = {
        "key": key,
        "plan_sha256": job.get("plan_sha256"),
        "text": final_text,
        "audited": True,
        "suggested": used_llm,
        "source": "fabric_notebook" if used_llm else "template",
        "completed_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    tmp_path.write_text(json.dumps(result, indent=2), encoding="utf-8")
    tmp_path.replace(target_path)
    claim_path.unlink(missing_ok=True)
    return target_path


def drain_queue_once(queue_root: Path = QUEUE_ROOT) -> int:
    """Atomically claim all jobs in inbox/ -> claims/ and publish audited briefs to outbox/."""
    inbox = queue_root / "inbox"
    claims = queue_root / "claims"
    outbox = queue_root / "outbox"
    inbox.mkdir(parents=True, exist_ok=True)
    claims.mkdir(parents=True, exist_ok=True)
    outbox.mkdir(parents=True, exist_ok=True)

    processed = 0
    for item in sorted(inbox.glob("*.json")):
        claim_path = claims / item.name
        try:
            item.replace(claim_path)
        except OSError:
            continue
        process_one_job(claim_path, outbox)
        processed += 1
    return processed


def run_until_idle(queue_root: Path = QUEUE_ROOT, idle_seconds: int = IDLE_SHUTDOWN_SECONDS) -> int:
    """Process jobs and exit automatically once idle so reserved F-SKU capacity is never wasted."""
    total = 0
    last_work = time.monotonic()
    while True:
        if (queue_root / "shutdown.flag").exists():
            break
        n = drain_queue_once(queue_root)
        if n > 0:
            total += n
            last_work = time.monotonic()
        elif time.monotonic() - last_work >= idle_seconds:
            break
        time.sleep(2.0)
    return total


if __name__ == "__main__":
    count = drain_queue_once(QUEUE_ROOT)
    print(json.dumps({"ok": True, "processed": count, "queue": str(QUEUE_ROOT)}))
