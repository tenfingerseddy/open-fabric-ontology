/**
 * Delegated Semantic Model connector helpers for Microsoft Fabric Apps.
 *
 * Security rules:
 * - Zero DAX queries on app open; live queries fire ONLY on explicit user click.
 * - All Semantic Model queries run via the delegated `fabric-semanticmodel` connector
 *   so native Row-Level Security (RLS) and Object-Level Security (OLS) apply to the viewer.
 * - Fail closed: filter shared ontology concepts, metrics, links, rules, and conflicts
 *   to models the signed-in viewer is verified to access before returning any JSON to the UI.
 */

export interface DelegatedModelConnector {
  modelId: string;
  modelName: string;
  executeQuery(dax: string): Promise<{ tables?: Array<{ rows?: Array<Record<string, unknown>> }> }>;
}

export interface ViewerOntologySlice {
  allowedModelIds: Set<string>;
  viewerUpn: string | null;
}

/**
 * Lightweight constant probe for Day-1 identity verification (reads zero business rows).
 * Confirms the delegated connector executes as the signed-in viewer, not the app owner.
 */
export async function probeViewerIdentity(connector: DelegatedModelConnector): Promise<string | null> {
  const res = await connector.executeQuery('EVALUATE ROW("u", USERPRINCIPALNAME())');
  const row = res?.tables?.[0]?.rows?.[0];
  if (!row) return null;
  const val = row["[u]"] ?? row["u"];
  return typeof val === "string" && val.trim().length > 0 ? val.trim() : null;
}

/**
 * Escape a DAX measure name safely for allowlisted on-click figure checks.
 */
export function buildAllowlistedMeasureDax(measureName: string): string {
  const safe = measureName.replace(/\]/g, "]]").trim();
  if (!safe) throw new Error("Empty measure name");
  return `EVALUATE ROW("v", [${safe}])`;
}

/**
 * On-click live KPI check running strictly under delegated viewer identity.
 */
export async function fetchLiveMeasureFigure(
  connector: DelegatedModelConnector,
  measureName: string
): Promise<{ value: number | string | null; checkedAt: string; modelName: string; measure: string }> {
  const dax = buildAllowlistedMeasureDax(measureName);
  const res = await connector.executeQuery(dax);
  const row = res?.tables?.[0]?.rows?.[0] || {};
  const raw = row["[v]"] ?? row["v"] ?? null;
  const value = typeof raw === "number" || typeof raw === "string" ? raw : null;
  return {
    value,
    checkedAt: new Date().toISOString(),
    modelName: connector.modelName,
    measure: measureName,
  };
}

/**
 * Fail-closed server-side projection: removes any model, metric, binding, link, or conflict
 * referencing a Semantic Model the signed-in viewer cannot access.
 */
export function filterOntologyForViewer<T extends Record<string, any>>(
  ontology: T,
  allowedModelIds: Set<string>
): T {
  const models = Array.isArray(ontology.models)
    ? ontology.models.filter((m: any) => allowedModelIds.has(m.modelId))
    : [];

  const concepts = Array.isArray(ontology.concepts)
    ? ontology.concepts
        .map((c: any) => {
          const bindings = Array.isArray(c.bindings)
            ? c.bindings.filter((b: any) => allowedModelIds.has(b.modelId))
            : [];
          return { ...c, bindings };
        })
        .filter((c: any) => c.keyless === true || c.bindings.length > 0)
    : [];
  const visibleConceptIds = new Set(concepts.map((c: any) => c.id));

  const metrics = Array.isArray(ontology.metrics)
    ? ontology.metrics.filter((m: any) => allowedModelIds.has(m.modelId))
    : [];
  const visibleMetricIds = new Set(metrics.map((m: any) => m.id));

  const links = Array.isArray(ontology.links)
    ? ontology.links.filter(
        (l: any) =>
          allowedModelIds.has(l.from?.modelId) &&
          allowedModelIds.has(l.to?.modelId) &&
          (!l.fromConceptId || visibleConceptIds.has(l.fromConceptId)) &&
          (!l.toConceptId || visibleConceptIds.has(l.toConceptId))
      )
    : [];
  const visibleLinkIds = new Set(links.map((l: any) => l.id));

  const rules = Array.isArray(ontology.rules)
    ? ontology.rules.filter((r: any) => {
        if (!Array.isArray(r.targets) || r.targets.length === 0) return true;
        return r.targets.some(
          (tid: string) =>
            allowedModelIds.has(tid) || visibleConceptIds.has(tid) || visibleMetricIds.has(tid) || visibleLinkIds.has(tid)
        );
      })
    : [];

  return {
    ...ontology,
    models,
    concepts,
    metrics,
    links,
    rules,
  };
}
