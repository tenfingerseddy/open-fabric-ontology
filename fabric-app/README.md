# Open Fabric Ontology - Microsoft Fabric App Host Pack

Deploy the **exact same React app bundle** (`../ui/bundle/index.html`) inside **Microsoft Fabric Apps** so business users can explore official metrics, compare conflicting definitions, preview live Ripple impact, and publish named OneLake checkpoints straight inside Microsoft Fabric.

Zero TMDL duplication. Zero Azure AI or external cloud AI setup required.

## Two Hosting Modes (One React Bundle)

1. **Embedded single binary (zero setup, trials, desktop stewards, private-link networks):**
   ```bash
   open-fabric-ontology --workspace "Finance Prod" --ontology "onelake://Finance Prod/Corp.Lakehouse/Files/ontology/v1" --ui
   ```
   Opens locally at `http://127.0.0.1:8787` with the full Rust ontology engine, exact-draft `plan-draft` and `publish-draft`, same-origin CSRF protection, and read-only MCP at `/mcp`.

2. **Microsoft Fabric App (business-user front door inside Fabric):**
   - **Frontend shell:** Serve `../ui/bundle/index.html` (single self-contained bundle, zero browser WASM or model downloads, compatible with Fabric Apps strict Content Security Policy).
   - **OneLake ontology store (`onelake-adls.ts`):** Reads immutable snapshots + `current.json` with `If-None-Match` (`304 Not Modified`, ~15 ms) and publishes reviewed drafts via 3-step atomic ADLS Gen2 staged rename with `If-Match` concurrency protection (`412` conflict handling, never silent overwrite).
   - **Semantic Model queries (`semantic-model-connector.ts`):** Uses the delegated `fabric-semanticmodel` connector (`auth.type: delegated`) so live KPI checks run strictly as the signed-in viewer with native Row-Level Security (RLS) and Object-Level Security (OLS). Zero DAX queries fire on page open.

## Optional Fabric Local AI (100% In-Tenant, Zero Offshore Egress)

Every screen works cleanly with AI turned **Off**. When you enable **Fabric Local AI**, all inference stays inside your Microsoft Fabric tenant:

- **Zero-idle semantic search & sensitive-text guard (Published Fabric Python 3.11 User Data Function):**
  - Pin inference threads to `1` (`intra_op_num_threads=1` / `-t 1`) to avoid Fabric Python UDF single-core CFS spinlock stalls, and keep memory under the `2,320 MiB` runtime cap.
  - Stage checksum-verified model weights (`embeddinggemma-2` Q4 for missed-word semantic search, `GLiNER-small-v2.1` INT8 for sensitive-text checks before save) in OneLake rather than inside the 28.6 MB private-library wheel limit.
- **On-demand / overnight steward writer (Fabric Pure Python Notebook):**
  - Run `Swift-Qwen4-35B-A3B` (`Q3_K` + compact `143 MB` PLE, `llama-server`, `--cache-ram 512`, reasoning OFF for executive briefs) over an atomic OneLake `inbox/ -> claims/ -> outbox/` queue with automatic idle shutdown (never leave a 4-vCore notebook warm all day on small capacities).
  - Every AI-drafted executive brief or conflict note is checked against the deterministic Rust plan receipt and labeled **Suggested** until a human steward approves it.
- **Optional external AI agents:** Connect Claude, Copilot Studio, Cursor, or VS Code to the same live ontology via the 7 read-only MCP tools (`open-fabric-ontology --http`).

## Mandatory Day-1 Gate: Two-User RLS/OLS Identity Test

Microsoft Fabric App server functions can run under app-owner identity for storage while `fabric-semanticmodel` connectors run under delegated viewer identity. **Always prove viewer isolation with two real accounts before sharing the app:**

```bash
node fabric-app/verify-two-user-rls.mjs \
  --app-url "https://<your-fabric-app-endpoint>" \
  --owner-token "$OWNER_BEARER_TOKEN" \
  --viewer-token "$VIEWER_BEARER_TOKEN" \
  --expected-viewer-upn "viewer@contoso.com" \
  --hidden-model-name "Executive Payroll"
```

Pass criteria:
1. `USERPRINCIPALNAME()` returned for the viewer matches `viewer@contoso.com` (not the app owner).
2. `GET /v1/app/snapshot` returns **0** hidden model names, concepts, metrics, conflicts, or links to the restricted viewer.
3. On-click `Check live figure` returns the viewer's row-filtered figure, never the owner's unfiltered total.
