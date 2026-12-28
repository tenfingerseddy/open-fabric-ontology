# Open Fabric Ontology - Microsoft Fabric App Host & Fabric Local AI Pack

Deploy the **exact same React app bundle** (`../ui/bundle/index.html`) inside **Microsoft Fabric Apps** (or run it directly via Node.js or the single compiled Rust binary `--ui`) so business users can explore official metrics, compare conflicting definitions, preview live Ripple impact, and publish named OneLake checkpoints straight inside Microsoft Fabric.

Zero TMDL duplication. Zero Azure AI or external cloud AI setup required.

## Quickstart: Run or Test the Fabric App Host

```bash
cd fabric-app

# Run the full automated host + RLS + exact-draft + Fabric Local AI test suite (zero npm install needed):
npm test

# Start the standalone Fabric App host locally serving ../ui/bundle/index.html:
ONTOLOGY_FILE=/path/to/ontology.v1.json npm start
```

Or run the single compiled Rust binary with the exact same React UI embedded:

```bash
open-fabric-ontology --workspace "Finance Prod" \
  --ontology "onelake://Finance Prod/Corp.Lakehouse/Files/ontology/v1" \
  --ui
```

## What Is Included in `fabric-app/`

- **`src/core-engine.mjs`:** Deterministic ontology core (viewer RLS/OLS filtering, conflict detection, allowlisted draft patching, SHA-256 plan receipts, shortest-path graph traversal, sensitive-text scanner, Say-it-see-it plain-English parser, and proof-grounding AI brief auditor).
- **`src/app-handlers.mjs` & `src/server.mjs`:** Complete HTTP & Fabric App server handlers implementing every `/v1/app/*`, `/v1/ontology/*`, and `/v1/app/ai/*` route with same-origin CSRF protection, `If-None-Match` ETag `304`, and strict HTTP `412` / `423` publish guards.
- **`onelake-adls.ts`:** 3-step atomic ADLS Gen2 staged rename helper + metadata-only guard for `Files/ontology/v1/`.
- **`semantic-model-connector.ts`:** Delegated `fabric-semanticmodel` connector helpers (`0` DAX on open, on-click live figure checks under viewer RLS/OLS).
- **`local-ai/ontology_ai_udf.py`:** Published Microsoft Fabric Python 3.11 User Data Function (`-t 1` pinned, `< 2,320 MiB` RAM cap, `A$0` idle) for semantic missed-word search (`embeddinggemma-2` / `bge-small-en-v1.5`) and pre-publish sensitive-text checks (`GLiNER-small-v2.1`) with deterministic fallback.
- **`local-ai/ontology_writer_notebook.py`:** On-demand / overnight Microsoft Fabric Notebook worker (`Swift-Qwen4-35B-A3B`, `--cache-ram 512`, `--reasoning-budget 0`, atomic `inbox/ -> claims/ -> outbox/` queue, automatic idle shutdown, and deterministic proof-grounding audit).
- **`verify-two-user-rls.mjs`:** Mandatory Day-1 two-user identity & RLS/OLS verification gate.

## Connecting Optional Fabric Local AI (Zero Offshore Egress)

Every screen works 100% deterministically with AI **Off**. To enable **Fabric Local AI** inside your Fabric tenant (works on both the Rust `--ui` binary and the Node.js Fabric App host):

```bash
export FABRIC_LOCAL_AI_UDF_URL="https://<your-fabric-python-udf-endpoint>"
export FABRIC_LOCAL_AI_QUEUE="/lakehouse/default/Files/ontology/v1/ai-queue"

open-fabric-ontology --workspace "Finance Prod" \
  --ontology "onelake://Finance Prod/Corp.Lakehouse/Files/ontology/v1" \
  --ui
```

Optional external AI agents (Claude, Copilot Studio, Cursor, VS Code) continue to connect cleanly via the 7 read-only MCP tools (`POST /mcp` or stdio).

## Mandatory Day-1 Gate: Two-User RLS/OLS Identity Test

Always prove viewer isolation with two real accounts before sharing the app:

```bash
node fabric-app/verify-two-user-rls.mjs \
  --app-url "https://<your-fabric-app-endpoint>" \
  --owner-token "$OWNER_BEARER_TOKEN" \
  --viewer-token "$VIEWER_BEARER_TOKEN" \
  --hidden-model-name "Executive Payroll"
```
