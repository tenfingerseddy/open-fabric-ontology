/**
 * Deterministic ontology core for the Microsoft Fabric App Node.js host.
 *
 * Implements viewer-filtered snapshots, conflict detection, allowlisted draft patching,
 * deterministic plan & SHA-256 receipts, graph shortest-path traversal, sensitive-text
 * scanning, Say-it-see-it plain-English draft parsing, and proof-grounding AI brief audits.
 * Zero external dependencies; works offline and under strict CSP.
 */

import { createHash } from "node:crypto";

export function sha256Hex(input) {
  return createHash("sha256").update(typeof input === "string" ? input : JSON.stringify(input)).digest("hex");
}

export function slug(raw) {
  return String(raw || "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");
}

const BANNED_ROW_KEYS = new Set(["rows", "sampleRows", "rawRows", "dataRows", "records"]);

export function assertMetadataOnly(value, path = "$") {
  if (value === null || typeof value !== "object") return;
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) assertMetadataOnly(value[i], `${path}[${i}]`);
    return;
  }
  for (const [k, v] of Object.entries(value)) {
    if (BANNED_ROW_KEYS.has(k) && Array.isArray(v) && v.length > 0) {
      throw new Error(`Metadata-only guard rejected row array at ${path}.${k}`);
    }
    assertMetadataOnly(v, `${path}.${k}`);
  }
}

export function filterOntologyForViewer(ontology, allowedModelIds) {
  if (!allowedModelIds || allowedModelIds.size === 0) return structuredClone(ontology);
  const models = (ontology.models || []).filter((m) => allowedModelIds.has(m.modelId));
  const concepts = (ontology.concepts || [])
    .map((c) => ({
      ...c,
      bindings: (c.bindings || []).filter((b) => allowedModelIds.has(b.modelId)),
    }))
    .filter((c) => c.keyless === true || c.bindings.length > 0);
  const visibleConcepts = new Set(concepts.map((c) => c.id));
  const metrics = (ontology.metrics || []).filter((m) => {
    const bm = m.ownerModelId || m.bindings?.[0]?.modelId;
    return !bm || allowedModelIds.has(bm);
  });
  const visibleMetrics = new Set(metrics.map((m) => m.id));
  const links = (ontology.links || []).filter(
    (l) =>
      (!l.from?.modelId || allowedModelIds.has(l.from.modelId)) &&
      (!l.to?.modelId || allowedModelIds.has(l.to.modelId)) &&
      (!l.fromConceptId || visibleConcepts.has(l.fromConceptId)) &&
      (!l.toConceptId || visibleConcepts.has(l.toConceptId))
  );
  const visibleLinks = new Set(links.map((l) => l.id));
  const rules = (ontology.rules || []).filter((r) => {
    if (!Array.isArray(r.targets) || r.targets.length === 0) return true;
    return r.targets.some(
      (tid) => allowedModelIds.has(tid) || visibleConcepts.has(tid) || visibleMetrics.has(tid) || visibleLinks.has(tid)
    );
  });
  return { ...structuredClone(ontology), models, concepts, metrics, links, rules };
}

export function detectAppConflicts(ont) {
  const conflicts = [];
  const byName = new Map();
  for (const m of ont.metrics || []) {
    const key = String(m.name || "").trim().toLowerCase();
    if (!key) continue;
    if (!byName.has(key)) byName.set(key, []);
    byName.get(key).push(m);
  }
  for (const [key, list] of byName.entries()) {
    if (list.length >= 2) {
      const left = list[0];
      const right = list[1];
      const h1 = left.bindings?.[0]?.daxHash || "";
      const h2 = right.bindings?.[0]?.daxHash || "";
      if (h1 !== h2 || left.state === "conflicted" || right.state === "conflicted") {
        conflicts.push({
          id: `conflict.${slug(key)}`,
          kind: "duplicate_metric",
          title: `Two teams use the name ${left.name} for different things`,
          leftId: left.id,
          rightId: right.id,
          summary: `${left.name} is defined differently across models.`,
        });
      }
    }
  }
  for (const m of ont.metrics || []) {
    if (m.state === "conflicted" && !conflicts.some((c) => c.leftId === m.id || c.rightId === m.id)) {
      conflicts.push({
        id: `drift.${slug(m.id)}`,
        kind: "formula_drift",
        title: `${m.name} changed quietly`,
        leftId: m.id,
        rightId: m.id,
        summary: `The underlying formula for ${m.name} needs steward review.`,
      });
    }
  }
  return conflicts;
}

export function applyDraftPatches(base, patches) {
  const next = structuredClone(base);
  const now = new Date().toISOString().replace(/\.\d+Z$/, "Z");
  next.concepts = next.concepts || [];
  next.metrics = next.metrics || [];
  next.links = next.links || [];
  next.rules = next.rules || [];

  for (const p of patches || []) {
    switch (p.op) {
      case "update_concept": {
        const c = next.concepts.find((x) => x.id === p.id);
        if (!c) throw new Error(`Unknown concept '${p.id}'`);
        if (p.name !== undefined) c.name = p.name;
        if (p.namespace !== undefined) c.namespace = p.namespace || null;
        if (p.extends !== undefined) c.extends = p.extends || null;
        if (p.description !== undefined) c.description = p.description;
        if (Array.isArray(p.synonyms)) c.synonyms = [...p.synonyms];
        if (p.state !== undefined) c.state = p.state;
        if (p.locked !== undefined) c.locked = Boolean(p.locked);
        c.provenance = { ...(c.provenance || {}), source: "steward", updatedAt: now };
        break;
      }
      case "update_metric": {
        const m = next.metrics.find((x) => x.id === p.id);
        if (!m) throw new Error(`Unknown metric '${p.id}'`);
        if (p.name !== undefined) m.name = p.name;
        if (p.namespace !== undefined) m.namespace = p.namespace || null;
        if (p.description !== undefined) m.description = p.description;
        if (Array.isArray(p.synonyms)) m.synonyms = [...p.synonyms];
        if (p.state !== undefined) m.state = p.state;
        if (p.locked !== undefined) m.locked = Boolean(p.locked);
        m.provenance = { ...(m.provenance || {}), source: "steward", updatedAt: now };
        break;
      }
      case "upsert_rule": {
        const r = p.rule;
        if (!r || !r.id) throw new Error("upsert_rule requires rule.id");
        const idx = next.rules.findIndex((x) => x.id === r.id);
        const rec = {
          id: r.id,
          name: r.name || r.id,
          statement: r.statement || "",
          namespace: r.namespace || null,
          scope: r.scope || "concept",
          targets: Array.isArray(r.targets) ? r.targets : [],
          severity: r.severity || "guidance",
          state: r.state || "certified",
          locked: Boolean(r.locked),
          provenance: { source: "steward", updatedAt: now },
        };
        if (idx >= 0) next.rules[idx] = rec;
        else next.rules.push(rec);
        break;
      }
      case "delete_rule": {
        next.rules = next.rules.filter((x) => x.id !== p.id);
        break;
      }
      case "add_synonym": {
        const syn = String(p.synonym || "").trim();
        if (!syn) throw new Error("Empty synonym");
        const arr = p.target_kind === "concept" ? next.concepts : next.metrics;
        const item = arr.find((x) => x.id === p.target_id);
        if (!item) throw new Error(`Unknown ${p.target_kind} '${p.target_id}'`);
        item.synonyms = item.synonyms || [];
        if (!item.synonyms.some((s) => s.toLowerCase() === syn.toLowerCase())) {
          item.synonyms.push(syn);
        }
        item.provenance = { ...(item.provenance || {}), source: "steward", updatedAt: now };
        break;
      }
      case "resolve_conflict": {
        const w = next.metrics.find((x) => x.id === p.winner_id);
        const l = next.metrics.find((x) => x.id === p.loser_id);
        if (p.action === "make_official" && w) {
          w.state = "certified";
          if (l && l.id !== w.id) l.state = "auto";
        } else if (p.action === "keep_both" && l && p.new_name) {
          l.name = p.new_name;
          if (w) w.state = "certified";
          l.state = "certified";
        } else if (p.action === "same_thing" && w && l && l.id !== w.id) {
          w.state = "certified";
          w.synonyms = Array.from(new Set([...(w.synonyms || []), l.name, ...(l.synonyms || [])]));
          next.metrics = next.metrics.filter((x) => x.id !== l.id);
        }
        break;
      }
      case "update_link": {
        const lk = next.links.find((x) => x.id === p.id);
        if (!lk) throw new Error(`Unknown link '${p.id}'`);
        if (p.predicate !== undefined) lk.predicate = p.predicate;
        if (p.inverse_predicate !== undefined) lk.inversePredicate = p.inverse_predicate;
        if (p.description !== undefined) lk.description = p.description;
        if (p.state !== undefined) lk.state = p.state;
        lk.provenance = { ...(lk.provenance || {}), source: "steward", updatedAt: now };
        break;
      }
      default:
        throw new Error(`Unsupported patch op '${p.op}'`);
    }
  }

  assertMetadataOnly(next);
  const contentHash = sha256Hex({ ...next, sha256: "", version: "" });
  next.sha256 = contentHash;
  next.version = `v1-${now.replace(/[-:TZ]/g, "").slice(0, 14)}-${contentHash.slice(0, 8)}`;
  next.generatedAt = now;
  return next;
}

export function planOntologyChange(base, candidate) {
  const affectedIds = new Set();
  const affectedModels = new Set();
  const protectedHits = new Set();
  const changes = [];

  const indexById = (arr) => new Map((arr || []).map((x) => [x.id, x]));
  const checkCollection = (kind, oldArr, newArr) => {
    const oldMap = indexById(oldArr);
    const newMap = indexById(newArr);
    for (const [id, oldItem] of oldMap.entries()) {
      const newItem = newMap.get(id);
      if (!newItem) {
        changes.push({ kind, id, change: "removed", breaking: oldItem.state === "certified" || Boolean(oldItem.locked) });
        affectedIds.add(id);
        if (oldItem.locked) protectedHits.add(id);
      } else if (JSON.stringify({ ...oldItem, provenance: undefined }) !== JSON.stringify({ ...newItem, provenance: undefined })) {
        changes.push({ kind, id, change: "modified", breaking: false });
        affectedIds.add(id);
        if (oldItem.locked) protectedHits.add(id);
      }
    }
    for (const [id] of newMap.entries()) {
      if (!oldMap.has(id)) {
        changes.push({ kind, id, change: "added", breaking: false });
        affectedIds.add(id);
      }
    }
  };

  checkCollection("concept", base.concepts, candidate.concepts);
  checkCollection("metric", base.metrics, candidate.metrics);
  checkCollection("link", base.links, candidate.links);
  checkCollection("rule", base.rules, candidate.rules);

  // Propagate concept changes transitively across extends inheritance, connected semantic links,
  // targeting rules, and metrics bound to modified concepts' models, while never marking unrelated
  // locked sibling metrics on a model as modified when only a single metric changed.
  const modifiedConceptModels = new Set();
  const conceptIds = new Set((candidate.concepts || []).map((c) => c.id));
  let changed = true;
  while (changed) {
    changed = false;
    for (const c of candidate.concepts || []) {
      if (c.extends && affectedIds.has(c.extends) && !affectedIds.has(c.id)) {
        affectedIds.add(c.id);
        changed = true;
      }
    }
  }
  const directlyAffectedConcepts = new Set([...affectedIds].filter((id) => conceptIds.has(id)));
  for (const c of candidate.concepts || []) {
    if (directlyAffectedConcepts.has(c.id)) {
      for (const b of c.bindings || []) {
        if (b.modelId) {
          affectedModels.add(b.modelId);
          modifiedConceptModels.add(b.modelId);
        }
      }
    }
  }
  for (const l of candidate.links || []) {
    if (
      affectedIds.has(l.id) ||
      (l.fromConceptId && directlyAffectedConcepts.has(l.fromConceptId)) ||
      (l.toConceptId && directlyAffectedConcepts.has(l.toConceptId)) ||
      (l.conceptId && directlyAffectedConcepts.has(l.conceptId))
    ) {
      affectedIds.add(l.id);
      if (l.from?.modelId) affectedModels.add(l.from.modelId);
      if (l.to?.modelId) affectedModels.add(l.to.modelId);
    }
  }
  for (const r of candidate.rules || []) {
    if (Array.isArray(r.targets) && r.targets.some((tid) => affectedIds.has(tid))) {
      affectedIds.add(r.id);
    }
  }
  for (const m of candidate.metrics || []) {
    const mid = m.ownerModelId || m.bindings?.[0]?.modelId;
    if (affectedIds.has(m.id)) {
      if (mid) affectedModels.add(mid);
    } else if (mid && modifiedConceptModels.has(mid)) {
      affectedIds.add(m.id);
      affectedModels.add(mid);
    }
  }

  const breakingCount = changes.filter((c) => c.breaking).length;
  const riskScore = Math.min(100, breakingCount * 35 + protectedHits.size * 25 + changes.length * 6);
  const affectedMetricCount = (candidate.metrics || []).filter((m) => affectedIds.has(m.id)).length;
  const modelCount = affectedModels.size;
  const protCount = protectedHits.size;
  let plainSummary = `Affects ${affectedMetricCount} official metric${affectedMetricCount === 1 ? "" : "s"} in ${modelCount} model${modelCount === 1 ? "" : "s"}.`;
  if (protCount > 0) {
    plainSummary += ` ${protCount} ${protCount === 1 ? "is" : "are"} protected.`;
  }

  const planPayload = {
    breaking: breakingCount > 0,
    risk_score: riskScore,
    changes,
    affected_ids: [...affectedIds].sort(),
    affected_models: [...affectedModels].sort(),
    protected_hits: [...protectedHits].sort(),
  };
  const planSha = sha256Hex(planPayload);

  return {
    plan_sha256: planSha,
    plan: { ...planPayload, plan_sha256: planSha, summary: plainSummary },
    affected_ids: planPayload.affected_ids,
    affected_models: planPayload.affected_models,
    protected_hits: planPayload.protected_hits,
    plain_summary: plainSummary,
  };
}

export function shortestGraphPath(ont, fromQuery, toQuery, maxHops = 4) {
  const nodesById = new Map();
  const resolveNodeId = (q) => {
    const raw = String(q || "").trim();
    if (!raw) return null;
    const ql = raw.toLowerCase();
    for (const c of ont.concepts || []) {
      if (c.id.toLowerCase() === ql) return c.id;
    }
    for (const m of ont.metrics || []) {
      if (m.id.toLowerCase() === ql) return m.id;
    }
    for (const c of ont.concepts || []) {
      if (String(c.name || "").toLowerCase() === ql || (c.synonyms || []).some((s) => String(s).toLowerCase() === ql)) {
        return c.id;
      }
    }
    for (const m of ont.metrics || []) {
      if (
        String(m.name || "").toLowerCase() === ql ||
        (m.synonyms || []).some((s) => String(s).toLowerCase() === ql) ||
        (m.bindings || []).some((b) => String(b.measure || "").toLowerCase() === ql)
      ) {
        return m.id;
      }
    }
    return null;
  };

  for (const c of ont.concepts || []) {
    nodesById.set(c.id, { id: c.id, kind: "concept", name: c.name || c.id });
  }
  for (const m of ont.metrics || []) {
    nodesById.set(m.id, { id: m.id, kind: "metric", name: m.name || m.id });
  }

  const fromId = resolveNodeId(fromQuery);
  const toId = resolveNodeId(toQuery);
  if (!fromId || !toId || !nodesById.has(fromId) || !nodesById.has(toId)) {
    return { found: false, hops: 0, nodes: [], edges: [] };
  }
  if (fromId === toId) {
    return { found: true, hops: 0, nodes: [nodesById.get(fromId)], edges: [], summary: nodesById.get(fromId).name };
  }

  const adj = new Map();
  const addEdge = (a, b, edge) => {
    if (!adj.has(a)) adj.set(a, []);
    adj.get(a).push({ next: b, edge });
  };

  for (const l of ont.links || []) {
    if (!l.fromConceptId || !l.toConceptId || l.fromConceptId === l.toConceptId) continue;
    const pred = l.predicate || "relates_to";
    const inv = l.inversePredicate || "relates_to";
    const filterable = l.joinSafety === "safe_treatas";
    const fromName = nodesById.get(l.fromConceptId)?.name || l.fromConceptId;
    const toName = nodesById.get(l.toConceptId)?.name || l.toConceptId;
    addEdge(l.fromConceptId, l.toConceptId, {
      from: l.fromConceptId,
      to: l.toConceptId,
      predicate: pred,
      inverse_predicate: inv,
      can_filter_cross_model: filterable,
      description: l.description || `${fromName} ${pred} ${toName}`,
    });
    addEdge(l.toConceptId, l.fromConceptId, {
      from: l.toConceptId,
      to: l.fromConceptId,
      predicate: inv,
      inverse_predicate: pred,
      can_filter_cross_model: filterable,
      description: l.description || `${toName} ${inv} ${fromName}`,
    });
  }

  // Entity inheritance edges (extends)
  for (const c of ont.concepts || []) {
    if (c.extends && nodesById.has(c.extends) && c.extends !== c.id) {
      const parentName = nodesById.get(c.extends).name;
      addEdge(c.id, c.extends, {
        from: c.id,
        to: c.extends,
        predicate: "inherits_from",
        inverse_predicate: "subtypes",
        can_filter_cross_model: false,
        description: `${c.name} inherits from ${parentName}`,
      });
      addEdge(c.extends, c.id, {
        from: c.extends,
        to: c.id,
        predicate: "subtypes",
        inverse_predicate: "inherits_from",
        can_filter_cross_model: false,
        description: `${parentName} is specialized by ${c.name}`,
      });
    }
  }

  // Metric-to-concept attachment edges (preferring matching table or active fact table in same model)
  const factOutCount = new Map();
  for (const l of ont.links || []) {
    if (l.fromConceptId) factOutCount.set(l.fromConceptId, (factOutCount.get(l.fromConceptId) || 0) + 1);
  }
  const conceptsByModel = new Map();
  for (const c of ont.concepts || []) {
    for (const b of c.bindings || []) {
      if (!b.modelId) continue;
      if (!conceptsByModel.has(b.modelId)) conceptsByModel.set(b.modelId, []);
      conceptsByModel.get(b.modelId).push({ concept: c, table: String(b.table || "").toLowerCase() });
    }
  }
  for (const m of ont.metrics || []) {
    const binding = (m.bindings || []).find((b) => b.role === "canonical") || m.bindings?.[0];
    const mid = m.ownerModelId || binding?.modelId;
    if (!mid || !conceptsByModel.has(mid)) continue;
    const candidates = conceptsByModel.get(mid);
    const bt = String(binding?.table || "").toLowerCase();
    const matched =
      candidates.find((x) => bt && x.table === bt)?.concept ||
      [...candidates].sort((a, b) => (factOutCount.get(b.concept.id) || 0) - (factOutCount.get(a.concept.id) || 0))[0]?.concept;
    if (matched) {
      addEdge(m.id, matched.id, {
        from: m.id,
        to: matched.id,
        predicate: "measures",
        inverse_predicate: "measured_by",
        can_filter_cross_model: false,
        description: `${m.name} measures ${matched.name}`,
      });
      addEdge(matched.id, m.id, {
        from: matched.id,
        to: m.id,
        predicate: "measured_by",
        inverse_predicate: "measures",
        can_filter_cross_model: false,
        description: `${matched.name} is measured by ${m.name}`,
      });
    }
  }

  const queue = [[fromId, []]];
  const visited = new Set([fromId]);
  while (queue.length > 0) {
    const [curr, path] = queue.shift();
    if (curr === toId) {
      const nodeIds = [fromId, ...path.map((e) => e.to)];
      const summary = path
        .map((e) => `${nodesById.get(e.from)?.name || e.from} ${e.predicate.replace(/_/g, " ")} ${nodesById.get(e.to)?.name || e.to}`)
        .join(", ");
      return {
        found: true,
        hops: path.length,
        nodes: nodeIds.map((id) => nodesById.get(id) || { id, kind: "concept", name: id }),
        edges: path,
        summary,
      };
    }
    if (path.length >= maxHops) continue;
    for (const { next, edge } of adj.get(curr) || []) {
      if (!visited.has(next)) {
        visited.add(next);
        queue.push([next, [...path, edge]]);
      }
    }
  }
  return { found: false, hops: 0, nodes: [], edges: [] };
}

function ttlId(raw) {
  const s = String(raw || "item").replace(/[^A-Za-z0-9_]/g, "_");
  return /^[A-Za-z_]/.test(s) ? s : `n_${s}`;
}

function ttlEsc(raw) {
  return String(raw || "")
    .replace(/\\/g, "\\\\")
    .replace(/"/g, '\\"')
    .replace(/\r?\n/g, "\\n");
}

function xmlEsc(raw) {
  return String(raw || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function exportRdfTurtle(ont) {
  const lines = [
    "@prefix owl: <http://www.w3.org/2002/07/owl#> .",
    "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .",
    "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .",
    "@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .",
    "@prefix ofo: <https://open-fabric-ontology.org/ns#> .",
    "",
    `ofo:ontology a owl:Ontology ; rdfs:label "${ttlEsc(ont.version || "v1")}" .`,
  ];
  for (const ns of ont.namespaces || []) {
    lines.push(`ofo:ns_${ttlId(ns.id || ns.prefix)} a ofo:Namespace ; rdfs:label "${ttlEsc(ns.name || ns.prefix || ns.id)}" .`);
  }
  for (const sp of ont.sharedProperties || []) {
    lines.push(`ofo:sp_${ttlId(sp.id || sp.name)} a owl:DatatypeProperty ; rdfs:label "${ttlEsc(sp.name || sp.id)}" ; ofo:dataType "${ttlEsc(sp.dataType || "String")}" .`);
  }
  for (const c of ont.concepts || []) {
    const cid = ttlId(c.id);
    const parts = [`a owl:Class`, `rdfs:label "${ttlEsc(c.name || c.id)}"`];
    if (c.description) parts.push(`rdfs:comment "${ttlEsc(c.description)}"`);
    if (c.extends) parts.push(`rdfs:subClassOf ofo:${ttlId(c.extends)}`);
    if (c.keyless) parts.push(`ofo:keyless true`);
    if (c.namespace) parts.push(`ofo:namespace "${ttlEsc(c.namespace)}"`);
    for (const syn of c.synonyms || []) parts.push(`ofo:synonym "${ttlEsc(syn)}"`);
    lines.push(`ofo:${cid} ${parts.join(" ; ")} .`);
    for (const prop of c.properties || []) {
      lines.push(
        `ofo:${cid}_${ttlId(prop.name)} a owl:DatatypeProperty ; rdfs:domain ofo:${cid} ; rdfs:label "${ttlEsc(prop.name)}" ; ofo:dataType "${ttlEsc(prop.dataType || "String")}" .`
      );
    }
  }
  for (const l of ont.links || []) {
    const lid = ttlId(l.id);
    const parts = [`a owl:ObjectProperty`, `rdfs:label "${ttlEsc(l.predicate || "relates_to")}"`];
    if (l.inversePredicate) parts.push(`ofo:inversePredicate "${ttlEsc(l.inversePredicate)}"`);
    if (l.fromConceptId) parts.push(`rdfs:domain ofo:${ttlId(l.fromConceptId)}`);
    if (l.toConceptId) parts.push(`rdfs:range ofo:${ttlId(l.toConceptId)}`);
    if (l.scope) parts.push(`ofo:scope "${ttlEsc(l.scope)}"`);
    if (l.description) parts.push(`rdfs:comment "${ttlEsc(l.description)}"`);
    lines.push(`ofo:${lid} ${parts.join(" ; ")} .`);
  }
  for (const m of ont.metrics || []) {
    const mid = ttlId(m.id);
    const parts = [`a ofo:Metric`, `rdfs:label "${ttlEsc(m.name || m.id)}"`, `ofo:state "${ttlEsc(m.state || "auto")}"`];
    if (m.description) parts.push(`rdfs:comment "${ttlEsc(m.description)}"`);
    const bind = (m.bindings || []).find((b) => b.role === "canonical") || m.bindings?.[0];
    if (bind?.measure) parts.push(`ofo:canonicalMeasure "${ttlEsc(bind.measure)}"`);
    lines.push(`ofo:${mid} ${parts.join(" ; ")} .`);
  }
  for (const r of ont.rules || []) {
    const rid = ttlId(r.id);
    const parts = [
      `a ofo:BusinessRule`,
      `rdfs:label "${ttlEsc(r.name || r.id)}"`,
      `ofo:severity "${ttlEsc(r.severity || "guidance")}"`,
      `rdfs:comment "${ttlEsc(r.statement || "")}"`,
    ];
    for (const tid of r.targets || []) parts.push(`ofo:appliesTo ofo:${ttlId(tid)}`);
    lines.push(`ofo:${rid} ${parts.join(" ; ")} .`);
  }
  return `${lines.join("\n")}\n`;
}

export function exportRdfOwl(ont) {
  const lines = [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#" xmlns:owl="http://www.w3.org/2002/07/owl#" xmlns:ofo="https://open-fabric-ontology.org/ns#">',
    `  <owl:Ontology rdf:about="https://open-fabric-ontology.org/ns#ontology"><rdfs:label>${xmlEsc(ont.version || "v1")}</rdfs:label></owl:Ontology>`,
  ];
  for (const c of ont.concepts || []) {
    const cid = ttlId(c.id);
    lines.push(`  <owl:Class rdf:about="https://open-fabric-ontology.org/ns#${cid}">`);
    lines.push(`    <rdfs:label>${xmlEsc(c.name || c.id)}</rdfs:label>`);
    if (c.description) lines.push(`    <rdfs:comment>${xmlEsc(c.description)}</rdfs:comment>`);
    if (c.extends) lines.push(`    <rdfs:subClassOf rdf:resource="https://open-fabric-ontology.org/ns#${ttlId(c.extends)}"/>`);
    lines.push("  </owl:Class>");
  }
  for (const l of ont.links || []) {
    const lid = ttlId(l.id);
    lines.push(`  <owl:ObjectProperty rdf:about="https://open-fabric-ontology.org/ns#${lid}">`);
    lines.push(`    <rdfs:label>${xmlEsc(l.predicate || "relates_to")}</rdfs:label>`);
    if (l.fromConceptId) lines.push(`    <rdfs:domain rdf:resource="https://open-fabric-ontology.org/ns#${ttlId(l.fromConceptId)}"/>`);
    if (l.toConceptId) lines.push(`    <rdfs:range rdf:resource="https://open-fabric-ontology.org/ns#${ttlId(l.toConceptId)}"/>`);
    lines.push("  </owl:ObjectProperty>");
  }
  for (const m of ont.metrics || []) {
    lines.push(`  <ofo:Metric rdf:about="https://open-fabric-ontology.org/ns#${ttlId(m.id)}"><rdfs:label>${xmlEsc(m.name || m.id)}</rdfs:label></ofo:Metric>`);
  }
  for (const r of ont.rules || []) {
    lines.push(`  <ofo:BusinessRule rdf:about="https://open-fabric-ontology.org/ns#${ttlId(r.id)}"><rdfs:label>${xmlEsc(r.name || r.id)}</rdfs:label><rdfs:comment>${xmlEsc(r.statement || "")}</rdfs:comment></ofo:BusinessRule>`);
  }
  lines.push("</rdf:RDF>");
  return `${lines.join("\n")}\n`;
}

export function scanSensitiveText(texts) {
  const findings = [];
  const rules = [
    { kind: "email", re: /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g, suggestion: "Remove personal email address before saving to shared OneLake." },
    { kind: "phone", re: /\b(?:\+?\d{1,3}[-.\s]?)?(?:\(?\d{2,4}\)?[-.\s]?)\d{3,4}[-.\s]?\d{3,4}\b/g, suggestion: "Remove phone number before saving to shared OneLake." },
    { kind: "tax_or_id", re: /\b\d{3}[-\s]?\d{3}[-\s]?\d{3}\b/g, suggestion: "Remove personal tax or ID number before saving." },
    { kind: "secret_token", re: /\b(?:eyJ[A-Za-z0-9_-]{12,}|sk-[A-Za-z0-9_-]{12,}|Bearer\s+[A-Za-z0-9._-]{16,})\b/g, suggestion: "Remove credential or bearer token immediately." },
  ];
  for (const item of texts || []) {
    const label = String(item.label || "Text");
    const text = String(item.text || "");
    for (const r of rules) {
      const matches = text.match(r.re);
      if (matches) {
        for (const snippet of matches) {
          findings.push({ label, kind: r.kind, snippet, suggestion: r.suggestion });
        }
      }
    }
  }
  return findings;
}

export function auditGroundedAiText(text, expectedCounts) {
  const raw = String(text || "").trim();
  if (!raw) return { passed: false, reasons: ["empty brief"] };
  if (raw.includes("```") || /\b(RDF|OWL|AST|DAG)\b/.test(raw)) {
    return { passed: false, reasons: ["contains disallowed code fence or jargon"] };
  }
  const reasons = [];
  const checkCount = (re, key) => {
    if (expectedCounts[key] === undefined) return;
    for (const m of raw.matchAll(re)) {
      const got = Number.parseInt(m[1], 10);
      if (!Number.isNaN(got) && got !== expectedCounts[key]) {
        reasons.push(`cited ${got} ${key} but plan has ${expectedCounts[key]}`);
      }
    }
  };
  checkCount(/\b(\d+)\s+(?:official\s+)?metrics?\b/gi, "metrics");
  checkCount(/\b(\d+)\s+(?:semantic\s+)?models?\b/gi, "models");
  checkCount(/\b(\d+)\s+(?:item(?:s)?\s+(?:is|are)\s+)?protected\b/gi, "protected");
  return { passed: reasons.length === 0, reasons };
}

export function parsePlainEnglishDraft(ont, prompt, targetId) {
  const text = String(prompt || "").trim();
  const patches = [];
  const unmatched = [];
  if (!text) return { summary: "Enter a plain-English change to preview.", patches, unmatched };

  const concepts = ont.concepts || [];
  const metrics = ont.metrics || [];
  const findConcept = (name) =>
    concepts.find((c) => c.name.toLowerCase() === name.toLowerCase() || c.id === name);
  const findMetric = (name) =>
    metrics.find((m) => m.name.toLowerCase() === name.toLowerCase() || m.id === name);

  // Pattern 1: "Add <word> as another name/synonym for <Target>"
  const synMatch = /add\s+["']?([^"']+?)["']?\s+as\s+(?:another\s+name|a\s+synonym|synonym)\s+for\s+["']?([^"'.]+)["']?/i.exec(text);
  if (synMatch) {
    const syn = synMatch[1].trim();
    const tgtName = synMatch[2].trim();
    const mc = findMetric(tgtName);
    const cc = findConcept(tgtName);
    if (mc) {
      patches.push({ op: "add_synonym", target_kind: "metric", target_id: mc.id, synonym: syn });
    } else if (cc) {
      patches.push({ op: "add_synonym", target_kind: "concept", target_id: cc.id, synonym: syn });
    } else {
      unmatched.push(tgtName);
    }
  }

  // Pattern 2: "<Child> is a type of <Parent> where <Field> is <op> <Val>"
  const inheritMatch = /^(.+?)\s+is\s+a\s+type\s+of\s+([A-Za-z0-9 _-]+?)(?:\s+where\s+(.+?)\s+is\s+(at least|more than|at most|less than)\s+([^.;]+))?(?:[.;]|$)/i.exec(text);
  if (inheritMatch) {
    const childName = inheritMatch[1].trim();
    const parentName = inheritMatch[2].trim();
    const child = (targetId && concepts.find((c) => c.id === targetId)) || findConcept(childName);
    const parent = findConcept(parentName);
    if (child && parent) {
      patches.push({ op: "update_concept", id: child.id, extends: parent.id });
    } else {
      if (!child) unmatched.push(childName);
      if (!parent) unmatched.push(parentName);
    }
    if (child && inheritMatch[3] && inheritMatch[4] && inheritMatch[5]) {
      const field = inheritMatch[3].trim();
      const op = inheritMatch[4].trim().toLowerCase();
      const val = inheritMatch[5].trim();
      patches.push({
        op: "upsert_rule",
        rule: {
          id: `rule.${slug(child.name)}_${slug(field)}`,
          name: `${child.name} ${field} rule`,
          statement: `${field} is ${op} ${val}.`,
          namespace: child.namespace || null,
          scope: "concept",
          targets: [child.id],
          severity: "must",
          state: "certified",
        },
      });
    }
  }

  // Pattern 3: "Exclude <clause>"
  const exclMatch = /\bexclude\s+([^.;]+)/i.exec(text);
  if (exclMatch) {
    const clause = exclMatch[1].trim();
    const target = (targetId && (concepts.find((c) => c.id === targetId) || metrics.find((m) => m.id === targetId))) || concepts[0];
    if (target) {
      patches.push({
        op: "upsert_rule",
        rule: {
          id: `rule.${slug(target.name)}_exclude_${slug(clause).slice(0, 24)}`,
          name: `Exclude ${clause}`,
          statement: `Exclude ${clause}.`,
          namespace: target.namespace || null,
          scope: concepts.some((c) => c.id === target.id) ? "concept" : "metric",
          targets: [target.id],
          severity: "must",
          state: "certified",
        },
      });
    }
  }

  const summary =
    patches.length > 0
      ? `Proposed ${patches.length} change${patches.length === 1 ? "" : "s"} grounded to existing items.`
      : "Could not match that wording to an existing term or metric yet.";
  return { summary, patches, unmatched };
}
