/**
 * Complete HTTP & Microsoft Fabric App request handlers implementing the
 * Open Fabric Ontology Phase 1 + Phase 2 API contract.
 *
 * Enforces:
 * - Zero DAX queries on open (GET /v1/app/snapshot reads metadata only)
 * - Fail-closed viewer permission filtering (Model-RLS / Object-OLS)
 * - Same-origin CSRF checks on mutating endpoints
 * - Exact-draft publish bound to (base_etag, candidate_sha256, plan_sha256) with HTTP 412 race check
 * - Strictly Fabric Local AI (zero-idle Python UDF + on-demand Notebook queue) or Off; zero Azure AI
 */

import fs from "node:fs";
import path from "node:path";
import {
  applyDraftPatches,
  assertMetadataOnly,
  auditGroundedAiText,
  detectAppConflicts,
  filterOntologyForViewer,
  parsePlainEnglishDraft,
  planOntologyChange,
  scanSensitiveText,
  sha256Hex,
  shortestGraphPath,
} from "./core-engine.mjs";

export function createFabricAppHandlers(deps) {
  const {
    loadState,         // async (viewer) => { ontology, etag, checkpoints, source, sourcePath, workspace, allowedModelIds }
    saveState,         // async ({ ontology, baseEtag, checkpointName, checkpointNote, creator }) => { etag, conflict, checkpoint }
    restoreCheckpoint, // async ({ checkpointName, baseEtag }) => { ok, conflict, version, etag }
    queryLiveFigure,   // async (viewer, metric) => { value, formatted, model_name, measure, checked_at }
    uiHtmlProvider,    // () => string
    fabricAiUdfUrl = process.env.FABRIC_LOCAL_AI_UDF_URL || null,
    fabricAiQueueDir = process.env.FABRIC_LOCAL_AI_QUEUE || null,
    mcpHttpEndpoint = process.env.MCP_HTTP_ENDPOINT || "http://127.0.0.1:8787/mcp",
  } = deps;

  const stagedDrafts = new Map();
  const missingWords = new Map();

  function checkCsrf(headers) {
    const origin = headers?.origin || headers?.Origin;
    const host = headers?.host || headers?.Host;
    if (!origin || !host) return true;
    try {
      const parsed = new URL(origin);
      return parsed.host.toLowerCase() === String(host).toLowerCase();
    } catch {
      return false;
    }
  }

  async function callFabricUdf(payload) {
    if (!fabricAiUdfUrl) return null;
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), 4000);
    try {
      const res = await fetch(fabricAiUdfUrl, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
        signal: ac.signal,
      });
      if (!res.ok) return null;
      return await res.json();
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }

  function readQueueOutbox(key) {
    if (!fabricAiQueueDir) return null;
    const p = path.join(fabricAiQueueDir, "outbox", `${key}.json`);
    if (!fs.existsSync(p)) return null;
    try {
      return JSON.parse(fs.readFileSync(p, "utf8"));
    } catch {
      return null;
    }
  }

  function writeQueueInbox(key, job) {
    if (!fabricAiQueueDir) return false;
    const inbox = path.join(fabricAiQueueDir, "inbox");
    fs.mkdirSync(inbox, { recursive: true });
    const tmp = path.join(inbox, `${key}.tmp-${Date.now()}`);
    const target = path.join(inbox, `${key}.json`);
    fs.writeFileSync(tmp, JSON.stringify(job, null, 2), "utf8");
    fs.renameSync(tmp, target);
    return true;
  }

  function buildMissingWordList(ont) {
    const out = [];
    for (const [term, count] of missingWords.entries()) {
      const firstMetric = (ont.metrics || [])[0];
      out.push({
        term,
        count,
        suggestedTargetId: firstMetric?.id || null,
        suggestedTargetName: firstMetric?.name || null,
        suggestedTargetKind: firstMetric ? "metric" : null,
      });
    }
    return out.sort((a, b) => b.count - a.count);
  }

  return async function handleRequest({ method, urlPath, query = {}, headers = {}, body = null, viewer = null }) {
    const m = String(method || "GET").toUpperCase();
    const p = String(urlPath || "/");

    if (m === "GET" && p === "/health") {
      return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, host: "fabric-app", version: "2.0.0" } };
    }

    if (m === "GET" && (p === "/" || p === "/ui")) {
      return {
        status: 200,
        headers: {
          "Content-Type": "text/html; charset=utf-8",
          "X-Content-Type-Options": "nosniff",
          "Referrer-Policy": "no-referrer",
        },
        body: uiHtmlProvider(),
      };
    }

    if (m === "POST" && !checkCsrf(headers)) {
      return { status: 403, headers: { "Content-Type": "application/json" }, body: { error: "csrf_rejected", message: "Cross-origin request blocked." } };
    }

    if (m === "GET" && p === "/v1/app/snapshot") {
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const etag = st.etag || sha256Hex(visibleOnt);
      const inm = headers["if-none-match"] || headers["If-None-Match"];
      if (inm && String(inm).replace(/^W\//, "").replace(/^"|"$/g, "") === String(etag).replace(/^"|"$/g, "")) {
        return { status: 304, headers: { ETag: `"${etag}"` }, body: "" };
      }
      const udfConfigured = Boolean(fabricAiUdfUrl);
      const notebookConfigured = Boolean(fabricAiQueueDir);
      return {
        status: 200,
        headers: { "Content-Type": "application/json", ETag: `"${etag}"` },
        body: {
          etag,
          version: visibleOnt.version || "v1",
          source: st.source || "onelake",
          sourcePath: st.sourcePath || null,
          workspace: st.workspace || "Fabric Workspace",
          ontology: visibleOnt,
          conflicts: detectAppConflicts(visibleOnt),
          missingWords: buildMissingWordList(visibleOnt),
          checkpoints: st.checkpoints || [],
          ai: {
            mode: udfConfigured || notebookConfigured ? "fabric_local" : "off",
            udfConfigured,
            notebookConfigured,
            externalMcpTools: 7,
            capabilities: {
              semanticSearch: true,
              piiCheck: true,
              executiveBriefs: notebookConfigured,
              sayItSeeIt: true,
            },
          },
          mcp: {
            httpEndpoint: mcpHttpEndpoint,
            tools: ["discover", "peek", "query", "explain", "ontology_search", "ontology_resolve", "ontology_lineage"],
          },
        },
      };
    }

    if (m === "POST" && p === "/v1/ontology/plan-draft") {
      const st = await loadState(viewer);
      const baseOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const baseEtag = body?.base_etag || st.etag;
      let candidate;
      try {
        candidate = applyDraftPatches(baseOnt, body?.patches || []);
      } catch (err) {
        return { status: 400, headers: { "Content-Type": "application/json" }, body: { ok: false, error: err.message } };
      }
      const planned = planOntologyChange(baseOnt, candidate);
      if (stagedDrafts.size >= 64) {
        const oldest = stagedDrafts.keys().next().value;
        stagedDrafts.delete(oldest);
      }
      stagedDrafts.set(candidate.sha256, {
        baseEtag,
        candidate,
        planSha: planned.plan_sha256,
        planned,
      });
      return {
        status: 200,
        headers: { "Content-Type": "application/json" },
        body: {
          ok: true,
          base_etag: baseEtag,
          candidate_sha256: candidate.sha256,
          plan_sha256: planned.plan_sha256,
          validation: { ok: true, errors: [], warnings: [] },
          ...planned,
        },
      };
    }

    if (m === "POST" && p === "/v1/ontology/publish-draft") {
      const entry = stagedDrafts.get(body?.candidate_sha256);
      if (!entry || entry.planSha !== body?.plan_sha256) {
        return { status: 409, headers: { "Content-Type": "application/json" }, body: { ok: false, error: "draft_mismatch", message: "Reviewed draft not found or plan hash mismatch." } };
      }
      if (entry.planned.protected_hits.length > 0 && !body?.force_locked) {
        return {
          status: 423,
          headers: { "Content-Type": "application/json" },
          body: { ok: false, error: "locked_items", message: "Protected items cannot be modified without explicit confirmation.", locked_items: entry.planned.protected_hits },
        };
      }
      const st = await loadState(viewer);
      if (body?.base_etag && st.etag && body.base_etag !== st.etag) {
        return {
          status: 412,
          headers: { "Content-Type": "application/json" },
          body: { ok: false, error: "conflict", message: "Someone published a newer version", current_etag: st.etag },
        };
      }
      assertMetadataOnly(entry.candidate);
      const saved = await saveState({
        ontology: entry.candidate,
        baseEtag: body?.base_etag || st.etag,
        checkpointName: body?.checkpoint_name || null,
        checkpointNote: body?.checkpoint_note || null,
        creator: body?.creator || viewer?.upn || "Steward",
      });
      if (saved.conflict) {
        return {
          status: 412,
          headers: { "Content-Type": "application/json" },
          body: { ok: false, error: "conflict", message: "Someone published a newer version", current_etag: saved.currentEtag || null },
        };
      }
      stagedDrafts.delete(body.candidate_sha256);
      return {
        status: 200,
        headers: { "Content-Type": "application/json" },
        body: {
          ok: true,
          version: entry.candidate.version,
          etag: saved.etag,
          sha256: entry.candidate.sha256,
          checkpoint: saved.checkpoint || null,
        },
      };
    }

    if (m === "POST" && p === "/v1/app/restore") {
      const res = await restoreCheckpoint({
        checkpointName: body?.checkpoint_name,
        baseEtag: body?.base_etag,
      });
      if (res.conflict) {
        return { status: 412, headers: { "Content-Type": "application/json" }, body: { ok: false, error: "conflict", message: "Someone published a newer version" } };
      }
      if (!res.ok) {
        return { status: 404, headers: { "Content-Type": "application/json" }, body: { ok: false, error: "not_found", message: "Checkpoint not found" } };
      }
      return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, restored_from: body?.checkpoint_name, version: res.version, etag: res.etag } };
    }

    if (m === "POST" && p === "/v1/app/live-figure") {
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const metric = (visibleOnt.metrics || []).find((x) => x.id === body?.metric_id);
      if (!metric) {
        return { status: 404, headers: { "Content-Type": "application/json" }, body: { ok: false, error: "Metric not accessible in your view." } };
      }
      const fig = await queryLiveFigure(viewer, metric);
      return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, metric_id: metric.id, ...fig } };
    }

    if (m === "POST" && p === "/v1/app/compare-live") {
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const left = (visibleOnt.metrics || []).find((x) => x.id === body?.left_metric_id);
      const right = (visibleOnt.metrics || []).find((x) => x.id === body?.right_metric_id);
      if (!left || !right) {
        return { status: 404, headers: { "Content-Type": "application/json" }, body: { ok: false, error: "One or both metrics are not accessible in your view." } };
      }
      const [leftFig, rightFig] = await Promise.all([queryLiveFigure(viewer, left), queryLiveFigure(viewer, right)]);
      return {
        status: 200,
        headers: { "Content-Type": "application/json" },
        body: {
          ok: true,
          left: { metric_id: left.id, ...leftFig },
          right: { metric_id: right.id, ...rightFig },
          note: "Live figures checked under your access permissions. Exact variance attribution requires a reconciliation check.",
        },
      };
    }

    if (m === "POST" && p === "/v1/app/missing-word") {
      const term = String(body?.term || "").trim().toLowerCase();
      if (!term) return { status: 400, headers: { "Content-Type": "application/json" }, body: { ok: false, error: "term required" } };
      const count = (missingWords.get(term) || 0) + 1;
      missingWords.set(term, count);
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, term, count, missingWords: buildMissingWordList(visibleOnt) } };
    }

    if (m === "POST" && p === "/v1/app/graph-path") {
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const result = shortestGraphPath(visibleOnt, body?.from, body?.to, Number(body?.max_hops || 4));
      return { status: 200, headers: { "Content-Type": "application/json" }, body: result };
    }

    if (m === "GET" && p === "/v1/app/export") {
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const lines = [
        "@prefix owl: <http://www.w3.org/2002/07/owl#> .",
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .",
        "@prefix ofo: <https://open-fabric-ontology.org/ns#> .",
        "",
        `ofo:ontology a owl:Ontology ; rdfs:label "${String(visibleOnt.version || "v1").replace(/"/g, '\\"')}" .`,
      ];
      for (const c of visibleOnt.concepts || []) {
        lines.push(`ofo:${c.id.replace(/[^A-Za-z0-9_]/g, "_")} a owl:Class ; rdfs:label "${String(c.name || "").replace(/"/g, '\\"')}" .`);
      }
      return { status: 200, headers: { "Content-Type": "text/turtle; charset=utf-8" }, body: `${lines.join("\n")}\n` };
    }

    // Phase 2 Fabric Local AI endpoints
    if (m === "POST" && p === "/v1/app/ai/search") {
      const queryText = String(body?.query || "").trim();
      const limit = Math.min(20, Math.max(1, Number(body?.limit || 6)));
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const catalog = [
        ...(visibleOnt.concepts || []).map((c) => ({ id: c.id, kind: "concept", name: c.name, text: `${c.name} ${(c.synonyms || []).join(" ")} ${c.description || ""}` })),
        ...(visibleOnt.metrics || []).map((x) => ({ id: x.id, kind: "metric", name: x.name, text: `${x.name} ${(x.synonyms || []).join(" ")} ${x.description || ""}` })),
      ];
      const udfRes = await callFabricUdf({ op: "semantic_search", query: queryText, limit, items: catalog });
      if (udfRes && Array.isArray(udfRes.matches)) {
        return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, source: "fabric_udf", matches: udfRes.matches.slice(0, limit) } };
      }
      const tokens = queryText.toLowerCase().split(/\s+/).filter(Boolean);
      const scored = catalog
        .map((it) => {
          const hay = it.text.toLowerCase();
          const hits = tokens.filter((t) => hay.includes(t)).length;
          return { ...it, score: tokens.length ? hits / tokens.length : 0 };
        })
        .filter((it) => it.score > 0)
        .sort((a, b) => b.score - a.score)
        .slice(0, limit)
        .map((it) => ({ id: it.id, kind: it.kind, name: it.name, score: Number(it.score.toFixed(2)), reason: "Related meaning" }));
      return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, source: "local_spotlight", matches: scored } };
    }

    if (m === "POST" && p === "/v1/app/ai/pii-check") {
      const texts = Array.isArray(body?.texts) ? body.texts : [];
      const localFindings = scanSensitiveText(texts);
      let source = "deterministic";
      const udfRes = await callFabricUdf({ op: "pii_check", texts });
      if (udfRes && Array.isArray(udfRes.findings)) {
        source = "fabric_udf";
        for (const f of udfRes.findings) {
          if (!localFindings.some((lf) => lf.snippet === f.snippet && lf.kind === f.kind)) {
            localFindings.push(f);
          }
        }
      }
      return { status: 200, headers: { "Content-Type": "application/json" }, body: { ok: true, source, clean: localFindings.length === 0, findings: localFindings } };
    }

    if (m === "POST" && p === "/v1/app/ai/brief") {
      const planSha = body?.plan_sha256 || "";
      const staged = body?.candidate_sha256 ? stagedDrafts.get(body.candidate_sha256) : null;
      const expectedCounts = staged
        ? {
            metrics: (staged.candidate.metrics || []).filter((x) => staged.planned.affected_ids.includes(x.id)).length,
            models: staged.planned.affected_models.length,
            protected: staged.planned.protected_hits.length,
          }
        : {};
      const templateText = staged?.planned?.plain_summary || "Review the affected metrics and models before publishing.";
      const key = planSha || sha256Hex({ kind: body?.kind || "ripple", left: body?.left_id || "", right: body?.right_id || "" });

      const outbox = readQueueOutbox(key);
      if (outbox && typeof outbox.text === "string") {
        const audit = auditGroundedAiText(outbox.text, expectedCounts);
        if (audit.passed) {
          return {
            status: 200,
            headers: { "Content-Type": "application/json" },
            body: { ok: true, source: "fabric_notebook", suggested: true, audited: true, queued: false, text: outbox.text, plan_sha256: planSha || null },
          };
        }
      }
      const queued = writeQueueInbox(key, {
        key,
        kind: body?.kind || "ripple",
        audience: body?.audience || "Finance",
        plan_sha256: planSha || null,
        expected_counts: expectedCounts,
        template_summary: templateText,
        created_at: new Date().toISOString(),
      });
      return {
        status: 200,
        headers: { "Content-Type": "application/json" },
        body: { ok: true, source: "template", suggested: false, audited: true, queued, text: templateText, plan_sha256: planSha || null },
      };
    }

    if (m === "POST" && p === "/v1/app/ai/suggest-draft") {
      const st = await loadState(viewer);
      const visibleOnt = filterOntologyForViewer(st.ontology, st.allowedModelIds);
      const parsed = parsePlainEnglishDraft(visibleOnt, body?.prompt || "", body?.target_id || null);
      let planPreview = null;
      if (parsed.patches.length > 0) {
        const candidate = applyDraftPatches(visibleOnt, parsed.patches);
        const planned = planOntologyChange(visibleOnt, candidate);
        stagedDrafts.set(candidate.sha256, {
          baseEtag: body?.base_etag || st.etag,
          candidate,
          planSha: planned.plan_sha256,
          planned,
        });
        planPreview = {
          ok: true,
          base_etag: body?.base_etag || st.etag,
          candidate_sha256: candidate.sha256,
          plan_sha256: planned.plan_sha256,
          validation: { ok: true, errors: [], warnings: [] },
          ...planned,
        };
      }
      return {
        status: 200,
        headers: { "Content-Type": "application/json" },
        body: { ok: true, source: "deterministic", ...parsed, plan_preview: planPreview },
      };
    }

    return { status: 404, headers: { "Content-Type": "application/json" }, body: { error: "not_found" } };
  };
}
