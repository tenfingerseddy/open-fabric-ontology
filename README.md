# Open Fabric Ontology

**No double up on TMDL. Use your existing Microsoft Fabric and Power BI Semantic Models directly with zero extra maintenance, and share certified business context across AI agents in one open OneLake JSON file.**

`open-fabric-ontology` is an open, portable OneLake ontology format and single compiled Rust binary that connects AI agents (Claude, Copilot Studio, Cursor, VS Code, Foundry) **live** across all your Semantic Models on VertiPaq. Store shared certified business terms, synonyms, lineage, and cross-model links in a simple MIT JSON file in OneLake (versioned in Git), while keeping Calculation Groups, RLS, Field Parameters, and exact Decimals working directly on your existing models with no second copy to maintain and no 200-row cap.

Built for **business users and AI analysts** who need fast, accurate answers across many live Semantic Models, not a 50-tool developer workbench.

## Live Benchmark Proof (v1.4.23, measured 2026-12-27)

### 1. Blinded 14-Question Live AI Analyst Bakeoff (Claude Sonnet on Live Microsoft Fabric)

Same live multi-model Fabric workspace, same AI model, same 14 business analyst questions (exact decimals, 250-row ranking past the 200-row cap, high-cardinality customer lookup, date ranges, YoY variance attribution, blank-cell diagnosis, non-additive ratio traps, cross-model snapshots, and model-less certified KPI routing):

| Metric | 2-Tool Fabric IQ Baseline | `open-fabric-ontology` v1.4.23 | Gain |
|---|---|---|---|
| **Accuracy (live VertiPaq ground truth)** | 12 / 14 (85.7%) | **14 / 14 (100%)** | **+14.3% (0 harmful errors)** |
| **Total wall time (all 14 questions)** | 248.6 s | **107.1 s** | **2.32x faster (-56.9%)** |
| **Median latency per question** | 15.10 s | **7.24 s** | **2.09x faster (-52.1%)** |
| **Total AI turns (avg per question)** | 75 (5.36 / q) | **41 (2.93 / q)** | **-45.3% fewer turns** |
| **Total LLM cost (Claude Sonnet)** | $0.899 | **$0.659** | **-26.7% lower cost** |

### 2. Live Fabric Engine Speed (`bench/live_bench.py` on Live 7-Model Workspace)

Reproduce these measurements on your own Fabric workspace with `python3 bench/live_bench.py --workspace "Your Workspace"`:

| Live Fabric workload | Serial REST | Cold (`v1.4.23`) | Warm (`v1.4.23`) | Why it wins |
|---|---|---|---|---|
| **Discover 7 live models + search** | 11,531 ms | **2,318 ms (4.97x)** | **17.5 ms (659x)** | Fuses 4 `INFO.VIEW.*` DMVs into 1 call (-75% API calls) + local SQLite FTS5 |
| **4-measure same-grain batch** | 1,242 ms | **214 ms (5.79x)** | **7.0 ms (177x)** | Fuses 4 queries into 1 VertiPaq call + refresh-keyed cache |
| **3-model executive snapshot** | 763 ms | **238 ms (3.21x)** | **5.2 ms (147x)** | Warm HTTP/2 parallel fan-out across models |
| **YoY variance attribution (`explain`)** | 2,299 ms | **657 ms (3.50x)** | **14.3 ms (161x)** | Single MCP call replaces 8 serial queries |
| **Typo + illegal ratio `SUM` guard** | 824 ms | **3.5 to 13.5 ms** | **3.5 to 13.5 ms** | Caught locally with 0 Fabric HTTP round-trips |

## How This Compares to Fabric IQ Ontology and Hosted Fabric IQ MCP

Microsoft's **old preview Fabric Ontology experience** retires on **January 31, 2027**, and existing preview items require manual migration into the new preview ontology experience. Both Fabric Ontology experiences are broad Fabric-wide modeling items (covering Lakehouses, Eventhouses, Warehouses, SQL databases, natural-language rules, namespaces, optional Fabric Graph GQL, and a portal canvas).

`open-fabric-ontology` is intentionally focused on **live Power BI and Fabric Semantic Models**: zero second preview item to maintain, open MIT JSON in OneLake (`Files/ontology/v1/`) with GitOps `plan`/`diff`/`rollback`, and a blazing-fast Rust MCP engine that cuts AI turns, latency, and Fabric API calls.

| What matters for Semantic Models | Fabric IQ Ontology (Preview) | Hosted Fabric IQ MCP | `open-fabric-ontology` (MIT Rust) |
|---|---|---|---|
| **Source of truth** | Separate preview Fabric ontology item (old experience retires Jan 31, 2027) | Live Semantic Models | **Live Semantic Models directly on VertiPaq (0 extra items)** |
| **Portable shared ontology** | Tied to Fabric preview item; RDF/Turtle export | No GitOps portable ontology | **Open MIT JSON in OneLake or Git with `plan`, `diff`, `publish`, named checkpoints, `rollback`, plus W3C RDF/Turtle and OWL import + export** |
| **AI turn efficiency** | Built-in portal / Fabric agent experiences | Serial explore + manual DAX retries | **Single-call fused `explain`, automatic batch fusion, inline `valid_values` hints** |
| **Discovery at scale** | Manual item generation / sync | Live round-trips per session | **1 fused `INFO.VIEW.*` call per model (-75% API load) + `< 2 ms` FTS5 & Vector Spotlight** |
| **Auth and isolation** | Fabric workspace / item permissions | Interactive user auth | **Work-account login, `az login` (isolated per `AZURE_CONFIG_DIR`), Service Principal, and OBO Bearer RLS** |
| **Rich ontology modeling** | Entities, properties, namespaces, inheritance, shared props, keyless entities | Schema only | **Full Semantic-Model parity: `namespaces[]`, `extends` inheritance (cycle-checked + inherited rules/props), `sharedProperties[]`, typed `properties[]`, and `keyless` entities** |
| **Business rules & guardrails** | Natural-language rules + source security | Model errors after round-trip | **First-class `rules[]` (including namespace & inherited rules) surfaced inline on live `query`/`explain`, plus pre-flight ratio `SUM`/`SUMX` blocks, join checks, and KPI conflict warnings** |
| **Relationships & graph traversal** | Named relationships + optional materialized Fabric Graph (GQL) | Schema joins only | **Named semantic verbs (`places`, `supplies`) across intra-model & cross-model join-table-free links + `< 2 ms` in-memory shortest-path, reachability, and impact traversal (no separate Graph item)** |
| **Non-Semantic-Model sources & portal UI** | Lakehouse, Eventhouse, Warehouse, SQL, portal canvas | Semantic Models | **Out of scope (Pure Semantic Models only; headless CLI + MCP/HTTP server)** |

## 30-Second Quickstart (No Rust Required)

Download a prebuilt binary from [GitHub Releases](https://github.com/tenfingerseddy/open-fabric-ontology/releases) with one command:

**macOS (Apple Silicon):**
```bash
curl -fsSL https://github.com/tenfingerseddy/open-fabric-ontology/releases/latest/download/open-fabric-ontology-macos-aarch64 -o /usr/local/bin/open-fabric-ontology
chmod +x /usr/local/bin/open-fabric-ontology
```

**Linux (x86_64):**
```bash
curl -fsSL https://github.com/tenfingerseddy/open-fabric-ontology/releases/latest/download/open-fabric-ontology-linux-x86_64 -o ~/.local/bin/open-fabric-ontology
chmod +x ~/.local/bin/open-fabric-ontology
```

**Windows (PowerShell):**
```powershell
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\open-fabric-ontology" | Out-Null
Invoke-WebRequest "https://github.com/tenfingerseddy/open-fabric-ontology/releases/latest/download/open-fabric-ontology-windows-x86_64.exe" -OutFile "$env:LOCALAPPDATA\open-fabric-ontology\open-fabric-ontology.exe"
```

Or build from source:
```bash
git clone https://github.com/tenfingerseddy/open-fabric-ontology.git
cd open-fabric-ontology
cargo build --release
```

Sign in once with your Microsoft work account (zero Azure app registration), or reuse an existing `az login` session, or set `FABRIC_CLIENT_ID`, `FABRIC_CLIENT_SECRET`, and `FABRIC_TENANT_ID` for a Service Principal:

```bash
open-fabric-ontology login
open-fabric-ontology discover --workspace "Your Workspace"
```

## Connect to Claude, Cursor, VS Code, or Copilot Studio

### Claude Desktop, Cursor, or VS Code (stdio MCP)

```json
{
  "mcpServers": {
    "open-fabric-ontology": {
      "command": "open-fabric-ontology",
      "args": ["--workspace", "Finance Prod"]
    }
  }
}
```

Add `"--ontology", "onelake://Finance Prod/Corp.Lakehouse/Files/ontology/v1"` to `args` so every user and agent shares the same certified definitions from OneLake.

### Copilot Studio, Foundry, or Web Apps (Stateless Streamable HTTP MCP)

Run as a standard stateless Streamable HTTP MCP server (`POST /mcp`) plus REST JSON sidecar (`/health`, `/v1/discover`, `/v1/peek`, `/v1/query`, `/v1/explain`, `/v1/spotlight`, `/v1/ontology/*`), forwarding per-user `Authorization: Bearer <token>` OBO headers with strict per-user RLS cache isolation:

```bash
open-fabric-ontology --ontology "onelake://Finance Prod/Corp.Lakehouse/Files/ontology/v1" --http 127.0.0.1:8787
```

## Business-User Visual App (`--ui` & Microsoft Fabric App)

Open the built-in business-user web app straight from the single binary (or deploy the exact same React bundle inside Microsoft Fabric Apps using [`fabric-app/`](fabric-app/README.md)):

```bash
open-fabric-ontology --workspace "Finance Prod" --ontology "onelake://Finance Prod/Corp.Lakehouse/Files/ontology/v1" --ui
```

- **Map + live Ripple + Say it, see it:** Auto-drafts star-schema business terms and readable relationship paths across live Semantic Models (including hidden-column fact tables and `Key Measures`), lets stewards edit definitions in plain English or type a rule sentence to preview amber Ripple impact before publishing.
- **To decide (Two Versions of the Truth):** Compare conflicting team definitions side by side, check live viewer-scoped figures on click (zero DAX queries on open), review quiet formula drift, and approve missing search synonyms in one click.
- **Exact Publish, Personal Details Check & Go back:** Automatically scans staged text for accidental emails, phone numbers, or tokens before saving to shared OneLake, publishes reviewed drafts with optimistic concurrency protection (`412` on concurrent edits) and named checkpoints, and restores previous versions anytime.
- **Strictly Fabric Local AI / Off + external MCP:** Works 100% deterministically with AI off. Optionally plug in 100% in-tenant **Fabric Local AI** (`--fabric-ai-udf` Published Python 3.11 UDF for semantic search and PII checks + `--fabric-ai-queue` on-demand Fabric Notebook worker with deterministic proof-grounding audit; see [`fabric-app/README.md`](fabric-app/README.md)), while external agents (Claude, Copilot Studio, Cursor, VS Code) connect through the 7 read-only MCP tools. Zero Azure AI or external cloud AI required.

## 7 Read-Only MCP Tools

### Live Data Tools

1. **`discover`:** Scans live Fabric models via a single fused `INFO.VIEW.*` query per model (`-75%` API calls) into a local user-scoped `SQLite FTS5` + quantized `Vector Spotlight` hybrid index (`< 2 ms` search). Prunes wide schemas (`-66%` to `-87%` tokens), ranks exact matches first, auto-links shared keys across models, marks non-additive ratios, and flags conflicting KPI formulas.
2. **`peek`:** Checks real distinct values, exact full-column min/max date ranges, and total distinct counts (cached per user and refresh). Accepts `Table[Column]` shorthand, auto-routes when `model` is omitted, and pushes `CONTAINSSTRING` search to VertiPaq on large columns.
3. **`query`:** Runs 1 to 12 queries in parallel across multiple models over warm HTTP/2. Supports structured slices (13 filter ops, ISO dates/timestamps, auto-healed filter values, forgiving inputs, and `cross_model_filter` auto-bridging via verified `TREATAS` links) or full read-only `EVALUATE` DAX. Fuses same-grain AND multi-filter scalar batches into one HTTP call, omits `model` to auto-route certified KPIs, blocks illegal ratio `SUM`/`SUMX`, surfaces matching `applicable_rules` inline, and caches per user and refresh.
4. **`explain`:** Single-call fused `UNION` top-drivers breakdown (including negative-total shortfalls) and YoY variance attribution (`compare_filters`), non-additive guards, 1-call `ROW` blank-cell diagnosis with inline `valid_values`, and automatic inline `applicable_rules` grounding.

### Open Virtual Ontology Tools

5. **`ontology_search`:** Searches models, namespaces, shared properties, concepts (and typed properties), metrics, links, business rules, and synonyms in `< 2 ms` via local SQLite FTS5.
6. **`ontology_resolve`:** Resolves a business term, namespace-qualified name (`finance.Revenue`), synonym, or DAX reference to its canonical metric or concept (with inherited `effectiveProperties`, `ancestors`, and matching business rules), preferring `certified` items and flagging `conflicted` terms.
7. **`ontology_lineage`:** Returns full provenance, owning model bindings, inheritance chain, effective properties, DAX/schema hashes, additivity safety, governing business rules, and `< 2 ms` in-memory multi-hop ontology graph traversal (`target` shortest path, `max_hops` reachability, and downstream impact).

## Shared Portable OneLake Ontology, Named Checkpoints, GitOps, and W3C RDF/OWL

Publish one shared, portable Virtual Ontology (`schemas/virtual-ontology.v1.schema.json`) straight into a Microsoft Fabric Lakehouse (`Files/ontology/v1/`) with Entra ID, `ETag` 304 caching, 3-step atomic ADLS Gen2 writes, named version checkpoints, and W3C RDF/Turtle + OWL import and export:

```bash
# Publish once to shared OneLake with a named checkpoint (preserves human-certified edits):
open-fabric-ontology discover --publish-ontology "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" --checkpoint-name "q4-close" --checkpoint-note "Certified Q4 metrics"

# List named checkpoints and roll back by checkpoint name or immutable snapshot ID:
open-fabric-ontology checkpoints "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1"
open-fabric-ontology rollback "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" --to-version "q4-close"

# GitOps CI: validate, compute blast-radius + risk score, and publish with a checkpoint:
open-fabric-ontology validate ./pr-ontology.v1.json
open-fabric-ontology plan "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" ./pr-ontology.v1.json --fail-on-breaking --max-risk 50
open-fabric-ontology publish ./pr-ontology.v1.json "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" --checkpoint-name "fy27-plan"

# Export W3C Turtle (.ttl), W3C OWL RDF/XML (.owl), Apache Ossie YAML, or Vector Spotlight JSON:
open-fabric-ontology --ontology "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" export --format turtle > ontology.ttl
open-fabric-ontology --ontology "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" export --format owl > ontology.owl
open-fabric-ontology --ontology "onelake://My Workspace/Corp.Lakehouse/Files/ontology/v1" export --format ossie > ontology.ossie.yaml
open-fabric-ontology export --format spotlight --model "Sales" > sales.spotlight.json

# Import an existing W3C Turtle or OWL ontology with a structured preserved/adjusted/unsupported migration report:
open-fabric-ontology import ./enterprise.ttl --out ./imported-ontology.v1.json
```

## Run the Automated Verification Suite

```bash
# Offline 155-check HTTP/2 suite + cold-boot, token-budget, and speed bars:
./eval.sh

# Live Microsoft Fabric speed & fidelity benchmark on your own workspace:
python3 bench/live_bench.py --workspace "Your Workspace"

# Include live Microsoft Fabric verification:
FABRIC_LIVE_TEST=1 ./eval.sh
```

## Licence

MIT License. Copyright (c) 2026 Kane Snyder.
