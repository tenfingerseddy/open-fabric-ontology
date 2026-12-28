# Open Fabric Ontology - 1-Page Plan

GitHub: `https://github.com/tenfingerseddy/open-fabric-ontology` | Licence: MIT | Runtime: Compiled Rust Single Binary

## 1. Problem & Goal

Business users and AI agents (Claude, Copilot Studio, Cursor, VS Code, Foundry) need both blazing-fast live queries across Microsoft Fabric and Power BI Semantic Models AND a real enterprise ontology (shared definitions, business rules, namespaces, inheritance, semantic relationships, multi-hop graph paths, and open standards) without doubling up on TMDL or maintaining a separate preview Fabric Ontology item.

**Mandate:** Pure Semantic Models, maximum performance, and **complete Semantic-Model ontology feature coverage vs stock Fabric IQ Ontology** so stock Fabric Ontology is unnecessary for Semantic Model estates.

## 2. Architecture: 1 Compiled Rust Binary + Portable OneLake Ontology

**`open-fabric-ontology`** exposes **7 sharp, read-only MCP tools** (4 live data tools + 3 open Virtual Ontology tools) plus a stateless Streamable HTTP MCP / REST sidecar (`--http`) and GitOps CLI:

1. **`discover`:** Single-call fused `INFO.VIEW.*` live scan (`-75%` API calls) into a user-scoped `SQLite FTS5` + quantized `Vector Spotlight` hybrid index (`< 2 ms`). Auto-links shared keys, detects parent chains, flags non-additive ratios, and spots cross-model KPI conflicts.
2. **`peek`:** Real distinct values, parallel exact full-column min/max date ranges, and `CONTAINSSTRING` pushdown on large columns.
3. **`query`:** Parallel 1-to-12 query batches over warm HTTP/2 with same-grain AND multi-filter scalar `ROW(...)` fusion, model-less certified auto-routing, cross-model `TREATAS` auto-bridging, active join checks, non-additive `SUM` refusal, exact `Decimal`, native VertiPaq RLS, and automatic inline business-rule grounding.
4. **`explain`:** Single-call fused `UNION` top-drivers and YoY variance attribution, 1-call `ROW(...)` leave-one-out blank diagnosis with inline `valid_values`, and automatic business-rule grounding.
5. **`ontology_search`, `ontology_resolve`, `ontology_lineage`:** `< 2 ms` FTS5 search, deterministic namespace/inheritance resolution, business rules, semantic relationship verbs, and `< 2 ms` in-memory multi-hop ontology graph traversal (reachability, shortest path, impact) over a portable OneLake/Git MIT JSON ontology (`schemas/virtual-ontology.v1.schema.json`).

## 3. Out of Scope (Strict)

- Strictly Semantic Models (VertiPaq): no Lakehouse SQL, Eventhouse KQL, Warehouse, Mirrored DB, or Fabric portal UI canvas.
- Strictly read-only on Semantic Models: zero TMDL authoring, model mutation, or admin deploy tools.
- Keep the 7 read-only MCP tools compact (`mcp_tools_bytes <= 3800`) while expanding ontology richness.

## 4. Milestones

- **v0.1 to v1.4.26 (Shipped):** Single-binary Rust MCP + `--http` OBO sidecar, shared portable OneLake/HTTPS ontology (`ETag` 304, atomic ADLS Gen2 writes, `rollback`), GitOps `validate`/`diff`/`plan --max-risk`/`publish` (`locked` IDs, `plan_sha256`), Vector Spotlight, single-call fused `INFO.VIEW.*` discovery (`-75%` calls), single-call fused `explain` (`-80%` to `-90%` calls), parallel high-cardinality `peek`, 1-call blank LOO, multi-filter scalar `ROW` batch fusion (`194 ms` cold / `1.9 ms` warm), Windows/multi-tenant `AZURE_CONFIG_DIR` isolation, and `14/14` live AI bakeoff (`2.32x` faster, `-45%` turns, `-27%` cost vs 2-tool IQ baseline).
- **v1.5 (Shipped - Business Rules & Live Grounding):** First-class natural-language `rules[]` scoped to concepts/metrics/links/models/namespaces, indexed in `ontology_search`, attached in `ontology_resolve`/`ontology_lineage`, protected by `validate`/`diff`/`plan`/`locked`, and surfaced automatically as `applicable_rules` in `query` and `explain`.
- **v1.6 (Shipped - Rich Entity Modeling):** `namespaces[]`, entity inheritance (`extends` with cycle validation and inherited properties/rules), `sharedProperties[]`, typed `properties[]`, and `keyless` entity types on `concepts`, with auto-drafted visible column properties.
- **v1.7 (Shipped - Semantic Relationships & In-Memory Graph):** Named semantic relationship verbs (`places`, `belongs_to`, `supplies`) across both intra-model and cross-model links (including join-table-free links), plus `< 2 ms` in-memory multi-hop graph traversal (reachability, shortest path, impact graph) in `ontology_lineage` without materializing a separate Fabric Graph item.
- **v1.8 (Shipped - Standards Interop & Named Checkpoints):** W3C RDF / Turtle (`.ttl`) and OWL export + import (with preserved/adjusted/unsupported migration report) alongside Apache Ossie YAML, plus named OneLake version checkpoints (`name`, `note`, `creator`) with restore by checkpoint name.
- **v1.9 to v2.0 (Shipped - Finished Microsoft Fabric App & Fabric Local AI):** One compact React + TypeScript bundle (`110 KB` gzipped) running in two hosts: embedded in the single Rust binary (`open-fabric-ontology --ui`) and packaged as a runnable Microsoft Fabric App host (`fabric-app/` with atomic OneLake ADLS Gen2 writes, viewer-delegated `fabric-semanticmodel` connector, Day-1 two-user RLS/OLS test script, Published Fabric Python 3.11 UDF `-t 1`, and On-Demand `Swift-Qwen4-35B-A3B` Notebook worker). Auto-drafts star-schema business entities (including hidden-column Power BI fact tables) and semantic verbs, connects `Key Measures` onto live Maps, and adds strictly **Fabric Local AI / Off + external MCP** (Related meanings search, Say-it-see-it plain-English drafting, proof-grounded Suggested briefs, and pre-publish personal details warnings; zero Azure AI or external cloud AI required).
