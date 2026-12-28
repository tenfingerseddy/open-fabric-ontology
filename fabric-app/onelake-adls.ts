/**
 * Atomic ADLS Gen2 OneLake helper for Files/ontology/v1/.
 *
 * Implements:
 * - If-None-Match ETag caching (304 Not Modified on unchanged current.json)
 * - 3-step atomic staged rename (PUT temp -> PATCH append -> PATCH flush -> PUT rename with If-Match)
 * - Strict metadata-only guard rejecting raw data row arrays before any write
 */

export interface OneLakeConfig {
  workspace: string;
  lakehouse: string;
  basePath?: string; // default: Files/ontology/v1
}

export interface JsonReadResult<T> {
  notModified: boolean;
  etag: string | null;
  data: T | null;
}

export interface AtomicWriteResult {
  etag: string | null;
  conflict: boolean;
  status: number;
}

const BANNED_ROW_KEYS = new Set(["rows", "sampleRows", "rawRows", "dataRows", "records"]);

export function assertMetadataOnly(value: unknown, path = "$"): void {
  if (value === null || typeof value !== "object") return;
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      assertMetadataOnly(value[i], `${path}[${i}]`);
    }
    return;
  }
  const obj = value as Record<string, unknown>;
  for (const [k, v] of Object.entries(obj)) {
    if (BANNED_ROW_KEYS.has(k) && Array.isArray(v) && v.length > 0) {
      throw new Error(`Metadata-only guard rejected row array at ${path}.${k}`);
    }
    assertMetadataOnly(v, `${path}.${k}`);
  }
}

export function buildDfsUrl(cfg: OneLakeConfig, relativeFile: string): string {
  const base = (cfg.basePath || "Files/ontology/v1").replace(/^\/+|\/+$/g, "");
  const rel = relativeFile.replace(/^\/+/, "");
  const ws = encodeURIComponent(cfg.workspace);
  const lh = encodeURIComponent(cfg.lakehouse);
  return `https://onelake.dfs.fabric.microsoft.com/${ws}/${lh}/${base}/${rel}`;
}

export async function readOneLakeJson<T>(
  cfg: OneLakeConfig,
  relativeFile: string,
  storageBearerToken: string,
  knownEtag?: string | null
): Promise<JsonReadResult<T>> {
  const url = buildDfsUrl(cfg, relativeFile);
  const headers: Record<string, string> = {
    Authorization: `Bearer ${storageBearerToken}`,
  };
  if (knownEtag) {
    headers["If-None-Match"] = knownEtag;
  }
  const res = await fetch(url, { method: "GET", headers });
  if (res.status === 304) {
    return { notModified: true, etag: knownEtag || null, data: null };
  }
  if (!res.ok) {
    throw new Error(`OneLake read failed (${res.status}) for ${relativeFile}`);
  }
  const etag = res.headers.get("etag");
  const data = (await res.json()) as T;
  return { notModified: false, etag, data };
}

/**
 * Atomically writes a UTF-8 JSON file using staged temp upload + ADLS Gen2 rename.
 * Pass expectedEtag to enforce optimistic concurrency (returns conflict: true on HTTP 412).
 */
export async function putOneLakeAdlsJson(
  cfg: OneLakeConfig,
  relativeFile: string,
  payload: unknown,
  storageBearerToken: string,
  expectedEtag?: string | null
): Promise<AtomicWriteResult> {
  assertMetadataOnly(payload);
  const body = new TextEncoder().encode(JSON.stringify(payload, null, 2));
  const tmpFile = `${relativeFile}.tmp-${crypto.randomUUID()}`;
  const tmpUrl = buildDfsUrl(cfg, tmpFile);
  const targetUrl = buildDfsUrl(cfg, relativeFile);
  const auth = { Authorization: `Bearer ${storageBearerToken}` };

  try {
    // 1. Create unique temp file
    const createRes = await fetch(`${tmpUrl}?resource=file`, {
      method: "PUT",
      headers: { ...auth, "If-None-Match": "*", "Content-Length": "0" },
    });
    if (!createRes.ok) {
      throw new Error(`OneLake stage create failed (${createRes.status})`);
    }

    // 2. Append complete UTF-8 JSON bytes
    const appendRes = await fetch(`${tmpUrl}?action=append&position=0`, {
      method: "PATCH",
      headers: { ...auth, "Content-Type": "application/json", "Content-Length": String(body.byteLength) },
      body,
    });
    if (!appendRes.ok) {
      throw new Error(`OneLake stage append failed (${appendRes.status})`);
    }

    // 3. Flush temp file
    const flushRes = await fetch(`${tmpUrl}?action=flush&position=${body.byteLength}`, {
      method: "PATCH",
      headers: { ...auth, "Content-Length": "0" },
    });
    if (!flushRes.ok) {
      throw new Error(`OneLake stage flush failed (${flushRes.status})`);
    }

    // 4. Atomic rename onto live path with strict ETag precondition
    const base = (cfg.basePath || "Files/ontology/v1").replace(/^\/+|\/+$/g, "");
    const renameSource = `/${encodeURIComponent(cfg.workspace)}/${encodeURIComponent(cfg.lakehouse)}/${base}/${tmpFile.replace(/^\/+/, "")}`;
    const renameHeaders: Record<string, string> = {
      ...auth,
      "x-ms-rename-source": renameSource,
      "Content-Length": "0",
    };
    if (expectedEtag) {
      renameHeaders["If-Match"] = expectedEtag;
    } else {
      renameHeaders["If-None-Match"] = "*";
    }

    const renameRes = await fetch(targetUrl, {
      method: "PUT",
      headers: renameHeaders,
    });

    if (renameRes.status === 412) {
      await bestEffortDelete(tmpUrl, storageBearerToken);
      return { etag: null, conflict: true, status: 412 };
    }
    if (!renameRes.ok) {
      throw new Error(`OneLake atomic rename failed (${renameRes.status})`);
    }
    return { etag: renameRes.headers.get("etag"), conflict: false, status: renameRes.status };
  } catch (err) {
    await bestEffortDelete(tmpUrl, storageBearerToken);
    throw err;
  }
}

async function bestEffortDelete(url: string, token: string): Promise<void> {
  try {
    await fetch(url, { method: "DELETE", headers: { Authorization: `Bearer ${token}` } });
  } catch {
    // Ignore best-effort cleanup errors
  }
}
