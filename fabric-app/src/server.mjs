#!/usr/bin/env node
/**
 * Standalone runnable Node.js host for the Open Fabric Ontology Microsoft Fabric App.
 *
 * Serves the exact compiled React bundle (../ui/bundle/index.html) alongside all
 * /v1/app/*, /v1/ontology/*, and /v1/app/ai/* endpoints backed by a local ontology JSON
 * file (with atomic temp-rename writes + named checkpoints) or OneLake ADLS Gen2.
 */

import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createFabricAppHandlers } from "./app-handlers.mjs";
import { sha256Hex } from "./core-engine.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_UI_PATH = path.resolve(__dirname, "../../ui/bundle/index.html");

export function createLocalFileStore(filePath, initialOntology) {
  const cpPath = `${filePath}.checkpoints.json`;
  if (!fs.existsSync(filePath)) {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, JSON.stringify(initialOntology, null, 2), "utf8");
  }
  const readCp = () => (fs.existsSync(cpPath) ? JSON.parse(fs.readFileSync(cpPath, "utf8")) : []);
  const writeCp = (list) => {
    const tmp = `${cpPath}.tmp-${Date.now()}`;
    fs.writeFileSync(tmp, JSON.stringify(list.slice(-50), null, 2), "utf8");
    fs.renameSync(tmp, cpPath);
  };

  return {
    async loadState(viewer) {
      const ontology = JSON.parse(fs.readFileSync(filePath, "utf8"));
      const etag = ontology.sha256 || sha256Hex(ontology);
      const checkpoints = readCp().map(({ snapshot: _snap, ...meta }) => meta);
      return {
        ontology,
        etag,
        checkpoints,
        source: "file",
        sourcePath: filePath,
        workspace: ontology.models?.[0]?.workspaceName || "Fabric Workspace",
        allowedModelIds: viewer?.allowedModelIds || null,
      };
    },
    async saveState({ ontology, baseEtag, checkpointName, checkpointNote, creator }) {
      const current = JSON.parse(fs.readFileSync(filePath, "utf8"));
      const currentEtag = current.sha256 || sha256Hex(current);
      if (baseEtag && baseEtag !== currentEtag) {
        return { conflict: true, currentEtag };
      }
      const tmp = `${filePath}.tmp-${Date.now()}`;
      fs.writeFileSync(tmp, JSON.stringify(ontology, null, 2), "utf8");
      fs.renameSync(tmp, filePath);
      let checkpoint = null;
      if (checkpointName) {
        const list = readCp();
        checkpoint = {
          name: checkpointName,
          version: ontology.version,
          sha256: ontology.sha256,
          createdAt: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
          creator: creator || "Steward",
          description: checkpointNote || "",
        };
        list.push({ ...checkpoint, snapshot: ontology });
        writeCp(list);
      }
      return { conflict: false, etag: ontology.sha256, checkpoint };
    },
    async restoreCheckpoint({ checkpointName, baseEtag }) {
      const current = JSON.parse(fs.readFileSync(filePath, "utf8"));
      const currentEtag = current.sha256 || sha256Hex(current);
      if (baseEtag && baseEtag !== currentEtag) return { ok: false, conflict: true };
      const list = readCp();
      const hit = [...list].reverse().find((c) => c.name.toLowerCase() === String(checkpointName || "").toLowerCase());
      if (!hit || !hit.snapshot) return { ok: false, conflict: false };
      const tmp = `${filePath}.tmp-${Date.now()}`;
      fs.writeFileSync(tmp, JSON.stringify(hit.snapshot, null, 2), "utf8");
      fs.renameSync(tmp, filePath);
      return { ok: true, conflict: false, version: hit.snapshot.version, etag: hit.snapshot.sha256 };
    },
  };
}

export function startFabricAppServer(options = {}) {
  const host = options.host || process.env.HOST || "127.0.0.1";
  const port = Number(options.port ?? process.env.PORT ?? 8790);
  const uiPath = options.uiPath || DEFAULT_UI_PATH;
  const uiHtml = fs.existsSync(uiPath) ? fs.readFileSync(uiPath, "utf8") : "<!doctype html><html><body>Build ui/ first.</body></html>";

  const handler = createFabricAppHandlers({
    loadState: options.loadState,
    saveState: options.saveState,
    restoreCheckpoint: options.restoreCheckpoint,
    queryLiveFigure:
      options.queryLiveFigure ||
      (async (_viewer, metric) => ({
        value: 0,
        formatted: "0",
        model_name: metric.bindings?.[0]?.table || "Semantic Model",
        measure: metric.name,
        checked_at: new Date().toISOString(),
      })),
    uiHtmlProvider: () => uiHtml,
    fabricAiUdfUrl: options.fabricAiUdfUrl,
    fabricAiQueueDir: options.fabricAiQueueDir,
  });

  const server = http.createServer(async (req, res) => {
    try {
      const parsed = new URL(req.url || "/", `http://${req.headers.host || `${host}:${port}`}`);
      let body = null;
      if (req.method === "POST") {
        const chunks = [];
        for await (const chunk of req) chunks.push(chunk);
        const raw = Buffer.concat(chunks).toString("utf8").trim();
        body = raw ? JSON.parse(raw) : {};
      }
      const viewer = options.resolveViewer ? await options.resolveViewer(req) : null;
      const out = await handler({
        method: req.method,
        urlPath: parsed.pathname,
        query: Object.fromEntries(parsed.searchParams.entries()),
        headers: req.headers,
        body,
        viewer,
      });
      res.writeHead(out.status, out.headers || {});
      res.end(typeof out.body === "string" ? out.body : JSON.stringify(out.body));
    } catch (err) {
      res.writeHead(500, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: "internal_error", message: String(err?.message || err) }));
    }
  });

  return new Promise((resolve) => {
    server.listen(port, host, () => {
      const addr = server.address();
      resolve({ server, port: typeof addr === "object" && addr ? addr.port : port, host });
    });
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const ontFile = process.env.ONTOLOGY_FILE || path.resolve(__dirname, "../.local-ontology.v1.json");
  const store = createLocalFileStore(ontFile, {
    schemaVersion: "1.0",
    version: "v1-initial",
    sha256: "",
    models: [],
    concepts: [],
    metrics: [],
    links: [],
    rules: [],
  });
  startFabricAppServer({ ...store }).then(({ host, port }) => {
    console.log(`Open Fabric Ontology Fabric App host listening on http://${host}:${port}`);
  });
}
