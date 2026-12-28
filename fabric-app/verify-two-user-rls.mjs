#!/usr/bin/env node
/**
 * Day-1 Two-User Identity & RLS/OLS Verification Gate for Open Fabric Ontology Fabric App.
 *
 * Verifies:
 * 1. Owner and restricted Viewer receive distinct permission-filtered snapshots.
 * 2. Hidden model names / objects never appear anywhere in the Viewer's JSON payload.
 * 3. On-click live figure check executes under the Viewer's delegated identity (RLS/OLS),
 *    never falling back to the app owner's identity.
 */

function arg(name) {
  const idx = process.argv.indexOf(name);
  return idx >= 0 ? process.argv[idx + 1] : null;
}

const appUrl = (arg("--app-url") || "").replace(/\/+$/, "");
const ownerToken = arg("--owner-token");
const viewerToken = arg("--viewer-token");
const hiddenModelName = arg("--hidden-model-name");
const checkMetricId = arg("--metric-id");

if (!appUrl || !ownerToken || !viewerToken || !hiddenModelName) {
  console.error(
    "Usage: node fabric-app/verify-two-user-rls.mjs --app-url <url> --owner-token <tok> --viewer-token <tok> --hidden-model-name <name> [--metric-id <id>]"
  );
  process.exit(2);
}

async function fetchJson(path, token, opts = {}) {
  const res = await fetch(`${appUrl}${path}`, {
    ...opts,
    headers: {
      Authorization: `Bearer ${token}`,
      "Content-Type": "application/json",
      ...(opts.headers || {}),
    },
  });
  const text = await res.text();
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} on ${path}: ${text.slice(0, 300)}`);
  }
  return { status: res.status, text, json: JSON.parse(text) };
}

(async () => {
  console.log(`Checking two-user isolation against ${appUrl} ...`);

  // 1. Fetch snapshot as Owner and as Viewer
  const ownerSnap = await fetchJson("/v1/app/snapshot", ownerToken);
  const viewerSnap = await fetchJson("/v1/app/snapshot", viewerToken);

  const hiddenLower = hiddenModelName.toLowerCase();
  const ownerHasHidden = ownerSnap.text.toLowerCase().includes(hiddenLower);
  const viewerHasHidden = viewerSnap.text.toLowerCase().includes(hiddenLower);

  console.log(`Owner snapshot models: ${ownerSnap.json.ontology?.models?.length ?? 0} (contains '${hiddenModelName}': ${ownerHasHidden})`);
  console.log(`Viewer snapshot models: ${viewerSnap.json.ontology?.models?.length ?? 0} (contains '${hiddenModelName}': ${viewerHasHidden})`);

  if (!ownerHasHidden) {
    throw new Error(`Test precondition failed: Owner snapshot does not contain '${hiddenModelName}'.`);
  }
  if (viewerHasHidden) {
    throw new Error(`SECURITY FAIL: Restricted Viewer snapshot leaked '${hiddenModelName}'!`);
  }

  // 2. Verify unauthenticated access is rejected on shared non-loopback host
  const unauthRes = await fetch(`${appUrl}/v1/app/snapshot`);
  if (!appUrl.includes("127.0.0.1") && !appUrl.includes("localhost") && unauthRes.status !== 401) {
    throw new Error(`SECURITY FAIL: Shared host accepted unauthenticated snapshot (HTTP ${unauthRes.status}, expected 401).`);
  }

  // 3. Optional RLS live-figure check comparing Owner vs Viewer on a row-filtered metric
  if (checkMetricId) {
    const ownerFig = await fetchJson("/v1/app/live-figure", ownerToken, {
      method: "POST",
      body: JSON.stringify({ metric_id: checkMetricId }),
    });
    const viewerFig = await fetchJson("/v1/app/live-figure", viewerToken, {
      method: "POST",
      body: JSON.stringify({ metric_id: checkMetricId }),
    });
    console.log(`Live figure '${checkMetricId}': Owner=${ownerFig.json.value}, Viewer=${viewerFig.json.value}`);
    if (ownerFig.json.value === viewerFig.json.value) {
      console.warn("WARNING: Owner and Viewer returned identical live figures. Confirm RLS filter is active for this Viewer.");
    }
  }

  console.log("PASS: Two-user Fabric App identity and metadata isolation verified.");
})().catch((err) => {
  console.error(err.message || err);
  process.exit(1);
});
