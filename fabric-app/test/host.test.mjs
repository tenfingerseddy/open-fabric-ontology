import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { createLocalFileStore, startFabricAppServer } from "../src/server.mjs";

const FIXTURE_ONTOLOGY = {
  schemaVersion: "1.0",
  version: "v1-fixture",
  sha256: "1111111111111111111111111111111111111111111111111111111111111111",
  namespaces: [
    { id: "ns.finance", name: "Finance", ownerTeam: "Priya Nair", state: "certified" },
    { id: "ns.sales", name: "Sales", ownerTeam: "Tom Becker", state: "certified" },
  ],
  models: [
    { modelId: "m-fin", workspaceId: "ws-1", workspaceName: "Enterprise", name: "Finance Reporting", status: "certified" },
    { modelId: "m-sales", workspaceId: "ws-1", workspaceName: "Enterprise", name: "Sales Performance", status: "certified" },
    { modelId: "m-payroll", workspaceId: "ws-1", workspaceName: "Enterprise", name: "Executive Payroll", status: "certified" },
  ],
  concepts: [
    {
      id: "concept.customer",
      name: "Customer",
      namespace: "ns.finance",
      description: "Active customer account",
      synonyms: ["client"],
      state: "certified",
      bindings: [{ modelId: "m-fin", table: "Customer", keyColumn: "CustomerKey" }],
    },
    {
      id: "concept.enterprise_customer",
      name: "Enterprise Customer",
      namespace: "ns.finance",
      extends: "concept.customer",
      description: "Large enterprise account",
      synonyms: ["key account"],
      state: "certified",
      bindings: [{ modelId: "m-fin", table: "Customer", keyColumn: "CustomerKey" }],
    },
    {
      id: "concept.product",
      name: "Product",
      namespace: "ns.sales",
      description: "Catalog SKU",
      synonyms: ["item"],
      state: "certified",
      bindings: [{ modelId: "m-sales", table: "Product", keyColumn: "ProductKey" }],
    },
    {
      id: "concept.payroll_exec",
      name: "Executive Compensation",
      namespace: "ns.finance",
      description: "Restricted executive payroll",
      synonyms: [],
      state: "certified",
      bindings: [{ modelId: "m-payroll", table: "Payroll", keyColumn: "EmpKey" }],
    },
  ],
  metrics: [
    {
      id: "metric.net_sales_fin",
      name: "Net Sales",
      namespace: "ns.finance",
      ownerModelId: "m-fin",
      description: "Sales excluding freight",
      synonyms: [],
      state: "certified",
      locked: false,
      bindings: [{ modelId: "m-fin", table: "Sales", measure: "Net Sales", daxHash: "aaa111" }],
    },
    {
      id: "metric.net_sales_sales",
      name: "Net Sales",
      namespace: "ns.sales",
      ownerModelId: "m-sales",
      description: "Confirmed orders including freight",
      synonyms: [],
      state: "conflicted",
      locked: false,
      bindings: [{ modelId: "m-sales", table: "Orders", measure: "Net Sales", daxHash: "bbb222" }],
    },
    {
      id: "metric.board_margin",
      name: "Board Gross Margin %",
      namespace: "ns.finance",
      ownerModelId: "m-fin",
      description: "Protected board metric",
      synonyms: [],
      state: "certified",
      locked: true,
      bindings: [{ modelId: "m-fin", table: "Sales", measure: "Board Gross Margin %", daxHash: "ccc333" }],
    },
    {
      id: "metric.payroll_total",
      name: "Executive Bonus Pool",
      namespace: "ns.finance",
      ownerModelId: "m-payroll",
      description: "Confidential payroll total",
      synonyms: [],
      state: "certified",
      locked: true,
      bindings: [{ modelId: "m-payroll", table: "Payroll", measure: "Bonus Pool", daxHash: "ddd444" }],
    },
  ],
  links: [
    {
      id: "link.cust_prod",
      conceptId: "concept.customer",
      fromConceptId: "concept.customer",
      toConceptId: "concept.product",
      predicate: "buys",
      inversePredicate: "bought_by",
      joinSafety: "safe_treatas",
      from: { modelId: "m-fin", table: "Customer", column: "CustomerKey" },
      to: { modelId: "m-sales", table: "Product", column: "ProductKey" },
      state: "certified",
    },
  ],
  rules: [
    {
      id: "rule.exclude_test_accounts",
      name: "Exclude test accounts",
      scope: "concept",
      severity: "must",
      statement: "Always exclude internal test accounts from Customer totals.",
      targets: ["concept.customer"],
      state: "certified",
    },
  ],
};

function startMockUdfServer() {
  return new Promise((resolve) => {
    const srv = http.createServer(async (req, res) => {
      const chunks = [];
      for await (const c of req) chunks.push(c);
      const body = JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}");
      res.writeHead(200, { "Content-Type": "application/json" });
      if (body.op === "semantic_search") {
        res.end(
          JSON.stringify({
            ok: true,
            matches: [{ id: "metric.net_sales_fin", kind: "metric", name: "Net Sales", score: 0.92, reason: "Related meaning" }],
          })
        );
      } else if (body.op === "pii_check") {
        res.end(
          JSON.stringify({
            ok: true,
            findings: [{ label: "UDF", kind: "person_name", snippet: "Jane Doe", suggestion: "Remove personal name." }],
          })
        );
      } else {
        res.end(JSON.stringify({ ok: false }));
      }
    });
    srv.listen(0, "127.0.0.1", () => {
      const { port } = srv.address();
      resolve({ server: srv, url: `http://127.0.0.1:${port}` });
    });
  });
}

test("Fabric App host enforces 0-DAX open, RLS isolation, exact-draft 412/423, CSRF, and Fabric Local AI", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.homedir(), ".cache", "ofo-fabric-app-test-"));
  const ontFile = path.join(tmpDir, "ontology.v1.json");
  const queueDir = path.join(tmpDir, "ai-queue");
  const store = createLocalFileStore(ontFile, FIXTURE_ONTOLOGY);
  const mockUdf = await startMockUdfServer();
  let daxCalls = 0;

  const { server, port } = await startFabricAppServer({
    ...store,
    port: 0,
    fabricAiUdfUrl: mockUdf.url,
    fabricAiQueueDir: queueDir,
    resolveViewer: async (req) => {
      const auth = String(req.headers.authorization || "");
      if (auth.includes("viewer-restricted")) {
        return { upn: "viewer@contoso.com", allowedModelIds: new Set(["m-fin", "m-sales"]) };
      }
      return { upn: "owner@contoso.com", allowedModelIds: new Set(["m-fin", "m-sales", "m-payroll"]) };
    },
    queryLiveFigure: async (viewer, metric) => {
      daxCalls += 1;
      const val = viewer?.upn === "viewer@contoso.com" ? 4100000 : 14820000;
      return {
        value: val,
        formatted: val.toLocaleString("en-US"),
        model_name: metric.ownerModelId === "m-fin" ? "Finance Reporting" : "Sales Performance",
        measure: metric.name,
        checked_at: "2026-12-29T05:00:00Z",
      };
    },
  });

  const base = `http://127.0.0.1:${port}`;
  try {
    // 1. UI shell served cleanly
    const uiRes = await fetch(`${base}/`);
    assert.equal(uiRes.status, 200);
    assert.equal(uiRes.headers.get("x-content-type-options"), "nosniff");
    const uiText = await uiRes.text();
    assert.ok(uiText.includes("Open Fabric Ontology"), "embedded React bundle served");

    // 2. Snapshot fires 0 DAX queries and enforces viewer RLS/OLS filtering
    const ownerSnapRes = await fetch(`${base}/v1/app/snapshot`, { headers: { Authorization: "Bearer owner" } });
    const ownerSnap = await ownerSnapRes.json();
    assert.equal(daxCalls, 0, "0 DAX queries on open");
    assert.equal(ownerSnap.ontology.models.length, 3);
    assert.equal(ownerSnap.ai.udfConfigured, true);
    assert.equal(ownerSnap.ai.notebookConfigured, true);

    const viewerSnapRes = await fetch(`${base}/v1/app/snapshot`, { headers: { Authorization: "Bearer viewer-restricted" } });
    const viewerSnapText = await viewerSnapRes.text();
    assert.ok(!viewerSnapText.includes("Executive Payroll"), "hidden model never leaks to restricted viewer");
    assert.ok(!viewerSnapText.includes("Executive Bonus Pool"), "hidden metric never leaks to restricted viewer");
    const viewerSnap = JSON.parse(viewerSnapText);
    assert.equal(viewerSnap.ontology.models.length, 2);
    assert.equal(viewerSnap.conflicts.length, 1);

    // 3. ETag 304 Not Modified
    const res304 = await fetch(`${base}/v1/app/snapshot`, {
      headers: { Authorization: "Bearer viewer-restricted", "If-None-Match": `"${viewerSnap.etag}"` },
    });
    assert.equal(res304.status, 304);

    // 4. On-click live figure runs under viewer identity (distinct owner vs viewer RLS)
    const ownerFig = await (
      await fetch(`${base}/v1/app/live-figure`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({ metric_id: "metric.net_sales_fin" }),
      })
    ).json();
    const viewerFig = await (
      await fetch(`${base}/v1/app/live-figure`, {
        method: "POST",
        headers: { Authorization: "Bearer viewer-restricted", "Content-Type": "application/json" },
        body: JSON.stringify({ metric_id: "metric.net_sales_fin" }),
      })
    ).json();
    assert.equal(daxCalls, 2);
    assert.notEqual(ownerFig.value, viewerFig.value, "delegated viewer receives RLS-filtered figure");

    // 5. Exact-draft plan -> publish -> competing 412 -> restore
    const plan1 = await (
      await fetch(`${base}/v1/ontology/plan-draft`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          base_etag: ownerSnap.etag,
          patches: [{ op: "add_synonym", target_kind: "metric", target_id: "metric.net_sales_fin", synonym: "takings" }],
        }),
      })
    ).json();
    const plan2 = await (
      await fetch(`${base}/v1/ontology/plan-draft`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          base_etag: ownerSnap.etag,
          patches: [{ op: "add_synonym", target_kind: "metric", target_id: "metric.net_sales_fin", synonym: "receipts" }],
        }),
      })
    ).json();
    assert.equal(plan1.ok, true);
    assert.equal(plan1.candidate_sha256.length, 64);

    // Locked metric returns 423
    const lockedPlan = await (
      await fetch(`${base}/v1/ontology/plan-draft`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          base_etag: ownerSnap.etag,
          patches: [{ op: "update_metric", id: "metric.board_margin", description: "Changed protected metric" }],
        }),
      })
    ).json();
    const lockedPub = await fetch(`${base}/v1/ontology/publish-draft`, {
      method: "POST",
      headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
      body: JSON.stringify({
        base_etag: ownerSnap.etag,
        candidate_sha256: lockedPlan.candidate_sha256,
        plan_sha256: lockedPlan.plan_sha256,
      }),
    });
    assert.equal(lockedPub.status, 423, "locked item rejected without force_locked");

    // Publish plan1 with named checkpoint
    const pub1 = await (
      await fetch(`${base}/v1/ontology/publish-draft`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          base_etag: ownerSnap.etag,
          candidate_sha256: plan1.candidate_sha256,
          plan_sha256: plan1.plan_sha256,
          checkpoint_name: "q4-close",
          checkpoint_note: "Added takings synonym",
        }),
      })
    ).json();
    assert.equal(pub1.ok, true);
    assert.equal(pub1.checkpoint.name, "q4-close");

    // Competing plan2 against stale base_etag MUST fail with 412
    const stalePub = await fetch(`${base}/v1/ontology/publish-draft`, {
      method: "POST",
      headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
      body: JSON.stringify({
        base_etag: ownerSnap.etag,
        candidate_sha256: plan2.candidate_sha256,
        plan_sha256: plan2.plan_sha256,
      }),
    });
    assert.equal(stalePub.status, 412, "stale base_etag rejected with HTTP 412");

    // 6. Phase 2 Fabric Local AI endpoints: UDF search, PII check, Say-it-see-it, Notebook queue + audit
    const aiSearch = await (
      await fetch(`${base}/v1/app/ai/search`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({ query: "takings", limit: 5 }),
      })
    ).json();
    assert.equal(aiSearch.source, "fabric_udf");
    assert.equal(aiSearch.matches[0].id, "metric.net_sales_fin");

    const pii = await (
      await fetch(`${base}/v1/app/ai/pii-check`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({ texts: [{ label: "Note", text: "Email priya@contoso.com for details" }] }),
      })
    ).json();
    assert.equal(pii.clean, false);
    assert.ok(pii.findings.some((f) => f.kind === "email"));
    assert.ok(pii.findings.some((f) => f.kind === "person_name"));

    const draftRes = await (
      await fetch(`${base}/v1/app/ai/suggest-draft`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          base_etag: pub1.etag,
          prompt: "Enterprise Customer is a type of Customer where Annual revenue is at least A$250,000. Exclude test accounts.",
          target_id: "concept.enterprise_customer",
        }),
      })
    ).json();
    assert.equal(draftRes.ok, true);
    assert.ok(draftRes.patches.length >= 2);
    assert.equal(draftRes.plan_preview.ok, true);

    // Notebook brief: first call queues inbox job; grounded outbox passes; hallucinated outbox rejected!
    const brief1 = await (
      await fetch(`${base}/v1/app/ai/brief`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: "ripple",
          plan_sha256: draftRes.plan_preview.plan_sha256,
          candidate_sha256: draftRes.plan_preview.candidate_sha256,
          audience: "Finance",
        }),
      })
    ).json();
    assert.equal(brief1.queued, true);
    assert.equal(brief1.source, "template");

    fs.mkdirSync(path.join(queueDir, "outbox"), { recursive: true });
    // Hallucinated count (99 models) MUST be rejected by proof-grounding auditor!
    fs.writeFileSync(
      path.join(queueDir, "outbox", `${draftRes.plan_preview.plan_sha256}.json`),
      JSON.stringify({ text: "This update moves 99 models immediately." })
    );
    const briefBad = await (
      await fetch(`${base}/v1/app/ai/brief`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: "ripple",
          plan_sha256: draftRes.plan_preview.plan_sha256,
          candidate_sha256: draftRes.plan_preview.candidate_sha256,
        }),
      })
    ).json();
    assert.equal(briefBad.source, "template", "hallucinated notebook brief rejected");

    // Valid grounded brief passes auditor!
    const mCount = draftRes.plan_preview.affected_models.length;
    fs.writeFileSync(
      path.join(queueDir, "outbox", `${draftRes.plan_preview.plan_sha256}.json`),
      JSON.stringify({ text: `Finance stewards should review ${mCount} model before publishing.` })
    );
    const briefGood = await (
      await fetch(`${base}/v1/app/ai/brief`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: "ripple",
          plan_sha256: draftRes.plan_preview.plan_sha256,
          candidate_sha256: draftRes.plan_preview.candidate_sha256,
        }),
      })
    ).json();
    assert.equal(briefGood.source, "fabric_notebook");
    assert.equal(briefGood.suggested, true);
    assert.equal(briefGood.audited, true);

    // 7. Cross-origin CSRF blocked with 403
    const csrfRes = await fetch(`${base}/v1/app/missing-word`, {
      method: "POST",
      headers: { Origin: "https://evil.example", "Content-Type": "application/json" },
      body: JSON.stringify({ term: "hack" }),
    });
    assert.equal(csrfRes.status, 403);

    // 8. Graph path resolves names/synonyms/metrics/inheritance, and export emits full W3C Turtle & OWL
    const gpName = await (
      await fetch(`${base}/v1/app/graph-path`, {
        method: "POST",
        headers: { Authorization: "Bearer owner", "Content-Type": "application/json" },
        body: JSON.stringify({ from: "Customer", to: "Net Sales", max_hops: 6 }),
      })
    ).json();
    assert.equal(gpName.found, true, "graph-path resolves concept name to metric name");
    assert.ok(gpName.hops >= 1 && gpName.summary, "graph-path returns hops and plain summary");

    const ttlRes = await fetch(`${base}/v1/app/export?format=turtle`, {
      headers: { Authorization: "Bearer owner" },
    });
    assert.equal(ttlRes.status, 200);
    const ttl = await ttlRes.text();
    assert.ok(ttl.includes("a owl:Class"), "Turtle export includes classes");
    assert.ok(ttl.includes("a owl:ObjectProperty"), "Turtle export includes semantic links");
    assert.ok(ttl.includes("a ofo:Metric"), "Turtle export includes metrics");
    assert.ok(ttl.includes("a ofo:BusinessRule"), "Turtle export includes business rules");

    const owlRes = await fetch(`${base}/v1/app/export?format=owl`, {
      headers: { Authorization: "Bearer owner" },
    });
    assert.equal(owlRes.status, 200);
    const owl = await owlRes.text();
    assert.ok(owl.includes("<rdf:RDF") && owl.includes("<owl:Class") && owl.includes("<ofo:Metric"), "OWL XML export valid");
  } finally {
    server.close();
    mockUdf.server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
