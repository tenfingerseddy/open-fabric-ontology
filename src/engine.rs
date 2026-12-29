//! Core 4-tool live business-user engine: `discover`, `peek`, `query`, `explain`.

use crate::auth::sha256_hex;
use crate::cache::LocalCache;
use crate::dax::{
    build_filter_expr, build_structured_dax, check_reachability, detect_kpi_conflicts,
    discover_parent_chains, discover_shared_keys, quote_dax_str, quote_table, split_table_column,
    validate_readonly_dax, FilterSpec,
};
use crate::fabric::{FabricClient, ModelSchema};
use crate::onelake::{self, OntologySource, RemoteOntologyRead};
use crate::ontology::{self, MetricSafety, VirtualOntology};
use crate::vector;
use anyhow::{anyhow, bail, Result};
use futures::future::join_all;
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CrossModelFilter {
    pub from_model: String,
    #[serde(default)]
    pub table: String,
    #[serde(default)]
    pub key_column: String,
    #[serde(default)]
    pub target_column: String,
    #[serde(default)]
    pub filters: Vec<FilterSpec>,
    #[serde(default)]
    pub parent_column: Option<String>,
    #[serde(default)]
    pub start_id: Option<String>,
    #[serde(default = "default_max_hops")]
    pub max_hops: usize,
}

fn default_max_hops() -> usize {
    4
}

fn deserialize_string_or_vec<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Null => Ok(Vec::new()),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![s])
            }
        }
        Value::Array(arr) => Ok(arr
            .into_iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect()),
        other => Err(serde::de::Error::custom(format!(
            "expected string or array of strings, got {other}"
        ))),
    }
}

pub fn deserialize_filters_or_one<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<FilterSpec>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    parse_filters_value(val).map_err(serde::de::Error::custom)
}

/// Accept a JSON array of `FilterSpec`, a single `FilterSpec` object, or `null` so LLM tool calls
/// passing `"filters": {"column": ..., "values": ...}` succeed on Turn 1 without a retry.
pub fn parse_filters_value(val: Value) -> Result<Vec<FilterSpec>> {
    match val {
        Value::Null => Ok(Vec::new()),
        Value::Array(_) => Ok(serde_json::from_value(val)?),
        Value::Object(_) => Ok(vec![serde_json::from_value(val)?]),
        other => bail!("expected filter object or array of filters, got {other}"),
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SingleQuerySpec {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub dax: Option<String>,
    #[serde(default, alias = "measure", deserialize_with = "deserialize_string_or_vec")]
    pub measures: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub group_by: Vec<String>,
    #[serde(default, alias = "filter", deserialize_with = "deserialize_filters_or_one")]
    pub filters: Vec<FilterSpec>,
    #[serde(default)]
    pub cross_model_filter: Option<CrossModelFilter>,
    #[serde(default)]
    pub top: Option<usize>,
    #[serde(default)]
    pub sort_by: Option<String>,
    #[serde(default = "default_true")]
    pub descending: bool,
    #[serde(default = "default_max_rows")]
    pub max_rows: usize,
}

fn default_true() -> bool {
    true
}
fn default_max_rows() -> usize {
    500
}

#[derive(Clone, Debug)]
struct CachedOntologyEntry {
    ontology: VirtualOntology,
    mtime: Option<SystemTime>,
    etag: Option<String>,
    version: String,
    checked_at: Instant,
}

/// Typed error returned by App & Exact-Draft APIs so `src/http.rs` maps exact HTTP status codes
/// (`400`, `404`, `409`, `412`, `423`, `500`) without fragile string matching.
#[derive(Clone, Debug)]
pub enum AppApiError {
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    PreconditionFailed {
        message: String,
        current_etag: String,
    },
    Locked {
        message: String,
        locked_items: Vec<String>,
    },
    Internal(String),
}

#[derive(Clone, Debug, Deserialize)]
pub struct PublishDraftRequest {
    pub base_etag: String,
    pub candidate_sha256: String,
    pub plan_sha256: String,
    #[serde(default)]
    pub checkpoint_name: Option<String>,
    #[serde(default, alias = "description", alias = "note")]
    pub checkpoint_note: Option<String>,
    #[serde(default)]
    pub creator: Option<String>,
    #[serde(default)]
    pub force_locked: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FabricLocalAiConfig {
    pub udf_url: Option<String>,
    pub queue_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct AiBriefRequest {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub plan_sha256: Option<String>,
    #[serde(default)]
    pub candidate_sha256: Option<String>,
    #[serde(default)]
    pub left_id: Option<String>,
    #[serde(default)]
    pub right_id: Option<String>,
    #[serde(default)]
    pub audience: Option<String>,
}

#[derive(Clone, Debug)]
struct StagedDraftCandidate {
    #[allow(dead_code)]
    candidate_sha256: String,
    base_etag: String,
    plan_sha256: String,
    candidate_ontology: VirtualOntology,
    plan: Value,
    created_at: Instant,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalCheckpointRecord {
    meta: onelake::CheckpointMeta,
    ontology: VirtualOntology,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalCheckpointStore {
    checkpoints: Vec<LocalCheckpointRecord>,
}

const MAX_STAGED_DRAFTS: usize = 64;
const MAX_LOCAL_CHECKPOINTS: usize = 50;
static LOCAL_WRITE_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkippedModel {
    pub workspace: String,
    pub model: String,
    pub error: String,
}

type OntologyCache =
    Arc<tokio::sync::RwLock<std::collections::HashMap<String, CachedOntologyEntry>>>;
type SpotlightCacheKey = (String, String, String, u64);
type SpotlightCache = Arc<tokio::sync::RwLock<std::collections::HashMap<SpotlightCacheKey, Arc<vector::CompiledSpotlight>>>>;
type SkippedModelsCache = Arc<tokio::sync::RwLock<std::collections::HashMap<String, Vec<SkippedModel>>>>;
type StagedDraftStore =
    Arc<std::sync::Mutex<std::collections::HashMap<String, StagedDraftCandidate>>>;
type MissingWordStore = Arc<std::sync::Mutex<std::collections::HashMap<String, u32>>>;
type MemCheckpointStore = Arc<tokio::sync::RwLock<Vec<LocalCheckpointRecord>>>;
type AppScopeCache = Arc<tokio::sync::RwLock<Option<(String, Instant)>>>;

#[derive(Clone)]
pub struct RouterEngine {
    fabric: FabricClient,
    cache: Arc<LocalCache>,
    workspace_filter: Option<String>,
    ontology_source: Option<OntologySource>,
    ontology_state: OntologyCache,
    spotlight_cache: SpotlightCache,
    last_skipped: SkippedModelsCache,
    staged_drafts: StagedDraftStore,
    missing_words: MissingWordStore,
    mem_checkpoints: MemCheckpointStore,
    app_scope_cache: AppScopeCache,
    fabric_local_ai: FabricLocalAiConfig,
}

impl RouterEngine {
    pub fn new(
        fabric: FabricClient,
        cache: Arc<LocalCache>,
        workspace_filter: Option<String>,
    ) -> Self {
        Self {
            fabric,
            cache,
            workspace_filter,
            ontology_source: None,
            ontology_state: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
            spotlight_cache: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
            last_skipped: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
            staged_drafts: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            missing_words: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            mem_checkpoints: Arc::new(tokio::sync::RwLock::new(Vec::new())),
            app_scope_cache: Arc::new(tokio::sync::RwLock::new(None)),
            fabric_local_ai: FabricLocalAiConfig::default(),
        }
    }

    pub fn with_ontology_path(mut self, path: Option<PathBuf>) -> Self {
        self.ontology_source = path.map(OntologySource::LocalFile);
        self
    }

    pub fn with_ontology_source(mut self, source: Option<OntologySource>) -> Self {
        self.ontology_source = source;
        self
    }

    pub fn with_fabric_local_ai(mut self, cfg: FabricLocalAiConfig) -> Self {
        self.fabric_local_ai = cfg;
        self
    }

    /// Derive a lightweight per-request engine sharing the warm HTTP/2 pool, SQLite cache,
    /// hot-reloading ontology state, and user-keyed compiled Vector Spotlight cache,
    /// strictly scoped to the caller's delegated OBO Bearer token.
    pub fn with_bearer_token(&self, bearer: &str) -> Self {
        Self {
            fabric: self.fabric.with_bearer_token(bearer),
            cache: self.cache.clone(),
            workspace_filter: self.workspace_filter.clone(),
            ontology_source: self.ontology_source.clone(),
            ontology_state: self.ontology_state.clone(),
            spotlight_cache: self.spotlight_cache.clone(),
            last_skipped: self.last_skipped.clone(),
            staged_drafts: self.staged_drafts.clone(),
            missing_words: self.missing_words.clone(),
            mem_checkpoints: self.mem_checkpoints.clone(),
            app_scope_cache: Arc::new(tokio::sync::RwLock::new(None)),
            fabric_local_ai: self.fabric_local_ai.clone(),
        }
    }

    /// Return a cached pre-compiled `CompiledSpotlight` for `(user_hash, model_id, refresh_gen, overlay_fp)`
    /// so repeated `discover(query)` calls execute pure integer dot products with zero re-tokenization
    /// and strict per-user metadata isolation.
    async fn get_compiled_spotlight(
        &self,
        user_hash: &str,
        schema: &ModelSchema,
        ont: Option<&VirtualOntology>,
        overlay_fp: u64,
    ) -> Arc<vector::CompiledSpotlight> {
        let key = (
            user_hash.to_string(),
            schema.model_id.clone(),
            schema.refresh_gen.clone(),
            overlay_fp,
        );
        if let Some(hit) = self.spotlight_cache.read().await.get(&key) {
            return hit.clone();
        }
        let compiled = Arc::new(vector::CompiledSpotlight::compile(schema, ont));
        let mut guard = self.spotlight_cache.write().await;
        if guard.len() >= 512 {
            guard.clear();
        }
        guard.insert(key, compiled.clone());
        compiled
    }

    async fn ontology_scope_key(&self) -> Result<String> {
        if self.ontology_source.is_some() {
            Ok("shared".to_string())
        } else {
            self.fabric.auth().user_hash().await
        }
    }

    async fn cached_ontology(&self) -> Option<VirtualOntology> {
        if self.ontology_source.is_some() {
            return self.current_ontology(false).await.ok();
        }
        let scope = self.fabric.auth().user_hash().await.ok()?;
        self.ontology_state
            .read()
            .await
            .get(&scope)
            .map(|e| e.ontology.clone())
    }

    /// Load or hot-reload the Virtual Ontology overlay (local file, shared OneLake `Files/ontology/v1/`,
    /// single OneLake/HTTPS JSON with `ETag` 304 caching, or auto-drafted per OBO user),
    /// keeping SQLite FTS5 `ontology_fts` in sync for < 2 ms search.
    pub async fn current_ontology(&self, refresh: bool) -> Result<VirtualOntology> {
        if let Some(source) = &self.ontology_source {
            match source {
                OntologySource::LocalFile(path) => {
                    let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
                    if !refresh {
                        let guard = self.ontology_state.read().await;
                        if let Some(entry) = guard.get("shared") {
                            if entry.mtime == mtime {
                                return Ok(entry.ontology.clone());
                            }
                        }
                    }
                    let ont = ontology::load_ontology_file(path)?;
                    self.cache.index_ontology_scoped("shared", &ont)?;
                    self.ontology_state.write().await.insert(
                        "shared".to_string(),
                        CachedOntologyEntry {
                            version: ont.version.clone(),
                            ontology: ont.clone(),
                            mtime,
                            etag: None,
                            checked_at: Instant::now(),
                        },
                    );
                    return Ok(ont);
                }
                OntologySource::OneLakeBase { base_url } => {
                    let cached = self.ontology_state.read().await.get("shared").cloned();
                    if !refresh {
                        if let Some(ref entry) = cached {
                            if entry.checked_at.elapsed().as_secs() < 15 {
                                return Ok(entry.ontology.clone());
                            }
                        }
                    }
                    let res = onelake::read_onelake_v1(
                        self.fabric.http(),
                        self.fabric.auth(),
                        base_url,
                        cached.as_ref().and_then(|e| e.etag.as_deref()),
                        cached.as_ref().map(|e| e.version.as_str()),
                    )
                    .await?;
                    match res {
                        Some(RemoteOntologyRead::NotModified { etag }) => {
                            if let Some(mut entry) = cached {
                                entry.checked_at = Instant::now();
                                if etag.is_some() {
                                    entry.etag = etag;
                                }
                                let ont = entry.ontology.clone();
                                self.ontology_state
                                    .write()
                                    .await
                                    .insert("shared".to_string(), entry);
                                return Ok(ont);
                            }
                            bail!("OneLake returned 304 Not Modified without a cached ontology");
                        }
                        Some(RemoteOntologyRead::Loaded {
                            ontology: ont_box,
                            etag,
                            version,
                        }) => {
                            let ont = *ont_box;
                            self.cache.index_ontology_scoped("shared", &ont)?;
                            self.ontology_state.write().await.insert(
                                "shared".to_string(),
                                CachedOntologyEntry {
                                    ontology: ont.clone(),
                                    mtime: None,
                                    etag,
                                    version,
                                    checked_at: Instant::now(),
                                },
                            );
                            return Ok(ont);
                        }
                        None => {
                            bail!(
                                "No shared ontology published yet at '{base_url}/current.json'. Run `discover --publish-ontology <onelake://...>` first."
                            );
                        }
                    }
                }
                OntologySource::OneLakeFile { url } | OntologySource::HttpJson { url } => {
                    let attach_storage = matches!(source, OntologySource::OneLakeFile { .. });
                    let cached = self.ontology_state.read().await.get("shared").cloned();
                    if !refresh {
                        if let Some(ref entry) = cached {
                            if entry.checked_at.elapsed().as_secs() < 15 {
                                return Ok(entry.ontology.clone());
                            }
                        }
                    }
                    match onelake::read_remote_json(
                        self.fabric.http(),
                        self.fabric.auth(),
                        url,
                        attach_storage,
                        cached.as_ref().and_then(|e| e.etag.as_deref()),
                    )
                    .await?
                    {
                        RemoteOntologyRead::NotModified { etag } => {
                            if let Some(mut entry) = cached {
                                entry.checked_at = Instant::now();
                                if etag.is_some() {
                                    entry.etag = etag;
                                }
                                let ont = entry.ontology.clone();
                                self.ontology_state
                                    .write()
                                    .await
                                    .insert("shared".to_string(), entry);
                                return Ok(ont);
                            }
                            bail!("Remote ontology returned 304 Not Modified without a cached copy");
                        }
                        RemoteOntologyRead::Loaded {
                            ontology: ont_box,
                            etag,
                            version,
                        } => {
                            let ont = *ont_box;
                            self.cache.index_ontology_scoped("shared", &ont)?;
                            self.ontology_state.write().await.insert(
                                "shared".to_string(),
                                CachedOntologyEntry {
                                    ontology: ont.clone(),
                                    mtime: None,
                                    etag,
                                    version,
                                    checked_at: Instant::now(),
                                },
                            );
                            return Ok(ont);
                        }
                    }
                }
            }
        }

        let scope = self.fabric.auth().user_hash().await?;
        if !refresh {
            let guard = self.ontology_state.read().await;
            if let Some(entry) = guard.get(&scope) {
                return Ok(entry.ontology.clone());
            }
        }
        let models = self.ensure_catalog(refresh, None).await?;
        let (ont, _) = ontology::draft_from_models(&models, None);
        self.cache.index_ontology_scoped(&scope, &ont)?;
        self.ontology_state.write().await.insert(
            scope,
            CachedOntologyEntry {
                version: ont.version.clone(),
                ontology: ont.clone(),
                mtime: None,
                etag: None,
                checked_at: Instant::now(),
            },
        );
        Ok(ont)
    }

    async fn ontology_metric_safety(&self, model_id: &str, measure_name: &str) -> Option<MetricSafety> {
        let ont = self.cached_ontology().await?;
        ont.metrics
            .iter()
            .find(|m| {
                m.bindings.iter().any(|b| {
                    b.model_id.eq_ignore_ascii_case(model_id)
                        && b.measure.eq_ignore_ascii_case(measure_name)
                }) || m.name.eq_ignore_ascii_case(measure_name)
            })
            .map(|m| m.safety.clone())
    }

    /// Resolve a requested measure name (including DAX-style `[Measure]` or `Table[Measure]` /
    /// `'Table'[Measure]`) or unambiguous Virtual Ontology synonym to the exact measure name on `schema`.
    async fn resolve_measure_name(&self, schema: &ModelSchema, requested: &str) -> Option<String> {
        let trimmed = requested.trim();
        if let Some(m) = schema
            .measures
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(trimmed))
        {
            return Some(m.name.clone());
        }
        let (tbl_hint, bare) = normalize_measure_ref(trimmed);
        if let Some(th) = tbl_hint.as_deref() {
            if let Some(m) = schema
                .measures
                .iter()
                .find(|m| m.table.eq_ignore_ascii_case(th) && m.name.eq_ignore_ascii_case(&bare))
            {
                return Some(m.name.clone());
            }
        }
        if bare != trimmed {
            if let Some(m) = schema
                .measures
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(&bare))
            {
                return Some(m.name.clone());
            }
        }
        let ont = self.cached_ontology().await?;
        if let Some(mea) = ontology::resolve_measure_on_model(&ont, &schema.model_id, &bare) {
            if let Some(m) = schema
                .measures
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(&mea))
            {
                return Some(m.name.clone());
            }
        }
        let resolved = ontology::resolve_term(&ont, &bare, Some("metric"));
        if resolved["ambiguous"].as_bool().unwrap_or(true) {
            return None;
        }
        let bindings = resolved["resolved"]["bindings"].as_array()?;
        for b in bindings {
            let b_mid = b["modelId"].as_str().unwrap_or("");
            let b_mea = b["measure"].as_str().unwrap_or("");
            if b_mid.eq_ignore_ascii_case(&schema.model_id) {
                if let Some(m) = schema
                    .measures
                    .iter()
                    .find(|m| m.name.eq_ignore_ascii_case(b_mea))
                {
                    return Some(m.name.clone());
                }
            }
        }
        None
    }

    pub async fn ensure_catalog(&self, force_refresh: bool, ws_override: Option<&str>) -> Result<Vec<ModelSchema>> {
        let user_hash = self.fabric.auth().user_hash().await?;
        let ws_filter = ws_override.or(self.workspace_filter.as_deref());
        if !force_refresh {
            let cached = self.cache.load_models(&user_hash)?;
            let filtered = filter_by_ws(cached.clone(), ws_filter);
            if !filtered.is_empty() || (ws_filter.is_none() && !cached.is_empty()) {
                return Ok(filtered);
            }
            if ws_filter.is_some() {
                let has_skipped = self
                    .last_skipped
                    .read()
                    .await
                    .get(&user_hash)
                    .map(|list| list.iter().any(|s| ws_name_matches(&s.workspace, ws_filter)))
                    .unwrap_or(false);
                if has_skipped {
                    return Ok(filtered);
                }
            }
        }

        let all_ws = self.fabric.list_workspaces().await?;
        let workspaces: Vec<_> = all_ws
            .into_iter()
            .filter(|w| match ws_filter {
                Some(f) if !f.trim().is_empty() => {
                    w.id.eq_ignore_ascii_case(f)
                        || w.display_name.to_lowercase().contains(&f.to_lowercase())
                }
                _ => true,
            })
            .collect();

        // Fetch model lists across matching workspaces with bounded concurrency (max 8 in-flight)
        let mut model_refs = Vec::new();
        let mut skipped: Vec<SkippedModel> = Vec::new();
        let ws_results: Vec<_> = stream::iter(workspaces)
            .map(|w| async move {
                let res = self.fabric.list_semantic_models(&w).await;
                (w, res)
            })
            .buffer_unordered(8)
            .collect()
            .await;
        for (w, res) in ws_results {
            match res {
                Ok(ms) => model_refs.extend(ms),
                Err(e) => skipped.push(SkippedModel {
                    workspace: w.display_name,
                    model: "(workspace)".to_string(),
                    error: compact_error_line(&e),
                }),
            }
        }

        // Fetch live INFO.VIEW.* schemas with bounded concurrency (max 8 models in-flight)
        // so 50+ model enterprise tenants stay fast without triggering Power BI HTTP 429 storms
        let schema_results: Vec<_> = stream::iter(model_refs)
            .map(|m| async move {
                let res = self.fabric.fetch_model_schema(&m).await;
                (m, res)
            })
            .buffer_unordered(8)
            .collect()
            .await;
        let mut schemas = Vec::new();
        for (m, res) in schema_results {
            match res {
                Ok(schema) => {
                    let _ = self.cache.upsert_model(&user_hash, &schema);
                    schemas.push(schema);
                }
                Err(e) => skipped.push(SkippedModel {
                    workspace: m.workspace_name,
                    model: m.display_name,
                    error: compact_error_line(&e),
                }),
            }
        }
        skipped.sort_by(|a, b| (&a.workspace, &a.model).cmp(&(&b.workspace, &b.model)));
        {
            let mut guard = self.last_skipped.write().await;
            let entry = guard.entry(user_hash.clone()).or_default();
            if ws_filter.is_some() {
                entry.retain(|s| !ws_name_matches(&s.workspace, ws_filter));
                entry.extend(skipped);
            } else {
                *entry = skipped;
            }
            if entry.is_empty() {
                guard.remove(&user_hash);
            }
        }
        // Prune deleted or revoked models from this user's local catalog/FTS5/cache on live refresh
        let active_ids: Vec<String> = schemas.iter().map(|s| s.model_id.clone()).collect();
        let _ = self.cache.prune_missing_models(&user_hash, &active_ids, ws_filter);
        schemas.sort_by(|a, b| (&a.workspace_name, &a.model_name).cmp(&(&b.workspace_name, &b.model_name)));
        Ok(schemas)
    }

    async fn ontology_model_status(&self, model_id: &str) -> Option<String> {
        let ont = self.cached_ontology().await?;
        ont.models
            .iter()
            .find(|m| m.model_id.eq_ignore_ascii_case(model_id))
            .map(|m| m.status.clone())
    }

    /// Auto-route an omitted `model` for structured `query` or `explain` calls using
    /// the caller's live accessible catalog (RLS-safe) and Virtual Ontology governance
    /// (certified metric binding > certified model > ontology auto > unique schema/catalog match).
    /// Refuses to guess silently when multiple models tie at the top governance tier.
    async fn resolve_model_for_measures(
        &self,
        measures: &[String],
        group_by: &[String],
        filters: &[FilterSpec],
    ) -> Result<(ModelSchema, String)> {
        if measures.is_empty() {
            bail!("At least one measure is required when 'model' is omitted.");
        }
        let models = self.ensure_catalog(false, None).await?;
        if models.is_empty() {
            bail!("No accessible Fabric Semantic Models found.");
        }
        let ont = self.cached_ontology().await;

        struct MetricHint {
            state: String,
            owner_model_id: Option<String>,
            bindings: Vec<(String, String, String)>, // (model_id, measure, role)
        }
        let hints: Vec<Option<MetricHint>> = measures
            .iter()
            .map(|req| {
                let (_, bare) = normalize_measure_ref(req);
                let o = ont.as_ref()?;
                let r = ontology::resolve_term(o, &bare, Some("metric"));
                if r["ambiguous"].as_bool().unwrap_or(true) {
                    return None;
                }
                let res = r.get("resolved").filter(|v| v.is_object())?;
                let state = res["state"].as_str().unwrap_or("").to_string();
                let owner_model_id = res["ownerModelId"].as_str().map(ToString::to_string);
                let bindings = res["bindings"]
                    .as_array()?
                    .iter()
                    .filter_map(|b| {
                        Some((
                            b["modelId"].as_str()?.to_string(),
                            b["measure"].as_str()?.to_string(),
                            b["role"].as_str().unwrap_or("").to_string(),
                        ))
                    })
                    .collect();
                Some(MetricHint {
                    state,
                    owner_model_id,
                    bindings,
                })
            })
            .collect();

        let model_status_rank = |model_id: &str| -> u8 {
            ont.as_ref()
                .and_then(|o| o.models.iter().find(|om| om.model_id.eq_ignore_ascii_case(model_id)))
                .map(|om| match om.status.as_str() {
                    "certified" => 0,
                    "promoted" => 1,
                    "working" => 2,
                    "deprecated" => 3,
                    _ => 2,
                })
                .unwrap_or(2)
        };

        struct Candidate<'a> {
            col_mismatch: usize,
            metric_tier_sum: usize,
            model_tier: u8,
            all_cert_metric: bool,
            all_ont_auto: bool,
            schema: &'a ModelSchema,
        }

        let mut candidates: Vec<Candidate<'_>> = Vec::new();
        for m in &models {
            let mut metric_tier_sum = 0usize;
            let mut all_cert_metric = true;
            let mut all_ont_auto = true;
            let mut matched_all = true;

            for (req, hint_opt) in measures.iter().zip(hints.iter()) {
                let mut best_for_req: Option<usize> = None;
                if let Some(hint) = hint_opt {
                    for (b_mid, b_mea, b_role) in &hint.bindings {
                        if b_mid.eq_ignore_ascii_case(&m.model_id)
                            && m.measures.iter().any(|mm| mm.name.eq_ignore_ascii_case(b_mea))
                        {
                            let tier = if hint.state == "certified"
                                && (b_role.eq_ignore_ascii_case("canonical")
                                    || hint
                                        .owner_model_id
                                        .as_deref()
                                        .map(|oid| oid.eq_ignore_ascii_case(&m.model_id))
                                        .unwrap_or(false))
                            {
                                0
                            } else if hint.state == "certified" {
                                1
                            } else {
                                2
                            };
                            best_for_req = Some(best_for_req.map_or(tier, |prev| prev.min(tier)));
                        }
                    }
                }
                if best_for_req.is_none() {
                    let (tbl_hint, bare) = normalize_measure_ref(req);
                    let direct_hit = if let Some(th) = tbl_hint.as_deref() {
                        m.measures
                            .iter()
                            .any(|mm| mm.table.eq_ignore_ascii_case(th) && mm.name.eq_ignore_ascii_case(&bare))
                            || m.measures.iter().any(|mm| mm.name.eq_ignore_ascii_case(&bare))
                    } else {
                        m.measures.iter().any(|mm| mm.name.eq_ignore_ascii_case(&bare))
                    };
                    if direct_hit {
                        best_for_req = Some(3);
                    }
                }
                match best_for_req {
                    Some(t) => {
                        metric_tier_sum += t;
                        if t != 0 {
                            all_cert_metric = false;
                        }
                        if t > 2 {
                            all_ont_auto = false;
                        }
                    }
                    None => {
                        matched_all = false;
                        break;
                    }
                }
            }
            if !matched_all {
                continue;
            }

            let mut col_mismatch = 0usize;
            for col_spec in group_by
                .iter()
                .map(String::as_str)
                .chain(filters.iter().map(|f| f.column.as_str()))
            {
                if resolve_column_spec_with_ont(m, col_spec, ont.as_ref()).is_err() {
                    col_mismatch += 1;
                }
            }

            candidates.push(Candidate {
                col_mismatch,
                metric_tier_sum,
                model_tier: model_status_rank(&m.model_id),
                all_cert_metric,
                all_ont_auto,
                schema: m,
            });
        }

        if candidates.is_empty() {
            let mut avail: Vec<&str> = Vec::new();
            for m in &models {
                for mm in &m.measures {
                    if !mm.is_hidden && !avail.contains(&mm.name.as_str()) {
                        avail.push(mm.name.as_str());
                    }
                }
            }
            bail!(
                "{}",
                format_not_found("Measure", &measures[0], "any accessible model", &avail)
            );
        }

        candidates.sort_by(|a, b| {
            (a.col_mismatch, a.metric_tier_sum, a.model_tier)
                .cmp(&(b.col_mismatch, b.metric_tier_sum, b.model_tier))
                .then((&a.schema.workspace_name, &a.schema.model_name).cmp(&(
                    &b.schema.workspace_name,
                    &b.schema.model_name,
                )))
        });

        if candidates.len() > 1 {
            let top = (
                candidates[0].col_mismatch,
                candidates[0].metric_tier_sum,
                candidates[0].model_tier,
            );
            let second = (
                candidates[1].col_mismatch,
                candidates[1].metric_tier_sum,
                candidates[1].model_tier,
            );
            if top == second {
                let tied: Vec<&str> = candidates
                    .iter()
                    .take_while(|c| (c.col_mismatch, c.metric_tier_sum, c.model_tier) == top)
                    .map(|c| c.schema.model_name.as_str())
                    .collect();
                bail!(
                    "Ambiguous measure(s) [{}]: matches multiple models equally ({}). Specify 'model' or certify a canonical model or metric in the Virtual Ontology.",
                    measures.join(", "),
                    tied.join(", ")
                );
            }
        }

        let best = &candidates[0];
        let via = if best.all_cert_metric {
            "ontology:certified_metric"
        } else if best.model_tier == 0 {
            "ontology:certified_model"
        } else if best.all_ont_auto {
            "ontology:auto"
        } else if candidates.len() > 1 && best.col_mismatch < candidates[1].col_mismatch {
            "catalog:schema_match"
        } else {
            "catalog:unique"
        };
        Ok((best.schema.clone(), via.to_string()))
    }

    async fn resolve_model(&self, model_name: &str) -> Result<ModelSchema> {
        let models = self.ensure_catalog(false, None).await?;
        let needle = model_name.trim().to_lowercase();
        if needle.is_empty() {
            if models.len() == 1 {
                return Ok(models[0].clone());
            }
            if models.is_empty() {
                bail!("No accessible Fabric Semantic Models found.");
            }
            let avail: Vec<&str> = models.iter().map(|m| m.model_name.as_str()).take(15).collect();
            bail!(
                "Model is required when multiple models are accessible. Available live models: {}",
                avail.join(", ")
            );
        }
        if let Some(m) = models
            .iter()
            .find(|m| m.model_name.to_lowercase() == needle || m.model_id.to_lowercase() == needle)
        {
            return Ok(m.clone());
        }
        let mut partial: Vec<&ModelSchema> = models
            .iter()
            .filter(|m| m.model_name.to_lowercase().contains(&needle))
            .collect();
        if !partial.is_empty() {
            if partial.len() > 1 {
                if let Some(ont) = self.cached_ontology().await {
                    let rank = |mid: &str| -> u8 {
                        ont.models
                            .iter()
                            .find(|om| om.model_id.eq_ignore_ascii_case(mid))
                            .map(|om| match om.status.as_str() {
                                "certified" => 0,
                                "promoted" => 1,
                                "working" => 2,
                                "deprecated" => 3,
                                _ => 2,
                            })
                            .unwrap_or(2)
                    };
                    partial.sort_by(|a, b| {
                        rank(&a.model_id)
                            .cmp(&rank(&b.model_id))
                            .then((&a.workspace_name, &a.model_name).cmp(&(&b.workspace_name, &b.model_name)))
                    });
                }
            }
            return Ok(partial[0].clone());
        }
        let avail: Vec<&str> = models.iter().map(|m| m.model_name.as_str()).collect();
        bail!("{}", format_not_found("Model", model_name, "live models", &avail))
    }

    /// Tool 1: `discover` — < 2 ms local FTS5 search across all live workspaces, auto-links, and KPI conflict radar.
    pub async fn discover(
        &self,
        query: Option<&str>,
        workspace: Option<&str>,
        refresh: bool,
    ) -> Result<Value> {
        self.discover_filtered(query, workspace, None, refresh).await
    }

    /// Filtered `discover` supporting optional `model` narrowing and compact `columns_by_table`
    /// so AI agents see visible table/column names on Turn 1 without extra `INFO.VIEW.COLUMNS()` calls.
    pub async fn discover_filtered(
        &self,
        query: Option<&str>,
        workspace: Option<&str>,
        model_filter: Option<&str>,
        refresh: bool,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let user_hash = self.fabric.auth().user_hash().await?;
        let mut models = self.ensure_catalog(refresh, workspace).await?;
        let overlay = if self.ontology_source.is_some() {
            Some(self.current_ontology(refresh).await?)
        } else {
            None
        };

        if let Some(ont) = &overlay {
            let status_rank = |model_id: &str| -> u8 {
                ont.models
                    .iter()
                    .find(|om| om.model_id.eq_ignore_ascii_case(model_id))
                    .map(|om| match om.status.as_str() {
                        "certified" => 0,
                        "promoted" => 1,
                        "working" => 2,
                        "deprecated" => 3,
                        _ => 2,
                    })
                    .unwrap_or(2)
            };
            models.sort_by(|a, b| {
                status_rank(&a.model_id)
                    .cmp(&status_rank(&b.model_id))
                    .then((&a.workspace_name, &a.model_name).cmp(&(&b.workspace_name, &b.model_name)))
            });
        }

        let shared_keys = discover_shared_keys(&models);
        let parent_chains = discover_parent_chains(&models);
        let kpi_conflicts = detect_kpi_conflicts(&models);

        let model_needle = model_filter.map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
        let mut display_models: Vec<&ModelSchema> = models
            .iter()
            .filter(|m| match &model_needle {
                Some(n) => m.model_name.to_lowercase().contains(n) || m.model_id.to_lowercase() == *n,
                None => true,
            })
            .collect();
        let col_cap = if model_needle.is_some() || display_models.len() == 1 { 64 } else { 14 };

        let query_clean = query.map(str::trim).filter(|s| !s.is_empty());
        let compact_desc = |s: &str| -> String {
            let trimmed = s.trim();
            if trimmed.chars().count() <= 96 {
                trimmed.to_string()
            } else {
                let mut out: String = trimmed.chars().take(93).collect();
                out.push_str("...");
                out
            }
        };
        let allowed_model_ids: Vec<&str> = display_models.iter().map(|m| m.model_id.as_str()).collect();
        let mut hits: Vec<Value> = if let Some(q) = query_clean {
            if allowed_model_ids.is_empty() {
                Vec::new()
            } else {
                self.cache
                    .search_fts_scoped(&user_hash, q, Some(&allowed_model_ids), 8)?
                    .into_iter()
                    .map(|h| {
                        let mut obj = json!({
                            "model_name": h.model_name,
                            "object_kind": h.object_kind,
                            "table_name": h.table_name,
                            "object_name": h.object_name,
                        });
                        if !h.description.trim().is_empty() {
                            obj["description"] = json!(compact_desc(&h.description));
                        }
                        obj
                    })
                    .collect()
            }
        } else {
            Vec::new()
        };
        let ontology_matches: Vec<Value> = if overlay.is_some() {
            if let Some(q) = query_clean {
                self.cache
                    .search_ontology_fts_scoped("shared", q, None, 5)?
                    .into_iter()
                    .map(|mut v| {
                        if let Some(obj) = v.as_object_mut() {
                            obj.remove("modelIds");
                            if let Some(d) = obj.get("description").and_then(|x| x.as_str()) {
                                if d.trim().is_empty() {
                                    obj.remove("description");
                                } else {
                                    obj.insert("description".into(), json!(compact_desc(d)));
                                }
                            }
                            if obj
                                .get("synonyms")
                                .and_then(|x| x.as_str())
                                .map(|s| s.trim().is_empty())
                                .unwrap_or(false)
                            {
                                obj.remove("synonyms");
                            }
                        }
                        v
                    })
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // Hybrid FTS5 + Cached Vector Spotlight: prune schemas to top matching measures/columns,
        // score each model for query relevance, and recover typo/morph hits in sub-millisecond time
        let mut seen_hit_keys: std::collections::HashSet<String> = hits
            .iter()
            .map(|h| {
                format!(
                    "{}|{}|{}",
                    h["model_name"].as_str().unwrap_or("").to_lowercase(),
                    h["table_name"].as_str().unwrap_or("").to_lowercase(),
                    h["object_name"].as_str().unwrap_or("").to_lowercase()
                )
            })
            .collect();
        let mut vector_hits: Vec<vector::SpotlightHit> = Vec::new();
        let mut pruned_by_model: std::collections::HashMap<String, vector::PrunedModelView> =
            std::collections::HashMap::new();
        if let Some(q) = query_clean {
            let overlay_fp = vector::overlay_fingerprint(overlay.as_ref());
            for m in &display_models {
                let compiled = self
                    .get_compiled_spotlight(&user_hash, m, overlay.as_ref(), overlay_fp)
                    .await;
                let (pruned, vhits) = compiled.prune(q, 6, 12);
                pruned_by_model.insert(m.model_id.clone(), pruned);
                vector_hits.extend(vhits);
            }
            // Rank models by governance tier (when --ontology is active) then Vector Spotlight relevance descending
            let status_rank = |model_id: &str| -> u8 {
                overlay
                    .as_ref()
                    .and_then(|ont| ont.models.iter().find(|om| om.model_id.eq_ignore_ascii_case(model_id)))
                    .map(|om| match om.status.as_str() {
                        "certified" => 0,
                        "promoted" => 1,
                        "working" => 2,
                        "deprecated" => 3,
                        _ => 2,
                    })
                    .unwrap_or(2)
            };
            display_models.sort_by(|a, b| {
                let sa = pruned_by_model.get(&a.model_id).map(|p| p.top_score).unwrap_or(0.0);
                let sb = pruned_by_model.get(&b.model_id).map(|p| p.top_score).unwrap_or(0.0);
                status_rank(&a.model_id)
                    .cmp(&status_rank(&b.model_id))
                    .then_with(|| sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal))
                    .then((&a.workspace_name, &a.model_name).cmp(&(&b.workspace_name, &b.model_name)))
            });
            vector_hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
            for vh in vector_hits.into_iter().take(8) {
                if hits.len() >= 8 {
                    break;
                }
                let key = format!(
                    "{}|{}|{}",
                    vh.model_name.to_lowercase(),
                    vh.table_name.to_lowercase(),
                    vh.object_name.to_lowercase()
                );
                if seen_hit_keys.insert(key) {
                    let mut obj = json!({
                        "model_name": vh.model_name,
                        "object_kind": vh.object_kind,
                        "table_name": vh.table_name,
                        "object_name": vh.object_name,
                        "matched_by": "vector_spotlight",
                        "score": vh.score,
                    });
                    if !vh.description.trim().is_empty() {
                        obj["description"] = json!(compact_desc(&vh.description));
                    }
                    hits.push(obj);
                }
            }
        }

        let include_cols = model_needle.is_some() || query_clean.is_some() || display_models.len() == 1;
        let multi_unfiltered =
            query_clean.is_none() && model_needle.is_none() && display_models.len() > 1;
        let single_unfiltered =
            query_clean.is_none() && model_needle.is_none() && display_models.len() == 1;
        let measure_preview_cap: Option<usize> = if multi_unfiltered {
            Some(15)
        } else if single_unfiltered {
            Some(40)
        } else {
            None
        };
        let top_model_score = display_models
            .first()
            .and_then(|m| pruned_by_model.get(&m.model_id))
            .map(|p| p.top_score)
            .unwrap_or(0.0);
        let compact_models: Vec<Value> = display_models
            .iter()
            .enumerate()
            .map(|(idx, m)| {
                let om_opt = overlay
                    .as_ref()
                    .and_then(|o| o.models.iter().find(|om| om.model_id.eq_ignore_ascii_case(&m.model_id)));
                let pruned_opt = pruned_by_model.get(&m.model_id);
                let visible_tables: Vec<&str> = m
                    .tables
                    .iter()
                    .filter(|t| !t.is_hidden)
                    .map(|t| t.name.as_str())
                    .collect();
                let total_visible_measures = m.measures.iter().filter(|x| !x.is_hidden).count();
                let m_score = pruned_opt.map(|p| p.top_score).unwrap_or(0.0);
                let is_low_relevance_stub = query_clean.is_some()
                    && display_models.len() > 3
                    && (idx >= 3 || (idx > 0 && top_model_score > 0.0 && m_score < top_model_score * 0.25));
                if is_low_relevance_stub {
                    let mut stub = json!({
                        "model": m.model_name,
                        "workspace": m.workspace_name,
                        "table_count": visible_tables.len(),
                        "measure_count": total_visible_measures,
                        "relationship_count": m.relationships.len(),
                        "spotlight_score": m_score,
                    });
                    if let Some(om) = om_opt {
                        stub["status"] = json!(om.status);
                    }
                    return stub;
                }
                let mut cols_by_table: std::collections::BTreeMap<String, Vec<String>> =
                    std::collections::BTreeMap::new();
                let huge_unfiltered_single =
                    single_unfiltered && visible_tables.len() > 20;
                let effective_col_cap = if visible_tables.len() > 20 { col_cap.min(12) } else { col_cap };
                if include_cols && !huge_unfiltered_single {
                    if let Some(pruned) = pruned_opt {
                        for cid in &pruned.pruned_columns {
                            if let Ok((t, c)) = split_table_column(cid) {
                                cols_by_table.entry(t).or_default().push(c);
                            }
                        }
                    } else {
                        for c in &m.columns {
                            if c.is_hidden || c.name.starts_with("RowNumber-") {
                                continue;
                            }
                            let entry = cols_by_table.entry(c.table.clone()).or_default();
                            if entry.len() < effective_col_cap {
                                entry.push(c.name.clone());
                            }
                        }
                    }
                }
                let pruned_m_set: Option<std::collections::HashSet<String>> = pruned_opt.map(|p| {
                    p.pruned_measures.iter().map(|s| s.to_lowercase()).collect()
                });
                let mut visible_measures: Vec<Value> = m
                    .measures
                    .iter()
                    .filter(|x| {
                        !x.is_hidden
                            && pruned_m_set
                                .as_ref()
                                .map(|s| s.contains(&x.name.to_lowercase()))
                                .unwrap_or(true)
                    })
                    .map(|x| {
                        let ov_safety = overlay.as_ref().and_then(|o| {
                            o.metrics.iter().find(|om| {
                                om.bindings.iter().any(|b| {
                                    b.model_id.eq_ignore_ascii_case(&m.model_id)
                                        && b.measure.eq_ignore_ascii_case(&x.name)
                                })
                            })
                        });
                        let effective_additive = ov_safety
                            .map(|om| om.safety.additivity == "additive")
                            .unwrap_or_else(|| crate::dax::is_measure_additive(x));
                        let mut mobj = json!({
                            "name": x.name,
                            "table": x.table,
                            "additive": effective_additive,
                        });
                        if !x.description.trim().is_empty() {
                            mobj["description"] = json!(compact_desc(&x.description));
                        }
                        mobj
                    })
                    .collect();
                let mut measures_truncated = false;
                let measure_count = if let Some(cap) = measure_preview_cap {
                    if visible_measures.len() > cap {
                        visible_measures.truncate(cap);
                        measures_truncated = true;
                    }
                    total_visible_measures
                } else {
                    visible_measures.len()
                };
                let total_visible_tables = visible_tables.len();
                let (out_tables, tables_pruned): (Vec<&str>, bool) =
                    if pruned_opt.is_some() && total_visible_tables > 20 {
                        let mut rel_t: std::collections::HashSet<String> = cols_by_table
                            .keys()
                            .map(|k| k.to_lowercase())
                            .collect();
                        for vm in &visible_measures {
                            if let Some(t) = vm["table"].as_str() {
                                rel_t.insert(t.to_lowercase());
                            }
                        }
                        let narrowed: Vec<&str> = visible_tables
                            .iter()
                            .copied()
                            .filter(|t| rel_t.contains(&t.to_lowercase()))
                            .collect();
                        if !narrowed.is_empty() && narrowed.len() < total_visible_tables {
                            (narrowed, true)
                        } else {
                            (visible_tables, false)
                        }
                    } else {
                        (visible_tables, false)
                    };
                let mut item = json!({
                    "model": m.model_name,
                    "workspace": m.workspace_name,
                    "refresh_gen": m.refresh_gen,
                    "tables": out_tables,
                    "measure_count": measure_count,
                    "measures": visible_measures,
                    "relationship_count": m.relationships.len(),
                });
                if tables_pruned {
                    item["table_count"] = json!(total_visible_tables);
                    item["tables_pruned"] = json!(true);
                }
                if huge_unfiltered_single {
                    item["columns_omitted"] = json!(true);
                }
                if measures_truncated {
                    item["measures_truncated"] = json!(true);
                }
                if !cols_by_table.is_empty() {
                    item["columns_by_table"] = json!(cols_by_table);
                }
                if let Some(pruned) = pruned_opt {
                    item["spotlight_pruned"] = json!(true);
                    item["spotlight_score"] = json!(pruned.top_score);
                    item["token_reduction_pct"] = json!(pruned.token_reduction_pct);
                    if let Some(da) = &pruned.date_axis {
                        item["date_axis"] = json!(da);
                    }
                }
                if let Some(om) = om_opt {
                    item["status"] = json!(om.status);
                    if let Some(dc) = &om.default_date_column {
                        item["default_date_column"] = json!(dc);
                    }
                }
                item
            })
            .collect();

        let ws_filter = workspace.or(self.workspace_filter.as_deref());
        let skipped_models: Vec<SkippedModel> = self
            .last_skipped
            .read()
            .await
            .get(&user_hash)
            .map(|list| {
                list.iter()
                    .filter(|s| {
                        ws_name_matches(&s.workspace, ws_filter)
                            && match &model_needle {
                                Some(n) => s.model.to_lowercase().contains(n),
                                None => true,
                            }
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let mut out = json!({
            "model_count": compact_models.len(),
            "ontology_loaded": overlay.is_some(),
            "models": compact_models,
            "elapsed_ms": elapsed_ms(t0),
        });
        if !skipped_models.is_empty() {
            out["skipped_models"] = json!(skipped_models);
        }
        if !hits.is_empty() {
            out["matches"] = json!(hits);
        }
        if !ontology_matches.is_empty() {
            out["ontology_matches"] = json!(ontology_matches);
        }
        if !shared_keys.is_empty() && model_needle.is_none() {
            out["auto_shared_keys"] = json!(shared_keys);
        }
        if !parent_chains.is_empty() && model_needle.is_none() {
            out["auto_parent_chains"] = json!(parent_chains);
        }
        if !kpi_conflicts.is_empty() && model_needle.is_none() {
            out["kpi_conflicts"] = json!(kpi_conflicts);
        }
        Ok(out)
    }

    /// Tool 2: `peek` — inspect real live column values, exact min/max range, and distinct count
    /// (user/refresh cached), with pre-flight schema validation and server-side CONTAINSSTRING pushdown.
    pub async fn peek(
        &self,
        model_name: &str,
        table: &str,
        column: &str,
        search: Option<&str>,
        limit: usize,
    ) -> Result<Value> {
        self.peek_inner(model_name, table, column, search, limit, true)
            .await
    }

    async fn peek_inner(
        &self,
        model_name: &str,
        table: &str,
        column: &str,
        search: Option<&str>,
        limit: usize,
        include_full_bounds: bool,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let user_hash = self.fabric.auth().user_hash().await?;
        let ont = self.cached_ontology().await;
        let (schema, routed_via) = if model_name.trim().is_empty() {
            let models = self.ensure_catalog(false, None).await?;
            if models.len() == 1 {
                (models[0].clone(), Some("catalog:single_model"))
            } else if models.is_empty() {
                bail!("No accessible Fabric Semantic Models found.");
            } else {
                let matching: Vec<&ModelSchema> = models
                    .iter()
                    .filter(|m| {
                        let res = if column.contains('[') || table.trim().is_empty() {
                            resolve_column_spec_with_ont(m, column, ont.as_ref())
                        } else if table.contains('[') {
                            let (t, _) = split_table_column(table)
                                .unwrap_or_else(|_| (table.to_string(), String::new()));
                            resolve_schema_column_with_ont(m, &t, column, ont.as_ref())
                        } else {
                            resolve_schema_column_with_ont(m, table, column, ont.as_ref())
                        };
                        res.is_ok()
                    })
                    .collect();
                if matching.len() == 1 {
                    (matching[0].clone(), Some("catalog:unique_column"))
                } else if matching.len() > 1 {
                    let names: Vec<&str> = matching.iter().map(|m| m.model_name.as_str()).collect();
                    bail!(
                        "Column '{}' matches multiple models ({}). Specify 'model'.",
                        if table.trim().is_empty() { column.to_string() } else { format!("{table}[{column}]") },
                        names.join(", ")
                    );
                } else {
                    let avail: Vec<&str> = models.iter().map(|m| m.model_name.as_str()).take(15).collect();
                    bail!(
                        "Column '{}' not found in any accessible model. Specify 'model' from: {}",
                        if table.trim().is_empty() { column.to_string() } else { format!("{table}[{column}]") },
                        avail.join(", ")
                    );
                }
            }
        } else {
            (self.resolve_model(model_name).await?, None)
        };
        let cap = limit.clamp(1, 200);

        // Pre-flight table/column validation + case/ontology canonicalization (< 0.1 ms, zero wasted Fabric HTTP calls)
        // Also gracefully accepts Table[Column], Concept[Property], or bare concept/column when `table` is empty.
        let (canon_table, canon_col) = if column.contains('[') || table.trim().is_empty() {
            resolve_column_spec_with_ont(&schema, column, ont.as_ref())?
        } else if table.contains('[') {
            let (t, _) = split_table_column(table).unwrap_or_else(|_| (table.to_string(), String::new()));
            resolve_schema_column_with_ont(&schema, &t, column, ont.as_ref())?
        } else {
            resolve_schema_column_with_ont(&schema, table, column, ont.as_ref())?
        };
        let is_bool_col = schema
            .columns
            .iter()
            .find(|c| c.table.eq_ignore_ascii_case(&canon_table) && c.name.eq_ignore_ascii_case(&canon_col))
            .map(|c| {
                let dl = c.data_type.to_lowercase();
                matches!(dl.as_str(), "boolean" | "bool" | "true/false")
            })
            .unwrap_or(false);

        let needle_opt = search.map(str::trim).filter(|s| !s.is_empty());

        // Serve from user/refresh-scoped dimension cache when no search is given OR cached profile is complete (not truncated)
        if let Some(mut cached) = self.cache.get_dim_profile(
            &user_hash,
            &schema.model_id,
            &schema.refresh_gen,
            &canon_table,
            &canon_col,
        ) {
            let is_truncated = cached["truncated"].as_bool().unwrap_or(false);
            let cached_len = cached["values"].as_array().map(|a| a.len()).unwrap_or(0);
            let needs_bounds_upgrade = include_full_bounds
                && is_truncated
                && !is_bool_col
                && cached.get("total_distinct_count").is_none();
            if let Some(needle) = needle_opt {
                if !is_truncated {
                    let nl = needle.to_lowercase();
                    if let Some(vals) = cached["values"].as_array() {
                        let mut filtered: Vec<Value> = vals
                            .iter()
                            .filter(|v| v.to_string().to_lowercase().contains(&nl))
                            .cloned()
                            .collect();
                        sort_peek_values(&mut filtered);
                        filtered.truncate(cap);
                        cached["distinct_sample_count"] = json!(filtered.len());
                        cached["min"] = filtered.first().cloned().unwrap_or(Value::Null);
                        cached["max"] = filtered.last().cloned().unwrap_or(Value::Null);
                        cached["values"] = Value::Array(filtered);
                    }
                    cached["cached"] = json!(true);
                    cached["pushed_search"] = json!(false);
                    if let Some(via) = routed_via {
                        cached["routed_model_via"] = json!(via);
                    }
                    cached["elapsed_ms"] = json!(elapsed_ms(t0));
                    return Ok(cached);
                }
                // High-cardinality (truncated) column with a search term -> fall through to server-side CONTAINSSTRING pushdown!
            } else if (!is_truncated || cached_len >= cap) && !needs_bounds_upgrade {
                if let Some(vals) = cached["values"].as_array().cloned() {
                    let mut sorted = vals;
                    sort_peek_values(&mut sorted);
                    if !is_truncated {
                        cached["min"] = sorted.first().cloned().unwrap_or(Value::Null);
                        cached["max"] = sorted.last().cloned().unwrap_or(Value::Null);
                    }
                    if sorted.len() > cap {
                        sorted.truncate(cap);
                        cached["distinct_sample_count"] = json!(sorted.len());
                    }
                    cached["values"] = Value::Array(sorted);
                }
                cached["cached"] = json!(true);
                cached["pushed_search"] = json!(false);
                if let Some(via) = routed_via {
                    cached["routed_model_via"] = json!(via);
                }
                cached["elapsed_ms"] = json!(elapsed_ms(t0));
                return Ok(cached);
            }
        }

        let qt = quote_table(&canon_table);
        let (dax, pushed_search) = if let Some(needle) = needle_opt {
            (
                format!(
                    "EVALUATE TOPN({cap}, FILTER(VALUES({qt}[{canon_col}]), CONTAINSSTRING({qt}[{canon_col}], {})), {qt}[{canon_col}], ASC) ORDER BY {qt}[{canon_col}] ASC",
                    quote_dax_str(needle)
                ),
                true,
            )
        } else {
            (
                format!(
                    "EVALUATE TOPN({cap}, SUMMARIZE({qt}, {qt}[{canon_col}]), {qt}[{canon_col}], ASC) ORDER BY {qt}[{canon_col}] ASC"
                ),
                false,
            )
        };

        let dax_hash = sha256_hex(&dax);
        let col_dt_str = schema
            .columns
            .iter()
            .find(|c| c.table.eq_ignore_ascii_case(&canon_table) && c.name.eq_ignore_ascii_case(&canon_col))
            .map(|c| c.data_type.as_str())
            .unwrap_or("String");
        let bounds_dax = format!(
            "EVALUATE ROW(\"min\", MIN({qt}[{canon_col}]), \"max\", MAX({qt}[{canon_col}]), \"distinct_count\", DISTINCTCOUNT({qt}[{canon_col}]))"
        );
        let b_hash = sha256_hex(&bounds_dax);
        let speculative_bounds = include_full_bounds
            && !pushed_search
            && !is_bool_col
            && likely_high_cardinality_column(&canon_col, col_dt_str);

        let fetch_main = async {
            if let Some(cached_rows) = self.cache.get_query_rows(
                &user_hash,
                &schema.model_id,
                &schema.refresh_gen,
                &dax_hash,
            ) {
                Ok((cached_rows, true))
            } else {
                let fetched = self
                    .fabric
                    .execute_dax(&schema.workspace_id, &schema.model_id, &dax)
                    .await?;
                let _ = self.cache.put_query_rows(
                    &user_hash,
                    &schema.model_id,
                    &schema.refresh_gen,
                    &dax_hash,
                    &fetched,
                );
                Ok::<_, anyhow::Error>((fetched, false))
            }
        };
        let fetch_bounds = || async {
            if let Some(cr) = self.cache.get_query_rows(
                &user_hash,
                &schema.model_id,
                &schema.refresh_gen,
                &b_hash,
            ) {
                Some(cr)
            } else if let Ok(fetched) = self
                .fabric
                .execute_dax(&schema.workspace_id, &schema.model_id, &bounds_dax)
                .await
            {
                let _ = self.cache.put_query_rows(
                    &user_hash,
                    &schema.model_id,
                    &schema.refresh_gen,
                    &b_hash,
                    &fetched,
                );
                Some(fetched)
            } else {
                None
            }
        };

        let ((rows, from_qcache), pre_bounds) = if speculative_bounds {
            let (m_res, b_res) = tokio::join!(fetch_main, fetch_bounds());
            (m_res?, b_res)
        } else {
            (fetch_main.await?, None)
        };

        let mut values: Vec<Value> = Vec::with_capacity(rows.len());
        let mut null_count = 0usize;
        for r in &rows {
            let v = r.values().next().cloned().unwrap_or(Value::Null);
            if v.is_null() {
                null_count += 1;
            } else {
                values.push(v);
            }
        }
        sort_peek_values(&mut values);
        let truncated = rows.len() >= cap;

        let mut col_min = values.first().cloned().unwrap_or(Value::Null);
        let mut col_max = values.last().cloned().unwrap_or(Value::Null);
        let mut total_distinct_count: Option<u64> = None;

        // When a non-search peek is truncated (e.g. Date[Date] or high-cardinality City),
        // use the parallel-fetched (or fallback-fetched) exact full-column min, max, and distinct_count
        // so date/numeric ranges are never truncated to the TOPN sample window.
        if include_full_bounds && truncated && !pushed_search && !is_bool_col {
            let b_rows = if let Some(b) = pre_bounds {
                Some(b)
            } else {
                fetch_bounds().await
            };
            if let Some(row) = b_rows.and_then(|mut rs| rs.drain(..).next()) {
                if let Some(v) = find_dax_col(&row, "min").filter(|v| !v.is_null()) {
                    col_min = v;
                }
                if let Some(v) = find_dax_col(&row, "max").filter(|v| !v.is_null()) {
                    col_max = v;
                }
                if let Some(dc) = find_dax_col(&row, "distinct_count").and_then(|v| v.as_u64()) {
                    total_distinct_count = Some(dc);
                }
            }
        }

        let mut profile = json!({
            "model": schema.model_name,
            "table": canon_table,
            "column": canon_col,
            "distinct_sample_count": values.len(),
            "truncated": truncated,
            "pushed_search": pushed_search,
            "has_nulls": null_count > 0,
            "min": col_min,
            "max": col_max,
            "values": values,
            "cached": from_qcache,
            "elapsed_ms": elapsed_ms(t0),
        });
        if let Some(dc) = total_distinct_count {
            profile["total_distinct_count"] = json!(dc);
        }
        if let Some(via) = routed_via {
            profile["routed_model_via"] = json!(via);
        }

        // Only store full (non-search) profiles in dim_cache so filtered subsets never pollute full column profiles
        if !pushed_search {
            let _ = self.cache.put_dim_profile(
                &user_hash,
                &schema.model_id,
                &schema.refresh_gen,
                &canon_table,
                &canon_col,
                &profile,
            );
        }

        Ok(profile)
    }

    /// Tool 3: `query` — execute 1 or many read-only DAX queries in parallel over warm HTTP/2
    /// with automatic same-grain DAX query fusion, in-flight dedupe, and refresh-keyed caching.
    pub async fn query_batch(&self, mut specs: Vec<SingleQuerySpec>) -> Result<Value> {
        let t0 = Instant::now();
        if specs.is_empty() {
            bail!("At least one query specification is required.");
        }
        if specs.len() > 12 {
            bail!("Batch size capped at 12 concurrent queries per call.");
        }
        let all_models = self.ensure_catalog(false, None).await?;
        let conflicts = detect_kpi_conflicts(&all_models);

        let n = specs.len();
        if n == 1 {
            return Ok(self
                .run_one_query(specs.into_iter().next().unwrap(), &conflicts, None)
                .await);
        }

        // Pre-resolve any omitted `model` names before fusion grouping so two model-less slots
        // targeting the same certified/owning model at the same grain fuse into 1 Fabric HTTP call!
        let mut routed_by_idx: std::collections::HashMap<usize, String> =
            std::collections::HashMap::new();
        for (idx, spec) in specs.iter_mut().enumerate() {
            if spec.model.trim().is_empty() && spec.dax.is_none() && !spec.measures.is_empty() {
                if let Ok((schema, via)) = self
                    .resolve_model_for_measures(&spec.measures, &spec.group_by, &spec.filters)
                    .await
                {
                    spec.model = schema.model_name;
                    routed_by_idx.insert(idx, via);
                }
            }
        }

        // Group same-grain, non-TOPN structured queries on the same model so they fuse into 1 HTTP call
        // Canonicalize quotes, casing, bare/shorthand column names, group_by ordering, and filter ordering
        // so semantically identical slices fuse cleanly even when one slot uses shorthand ("Year", "Category").
        let mut groups: std::collections::BTreeMap<String, Vec<(usize, SingleQuerySpec)>> =
            std::collections::BTreeMap::new();
        let mut singles: Vec<(usize, SingleQuerySpec)> = Vec::new();
        let batch_ont = self.cached_ontology().await;
        for (idx, mut spec) in specs.into_iter().enumerate() {
            if spec.dax.is_none()
                && !spec.measures.is_empty()
                && spec.top.is_none()
                && spec.cross_model_filter.is_none()
            {
                let m_needle = spec.model.trim().to_lowercase();
                let schema_opt = all_models
                    .iter()
                    .find(|m| m.model_name.to_lowercase() == m_needle || m.model_id.to_lowercase() == m_needle);
                if let Some(schema) = schema_opt {
                    for m in &mut spec.measures {
                        if let Some(exact) = self.resolve_measure_name(schema, m).await {
                            *m = exact;
                        }
                    }
                    dedup_ci(&mut spec.measures);
                    for g in &mut spec.group_by {
                        if let Ok((ct, cc)) = resolve_column_spec_with_ont(schema, g, batch_ont.as_ref()) {
                            *g = format!("{ct}[{cc}]");
                        }
                    }
                    dedup_ci(&mut spec.group_by);
                    for f in &mut spec.filters {
                        if let Ok((ct, cc)) = resolve_column_spec_with_ont(schema, &f.column, batch_ont.as_ref()) {
                            f.column = format!("{ct}[{cc}]");
                        }
                    }
                    if let Some(sb) = spec.sort_by.as_mut() {
                        if let Some(exact) = self.resolve_measure_name(schema, sb).await {
                            *sb = exact;
                        } else if let Ok((ct, cc)) = resolve_column_spec_with_ont(schema, sb, batch_ont.as_ref()) {
                            *sb = format!("{ct}[{cc}]");
                        }
                    }
                }
                let mut f_canon: Vec<(String, String, Vec<String>)> = spec
                    .filters
                    .iter()
                    .map(|f| {
                        let col_norm = split_table_column(&f.column)
                            .map(|(t, c)| format!("{}[{}]", t.to_lowercase(), c.to_lowercase()))
                            .unwrap_or_else(|_| f.column.trim().to_lowercase());
                        let op_norm = {
                            let o = f.op.trim().to_lowercase();
                            if o.is_empty() { "is".to_string() } else { o }
                        };
                        let mut vals = f.values.clone();
                        if matches!(op_norm.as_str(), "is" | "is_not") {
                            vals.sort();
                        }
                        (col_norm, op_norm, vals)
                    })
                    .collect();
                f_canon.sort();
                let mut g_canon: Vec<String> = spec
                    .group_by
                    .iter()
                    .map(|g| {
                        split_table_column(g)
                            .map(|(t, c)| format!("{}[{}]", t.to_lowercase(), c.to_lowercase()))
                            .unwrap_or_else(|_| g.trim().to_lowercase())
                    })
                    .collect();
                g_canon.sort();
                let sort_canon = spec.sort_by.as_deref().map(|sb| {
                    split_table_column(sb)
                        .map(|(t, c)| format!("{}[{}]", t.to_lowercase(), c.to_lowercase()))
                        .unwrap_or_else(|_| sb.trim().to_lowercase())
                });
                let key = format!(
                    "{}|{}|{}|{:?}|{}|{}",
                    spec.model.trim().to_lowercase(),
                    g_canon.join(","),
                    serde_json::to_string(&f_canon).unwrap_or_default(),
                    sort_canon,
                    spec.descending,
                    spec.max_rows
                );
                groups.entry(key).or_default().push((idx, spec));
            } else {
                singles.push((idx, spec));
            }
        }

        let mut fused_groups: Vec<Vec<(usize, SingleQuerySpec)>> = Vec::new();
        for (_, mut g) in groups {
            if g.len() >= 2 {
                fused_groups.push(g);
            } else if let Some(item) = g.pop() {
                singles.push(item);
            }
        }

        // Group remaining ungrouped scalar queries with DIFFERENT filters on the same model
        // so e.g. 6 regional or yearly KPI comparisons fuse into 1 `EVALUATE ROW(...)` HTTP call!
        let mut scalar_by_model: std::collections::BTreeMap<String, Vec<(usize, SingleQuerySpec)>> =
            std::collections::BTreeMap::new();
        let mut true_singles: Vec<(usize, SingleQuerySpec)> = Vec::new();
        for (idx, spec) in singles {
            let eligible = spec.dax.is_none()
                && !spec.measures.is_empty()
                && spec.group_by.is_empty()
                && spec.top.is_none()
                && spec.cross_model_filter.is_none();
            if eligible {
                let m_needle = spec.model.trim().to_lowercase();
                let schema_opt = all_models.iter().find(|m| {
                    m.model_name.to_lowercase() == m_needle || m.model_id.to_lowercase() == m_needle
                });
                if let Some(schema) = schema_opt {
                    let all_measures_ok = spec.measures.iter().all(|mn| {
                        schema
                            .measures
                            .iter()
                            .any(|m| m.name.eq_ignore_ascii_case(mn))
                    });
                    let all_filters_ok = spec
                        .filters
                        .iter()
                        .all(|f| resolve_column_spec_with_ont(schema, &f.column, batch_ont.as_ref()).is_ok());
                    if all_measures_ok && all_filters_ok {
                        scalar_by_model
                            .entry(schema.model_id.clone())
                            .or_default()
                            .push((idx, spec));
                        continue;
                    }
                }
            }
            true_singles.push((idx, spec));
        }

        let mut scalar_fused_groups: Vec<(ModelSchema, Vec<(usize, SingleQuerySpec)>)> = Vec::new();
        for (mid, mut g) in scalar_by_model {
            if g.len() >= 2 {
                if let Some(schema) = all_models.iter().find(|m| m.model_id == mid).cloned() {
                    scalar_fused_groups.push((schema, g));
                    continue;
                }
            }
            true_singles.append(&mut g);
        }

        let conflicts_ref = &conflicts;
        let routed_ref = &routed_by_idx;
        let single_futs = true_singles.into_iter().map(|(idx, spec)| async move {
            let via = routed_ref.get(&idx).cloned();
            (0usize, vec![(idx, self.run_one_query(spec, conflicts_ref, via).await)])
        });
        let scalar_fused_futs = scalar_fused_groups.into_iter().map(|(schema, group)| async move {
            let group_len = group.len();
            let slot_refs: Vec<(&[String], &[FilterSpec])> = group
                .iter()
                .map(|(_, s)| (s.measures.as_slice(), s.filters.as_slice()))
                .collect();
            let dax_res = crate::dax::build_fused_scalar_batch_dax(&schema, &slot_refs);
            let user_hash_res = self.fabric.auth().user_hash().await;
            let (dax, user_hash) = match (dax_res, user_hash_res) {
                (Ok(d), Ok(u)) => (d, u),
                _ => {
                    let fb = group.into_iter().map(|(idx, orig)| async move {
                        let via = routed_ref.get(&idx).cloned();
                        (idx, self.run_one_query(orig, conflicts_ref, via).await)
                    });
                    return (0usize, join_all(fb).await);
                }
            };
            let dax_hash = sha256_hex(&dax);
            let (rows_opt, from_cache) = if let Some(cached) = self.cache.get_query_rows(
                &user_hash,
                &schema.model_id,
                &schema.refresh_gen,
                &dax_hash,
            ) {
                (Some(cached), true)
            } else if let Ok(fetched) = self
                .fabric
                .execute_dax(&schema.workspace_id, &schema.model_id, &dax)
                .await
            {
                (Some(fetched), false)
            } else {
                (None, false)
            };
            let valid_row = rows_opt
                .as_ref()
                .and_then(|rs| rs.first())
                .filter(|row| find_dax_col(row, "__s0_m0").is_some())
                .cloned();
            let Some(row) = valid_row else {
                // Server did not return expected `__s0_m0` columns (or errored): isolate via parallel fallback
                let fb = group.into_iter().map(|(idx, orig)| async move {
                    let via = routed_ref.get(&idx).cloned();
                    (idx, self.run_one_query(orig, conflicts_ref, via).await)
                });
                return (0usize, join_all(fb).await);
            };
            if !from_cache {
                if let Some(ref rs) = rows_opt {
                    let _ = self.cache.put_query_rows(
                        &user_hash,
                        &schema.model_id,
                        &schema.refresh_gen,
                        &dax_hash,
                        rs,
                    );
                }
            }

            let dep_warn = self
                .ontology_model_status(&schema.model_id)
                .await
                .filter(|s| s == "deprecated")
                .map(|_| {
                    format!(
                        "Model '{}' is marked deprecated in the Virtual Ontology; prefer a certified model if available.",
                        schema.model_name
                    )
                });
            let ont_for_rules = self.cached_ontology().await;

            let mut out_slots: Vec<(usize, Value)> = Vec::with_capacity(group_len);
            let mut blank_fallbacks: Vec<(usize, SingleQuerySpec)> = Vec::new();
            let mut fused_ok_slots = 0usize;

            for (si, (idx, orig)) in group.into_iter().enumerate() {
                let mut row_obj = Map::new();
                let mut all_null = true;
                for (mi, m) in orig.measures.iter().enumerate() {
                    let val = find_dax_col(&row, &format!("__s{si}_m{mi}")).unwrap_or(Value::Null);
                    if !val.is_null() {
                        all_null = false;
                    }
                    row_obj.insert(m.clone(), val);
                }
                // Preserve cold-cache filter auto-healing & valid_values hints on blank filtered slots!
                if all_null && !orig.filters.is_empty() {
                    blank_fallbacks.push((idx, orig));
                    continue;
                }
                let mut warnings: Vec<String> = Vec::new();
                if let Some(ref dw) = dep_warn {
                    warnings.push(dw.clone());
                }
                let fcols: Vec<String> = orig.filters.iter().map(|f| f.column.clone()).collect();
                warnings.extend(check_reachability(&schema, &orig.measures, &fcols));
                for c in conflicts_ref {
                    if orig
                        .measures
                        .iter()
                        .any(|m| m.eq_ignore_ascii_case(&c.measure_name))
                    {
                        warnings.push(format!(
                            "KPI conflict: '{}' has different formulas across {} models.",
                            c.measure_name,
                            c.definitions.len()
                        ));
                    }
                }
                let (_, stmt) = build_structured_dax(
                    &schema,
                    &orig.measures,
                    &[],
                    &orig.filters,
                    None,
                    None,
                    true,
                    1,
                )
                .unwrap_or_else(|_| (String::new(), format!("Shows {}.", orig.measures.join(", "))));
                let mut proj = json!({
                    "ok": true,
                    "blocked": false,
                    "model": schema.model_name,
                    "workspace": schema.workspace_name,
                    "refresh_gen": schema.refresh_gen,
                    "statement": stmt,
                    "dax": dax,
                    "cached": from_cache,
                    "deduped": false,
                    "row_count": 1,
                    "rows": [Value::Object(row_obj)],
                    "resolved_filters": [],
                    "resolved_measures": [],
                    "warnings": warnings,
                    "fused": true,
                    "fused_count": group_len,
                    "elapsed_ms": elapsed_ms(t0),
                });
                let slot_rules = compact_applicable_rules(
                    ont_for_rules.as_ref(),
                    &schema,
                    &orig.measures,
                    &fcols,
                );
                if !slot_rules.is_empty() {
                    proj["applicable_rules"] = json!(slot_rules);
                }
                if let Some(via) = routed_ref.get(&idx) {
                    proj["routed_model_via"] = json!(via);
                }
                fused_ok_slots += 1;
                out_slots.push((idx, proj));
            }

            if !blank_fallbacks.is_empty() {
                let fb = blank_fallbacks.into_iter().map(|(idx, orig)| async move {
                    let via = routed_ref.get(&idx).cloned();
                    (idx, self.run_one_query(orig, conflicts_ref, via).await)
                });
                out_slots.extend(join_all(fb).await);
            }
            (fused_ok_slots.saturating_sub(1), out_slots)
        });
        let fused_futs = fused_groups.into_iter().map(|group| async move {
            let group_len = group.len();
            let mut merged = group[0].1.clone();
            let mut seen: std::collections::HashSet<String> =
                merged.measures.iter().map(|m| m.to_lowercase()).collect();
            for (_, s) in group.iter().skip(1) {
                for m in &s.measures {
                    if seen.insert(m.to_lowercase()) {
                        merged.measures.push(m.clone());
                    }
                }
            }
            let base = self.run_one_query(merged, conflicts_ref, None).await;
            // Safe partial-failure isolation: if a merged call fails (e.g. one slot had a typo),
            // re-run each slot individually in parallel so valid sibling queries still succeed!
            if !base["ok"].as_bool().unwrap_or(false) {
                let fallback_futs = group.into_iter().map(|(idx, orig)| async move {
                    let via = routed_ref.get(&idx).cloned();
                    (idx, self.run_one_query(orig, conflicts_ref, via).await)
                });
                return (0usize, join_all(fallback_futs).await);
            }
            // Map any resolved ontology synonym ("opex" -> "Total Annual Cost") so projection keeps the resolved column
            let mut syn_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            if let Some(rms) = base["resolved_measures"].as_array() {
                for rm in rms {
                    if let (Some(from), Some(to)) = (rm["from"].as_str(), rm["to"].as_str()) {
                        syn_map.insert(from.to_lowercase(), to.to_string());
                    }
                }
            }
            let ont_for_rules = self.cached_ontology().await;
            let fused_schema = if ont_for_rules
                .as_ref()
                .map(|o| !o.rules.is_empty())
                .unwrap_or(false)
            {
                self.resolve_model(base["model"].as_str().unwrap_or(&group[0].1.model))
                    .await
                    .ok()
            } else {
                None
            };
            let projected_slots = group
                .into_iter()
                .map(|(idx, orig)| {
                    let mut proj = base.clone();
                    // Project only the columns and measures requested by this slot (case-insensitive + resolved synonyms)
                    let mut keep_lower: std::collections::HashSet<String> = orig
                        .measures
                        .iter()
                        .map(|m| m.to_lowercase())
                        .collect();
                    let mut slot_measures: Vec<String> = orig.measures.clone();
                    for m in &orig.measures {
                        if let Some(resolved) = syn_map.get(&m.to_lowercase()) {
                            keep_lower.insert(resolved.to_lowercase());
                            slot_measures.push(resolved.clone());
                        }
                    }
                    for gcol in &orig.group_by {
                        if let Ok((_, c)) = split_table_column(gcol) {
                            keep_lower.insert(c.to_lowercase());
                        }
                        keep_lower.insert(gcol.to_lowercase());
                    }
                    if let Some(rows) = proj["rows"].as_array() {
                        let projected: Vec<Value> = rows
                            .iter()
                            .map(|r| {
                                let Some(obj) = r.as_object() else { return r.clone() };
                                let mut out = Map::new();
                                for (k, v) in obj {
                                    if keep_lower.contains(&k.to_lowercase()) {
                                        out.insert(k.clone(), v.clone());
                                    }
                                }
                                Value::Object(out)
                            })
                            .collect();
                        proj["row_count"] = json!(projected.len());
                        proj["rows"] = Value::Array(projected);
                    }
                    if let Some(sums) = proj.get("returned_rows_sum").and_then(|v| v.as_object()) {
                        let filtered: Map<String, Value> = sums
                            .iter()
                            .filter(|(k, _)| keep_lower.contains(&k.to_lowercase()))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        if filtered.is_empty() {
                            if let Some(obj) = proj.as_object_mut() {
                                obj.remove("returned_rows_sum");
                            }
                        } else {
                            proj["returned_rows_sum"] = Value::Object(filtered);
                        }
                    }
                    if let Some(ref sc) = fused_schema {
                        let slot_cols: Vec<String> = orig
                            .group_by
                            .iter()
                            .chain(orig.filters.iter().map(|f| &f.column))
                            .cloned()
                            .collect();
                        let slot_rules = compact_applicable_rules(
                            ont_for_rules.as_ref(),
                            sc,
                            &slot_measures,
                            &slot_cols,
                        );
                        if slot_rules.is_empty() {
                            if let Some(obj) = proj.as_object_mut() {
                                obj.remove("applicable_rules");
                            }
                        } else {
                            proj["applicable_rules"] = json!(slot_rules);
                        }
                    }
                    proj["fused"] = json!(true);
                    proj["fused_count"] = json!(group_len);
                    if let Some(via) = routed_ref.get(&idx) {
                        proj["routed_model_via"] = json!(via);
                    }
                    (idx, proj)
                })
                .collect::<Vec<_>>();
            (group_len.saturating_sub(1), projected_slots)
        });

        let (single_out, scalar_out, fused_out) = tokio::join!(
            join_all(single_futs),
            join_all(scalar_fused_futs),
            join_all(fused_futs)
        );
        let mut results = vec![Value::Null; n];
        let mut fused_calls_saved = 0usize;
        for (saved, batch) in single_out.into_iter().chain(scalar_out).chain(fused_out) {
            fused_calls_saved += saved;
            for (idx, val) in batch {
                results[idx] = val;
            }
        }

        Ok(json!({
            "batch_count": results.len(),
            "fused_calls_saved": fused_calls_saved,
            "elapsed_ms": elapsed_ms(t0),
            "results": results,
        }))
    }

    /// Resolve cross-model keys (with optional cyclic-safe multi-hop parent-chain BFS) into a TREATAS filter.
    /// Auto-resolves omitted `table`/`key_column`/`target_column` from verified `safe_treatas` ontology links
    /// (blocking `steward_only` links) or live shared keys, and auto-detects `parent_column` when `start_id` is set.
    async fn resolve_cross_model_filter(
        &self,
        cmf: &CrossModelFilter,
        target_model: &str,
    ) -> Result<(FilterSpec, Option<String>)> {
        let src = self.resolve_model(&cmf.from_model).await?;
        let dst = self.resolve_model(target_model).await?;
        let user_hash = self.fabric.auth().user_hash().await?;

        let mut table_in = cmf.table.trim().to_string();
        let mut key_in = cmf.key_column.trim().to_string();
        let mut target_in = cmf.target_column.trim().to_string();
        let mut bridged_via: Option<String> = None;

        if table_in.is_empty() || key_in.is_empty() || target_in.is_empty() {
            let mut resolved_bridge: Option<(String, String, String, String)> = None;
            if let Some(ont) = self.cached_ontology().await {
                let mut safe_links: Vec<(&crate::ontology::OntologyLink, &crate::ontology::ColumnRef, &crate::ontology::ColumnRef)> =
                    Vec::new();
                let mut blocked_links: Vec<&crate::ontology::OntologyLink> = Vec::new();
                for l in &ont.links {
                    if l.scope.as_deref() == Some("intra_model") {
                        continue;
                    }
                    let pair = if l.from.model_id.eq_ignore_ascii_case(&src.model_id)
                        && l.to.model_id.eq_ignore_ascii_case(&dst.model_id)
                    {
                        Some((&l.from, &l.to))
                    } else if l.to.model_id.eq_ignore_ascii_case(&src.model_id)
                        && l.from.model_id.eq_ignore_ascii_case(&dst.model_id)
                    {
                        Some((&l.to, &l.from))
                    } else {
                        None
                    };
                    if let Some((s_ref, d_ref)) = pair {
                        if l.join_safety == "safe_treatas" {
                            safe_links.push((l, s_ref, d_ref));
                        } else {
                            blocked_links.push(l);
                        }
                    }
                }
                if !safe_links.is_empty() {
                    safe_links.sort_by(|a, b| {
                        let rank = |st: &str| match st {
                            "certified" => 0u8,
                            "auto" => 1u8,
                            _ => 2u8,
                        };
                        rank(&a.0.state).cmp(&rank(&b.0.state)).then_with(|| {
                            b.0.verification
                                .overlap_pct
                                .partial_cmp(&a.0.verification.overlap_pct)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                    });
                    let (best_link, s_ref, d_ref) = safe_links[0];
                    resolved_bridge = Some((
                        s_ref.table.clone(),
                        s_ref.column.clone(),
                        format!("{}[{}]", d_ref.table, d_ref.column),
                        format!("ontology:{}:{}", best_link.state, best_link.join_safety),
                    ));
                } else if !blocked_links.is_empty() {
                    bail!(
                        "Blocked unsafe cross-model join between '{}' and '{}': ontology link '{}' is marked '{}' (cannot auto-bridge safely). Certify the link or provide explicit verified columns.",
                        src.model_name,
                        dst.model_name,
                        blocked_links[0].id,
                        blocked_links[0].join_safety
                    );
                }
            }
            if resolved_bridge.is_none() {
                let shared = discover_shared_keys(&[src.clone(), dst.clone()]);
                if let Some((shared_col, _)) = shared.into_iter().next() {
                    let s_col = src
                        .columns
                        .iter()
                        .find(|c| !c.is_hidden && c.name.eq_ignore_ascii_case(&shared_col));
                    let d_col = dst
                        .columns
                        .iter()
                        .find(|c| !c.is_hidden && c.name.eq_ignore_ascii_case(&shared_col));
                    if let (Some(sc), Some(dc)) = (s_col, d_col) {
                        resolved_bridge = Some((
                            sc.table.clone(),
                            sc.name.clone(),
                            format!("{}[{}]", dc.table, dc.name),
                            "auto_shared_key".to_string(),
                        ));
                    }
                }
            }
            let Some((bt, bk, btarget, via)) = resolved_bridge else {
                bail!(
                    "No verified ontology link or shared key found between '{}' and '{}'. Specify table, key_column, and target_column explicitly.",
                    src.model_name,
                    dst.model_name
                );
            };
            if table_in.is_empty() {
                table_in = bt;
            }
            if key_in.is_empty() {
                key_in = bk;
            }
            if target_in.is_empty() {
                target_in = btarget;
            }
            bridged_via = Some(format!(
                "{}:{}[{}] -> {}:{} ({via})",
                src.model_name, table_in, key_in, dst.model_name, target_in
            ));
        }

        let cmf_ont = self.cached_ontology().await;
        let (canon_table, canon_key) =
            resolve_schema_column_with_ont(&src, &table_in, &key_in, cmf_ont.as_ref())?;
        let canon_parent = if let Some(pcol) = cmf.parent_column.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let (_, cp) = resolve_schema_column_with_ont(&src, &canon_table, pcol, cmf_ont.as_ref())?;
            Some(cp)
        } else if cmf.start_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).is_some() {
            discover_parent_chains(std::slice::from_ref(&src))
                .into_iter()
                .find(|pc| {
                    pc.table.eq_ignore_ascii_case(&canon_table)
                        && pc.key_column.eq_ignore_ascii_case(&canon_key)
                })
                .map(|pc| pc.parent_column)
        } else {
            None
        };
        let mut canon_filters = cmf.filters.clone();
        for f in &mut canon_filters {
            let (ct, cc) = resolve_column_spec_with_ont(&src, &f.column, cmf_ont.as_ref())?;
            f.column = format!("{ct}[{cc}]");
        }

        let qt = quote_table(&canon_table);
        let dax = if let Some(pcol) = canon_parent.as_deref() {
            format!("EVALUATE SUMMARIZE({qt}, {qt}[{canon_key}], {qt}[{pcol}])")
        } else {
            let mut fargs: Vec<String> = Vec::new();
            for f in &canon_filters {
                if let Some(expr) = build_filter_expr(&src, f)? {
                    fargs.push(expr);
                }
            }
            if fargs.is_empty() {
                format!("EVALUATE SUMMARIZE({qt}, {qt}[{canon_key}])")
            } else {
                format!(
                    "EVALUATE SUMMARIZECOLUMNS({qt}[{canon_key}], {})",
                    fargs.join(", ")
                )
            }
        };

        let dax_hash = sha256_hex(&dax);
        let rows = if let Some(cached) =
            self.cache
                .get_query_rows(&user_hash, &src.model_id, &src.refresh_gen, &dax_hash)
        {
            cached
        } else {
            let fetched = self
                .fabric
                .execute_dax(&src.workspace_id, &src.model_id, &dax)
                .await?;
            let _ = self
                .cache
                .put_query_rows(&user_hash, &src.model_id, &src.refresh_gen, &dax_hash, &fetched);
            fetched
        };

        let resolved: Vec<String> = if let (Some(pcol), Some(start)) =
            (canon_parent.as_deref(), cmf.start_id.as_deref())
        {
            let edges: Vec<(String, String)> = rows
                .iter()
                .filter_map(|r| {
                    let child = val_as_key(r.get(&canon_key)?)?;
                    let parent = val_as_key(r.get(pcol)?)?;
                    Some((parent, child))
                })
                .collect();
            bfs_chain_ids(&edges, start, cmf.max_hops.clamp(1, 12))
        } else {
            let mut set = std::collections::BTreeSet::new();
            for r in &rows {
                if let Some(k) = r.get(&canon_key).and_then(val_as_key) {
                    set.insert(k);
                }
            }
            set.into_iter().collect()
        };

        Ok((
            FilterSpec {
                column: target_in,
                values: resolved,
                op: "is".to_string(),
            },
            bridged_via,
        ))
    }

    async fn run_one_query(
        &self,
        mut spec: SingleQuerySpec,
        conflicts: &[crate::dax::KpiConflict],
        mut routed_model_via: Option<String>,
    ) -> Value {
        let t0 = Instant::now();
        if spec.model.trim().is_empty() {
            if spec.dax.is_some() {
                return json!({
                    "ok": false,
                    "model": "",
                    "error": "Raw DAX queries require 'model' to be specified.",
                    "elapsed_ms": elapsed_ms(t0),
                });
            }
            match self
                .resolve_model_for_measures(&spec.measures, &spec.group_by, &spec.filters)
                .await
            {
                Ok((schema, via)) => {
                    spec.model = schema.model_name;
                    routed_model_via = Some(via);
                }
                Err(e) => {
                    return json!({
                        "ok": false,
                        "model": "",
                        "error": e.to_string(),
                        "elapsed_ms": elapsed_ms(t0),
                    });
                }
            }
        }
        let mut bridged_from: Option<String> = None;
        let mut bridged_via: Option<String> = None;
        if let Some(cmf) = spec.cross_model_filter.clone() {
            match self.resolve_cross_model_filter(&cmf, &spec.model).await {
                Ok((fspec, via)) => {
                    bridged_from = Some(cmf.from_model.clone());
                    bridged_via = via;
                    // Empty cross-model key intersection MUST return 0 rows instead of silently dropping the filter!
                    if fspec.values.is_empty() {
                        let target_name = self
                            .resolve_model(&spec.model)
                            .await
                            .map(|s| s.model_name)
                            .unwrap_or_else(|_| spec.model.clone());
                        let mut empty_resp = json!({
                            "ok": true,
                            "blocked": false,
                            "model": target_name,
                            "bridged_from": bridged_from,
                            "statement": format!(
                                "Cross-model filter from {} matched 0 keys for {}; returned 0 rows safely without querying unfiltered totals.",
                                cmf.from_model, fspec.column
                            ),
                            "cached": false,
                            "deduped": false,
                            "row_count": 0,
                            "rows": [],
                            "resolved_filters": [],
                            "resolved_measures": [],
                            "warnings": [],
                            "elapsed_ms": elapsed_ms(t0),
                        });
                        if let Some(bv) = bridged_via {
                            empty_resp["bridged_via"] = json!(bv);
                        }
                        if let Some(rv) = routed_model_via {
                            empty_resp["routed_model_via"] = json!(rv);
                        }
                        return empty_resp;
                    }
                    spec.filters.push(fspec);
                }
                Err(e) => {
                    return json!({
                        "ok": false,
                        "model": spec.model,
                        "error": format!("cross_model_filter failed: {e}"),
                        "elapsed_ms": elapsed_ms(t0),
                    })
                }
            }
        }
        let schema = match self.resolve_model(&spec.model).await {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "model": spec.model, "error": e.to_string() }),
        };
        let user_hash = match self.fabric.auth().user_hash().await {
            Ok(h) => h,
            Err(e) => return json!({ "ok": false, "model": schema.model_name, "error": e.to_string() }),
        };

        let mut warnings = Vec::new();
        let mut group_by_disconnected = false;
        if let Some(status) = self.ontology_model_status(&schema.model_id).await {
            if status == "deprecated" {
                warnings.push(format!(
                    "Model '{}' is marked deprecated in the Virtual Ontology; prefer a certified model if available.",
                    schema.model_name
                ));
            }
        }
        let mut resolved_filters: Vec<Value> = Vec::new();
        let mut resolved_measures: Vec<Value> = Vec::new();
        let mut resolved_columns: Vec<Value> = Vec::new();
        let (dax, statement) = if let Some(raw_dax) = spec.dax.as_deref() {
            if let Err(e) = validate_readonly_dax(raw_dax, &schema) {
                return json!({
                    "ok": false,
                    "blocked": true,
                    "model": schema.model_name,
                    "error": e.to_string(),
                    "elapsed_ms": elapsed_ms(t0),
                });
            }
            // Enforce certified/overlay non_additive SUM/SUMX blocks even if model DAX was hidden
            if self.ontology_source.is_some() {
                let upper = raw_dax.to_uppercase();
                if upper.contains("SUM(") || upper.contains("SUMX(") {
                    for m in &schema.measures {
                        let bracket = format!("[{}]", m.name.to_uppercase());
                        if upper.contains(&bracket) {
                            if let Some(safety) = self.ontology_metric_safety(&schema.model_id, &m.name).await {
                                if safety.additivity == "non_additive" {
                                    return json!({
                                        "ok": false,
                                        "blocked": true,
                                        "model": schema.model_name,
                                        "error": format!(
                                            "Blocked by ontology safety: '{}' is marked non_additive ({}), so SUM/SUMX is refused.",
                                            m.name, safety.detected_by
                                        ),
                                        "elapsed_ms": elapsed_ms(t0),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            (raw_dax.trim().to_string(), format!("Executed read-only DAX against {}.", schema.model_name))
        } else {
            // Auto-resolve exact casing or unambiguous Virtual Ontology metric synonyms (e.g. "opex" -> "Total Annual Cost")
            // and fail fast (< 0.1 ms, 0 HTTP calls) on unknown measures or columns!
            for m in &mut spec.measures {
                if let Some(exact) = self.resolve_measure_name(&schema, m).await {
                    if exact != *m {
                        resolved_measures.push(json!({ "from": m.clone(), "to": exact.clone() }));
                        if spec.sort_by.as_deref().map(|s| s.eq_ignore_ascii_case(m)).unwrap_or(false) {
                            spec.sort_by = Some(exact.clone());
                        }
                        *m = exact;
                    }
                } else if !schema.measures.is_empty() {
                    let avail: Vec<&str> = schema
                        .measures
                        .iter()
                        .filter(|x| !x.is_hidden)
                        .map(|x| x.name.as_str())
                        .collect();
                    return json!({
                        "ok": false,
                        "model": schema.model_name,
                        "error": format_not_found("Measure", m, &schema.model_name, &avail),
                        "elapsed_ms": elapsed_ms(t0),
                    });
                }
            }
            // Deduplicate canonicalized measures (e.g. ["Sales", "sales"] or synonym + exact name)
            // so SUMMARIZECOLUMNS never fails with HTTP 400 duplicate column name!
            dedup_ci(&mut spec.measures);

            // Pre-flight validate & case/ontology-canonicalize group_by and filter columns (supports
            // Table[Column], Concept[Property], Concept.Column, bare concept, or bare column) so fuzzy
            // dim_cache lookups and DAX always match exact schema casing with 0 wasted Fabric HTTP calls.
            let query_ont = self.cached_ontology().await;
            for g in &mut spec.group_by {
                let raw_g = g.clone();
                match resolve_column_spec_with_ont(&schema, &raw_g, query_ont.as_ref()) {
                    Ok((ct, cc)) => {
                        let canon = format!("{ct}[{cc}]");
                        if resolve_column_spec(&schema, &raw_g).is_err() {
                            resolved_columns.push(json!({ "from": raw_g, "to": canon }));
                        }
                        *g = canon;
                    }
                    Err(e) => {
                        return json!({
                            "ok": false,
                            "model": schema.model_name,
                            "error": e.to_string(),
                            "elapsed_ms": elapsed_ms(t0),
                        });
                    }
                }
            }
            dedup_ci(&mut spec.group_by);
            for f in &mut spec.filters {
                let raw_f = f.column.clone();
                match resolve_column_spec_with_ont(&schema, &raw_f, query_ont.as_ref()) {
                    Ok((ct, cc)) => {
                        let canon = format!("{ct}[{cc}]");
                        if resolve_column_spec(&schema, &raw_f).is_err() {
                            resolved_columns.push(json!({ "from": raw_f, "to": canon }));
                        }
                        f.column = canon;
                    }
                    Err(e) => {
                        return json!({
                            "ok": false,
                            "model": schema.model_name,
                            "error": e.to_string(),
                            "elapsed_ms": elapsed_ms(t0),
                        });
                    }
                }
            }
            if let Some(sb) = spec.sort_by.as_mut() {
                if let Some(exact) = self.resolve_measure_name(&schema, sb).await {
                    *sb = exact;
                } else if let Ok((ct, cc)) = resolve_column_spec_with_ont(&schema, sb, query_ont.as_ref()) {
                    *sb = format!("{ct}[{cc}]");
                }
            }

            // Auto-resolve fuzzy string filter spellings against user-scoped dim_cache (<0.1ms, zero extra calls)
            for f in &mut spec.filters {
                if !matches!(f.op.to_lowercase().as_str(), "is" | "is_not") {
                    continue;
                }
                let Ok((ft, fc)) = split_table_column(&f.column) else { continue };
                let Some(prof) = self.cache.get_dim_profile(&user_hash, &schema.model_id, &schema.refresh_gen, &ft, &fc) else {
                    continue;
                };
                let Some(real_vals) = prof["values"].as_array() else { continue };
                let real_strs: Vec<&str> = real_vals.iter().filter_map(|v| v.as_str()).collect();
                for v in &mut f.values {
                    if let Some(mval) = match_filter_value(v, &real_strs) {
                        resolved_filters.push(json!({ "column": f.column, "from": v.clone(), "to": mval }));
                        *v = mval.to_string();
                    }
                }
            }

            // Check active relationship reachability BEFORE hitting Fabric
            let group_reach_warnings = check_reachability(&schema, &spec.measures, &spec.group_by);
            group_by_disconnected = !group_reach_warnings.is_empty();
            let filter_cols: Vec<String> = spec.filters.iter().map(|f| f.column.clone()).collect();
            warnings.extend(group_reach_warnings);
            warnings.extend(check_reachability(&schema, &spec.measures, &filter_cols));

            // Warn if grouping a semi_additive_time measure across a time axis
            let time_groups: Vec<&str> = spec
                .group_by
                .iter()
                .filter(|g| is_time_column(&schema, g))
                .map(String::as_str)
                .collect();
            if !time_groups.is_empty() {
                for mname in &spec.measures {
                    if let Some(safety) = self.ontology_metric_safety(&schema.model_id, mname).await {
                        if safety.additivity == "semi_additive_time" {
                            warnings.push(format!(
                                "Semi-additive over time: '{}' ({}) should not be summed across {}.",
                                mname,
                                safety.detected_by,
                                time_groups.join(", ")
                            ));
                        }
                    }
                }
            }

            // Flag cross-model KPI conflicts so agents never guess silently
            for mname in &spec.measures {
                if let Some(c) = conflicts
                    .iter()
                    .find(|c| c.measure_name.eq_ignore_ascii_case(mname))
                {
                    let others: Vec<_> = c
                        .definitions
                        .iter()
                        .filter(|d| !d.model.eq_ignore_ascii_case(&schema.model_name))
                        .map(|d| format!("{} ({})", d.model, d.expression))
                        .collect();
                    if !others.is_empty() {
                        warnings.push(format!(
                            "KPI conflict: '{}' is also defined differently in {}.",
                            mname,
                            others.join("; ")
                        ));
                    }
                }
            }

            match build_structured_dax(
                &schema,
                &spec.measures,
                &spec.group_by,
                &spec.filters,
                spec.top,
                spec.sort_by.as_deref(),
                spec.descending,
                spec.max_rows,
            ) {
                Ok(pair) => pair,
                Err(e) => return json!({ "ok": false, "model": schema.model_name, "error": e.to_string() }),
            }
        };

        let norm_dax = dax.split_whitespace().collect::<Vec<_>>().join(" ");
        let dax_hash = sha256_hex(&norm_dax);

        // Resolve applicable business rules inline (0 overhead & omitted when no rules exist)
        let applicable_rules: Vec<Value> = match self.cached_ontology().await {
            Some(ref ont) if !ont.rules.is_empty() => {
                if let Some(raw_dax) = spec.dax.as_deref() {
                    let upper = raw_dax.to_uppercase();
                    let ms: Vec<String> = schema
                        .measures
                        .iter()
                        .filter(|m| upper.contains(&format!("[{}]", m.name.to_uppercase())))
                        .map(|m| m.name.clone())
                        .collect();
                    let cs: Vec<String> = schema
                        .columns
                        .iter()
                        .filter(|c| upper.contains(&format!("[{}]", c.name.to_uppercase())))
                        .map(|c| format!("{}[{}]", c.table, c.name))
                        .collect();
                    compact_applicable_rules(Some(ont), &schema, &ms, &cs)
                } else {
                    let cols: Vec<String> = spec
                        .group_by
                        .iter()
                        .chain(spec.filters.iter().map(|f| &f.column))
                        .cloned()
                        .collect();
                    compact_applicable_rules(Some(ont), &schema, &spec.measures, &cols)
                }
            }
            _ => Vec::new(),
        };

        // Pre-compute strictly-additive measure names for `returned_rows_sum` (never sums ratios,
        // disconnected tables, or Calculation Groups like Current + YTD + PY + YoY %!)
        let group_by_unsafe_to_sum = spec.dax.is_none()
            && (group_by_disconnected
                || spec.group_by.iter().any(|g| {
                    let tl = split_table_column(g)
                        .map(|(t, _)| t.to_lowercase())
                        .unwrap_or_default();
                    tl.contains("time intelligence")
                        || tl.contains("calculation group")
                        || tl.contains("calc group")
                }));
        let mut additive_measures: Vec<String> = Vec::new();
        if spec.dax.is_none() && !group_by_unsafe_to_sum {
            for mname in &spec.measures {
                let schema_add = schema
                    .measures
                    .iter()
                    .find(|m| m.name.eq_ignore_ascii_case(mname))
                    .map(crate::dax::is_measure_additive)
                    .unwrap_or(false);
                if !schema_add {
                    continue;
                }
                let ont_blocks = self
                    .ontology_metric_safety(&schema.model_id, mname)
                    .await
                    .map(|s| s.additivity != "additive")
                    .unwrap_or(false);
                if !ont_blocks {
                    additive_measures.push(mname.clone());
                }
            }
        }
        let compute_row_sums = |rows: &[Map<String, Value>]| -> Option<Map<String, Value>> {
            if rows.len() <= 1 || additive_measures.is_empty() {
                return None;
            }
            let mut sums = Map::new();
            for mname in &additive_measures {
                let mut total = 0.0f64;
                let mut count = 0usize;
                for r in rows {
                    if let Some(v) = r.get(mname).and_then(|x| x.as_f64()) {
                        total += v;
                        count += 1;
                    }
                }
                if count > 0 {
                    let rounded = (total * 1_000_000.0).round() / 1_000_000.0;
                    sums.insert(mname.clone(), json!(rounded));
                }
            }
            if sums.is_empty() { None } else { Some(sums) }
        };

        let max_rows_cap = spec.max_rows.clamp(1, 10_000);
        let effective_cap = spec.top.unwrap_or(max_rows_cap).clamp(1, 10_000);
        // 1. Check user+model+refresh-scoped cache (< 1 ms hit!)
        if let Some(mut rows) =
            self.cache
                .get_query_rows(&user_hash, &schema.model_id, &schema.refresh_gen, &dax_hash)
        {
            let raw_len = rows.len();
            let raw_dax_truncated = spec.dax.is_some() && raw_len > max_rows_cap;
            if raw_dax_truncated {
                rows.truncate(max_rows_cap);
                warnings.push(format!(
                    "Raw DAX returned {raw_len} rows, truncated to max_rows ({max_rows_cap}). Add TOPN/ORDER BY in DAX or raise max_rows."
                ));
            }
            let row_sums = compute_row_sums(&rows);
            let grouped_truncated = spec.dax.is_none()
                && !spec.group_by.is_empty()
                && rows.len() >= effective_cap;
            if grouped_truncated && spec.top.is_none() {
                warnings.push(format!(
                    "Result hit max_rows cap ({effective_cap}); additional rows were omitted, so returned_rows_sum covers only the returned rows, not the full grand total. Pass top or filters to narrow, or omit group_by for the exact total."
                ));
            }
            let is_truncated = raw_dax_truncated || grouped_truncated;
            let mut resp = json!({
                "ok": true,
                "model": schema.model_name,
                "workspace": schema.workspace_name,
                "refresh_gen": schema.refresh_gen,
                "statement": statement,
                "dax": compact_dax_preview(&norm_dax),
                "cached": true,
                "row_count": rows.len(),
                "rows": rows,
                "elapsed_ms": elapsed_ms(t0),
            });
            if is_truncated {
                resp["truncated"] = json!(true);
            }
            if rows.is_empty()
                && spec.dax.is_none()
                && spec.cross_model_filter.is_none()
                && !spec.filters.is_empty()
            {
                let hints = self.cached_empty_filter_hints(&user_hash, &schema, &spec.filters);
                if !hints.is_empty() {
                    resp["filter_hints"] = json!(hints);
                }
            }
            if let Some(sums) = row_sums {
                resp["returned_rows_sum"] = Value::Object(sums);
            }
            if let Some(bf) = bridged_from {
                resp["bridged_from"] = json!(bf);
            }
            if let Some(bv) = bridged_via {
                resp["bridged_via"] = json!(bv);
            }
            if let Some(rv) = routed_model_via {
                resp["routed_model_via"] = json!(rv);
            }
            if !resolved_filters.is_empty() {
                resp["resolved_filters"] = json!(resolved_filters);
            }
            if !resolved_measures.is_empty() {
                resp["resolved_measures"] = json!(resolved_measures);
            }
            if !resolved_columns.is_empty() {
                resp["resolved_columns"] = json!(resolved_columns);
            }
            if !warnings.is_empty() {
                resp["warnings"] = json!(warnings);
            }
            if !applicable_rules.is_empty() {
                resp["applicable_rules"] = json!(applicable_rules);
            }
            return resp;
        }

        // 2. Live execution with in-flight deduplication
        let inflight_key = format!("{}:{}:{}:{}", user_hash, schema.model_id, schema.refresh_gen, dax_hash);
        let fabric = self.fabric.clone();
        let ws_id = schema.workspace_id.clone();
        let model_id = schema.model_id.clone();
        let dax_run = dax.clone();

        let (rows, deduped) = match self
            .cache
            .run_deduped(inflight_key, move || async move {
                fabric.execute_dax(&ws_id, &model_id, &dax_run).await
            })
            .await
        {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "model": schema.model_name,
                    "dax": compact_dax_preview(&norm_dax),
                    "error": e.to_string(),
                    "warnings": warnings,
                    "elapsed_ms": elapsed_ms(t0),
                })
            }
        };

        // Keep full rows (up to hard 10,000 safety cap) for raw DAX cache storage so a small
        // `max_rows` call (e.g. max_rows=3) never poisons query_cache for later larger `max_rows` calls.
        let cacheable_rows: Vec<Map<String, Value>> = if spec.dax.is_some() {
            rows.into_iter().take(10_000).collect()
        } else {
            rows.into_iter().take(max_rows_cap).collect()
        };
        let raw_len = cacheable_rows.len();
        let raw_dax_truncated = spec.dax.is_some() && raw_len > max_rows_cap;
        let mut capped: Vec<Map<String, Value>> = if raw_dax_truncated {
            cacheable_rows.iter().take(max_rows_cap).cloned().collect()
        } else {
            cacheable_rows.clone()
        };
        let mut final_statement = statement;
        let mut final_norm_dax = norm_dax;
        let mut filter_hints: Vec<Value> = Vec::new();
        let mut healed_from_empty = false;

        // 2b. Lazy zero-row filter recovery (0 overhead when rows > 0):
        //     If a structured filtered query returns 0 rows on a cold dim_cache, peek the string
        //     `is` filter column(s) once (warming dim_cache): auto-heal unique matches like
        //     "2009" -> "CY 2009" or "Cameras" -> "Cameras and camcorders" on Turn 1, or attach
        //     compact `filter_hints` with valid_values when no unique match exists.
        if capped.is_empty()
            && spec.dax.is_none()
            && spec.cross_model_filter.is_none()
            && !spec.filters.is_empty()
        {
            let (healed_filters, new_resolved, hints) = self
                .try_recover_empty_filters(&user_hash, &schema, &spec.filters)
                .await;
            if !new_resolved.is_empty() {
                if let Ok((healed_dax, healed_stmt)) = build_structured_dax(
                    &schema,
                    &spec.measures,
                    &spec.group_by,
                    &healed_filters,
                    spec.top,
                    spec.sort_by.as_deref(),
                    spec.descending,
                    spec.max_rows,
                ) {
                    let h_norm = healed_dax.split_whitespace().collect::<Vec<_>>().join(" ");
                    let h_hash = sha256_hex(&h_norm);
                    let h_rows_opt = if let Some(c_rows) = self.cache.get_query_rows(
                        &user_hash,
                        &schema.model_id,
                        &schema.refresh_gen,
                        &h_hash,
                    ) {
                        Some(c_rows)
                    } else if let Ok(live_rows) = self
                        .fabric
                        .execute_dax(&schema.workspace_id, &schema.model_id, &healed_dax)
                        .await
                    {
                        let h_capped: Vec<Map<String, Value>> = live_rows
                            .into_iter()
                            .take(spec.max_rows.clamp(1, 10_000))
                            .collect();
                        let _ = self.cache.put_query_rows(
                            &user_hash,
                            &schema.model_id,
                            &schema.refresh_gen,
                            &h_hash,
                            &h_capped,
                        );
                        Some(h_capped)
                    } else {
                        None
                    };
                    if let Some(h_capped) = h_rows_opt {
                        capped = h_capped;
                        final_statement = healed_stmt;
                        final_norm_dax = h_norm;
                        resolved_filters.extend(new_resolved);
                        healed_from_empty = true;
                    }
                }
            } else {
                filter_hints = hints;
            }
        }

        if !healed_from_empty {
            let to_store = if spec.dax.is_some() {
                &cacheable_rows
            } else {
                &capped
            };
            let _ = self.cache.put_query_rows(
                &user_hash,
                &schema.model_id,
                &schema.refresh_gen,
                &dax_hash,
                to_store,
            );
        }
        let row_sums = compute_row_sums(&capped);
        if raw_dax_truncated {
            warnings.push(format!(
                "Raw DAX returned {raw_len} rows, truncated to max_rows ({max_rows_cap}). Add TOPN/ORDER BY in DAX or raise max_rows."
            ));
        }
        let grouped_truncated = spec.dax.is_none()
            && !spec.group_by.is_empty()
            && capped.len() >= effective_cap;
        if grouped_truncated && spec.top.is_none() {
            warnings.push(format!(
                "Result hit max_rows cap ({effective_cap}); additional rows were omitted, so returned_rows_sum covers only the returned rows, not the full grand total. Pass top or filters to narrow, or omit group_by for the exact total."
            ));
        }
        let is_truncated = raw_dax_truncated || grouped_truncated;

        let mut resp = json!({
            "ok": true,
            "model": schema.model_name,
            "workspace": schema.workspace_name,
            "refresh_gen": schema.refresh_gen,
            "statement": final_statement,
            "dax": compact_dax_preview(&final_norm_dax),
            "cached": false,
            "row_count": capped.len(),
            "rows": capped,
            "elapsed_ms": elapsed_ms(t0),
        });
        if is_truncated {
            resp["truncated"] = json!(true);
        }
        if deduped {
            resp["deduped"] = json!(true);
        }
        if let Some(sums) = row_sums {
            resp["returned_rows_sum"] = Value::Object(sums);
        }
        if !filter_hints.is_empty() {
            resp["filter_hints"] = json!(filter_hints);
        }
        if let Some(bf) = bridged_from {
            resp["bridged_from"] = json!(bf);
        }
        if let Some(bv) = bridged_via {
            resp["bridged_via"] = json!(bv);
        }
        if let Some(rv) = routed_model_via {
            resp["routed_model_via"] = json!(rv);
        }
        if !resolved_filters.is_empty() {
            resp["resolved_filters"] = json!(resolved_filters);
        }
        if !resolved_measures.is_empty() {
            resp["resolved_measures"] = json!(resolved_measures);
        }
        if !resolved_columns.is_empty() {
            resp["resolved_columns"] = json!(resolved_columns);
        }
        if !warnings.is_empty() {
            resp["warnings"] = json!(warnings);
        }
        if !applicable_rules.is_empty() {
            resp["applicable_rules"] = json!(applicable_rules);
        }
        resp
    }

    fn cached_empty_filter_hints(
        &self,
        user_hash: &str,
        schema: &ModelSchema,
        filters: &[FilterSpec],
    ) -> Vec<Value> {
        let mut hints = Vec::new();
        for f in filters.iter().take(3) {
            if !f.op.eq_ignore_ascii_case("is") {
                continue;
            }
            let Ok((ft, fc)) = split_table_column(&f.column) else { continue };
            let Some(prof) = self
                .cache
                .get_dim_profile(user_hash, &schema.model_id, &schema.refresh_gen, &ft, &fc)
            else {
                continue;
            };
            if prof["truncated"].as_bool().unwrap_or(false) {
                continue;
            }
            let Some(vals) = prof["values"].as_array() else { continue };
            let real_strs: Vec<&str> = vals.iter().filter_map(|v| v.as_str()).collect();
            let unmatched: Vec<&String> = f
                .values
                .iter()
                .filter(|v| !real_strs.contains(&v.as_str()))
                .collect();
            if !unmatched.is_empty() && !real_strs.is_empty() {
                hints.push(json!({
                    "column": f.column,
                    "unmatched": unmatched,
                    "valid_values": real_strs.into_iter().take(15).collect::<Vec<_>>(),
                }));
            }
        }
        hints
    }

    async fn try_recover_empty_filters(
        &self,
        user_hash: &str,
        schema: &ModelSchema,
        filters: &[FilterSpec],
    ) -> (Vec<FilterSpec>, Vec<Value>, Vec<Value>) {
        let mut healed = filters.to_vec();
        let mut resolved = Vec::new();
        let mut hints = Vec::new();

        for f in healed.iter_mut().take(3) {
            if !f.op.eq_ignore_ascii_case("is") {
                continue;
            }
            let Ok((ft, fc)) = split_table_column(&f.column) else { continue };
            let is_str_col = schema
                .columns
                .iter()
                .find(|c| c.table.eq_ignore_ascii_case(&ft) && c.name.eq_ignore_ascii_case(&fc))
                .map(|c| matches!(c.data_type.to_lowercase().as_str(), "string" | "text"))
                .unwrap_or(false);
            if !is_str_col {
                continue;
            }
            let prof = if let Some(cached) = self
                .cache
                .get_dim_profile(user_hash, &schema.model_id, &schema.refresh_gen, &ft, &fc)
            {
                cached
            } else {
                match self.peek_inner(&schema.model_name, &ft, &fc, None, 50, false).await {
                    Ok(p) => p,
                    Err(_) => continue,
                }
            };
            let truncated = prof["truncated"].as_bool().unwrap_or(false);
            let real_strs: Vec<String> = prof["values"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToString::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let real_refs: Vec<&str> = real_strs.iter().map(String::as_str).collect();
            let mut unmatched: Vec<String> = Vec::new();
            let mut suggested: Vec<String> = Vec::new();

            for v in &mut f.values {
                if real_refs.contains(&v.as_str()) {
                    continue;
                }
                if !truncated {
                    if let Some(mval) = match_filter_value(v, &real_refs) {
                        resolved.push(json!({ "column": f.column, "from": v.clone(), "to": mval }));
                        *v = mval.to_string();
                        continue;
                    }
                    unmatched.push(v.clone());
                } else {
                    // High-cardinality column: run bounded server-side CONTAINSSTRING peek
                    if let Ok(sp) = self.peek_inner(&schema.model_name, &ft, &fc, Some(v), 15, false).await {
                        let svals: Vec<String> = sp["values"]
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.as_str().map(ToString::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if svals.len() == 1 {
                            resolved.push(json!({ "column": f.column, "from": v.clone(), "to": svals[0] }));
                            *v = svals[0].clone();
                            continue;
                        }
                        if !svals.is_empty() {
                            unmatched.push(v.clone());
                            for sv in svals.into_iter().take(10) {
                                if !suggested.contains(&sv) {
                                    suggested.push(sv);
                                }
                            }
                            continue;
                        }
                    }
                    unmatched.push(v.clone());
                }
            }
            if !unmatched.is_empty() {
                let valid = if !suggested.is_empty() {
                    suggested
                } else {
                    real_strs.into_iter().take(15).collect()
                };
                if !valid.is_empty() {
                    hints.push(json!({
                        "column": f.column,
                        "unmatched": unmatched,
                        "valid_values": valid,
                    }));
                }
            }
        }
        (healed, resolved, hints)
    }

    /// Tool 4: `explain` — single-shot parallel top-drivers breakdown, period-over-period variance
    /// attribution (`compare_filters`), non-additive guard (+ math check), and why-is-this-blank diagnosis.
    pub async fn explain(
        &self,
        model_name: &str,
        measure_name: &str,
        mut filters: Vec<FilterSpec>,
        mut compare_filters: Vec<FilterSpec>,
        decompose_by: Option<&str>,
        top_k: usize,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let (schema, routed_model_via) = if model_name.trim().is_empty() {
            let group_slice: Vec<String> = decompose_by
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .into_iter()
                .collect();
            let mut all_f = filters.clone();
            all_f.extend(compare_filters.iter().cloned());
            let (s, via) = self
                .resolve_model_for_measures(
                    &[measure_name.to_string()],
                    &group_slice,
                    &all_f,
                )
                .await?;
            (s, Some(via))
        } else {
            (self.resolve_model(model_name).await?, None)
        };
        let target_name = self
            .resolve_measure_name(&schema, measure_name)
            .await
            .unwrap_or_else(|| measure_name.to_string());
        let measure = schema
            .measures
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(&target_name))
            .ok_or_else(|| {
                let avail: Vec<&str> = schema
                    .measures
                    .iter()
                    .filter(|x| !x.is_hidden)
                    .map(|x| x.name.as_str())
                    .collect();
                anyhow!("{}", format_not_found("Measure", measure_name, &schema.model_name, &avail))
            })?
            .clone();

        // Pre-flight validate & case/ontology-canonicalize filters, compare_filters, and decompose_by (0 wasted HTTP calls on typos)
        let explain_ont = self.cached_ontology().await;
        for f in filters.iter_mut().chain(compare_filters.iter_mut()) {
            let (ct, cc) = resolve_column_spec_with_ont(&schema, &f.column, explain_ont.as_ref())?;
            f.column = format!("{ct}[{cc}]");
        }
        let canon_decompose = if let Some(col) = decompose_by.map(str::trim).filter(|s| !s.is_empty()) {
            let (ct, cc) = resolve_column_spec_with_ont(&schema, col, explain_ont.as_ref())?;
            Some(format!("{}[{}]", quote_table(&ct), cc))
        } else {
            None
        };

        // Pre-flight check ontology additivity & rank candidate dimensions locally (0 HTTP calls)
        // so additive single-period and YoY explains can run in 1 fused UNION HTTP call instead of 5-10 calls across 2 waves.
        let ont_safety = self.ontology_metric_safety(&schema.model_id, &measure.name).await;
        let overlay_non_additive = ont_safety
            .as_ref()
            .map(|s| s.additivity == "non_additive")
            .unwrap_or(false);
        let overlay_semi_additive_time = ont_safety
            .as_ref()
            .map(|s| s.additivity == "semi_additive_time")
            .unwrap_or(false);
        let k = top_k.clamp(1, 25);
        let explicit_decompose = canon_decompose.is_some();
        let candidates: Vec<String> = if let Some(ref col) = canon_decompose {
            vec![col.clone()]
        } else {
            // Skip columns already pinned to a single value by `filters` (they would only echo 1 row at 100%!)
            let pinned_cols: std::collections::HashSet<String> = filters
                .iter()
                .filter(|f| {
                    let op = f.op.trim().to_lowercase();
                    (op.is_empty() || op == "is") && f.values.len() == 1
                })
                .filter(|f| {
                    if compare_filters.is_empty() {
                        true
                    } else {
                        compare_filters.iter().any(|cf| {
                            let cop = cf.op.trim().to_lowercase();
                            (cop.is_empty() || cop == "is")
                                && cf.column.eq_ignore_ascii_case(&f.column)
                                && cf.values.len() == 1
                                && cf.values[0].eq_ignore_ascii_case(&f.values[0])
                        })
                    }
                })
                .map(|f| f.column.to_lowercase())
                .collect();
            // Star-schema topology: conformed dimension tables sit on the `to_table` ("one") side
            // of active relationships (`in_degree > 0`), whereas fact/simulation tables have `in_degree == 0`.
            let mut in_degree: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for r in &schema.relationships {
                if r.is_active {
                    *in_degree.entry(r.to_table.to_lowercase()).or_insert(0) += 1;
                }
            }
            let has_non_time_star_dims = schema.columns.iter().any(|c| {
                let dl = c.data_type.to_lowercase();
                if c.is_hidden || c.is_key || !(dl == "string" || dl == "text") {
                    return false;
                }
                let tl = c.table.to_lowercase();
                in_degree.get(&tl).copied().unwrap_or(0) > 0
                    && !is_time_column(&schema, &format!("{}[{}]", quote_table(&c.table), c.name))
            });
            let mut ranked: Vec<(u8, usize, String, String, String)> = schema
                .columns
                .iter()
                .filter(|c| {
                    let dl = c.data_type.to_lowercase();
                    let nl = c.name.to_lowercase();
                    let is_noisy_text = [
                        "note", "audit", "comment", "desc", "log", "memo", "email", "phone",
                        "url", "uri", "address", "json", "xml", "hash", "guid", "uuid", "token",
                        "path", "batch",
                    ]
                    .iter()
                    .any(|kw| nl.contains(kw));
                    !c.is_hidden
                        && !c.is_key
                        && !is_noisy_text
                        && (dl == "string" || dl == "text")
                        && !nl.ends_with("id")
                        && !nl.ends_with("identifier")
                        && !nl.ends_with("key")
                        && !nl.ends_with("code")
                        && !nl.ends_with("number")
                        && !pinned_cols.contains(&format!("{}[{}]", c.table, c.name).to_lowercase())
                })
                .filter_map(|c| {
                    let col = format!("{}[{}]", quote_table(&c.table), c.name);
                    let is_time = is_time_column(&schema, &col);
                    if (overlay_semi_additive_time || !compare_filters.is_empty()) && is_time {
                        return None;
                    }
                    if !check_reachability(&schema, std::slice::from_ref(&measure.name), std::slice::from_ref(&col)).is_empty() {
                        return None;
                    }
                    let tl = c.table.to_lowercase();
                    let nl = c.name.to_lowercase();
                    let tbl_in_deg = in_degree.get(&tl).copied().unwrap_or(0);
                    let is_dim = !c.table.eq_ignore_ascii_case(&measure.table)
                        && (!has_non_time_star_dims || tbl_in_deg > 0);
                    let is_primary_exec = matches!(nl.as_str(), "region" | "category" | "segment" | "department")
                        || nl.ends_with(" category")
                        || nl.ends_with("_category")
                        || nl.ends_with(" category name")
                        || nl.ends_with(" region")
                        || nl.ends_with(" segment")
                        || nl.ends_with(" department");
                    let is_secondary_exec = matches!(
                        nl.as_str(),
                        "channel"
                            | "country"
                            | "state"
                            | "brand"
                            | "subcategory"
                            | "division"
                            | "type"
                            | "kind"
                            | "sku"
                            | "status"
                            | "group"
                            | "group_name"
                            | "vendor"
                            | "merchant"
                            | "supplier"
                            | "product"
                            | "store"
                            | "territory"
                            | "team"
                            | "location"
                            | "continent"
                            | "class"
                            | "cost center"
                            | "cost_center"
                            | "expense type"
                            | "expense_type"
                            | "business unit"
                            | "business_unit"
                            | "workspace name"
                            | "capacity name"
                            | "operation name"
                    ) || nl.ends_with(" type")
                        || nl.ends_with("_type")
                        || nl.ends_with(" type name")
                        || nl.ends_with(" kind")
                        || nl.ends_with("_kind")
                        || nl.ends_with(" state")
                        || nl.ends_with(" state name")
                        || nl.ends_with(" status")
                        || nl.ends_with(" status name")
                        || nl.ends_with(" group")
                        || nl.ends_with(" brand");
                    let is_high_card_name = nl.ends_with("name")
                        && !is_primary_exec
                        && !is_secondary_exec
                        && !nl.contains("month")
                        && !nl.contains("day");
                    let prio = if is_time {
                        6
                    } else {
                        match (is_dim, is_primary_exec, is_secondary_exec, is_high_card_name) {
                            (true, true, _, _) => 0,
                            (true, false, true, _) => 1,
                            (true, false, false, false) => 2,
                            (false, true, _, _) | (false, false, true, _) => 3,
                            (true, false, false, true) => 4,
                            _ => 5,
                        }
                    };
                    Some((prio, tbl_in_deg, tl, dim_concept(&c.name), col))
                })
                .collect();
            ranked.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.4.cmp(&b.4)));
            // Never let time columns (e.g. Dates[Day Name]) hijack single-period driver explains
            // when any non-time business dimension exists
            let ranked: Vec<(u8, usize, String, String, String)> = if ranked.iter().any(|r| r.0 < 6) {
                ranked.into_iter().filter(|r| r.0 < 6).collect()
            } else {
                ranked
            };
            // Pick 1 executive dimension (prio <= 1) per distinct table AND distinct concept first
            // (so 3-4 duplicate Region columns across tables never starve Workspace/Item/SKU/Category),
            // then remaining executive dimensions with distinct concepts, before falling back.
            let mut cols: Vec<String> = Vec::with_capacity(4);
            let mut used_tables: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut used_concepts: std::collections::HashSet<String> = std::collections::HashSet::new();
            for (prio, _, tbl, concept, col) in &ranked {
                if cols.len() >= 4 || *prio > 1 {
                    break;
                }
                if !used_tables.contains(tbl) && !used_concepts.contains(concept) {
                    used_tables.insert(tbl.clone());
                    used_concepts.insert(concept.clone());
                    cols.push(col.clone());
                }
            }
            for (prio, _, tbl, concept, col) in &ranked {
                if cols.len() >= 4 || *prio > 1 {
                    break;
                }
                if !cols.contains(col) && used_concepts.insert(concept.clone()) {
                    used_tables.insert(tbl.clone());
                    cols.push(col.clone());
                }
            }
            for (_, _, tbl, concept, col) in &ranked {
                if cols.len() >= 4 {
                    break;
                }
                if !cols.contains(col) && !used_tables.contains(tbl) && !used_concepts.contains(concept) {
                    used_tables.insert(tbl.clone());
                    used_concepts.insert(concept.clone());
                    cols.push(col.clone());
                }
            }
            for (_, _, _, _, col) in ranked {
                if cols.len() >= 4 {
                    break;
                }
                if !cols.contains(&col) {
                    cols.push(col);
                }
            }
            if cols.is_empty() {
                if let Some(c) = schema.columns.iter().find(|c| !c.is_hidden) {
                    cols.push(format!("{}[{}]", quote_table(&c.table), c.name));
                }
            }
            cols
        };

        let explain_cap = if compare_filters.is_empty() {
            (k * 4).clamp(25, 100)
        } else {
            (k * 4).clamp(20, 100)
        };
        let semi_time_blocked = overlay_semi_additive_time
            && canon_decompose
                .as_deref()
                .map(|c| is_time_column(&schema, c))
                .unwrap_or(false);
        let can_try_fused = crate::dax::is_measure_additive(&measure)
            && !overlay_non_additive
            && !semi_time_blocked
            && !candidates.is_empty();
        let mut fused_outcome = if can_try_fused {
            self.try_fused_explain(
                &schema,
                &measure.name,
                &candidates,
                &filters,
                &compare_filters,
                explain_cap,
            )
            .await
        } else {
            FusedExplainOutcome::Fallback
        };

        // If single-period fused UNION saw a blank result with filters, attempt cold-cache filter
        // auto-healing directly without burning a duplicate `cell_spec` HTTP round-trip!
        let mut healed_from_blank: Vec<Value> = Vec::new();
        let mut confirmed_blank_from_fused = false;
        if matches!(fused_outcome, FusedExplainOutcome::BlankCurrent) && compare_filters.is_empty() {
            if !filters.is_empty() {
                if let Ok(uh) = self.fabric.auth().user_hash().await {
                    let (healed_f, new_resolved, _hints) = self
                        .try_recover_empty_filters(&uh, &schema, &filters)
                        .await;
                    if !new_resolved.is_empty() {
                        filters = healed_f;
                        healed_from_blank = new_resolved;
                        fused_outcome = self
                            .try_fused_explain(
                                &schema,
                                &measure.name,
                                &candidates,
                                &filters,
                                &compare_filters,
                                explain_cap,
                            )
                            .await;
                    } else {
                        confirmed_blank_from_fused = true;
                    }
                }
            } else {
                confirmed_blank_from_fused = true;
            }
        }

        // 1. Re-derive current (and optional comparison) cell value in parallel (skipped when fused UNION hit or confirmed blank!)
        let (cell_val, prev_val, prev_res_opt, explain_resolved_filters, fused_single, fused_var) =
            match fused_outcome {
                FusedExplainOutcome::Hit(fused) => (
                    fused.cur_total,
                    fused.prev_total,
                    None,
                    healed_from_blank,
                    Some(fused.single_results),
                    Some(fused.var_results),
                ),
                FusedExplainOutcome::BlankCurrent if confirmed_blank_from_fused => (
                    Value::Null,
                    Value::Null,
                    None,
                    healed_from_blank,
                    None,
                    None,
                ),
                _ => {
                    let cell_spec = SingleQuerySpec {
                        model: schema.model_name.clone(),
                        measures: vec![measure.name.clone()],
                        filters: filters.clone(),
                        ..Default::default()
                    };
                    let (cell_res, prev_res_opt) = if compare_filters.is_empty() {
                        (self.run_one_query(cell_spec, &[], None).await, None)
                    } else {
                        let prev_spec = SingleQuerySpec {
                            model: schema.model_name.clone(),
                            measures: vec![measure.name.clone()],
                            filters: compare_filters.clone(),
                            ..Default::default()
                        };
                        let (c, p) = tokio::join!(
                            self.run_one_query(cell_spec, &[], None),
                            self.run_one_query(prev_spec, &[], None)
                        );
                        (c, Some(p))
                    };
                    let cv = cell_res["rows"]
                        .as_array()
                        .and_then(|arr| arr.first())
                        .and_then(|r| r.as_object())
                        .and_then(|o| o.values().next())
                        .cloned()
                        .unwrap_or(Value::Null);
                    let pv = prev_res_opt
                        .as_ref()
                        .and_then(|r| r["rows"].as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|r| r.as_object())
                        .and_then(|o| o.values().next())
                        .cloned()
                        .unwrap_or(Value::Null);
                    let mut resolved: Vec<Value> = healed_from_blank;
                    for src in std::iter::once(&cell_res).chain(prev_res_opt.iter()) {
                        if let Some(arr) = src["resolved_filters"].as_array() {
                            for item in arr {
                                if !resolved.contains(item) {
                                    resolved.push(item.clone());
                                }
                            }
                        }
                    }
                    (cv, pv, prev_res_opt, resolved, None, None)
                }
            };
        let explain_cols: Vec<String> = filters
            .iter()
            .chain(compare_filters.iter())
            .map(|f| f.column.clone())
            .chain(canon_decompose.iter().cloned())
            .collect();
        let explain_ont = self.cached_ontology().await;
        let explain_applicable_rules = compact_applicable_rules(
            explain_ont.as_ref(),
            &schema,
            std::slice::from_ref(&measure.name),
            &explain_cols,
        );
        let attach_route = |mut v: Value| -> Value {
            if let Some(ref via) = routed_model_via {
                v["routed_model_via"] = json!(via);
            }
            if !explain_resolved_filters.is_empty() {
                v["resolved_filters"] = json!(explain_resolved_filters);
            }
            if !explain_applicable_rules.is_empty() && v.get("applicable_rules").is_none() {
                v["applicable_rules"] = json!(explain_applicable_rules);
            }
            v
        };

        // 2. If blank/null, run parallel leave-one-out why-is-this-blank diagnosis!
        if cell_val.is_null() {
            let filter_cols: Vec<String> = filters.iter().map(|f| f.column.clone()).collect();
            let reach_warnings = check_reachability(&schema, std::slice::from_ref(&measure.name), &filter_cols);
            let mut checks = Vec::new();
            checks.push(json!({
                "check": "relationship_path",
                "status": if reach_warnings.is_empty() { "ok" } else { "likely_cause" },
                "finding": if reach_warnings.is_empty() {
                    "All filter tables have active relationship paths to this measure.".to_string()
                } else {
                    reach_warnings.join(" ")
                }
            }));

            let mut culprit_filters: Vec<Value> = Vec::new();
            if filters.is_empty() {
                checks.push(json!({
                    "check": "filters_remove_all_rows",
                    "status": "ok",
                    "finding": "No explicit filters were applied; the underlying table may be empty or filtered by RLS."
                }));
            } else {
                // Prefer 1-call fused `EVALUATE ROW("__base", ..., "__loo_0", ...)` when filters >= 2
                // (cutting 3..7 HTTP calls down to 1), falling back to parallel probes on unsupported hosts.
                let fused_loo = if filters.len() >= 2 {
                    self.try_fused_blank_loo(&schema, &measure.name, &filters).await
                } else {
                    None
                };
                let (base_val, loo_vals): (Value, Vec<(usize, Value)>) = if let Some(hit) = fused_loo {
                    hit
                } else {
                    let base_spec = SingleQuerySpec {
                        model: schema.model_name.clone(),
                        measures: vec![measure.name.clone()],
                        ..Default::default()
                    };
                    let loo_futs = (0..filters.len().min(6)).map(|drop_idx| {
                        let reduced: Vec<FilterSpec> = filters
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| *i != drop_idx)
                            .map(|(_, f)| f.clone())
                            .collect();
                        let spec = SingleQuerySpec {
                            model: schema.model_name.clone(),
                            measures: vec![measure.name.clone()],
                            filters: reduced,
                            ..Default::default()
                        };
                        async move { (drop_idx, self.run_one_query(spec, &[], None).await) }
                    });
                    let (base_res, loo_results) = if filters.len() >= 2 {
                        tokio::join!(self.run_one_query(base_spec, &[], None), join_all(loo_futs))
                    } else {
                        (self.run_one_query(base_spec, &[], None).await, Vec::new())
                    };
                    let lv = loo_results
                        .into_iter()
                        .map(|(i, r)| (i, first_cell_value(&r)))
                        .collect();
                    (first_cell_value(&base_res), lv)
                };

                if base_val.is_null() {
                    checks.push(json!({
                        "check": "filters_remove_all_rows",
                        "status": "ok",
                        "unfiltered_value": Value::Null,
                        "finding": "Measure is still blank even with all filters removed; underlying fact rows may be empty or restricted by RLS."
                    }));
                } else if filters.len() == 1 {
                    let f = &filters[0];
                    culprit_filters.push(json!({
                        "column": f.column,
                        "op": f.op,
                        "values": f.values,
                        "restored_value": base_val,
                    }));
                    checks.push(json!({
                        "check": "filters_remove_all_rows",
                        "status": "likely_cause",
                        "unfiltered_value": base_val,
                        "finding": format!(
                            "Filter '{} {} [{}]' removed all rows; removing it restores {}. Check exact spellings with `peek`.",
                            f.column,
                            f.op,
                            f.values.join(", "),
                            base_val
                        )
                    }));
                } else {
                    for (idx, v) in loo_vals {
                        if !v.is_null() {
                            let f = &filters[idx];
                            culprit_filters.push(json!({
                                "column": f.column,
                                "op": f.op,
                                "values": f.values,
                                "restored_value": v,
                            }));
                        }
                    }
                    let finding = if culprit_filters.is_empty() {
                        format!(
                            "Unfiltered total is {}, so the combination of {} filters has no overlapping rows.",
                            base_val,
                            filters.len()
                        )
                    } else {
                        let cols_str: Vec<String> = culprit_filters
                            .iter()
                            .filter_map(|c| c["column"].as_str().map(ToString::to_string))
                            .collect();
                        format!(
                            "Removing filter(s) [{}] restores a non-blank value (unfiltered total: {}). Check exact spellings with `peek`.",
                            cols_str.join(", "),
                            base_val
                        )
                    };
                    checks.push(json!({
                        "check": "filters_remove_all_rows",
                        "status": "likely_cause",
                        "unfiltered_value": base_val,
                        "finding": finding,
                    }));
                }
            }
            // Enrich culprit_filters with up to 12 real valid_values in parallel (from user-scoped cache or 1 fast peek)
            // so AI agents never need an extra turn calling `peek` to explain valid spellings!
            if !culprit_filters.is_empty() {
                let peek_futs = culprit_filters.iter().enumerate().map(|(i, cf)| {
                    let col = cf["column"].as_str().unwrap_or("").to_string();
                    let mname = schema.model_name.clone();
                    async move {
                        let vals = if let Ok((t, c)) = split_table_column(&col) {
                            self.peek_inner(&mname, &t, &c, None, 12, false)
                                .await
                                .ok()
                                .and_then(|p| p.get("values").cloned())
                        } else {
                            None
                        };
                        (i, vals)
                    }
                });
                for (i, vals_opt) in join_all(peek_futs).await {
                    if let Some(vals) = vals_opt {
                        culprit_filters[i]["valid_values"] = vals;
                    }
                }
            }
            checks.push(json!({
                "check": "rls_advisory",
                "status": "info",
                "finding": "Query ran live under your Microsoft Entra identity, so Row-Level Security filters apply automatically."
            }));
            return Ok(attach_route(json!({
                "model": schema.model_name,
                "measure": measure.name,
                "expression": measure.expression,
                "additive": crate::dax::is_measure_additive(&measure),
                "value": Value::Null,
                "culprit_filters": culprit_filters,
                "blank_diagnosis": checks,
                "elapsed_ms": elapsed_ms(t0),
            })));
        }

        // 2b. Short-circuit non-numeric text/date/boolean measures (0 wasted breakdown HTTP calls)
        if !cell_val.is_number() {
            return Ok(attach_route(json!({
                "model": schema.model_name,
                "measure": measure.name,
                "expression": measure.expression,
                "additive": false,
                "value": cell_val,
                "contributors": {
                    "skipped": true,
                    "reason": format!(
                        "'{}' returned a non-numeric value; driver share decomposition only applies to numeric measures.",
                        measure.name
                    )
                },
                "elapsed_ms": elapsed_ms(t0),
            })));
        }

        // 3. Refuse misleading sum-of-parts breakdown on non-additive ratios/distinct counts (model OR ontology overlay)
        //    and block time-axis breakdown on semi_additive_time measures!
        if overlay_semi_additive_time {
            if let Some(col) = canon_decompose.as_deref() {
                if is_time_column(&schema, col) {
                    return Ok(attach_route(json!({
                        "model": schema.model_name,
                        "measure": measure.name,
                        "expression": measure.expression,
                        "additive": false,
                        "additivity": "semi_additive_time",
                        "value": cell_val,
                        "contributors": {
                            "skipped": true,
                            "additive_check": "semi_additive_time_axis",
                            "reason": format!(
                                "'{}' is semi_additive_time ({}). Breakdown shares across time column '{}' are refused; break down by an entity dimension instead.",
                                measure.name,
                                ont_safety.as_ref().map(|s| s.detected_by.as_str()).unwrap_or("steward"),
                                col
                            )
                        },
                        "elapsed_ms": elapsed_ms(t0),
                    })));
                }
            }
        }
        if !crate::dax::is_measure_additive(&measure) || overlay_non_additive {
            let reason = if overlay_non_additive {
                format!(
                    "'{}' is marked non_additive in the Virtual Ontology ({}). Parts do not sum to the total, so driver shares are refused.",
                    measure.name,
                    ont_safety.as_ref().map(|s| s.detected_by.as_str()).unwrap_or("steward")
                )
            } else {
                let source = if measure.expression.trim().is_empty() {
                    "auto-detected from measure name/description".to_string()
                } else {
                    format!("auto-detected from DAX: {}", measure.expression)
                };
                format!(
                    "'{}' is non-additive ({}). Parts do not sum to the total, so driver shares are refused to prevent misleading numbers.",
                    measure.name, source
                )
            };
            let mut out = json!({
                "model": schema.model_name,
                "measure": measure.name,
                "expression": measure.expression,
                "additive": false,
                "value": cell_val,
                "contributors": {
                    "skipped": true,
                    "reason": reason
                },
                "elapsed_ms": elapsed_ms(t0),
            });
            if !compare_filters.is_empty() {
                let (cur, prev) = (cell_val.as_f64().unwrap_or(0.0), prev_val.as_f64().unwrap_or(0.0));
                out["comparison"] = json!({
                    "previous_value": prev_val,
                    "delta": ((cur - prev) * 10000.0).round() / 10000.0,
                });
            }
            return Ok(attach_route(out));
        }

        // 4. Single-shot top-driver & variance attribution (using fused 1-call UNION result when available,
        //    else parallel per-dimension fallback).
        let total_num = cell_val.as_f64().unwrap_or(0.0);

        // 4a. Period-over-period variance driver attribution when `compare_filters` is provided!
        if !compare_filters.is_empty() {
            let prev_is_blank = prev_val.is_null();
            let prev_num = prev_val.as_f64().unwrap_or(0.0);
            let total_delta = total_num - prev_num;
            let total_delta_pct = if prev_num.abs() > 1e-9 {
                Some(((total_delta / prev_num) * 1000.0).round() / 10.0)
            } else {
                None
            };
            let var_cap = explain_cap;
            let var_results = if let Some(pre) = fused_var {
                pre
            } else {
                let var_futs = candidates.iter().map(|dim| {
                    let s_cur = SingleQuerySpec {
                        model: schema.model_name.clone(),
                        measures: vec![measure.name.clone()],
                        group_by: vec![dim.clone()],
                        filters: filters.clone(),
                        top: Some(var_cap),
                        sort_by: Some(measure.name.clone()),
                        descending: total_num >= 0.0,
                        max_rows: var_cap,
                        ..Default::default()
                    };
                    let s_prev = SingleQuerySpec {
                        model: schema.model_name.clone(),
                        measures: vec![measure.name.clone()],
                        group_by: vec![dim.clone()],
                        filters: compare_filters.clone(),
                        top: Some(var_cap),
                        sort_by: Some(measure.name.clone()),
                        descending: prev_num >= 0.0,
                        max_rows: var_cap,
                        ..Default::default()
                    };
                    async move {
                        if prev_is_blank {
                            // Comparison total is already blank/null: skip wasted per-dimension comparison queries
                            let rc = self.run_one_query(s_cur, &[], None).await;
                            (dim.clone(), rc, json!({ "ok": true, "rows": [] }))
                        } else {
                            let (rc, rp) = tokio::join!(
                                self.run_one_query(s_cur, &[], None),
                                self.run_one_query(s_prev, &[], None)
                            );
                            (dim.clone(), rc, rp)
                        }
                    }
                });
                join_all(var_futs).await
            };

            let mut best_dim = String::new();
            let mut best_abs_cov = -1.0f64;
            let mut best_drivers: Vec<Value> = Vec::new();
            let mut alternatives: Vec<String> = Vec::new();
            let mut all_dims: Vec<(f64, String, Vec<Value>)> = Vec::new();

            for (dim, rc, rp) in var_results {
                if !rc["ok"].as_bool().unwrap_or(false) && !rp["ok"].as_bool().unwrap_or(false) {
                    continue;
                }
                let (_, col_only) = split_table_column(&dim).unwrap_or_else(|_| (String::new(), dim.clone()));
                let mut map: std::collections::BTreeMap<String, (f64, f64)> = std::collections::BTreeMap::new();
                if let Some(rows) = rc["rows"].as_array() {
                    for r in rows {
                        let key = r.get(&col_only).and_then(val_as_key).unwrap_or_else(|| "(Blank)".into());
                        let v = r.get(&measure.name).and_then(|x| x.as_f64()).unwrap_or(0.0);
                        map.entry(key).or_insert((0.0, 0.0)).0 += v;
                    }
                }
                if let Some(rows) = rp["rows"].as_array() {
                    for r in rows {
                        let key = r.get(&col_only).and_then(val_as_key).unwrap_or_else(|| "(Blank)".into());
                        let v = r.get(&measure.name).and_then(|x| x.as_f64()).unwrap_or(0.0);
                        map.entry(key).or_insert((0.0, 0.0)).1 += v;
                    }
                }
                if map.is_empty() {
                    continue;
                }
                // Skip filter-insensitive dimensions (e.g. CALCULATE-overwritten Status/State columns
                // that repeat the exact grand total on every row) so they never hijack YoY explain!
                if !explicit_decompose && map.len() >= 2 && (total_num.abs() > 1e-9 || prev_num.abs() > 1e-9) {
                    let repeats_both = map.values().all(|&(cur, prev)| {
                        let cur_same = total_num.abs() <= 1e-9
                            || ((cur - total_num).abs() / total_num.abs()) <= 0.001;
                        let prev_same = prev_num.abs() <= 1e-9
                            || ((prev - prev_num).abs() / prev_num.abs()) <= 0.001;
                        cur_same && prev_same
                    });
                    if repeats_both {
                        continue;
                    }
                }
                let mut rows_v: Vec<(f64, Value)> = map
                    .into_iter()
                    .map(|(member, (cur, prev))| {
                        let d = ((cur - prev) * 100.0).round() / 100.0;
                        let dpct = if prev.abs() > 1e-9 {
                            Some(((d / prev) * 1000.0).round() / 10.0)
                        } else {
                            None
                        };
                        let contrib = if total_delta.abs() > 1e-9 {
                            ((d / total_delta) * 1000.0).round() / 10.0
                        } else {
                            0.0
                        };
                        (
                            d.abs(),
                            json!({
                                "member": member,
                                "current": (cur * 100.0).round() / 100.0,
                                "previous": (prev * 100.0).round() / 100.0,
                                "delta": d,
                                "delta_pct": dpct,
                                "contribution_to_change_pct": contrib,
                            }),
                        )
                    })
                    .collect();
                rows_v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                let top_sum: f64 = rows_v.iter().take(k).map(|x| x.0).sum();
                let cov = top_sum / total_delta.abs().max(1.0)
                    + if rows_v.len() >= 2 && rows_v.len() <= 12 {
                        0.2
                    } else if rows_v.len() == 1 {
                        -0.5
                    } else {
                        0.0
                    };
                let top_rows: Vec<Value> = rows_v.into_iter().take(k).map(|x| x.1).collect();
                alternatives.push(dim.clone());
                all_dims.push((cov, dim.clone(), top_rows.clone()));
                if cov > best_abs_cov {
                    best_abs_cov = cov;
                    best_dim = dim;
                    best_drivers = top_rows;
                }
            }
            alternatives.retain(|d| d != &best_dim);
            all_dims.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let other_dimensions: Vec<Value> = all_dims
                .into_iter()
                .filter(|(_, d, _)| d != &best_dim)
                .take(3)
                .map(|(_, d, rs)| json!({ "dimension": d, "top_rows": rs.into_iter().take(3).collect::<Vec<_>>() }))
                .collect();

            let mut vd = json!({
                "dimension": best_dim,
                "rows": best_drivers,
                "alternatives": alternatives,
            });
            if !other_dimensions.is_empty() {
                vd["other_dimensions"] = json!(other_dimensions);
            }
            let mut out = json!({
                "model": schema.model_name,
                "measure": measure.name,
                "expression": measure.expression,
                "additive": true,
                "current_value": cell_val,
                "previous_value": prev_val,
                "delta": (total_delta * 100.0).round() / 100.0,
                "delta_pct": total_delta_pct,
                "variance_drivers": vd,
                "elapsed_ms": elapsed_ms(t0),
            });
            if prev_is_blank {
                let desc: Vec<String> = compare_filters
                    .iter()
                    .map(|f| format!("{} {} [{}]", f.column, f.op, f.values.join(", ")))
                    .collect();
                out["comparison_warning"] = json!(format!(
                    "Comparison period ({}) returned blank/no data, so delta equals current_value; check compare_filters values or date coverage.",
                    desc.join(" AND ")
                ));
                if let Some(hints) = prev_res_opt
                    .as_ref()
                    .and_then(|r| r.get("filter_hints"))
                    .filter(|v| v.as_array().map(|a| !a.is_empty()).unwrap_or(false))
                {
                    out["comparison_filter_hints"] = hints.clone();
                }
            }
            if !best_dim.is_empty() && explain_ont.as_ref().map(|o| !o.rules.is_empty()).unwrap_or(false) {
                let mut cols_with_dim = explain_cols.clone();
                cols_with_dim.push(best_dim.clone());
                let rules_with_dim = compact_applicable_rules(
                    explain_ont.as_ref(),
                    &schema,
                    std::slice::from_ref(&measure.name),
                    &cols_with_dim,
                );
                if !rules_with_dim.is_empty() {
                    out["applicable_rules"] = json!(rules_with_dim);
                }
            }
            return Ok(attach_route(out));
        }

        // 4b. Single-period parallel top-driver fan-out + mathematical sum-of-parts additivity check
        // Fetch up to `fetch_k` (>= 25) rows so complete breakdowns on typical 6-24 member executive
        // dimensions (e.g. Category, Region, Department) prove sum-of-parts additivity exactly
        // (catching hidden-DAX DISTINCTCOUNT measures) while still returning only `top_k` rows.
        let fetch_k = explain_cap;
        let fan_results = if let Some(pre) = fused_single {
            pre
        } else {
            let fan_futs = candidates.iter().map(|dim| {
                let spec = SingleQuerySpec {
                    model: schema.model_name.clone(),
                    measures: vec![measure.name.clone()],
                    group_by: vec![dim.clone()],
                    filters: filters.clone(),
                    cross_model_filter: None,
                    top: Some(fetch_k),
                    sort_by: Some(measure.name.clone()),
                    descending: total_num >= 0.0,
                    max_rows: fetch_k,
                    dax: None,
                };
                async move { (dim.clone(), self.run_one_query(spec, &[], None).await) }
            });
            join_all(fan_futs).await
        };

        let mut best_dim = String::new();
        let mut best_score = -1.0f64;
        let mut best_rows: Vec<Value> = Vec::new();
        let mut alternatives: Vec<String> = Vec::new();
        let mut all_dims: Vec<(f64, String, Vec<Value>)> = Vec::new();
        let mut skipped_insensitive: Vec<String> = Vec::new();

        for (dim, res) in fan_results {
            if !res["ok"].as_bool().unwrap_or(false) {
                continue;
            }
            let Some(rows) = res["rows"].as_array() else {
                continue;
            };
            if rows.is_empty() {
                continue;
            }
            // Detect filter-insensitive dimensions (e.g. CALCULATE(..., State = "Open") repeating
            // the exact grand total on every row): skip on auto-pick so valid additive dimensions win!
            let all_repeat_total = rows.len() >= 2
                && total_num.abs() > 1e-9
                && rows.iter().all(|r| {
                    let v = r.get(&measure.name).and_then(|x| x.as_f64()).unwrap_or(0.0);
                    ((v - total_num).abs() / total_num.abs()) <= 0.001
                });
            if all_repeat_total {
                if explicit_decompose {
                    return Ok(attach_route(json!({
                        "model": schema.model_name,
                        "measure": measure.name,
                        "expression": measure.expression,
                        "additive": true,
                        "value": cell_val,
                        "contributors": {
                            "skipped": true,
                            "additive_check": "filter_insensitive",
                            "reason": format!(
                                "Column '{}' repeats total ({:.2}) on every row (likely overwritten by CALCULATE/ALL in the measure); choose a different decompose_by column.",
                                dim, total_num
                            )
                        },
                        "elapsed_ms": elapsed_ms(t0),
                    })));
                }
                skipped_insensitive.push(dim);
                continue;
            }
            // Mathematical sum-of-parts check: if a complete breakdown (rows < fetch_k) disagrees with total > 5%, flag non-additive!
            let signed_sum: f64 = rows
                .iter()
                .map(|r| r.get(&measure.name).and_then(|x| x.as_f64()).unwrap_or(0.0))
                .sum();
            if rows.len() < fetch_k
                && total_num.abs() > 1e-9
                && ((signed_sum - total_num).abs() / total_num.abs()) > 0.05
            {
                return Ok(attach_route(json!({
                    "model": schema.model_name,
                    "measure": measure.name,
                    "expression": measure.expression,
                    "additive": false,
                    "value": cell_val,
                    "contributors": {
                        "skipped": true,
                        "additive_check": "failed_sum_of_parts",
                        "reason": format!(
                            "Sum of parts across '{}' ({:.2}) does not match total ({:.2}); refusing misleading driver shares.",
                            dim, signed_sum, total_num
                        )
                    },
                    "elapsed_ms": elapsed_ms(t0),
                })));
            }
            let mut formatted = Vec::new();
            let mut covered = 0.0f64;
            let (_, col_only) = split_table_column(&dim).unwrap_or_else(|_| (String::new(), dim.clone()));
            for r in rows.iter().take(k) {
                let member = r.get(&col_only).cloned().unwrap_or(Value::Null);
                let val_v = r.get(&measure.name).cloned().unwrap_or(Value::Null);
                let num = val_v.as_f64().unwrap_or(0.0);
                let share = if total_num.abs() > 1e-9 {
                    (num / total_num * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                covered += num.abs();
                formatted.push(json!({ "member": member, "value": val_v, "share_pct": share }));
            }
            // Score: concentration in top-K with bonus for concise dimensions
            let coverage = if total_num.abs() > 1e-9 {
                (covered / total_num.abs()).min(1.0)
            } else {
                0.0
            };
            let score = coverage
                + if rows.len() >= 2 && rows.len() <= 10 {
                    0.2
                } else if rows.len() == 1 {
                    -0.5
                } else {
                    0.0
                };
            alternatives.push(dim.clone());
            all_dims.push((score, dim.clone(), formatted.clone()));
            if score > best_score {
                best_score = score;
                best_dim = dim;
                best_rows = formatted;
            }
        }
        if best_dim.is_empty() && !skipped_insensitive.is_empty() {
            return Ok(attach_route(json!({
                "model": schema.model_name,
                "measure": measure.name,
                "expression": measure.expression,
                "additive": true,
                "value": cell_val,
                "contributors": {
                    "skipped": true,
                    "additive_check": "filter_insensitive",
                    "reason": format!(
                        "All tested candidate dimensions ({}) repeated total ({:.2}) on every row (likely overwritten by CALCULATE/ALL); specify a different decompose_by column.",
                        skipped_insensitive.join(", "),
                        total_num
                    )
                },
                "elapsed_ms": elapsed_ms(t0),
            })));
        }
        alternatives.retain(|d| d != &best_dim);
        all_dims.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let other_dimensions: Vec<Value> = all_dims
            .into_iter()
            .filter(|(_, d, _)| d != &best_dim)
            .take(3)
            .map(|(_, d, rs)| json!({ "dimension": d, "top_rows": rs.into_iter().take(3).collect::<Vec<_>>() }))
            .collect();

        let mut contrib = json!({
            "dimension": best_dim,
            "rows": best_rows,
            "alternatives": alternatives,
        });
        if !other_dimensions.is_empty() {
            contrib["other_dimensions"] = json!(other_dimensions);
        }
        let mut final_out = json!({
            "model": schema.model_name,
            "measure": measure.name,
            "expression": measure.expression,
            "additive": true,
            "value": cell_val,
            "contributors": contrib,
            "elapsed_ms": elapsed_ms(t0),
        });
        if !best_dim.is_empty() && explain_ont.as_ref().map(|o| !o.rules.is_empty()).unwrap_or(false) {
            let mut cols_with_dim = explain_cols.clone();
            cols_with_dim.push(best_dim.clone());
            let rules_with_dim = compact_applicable_rules(
                explain_ont.as_ref(),
                &schema,
                std::slice::from_ref(&measure.name),
                &cols_with_dim,
            );
            if !rules_with_dim.is_empty() {
                final_out["applicable_rules"] = json!(rules_with_dim);
            }
        }
        Ok(attach_route(final_out))
    }

    /// Execute a single-call fused `UNION(SELECTCOLUMNS(...))` DAX query for `explain`,
    /// replacing 5 (single-period) or 10 (YoY) HTTP calls across 2 waves with 1 call (0 warm).
    async fn try_fused_explain(
        &self,
        schema: &ModelSchema,
        measure_name: &str,
        candidates: &[String],
        filters: &[FilterSpec],
        compare_filters: &[FilterSpec],
        cap: usize,
    ) -> FusedExplainOutcome {
        let Ok(dax) = crate::dax::build_fused_explain_dax(
            schema,
            measure_name,
            candidates,
            filters,
            compare_filters,
            cap,
            true,
        ) else {
            return FusedExplainOutcome::Fallback;
        };
        let Ok(user_hash) = self.fabric.auth().user_hash().await else {
            return FusedExplainOutcome::Fallback;
        };
        let dax_hash = sha256_hex(&dax);
        let is_yoy = !compare_filters.is_empty();

        if let Some(cached_rows) = self.cache.get_query_rows(
            &user_hash,
            &schema.model_id,
            &schema.refresh_gen,
            &dax_hash,
        ) {
            return match parse_fused_explain_rows(&cached_rows, measure_name, candidates, is_yoy, cap) {
                Some(hit) => FusedExplainOutcome::Hit(hit),
                None => FusedExplainOutcome::Fallback,
            };
        }

        let Ok(fetched) = self
            .fabric
            .execute_dax(&schema.workspace_id, &schema.model_id, &dax)
            .await
        else {
            return FusedExplainOutcome::Fallback;
        };
        if !is_yoy {
            if fetched.is_empty() && !filters.is_empty() {
                return FusedExplainOutcome::BlankCurrent;
            }
            let explicit_blank = fetched.iter().any(|r| {
                r.get("P").and_then(|v| v.as_str()) == Some("C")
                    && r.get("D").and_then(|v| v.as_str()) == Some("__TOTAL__")
                    && r.get("V").map(Value::is_null).unwrap_or(true)
            });
            if explicit_blank {
                return FusedExplainOutcome::BlankCurrent;
            }
        }
        let Some(parsed) = parse_fused_explain_rows(&fetched, measure_name, candidates, is_yoy, cap) else {
            return FusedExplainOutcome::Fallback;
        };
        let _ = self.cache.put_query_rows(
            &user_hash,
            &schema.model_id,
            &schema.refresh_gen,
            &dax_hash,
            &fetched,
        );
        FusedExplainOutcome::Hit(parsed)
    }

    /// Execute a single-call `EVALUATE ROW("__base", ..., "__loo_0", ...)` blank-cell diagnosis
    /// probe (replacing `1 + N` separate Fabric HTTP calls with 1 call, cached per user+refresh).
    async fn try_fused_blank_loo(
        &self,
        schema: &ModelSchema,
        measure_name: &str,
        filters: &[FilterSpec],
    ) -> Option<(Value, Vec<(usize, Value)>)> {
        let dax = crate::dax::build_blank_loo_dax(schema, measure_name, filters).ok()?;
        let user_hash = self.fabric.auth().user_hash().await.ok()?;
        let dax_hash = sha256_hex(&dax);
        let rows = if let Some(cached) = self.cache.get_query_rows(
            &user_hash,
            &schema.model_id,
            &schema.refresh_gen,
            &dax_hash,
        ) {
            cached
        } else {
            let fetched = self
                .fabric
                .execute_dax(&schema.workspace_id, &schema.model_id, &dax)
                .await
                .ok()?;
            let _ = self.cache.put_query_rows(
                &user_hash,
                &schema.model_id,
                &schema.refresh_gen,
                &dax_hash,
                &fetched,
            );
            fetched
        };
        let row = rows.first()?;
        let base_val = find_dax_col(row, "__base")?;
        let n = filters.len().min(6);
        let mut loo_vals = Vec::with_capacity(n);
        for idx in 0..n {
            let key = format!("__loo_{idx}");
            let v = find_dax_col(row, &key)?;
            loo_vals.push((idx, v));
        }
        Some((base_val, loo_vals))
    }

    /// Auto-draft a schema-valid Virtual Ontology + companion Gap Queue from live models,
    /// preserving any existing human-certified items from `--ontology` (local file, OneLake, or HTTPS).
    pub async fn draft_ontology(&self, refresh: bool) -> Result<Value> {
        let t0 = Instant::now();
        let existing = if self.ontology_source.is_some() {
            self.current_ontology(false).await.ok()
        } else {
            None
        };
        let models = self.ensure_catalog(refresh, None).await?;
        let (ont, gaps) = ontology::draft_from_models(&models, existing.as_ref());
        let scope = self.ontology_scope_key().await?;
        self.cache.index_ontology_scoped(&scope, &ont)?;
        self.ontology_state.write().await.insert(
            scope,
            CachedOntologyEntry {
                version: ont.version.clone(),
                ontology: ont.clone(),
                mtime: None,
                etag: None,
                checked_at: Instant::now(),
            },
        );
        Ok(json!({
            "ontology": ont,
            "gaps": gaps,
            "elapsed_ms": elapsed_ms(t0),
        }))
    }

    /// Draft from live Fabric models (preserving any existing human-certified definitions already stored
    /// at the target OneLake store or configured `--ontology`) and atomically publish a versioned snapshot
    /// + `current.json` pointer + audit event to shared OneLake `Files/ontology/v1/`.
    pub async fn publish_ontology(&self, target: &str, refresh: bool) -> Result<Value> {
        self.publish_ontology_with_checkpoint(target, refresh, None, None, None)
            .await
    }

    /// Same as `publish_ontology`, with optional named OneLake checkpoint metadata
    /// (`checkpoint_name`, `checkpoint_note`, `creator`).
    pub async fn publish_ontology_with_checkpoint(
        &self,
        target: &str,
        refresh: bool,
        checkpoint_name: Option<&str>,
        checkpoint_note: Option<&str>,
        creator: Option<&str>,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let src = OntologySource::parse(target)?;
        let base_url = match src {
            OntologySource::OneLakeBase { base_url } => base_url,
            other => bail!(
                "publish_ontology target must be a OneLake base folder (e.g. onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1), got '{}'",
                other.display_label()
            ),
        };
        // Load existing certified definitions from target OneLake store first (fallback to configured source)
        let existing = match onelake::read_onelake_v1(
            self.fabric.http(),
            self.fabric.auth(),
            &base_url,
            None,
            None,
        )
        .await
        .ok()
        .flatten()
        {
            Some(RemoteOntologyRead::Loaded { ontology, .. }) => Some(*ontology),
            _ => {
                if self.ontology_source.is_some() {
                    self.current_ontology(false).await.ok()
                } else {
                    None
                }
            }
        };

        let models = self.ensure_catalog(refresh, None).await?;
        let (mut ont, gaps) = ontology::draft_from_models(&models, existing.as_ref());
        // Ensure each published snapshot gets a distinct immutable version string
        if existing.as_ref().map(|e| e.version.as_str()) == Some(ont.version.as_str()) {
            ont.version = format!(
                "{}-{}",
                ont.version,
                chrono::Utc::now().format("%Y%m%d%H%M%S")
            );
        }

        let mut receipt = onelake::publish_onelake_v1_with_checkpoint(
            self.fabric.http(),
            self.fabric.auth(),
            &base_url,
            &ont,
            Some(&gaps),
            "open-fabric-ontology",
            checkpoint_name,
            checkpoint_note,
            creator,
        )
        .await?;

        self.cache.index_ontology_scoped("shared", &ont)?;
        self.ontology_state.write().await.insert(
            "shared".to_string(),
            CachedOntologyEntry {
                version: ont.version.clone(),
                ontology: ont,
                mtime: None,
                etag: receipt["etag"].as_str().map(ToString::to_string),
                checked_at: Instant::now(),
            },
        );
        receipt["elapsed_ms"] = json!(elapsed_ms(t0));
        Ok(receipt)
    }

    /// List named OneLake version checkpoints stored in `<target>/current.json`.
    pub async fn list_checkpoints(&self, target: &str) -> Result<Value> {
        let t0 = Instant::now();
        let src = OntologySource::parse(target)?;
        let base_url = match src {
            OntologySource::OneLakeBase { base_url } => base_url,
            other => bail!(
                "list_checkpoints target must be a OneLake base folder (e.g. onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1), got '{}'",
                other.display_label()
            ),
        };
        let mut out =
            onelake::list_onelake_checkpoints(self.fabric.http(), self.fabric.auth(), &base_url)
                .await?;
        out["elapsed_ms"] = json!(elapsed_ms(t0));
        Ok(out)
    }

    /// Atomically roll back a shared OneLake `Files/ontology/v1/` store to `to_version`
    /// (or `previousVersion` when omitted), append a rollback audit event, and refresh local FTS5.
    pub async fn rollback_ontology(
        &self,
        target: &str,
        to_version: Option<&str>,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let src = OntologySource::parse(target)?;
        let base_url = match src {
            OntologySource::OneLakeBase { base_url } => base_url,
            other => bail!(
                "rollback_ontology target must be a OneLake base folder (e.g. onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1), got '{}'",
                other.display_label()
            ),
        };
        let (restored, mut receipt) = onelake::rollback_onelake_v1(
            self.fabric.http(),
            self.fabric.auth(),
            &base_url,
            to_version,
            "open-fabric-ontology",
        )
        .await?;
        self.cache.index_ontology_scoped("shared", &restored)?;
        self.ontology_state.write().await.insert(
            "shared".to_string(),
            CachedOntologyEntry {
                version: restored.version.clone(),
                ontology: restored,
                mtime: None,
                etag: receipt["etag"].as_str().map(ToString::to_string),
                checked_at: Instant::now(),
            },
        );
        receipt["elapsed_ms"] = json!(elapsed_ms(t0));
        Ok(receipt)
    }

    /// Tool 5: `ontology_search` — < 2 ms FTS5 search across Virtual Ontology collections and synonyms.
    pub async fn ontology_search(
        &self,
        query: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let ont = self.current_ontology(false).await?;
        let scope = self.ontology_scope_key().await?;
        let matches = self.cache.search_ontology_fts_scoped(&scope, query, kind, limit)?;
        Ok(json!({
            "query": query,
            "kind": kind,
            "ontology_version": ont.version,
            "count": matches.len(),
            "matches": matches,
            "elapsed_ms": elapsed_ms(t0),
        }))
    }

    /// Tool 6: `ontology_resolve` — deterministic business-term resolution preferring certified items.
    pub async fn ontology_resolve(&self, term: &str, kind: Option<&str>) -> Result<Value> {
        let t0 = Instant::now();
        let ont = self.current_ontology(false).await?;
        let mut res = ontology::resolve_term(&ont, term, kind);
        res["ontology_version"] = json!(ont.version);
        res["elapsed_ms"] = json!(elapsed_ms(t0));
        Ok(res)
    }

    /// Export a compact `open-fabric-ontology.spotlight.v1` JSON index for a live model.
    pub async fn export_spotlight(&self, model_name: &str) -> Result<Value> {
        let schema = self.resolve_model(model_name).await?;
        let ont = self.cached_ontology().await;
        Ok(vector::export_spotlight_json(&schema, ont.as_ref()))
    }

    /// Tool 7: `ontology_lineage` — full provenance, model bindings, hashes, verified links,
    /// and `< 2 ms` in-memory multi-hop ontology graph traversal (`target` shortest path / `max_hops` impact & reachability).
    pub async fn ontology_lineage(&self, id_or_name: &str) -> Result<Value> {
        self.ontology_lineage_with_options(id_or_name, None, None).await
    }

    pub async fn ontology_lineage_with_options(
        &self,
        id_or_name: &str,
        target: Option<&str>,
        max_hops: Option<usize>,
    ) -> Result<Value> {
        let t0 = Instant::now();
        let ont = self.current_ontology(false).await?;
        let mut res = ontology::get_lineage_with_graph(&ont, id_or_name, target, max_hops);
        res["ontology_version"] = json!(ont.version);
        res["elapsed_ms"] = json!(elapsed_ms(t0));
        Ok(res)
    }

    // ========================================================================
    // Open Fabric Ontology App & Exact-Draft Plan/Publish APIs (v1.9.0)
    // ========================================================================

    async fn app_scope_key(&self) -> String {
        if self.ontology_source.is_some() {
            return "shared".to_string();
        }
        {
            let guard = self.app_scope_cache.read().await;
            if let Some((ref key, ts)) = *guard {
                if ts.elapsed().as_secs() < 60 {
                    return key.clone();
                }
            }
        }
        let key = self
            .fabric
            .auth()
            .user_hash()
            .await
            .unwrap_or_else(|_| "local-ui".to_string());
        let mut guard = self.app_scope_cache.write().await;
        *guard = Some((key.clone(), Instant::now()));
        key
    }

    /// Load the active ontology and its normalized ETag WITHOUT issuing any Fabric DAX queries.
    async fn load_app_state(
        &self,
        force_fresh: bool,
        include_checkpoints: bool,
    ) -> Result<
        (
            VirtualOntology,
            String,
            &'static str,
            Option<String>,
            Vec<onelake::CheckpointMeta>,
        ),
        AppApiError,
    > {
        if let Some(source) = &self.ontology_source {
            match source {
                OntologySource::LocalFile(path) => {
                    let ont = if !force_fresh {
                        let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
                        let cached = self.ontology_state.read().await.get("shared").cloned();
                        match cached {
                            Some(entry) if entry.mtime == mtime => entry.ontology,
                            _ => {
                                let loaded = ontology::load_ontology_file(path)
                                    .map_err(|e| AppApiError::Internal(e.to_string()))?;
                                let _ = self.cache.index_ontology_scoped("shared", &loaded);
                                let etag = compute_ontology_etag(&loaded);
                                self.ontology_state.write().await.insert(
                                    "shared".to_string(),
                                    CachedOntologyEntry {
                                        version: loaded.version.clone(),
                                        ontology: loaded.clone(),
                                        mtime,
                                        etag: Some(etag),
                                        checked_at: Instant::now(),
                                    },
                                );
                                loaded
                            }
                        }
                    } else {
                        let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
                        let loaded = ontology::load_ontology_file(path)
                            .map_err(|e| AppApiError::Internal(e.to_string()))?;
                        let _ = self.cache.index_ontology_scoped("shared", &loaded);
                        let etag = compute_ontology_etag(&loaded);
                        self.ontology_state.write().await.insert(
                            "shared".to_string(),
                            CachedOntologyEntry {
                                version: loaded.version.clone(),
                                ontology: loaded.clone(),
                                mtime,
                                etag: Some(etag),
                                checked_at: Instant::now(),
                            },
                        );
                        loaded
                    };
                    let etag = compute_ontology_etag(&ont);
                    let cps = if include_checkpoints {
                        read_local_checkpoints(path)
                            .into_iter()
                            .map(|r| r.meta)
                            .collect()
                    } else {
                        Vec::new()
                    };
                    return Ok((ont, etag, "file", Some(path.display().to_string()), cps));
                }
                OntologySource::OneLakeBase { base_url } => {
                    let cached = self.ontology_state.read().await.get("shared").cloned();
                    let (ont, etag) = if !force_fresh {
                        if let Some(ref entry) = cached {
                            if entry.checked_at.elapsed().as_secs() < 15 {
                                let et = entry
                                    .etag
                                    .as_deref()
                                    .map(normalize_etag)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| compute_ontology_etag(&entry.ontology));
                                (entry.ontology.clone(), et)
                            } else {
                                self.read_onelake_fresh(base_url, cached.as_ref()).await?
                            }
                        } else {
                            self.read_onelake_fresh(base_url, None).await?
                        }
                    } else {
                        self.read_onelake_fresh(base_url, None).await?
                    };
                    let cps = if include_checkpoints {
                        match onelake::list_onelake_checkpoints(
                            self.fabric.http(),
                            self.fabric.auth(),
                            base_url,
                        )
                        .await
                        {
                            Ok(val) => val
                                .get("checkpoints")
                                .and_then(|v| serde_json::from_value(v.clone()).ok())
                                .unwrap_or_default(),
                            Err(_) => Vec::new(),
                        }
                    } else {
                        Vec::new()
                    };
                    return Ok((ont, etag, "onelake", Some(base_url.clone()), cps));
                }
                OntologySource::OneLakeFile { url } | OntologySource::HttpJson { url } => {
                    let ont = self
                        .current_ontology(force_fresh)
                        .await
                        .map_err(|e| AppApiError::Internal(e.to_string()))?;
                    let etag = self
                        .ontology_state
                        .read()
                        .await
                        .get("shared")
                        .and_then(|e| e.etag.as_deref())
                        .map(normalize_etag)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| compute_ontology_etag(&ont));
                    let src_kind = if matches!(source, OntologySource::OneLakeFile { .. }) {
                        "onelake"
                    } else {
                        "file"
                    };
                    return Ok((ont, etag, src_kind, Some(url.clone()), Vec::new()));
                }
            }
        }

        // No --ontology source configured: use in-memory state, else cached SQLite models (0 DAX), else built-in sample
        let scope = self.app_scope_key().await;
        if let Some(entry) = self.ontology_state.read().await.get(&scope).cloned() {
            let etag = entry
                .etag
                .as_deref()
                .map(normalize_etag)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| compute_ontology_etag(&entry.ontology));
            let src = if entry.ontology.models.iter().any(|m| m.workspace_id == "ws-sample") {
                "sample"
            } else {
                "live"
            };
            let cps = if include_checkpoints {
                self.mem_checkpoints
                    .read()
                    .await
                    .iter()
                    .map(|r| r.meta.clone())
                    .collect()
            } else {
                Vec::new()
            };
            return Ok((entry.ontology, etag, src, None, cps));
        }

        // Pure local SQLite read ONLY (zero Fabric API or DAX calls)
        let cached_models = self
            .cache
            .load_models(&scope)
            .ok()
            .map(|ms| filter_by_ws(ms, self.workspace_filter.as_deref()))
            .unwrap_or_default();
        let (ont, src_kind) = if !cached_models.is_empty() {
            let (drafted, _) = ontology::draft_from_models(&cached_models, None);
            (drafted, "live")
        } else {
            (ontology::sample_app_ontology(), "sample")
        };
        let etag = compute_ontology_etag(&ont);
        let _ = self.cache.index_ontology_scoped(&scope, &ont);
        self.ontology_state.write().await.insert(
            scope,
            CachedOntologyEntry {
                version: ont.version.clone(),
                ontology: ont.clone(),
                mtime: None,
                etag: Some(etag.clone()),
                checked_at: Instant::now(),
            },
        );
        let cps = if include_checkpoints {
            self.mem_checkpoints
                .read()
                .await
                .iter()
                .map(|r| r.meta.clone())
                .collect()
        } else {
            Vec::new()
        };
        Ok((ont, etag, src_kind, None, cps))
    }

    async fn read_onelake_fresh(
        &self,
        base_url: &str,
        cached: Option<&CachedOntologyEntry>,
    ) -> Result<(VirtualOntology, String), AppApiError> {
        let res = onelake::read_onelake_v1(
            self.fabric.http(),
            self.fabric.auth(),
            base_url,
            cached.and_then(|e| e.etag.as_deref()),
            cached.map(|e| e.version.as_str()),
        )
        .await
        .map_err(|e| AppApiError::Internal(e.to_string()))?;
        match res {
            Some(RemoteOntologyRead::NotModified { etag }) => {
                if let Some(mut entry) = cached.cloned() {
                    entry.checked_at = Instant::now();
                    if etag.is_some() {
                        entry.etag = etag;
                    }
                    let norm_et = entry
                        .etag
                        .as_deref()
                        .map(normalize_etag)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| compute_ontology_etag(&entry.ontology));
                    let ont = entry.ontology.clone();
                    self.ontology_state
                        .write()
                        .await
                        .insert("shared".to_string(), entry);
                    Ok((ont, norm_et))
                } else {
                    Err(AppApiError::Internal(
                        "OneLake returned 304 Not Modified without a cached ontology".to_string(),
                    ))
                }
            }
            Some(RemoteOntologyRead::Loaded {
                ontology: ont_box,
                etag,
                version,
            }) => {
                let ont = *ont_box;
                let _ = self.cache.index_ontology_scoped("shared", &ont);
                let norm_et = etag
                    .as_deref()
                    .map(normalize_etag)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| compute_ontology_etag(&ont));
                self.ontology_state.write().await.insert(
                    "shared".to_string(),
                    CachedOntologyEntry {
                        ontology: ont.clone(),
                        mtime: None,
                        etag,
                        version,
                        checked_at: Instant::now(),
                    },
                );
                Ok((ont, norm_et))
            }
            None => Err(AppApiError::NotFound(format!(
                "No shared ontology published yet at '{base_url}/current.json'"
            ))),
        }
    }

    fn build_missing_words_json(&self, ont: &VirtualOntology) -> Vec<Value> {
        let mut entries: Vec<(String, u32)> = {
            let guard = self.missing_words.lock().unwrap_or_else(|e| e.into_inner());
            guard.iter().map(|(k, v)| (k.clone(), *v)).collect()
        };
        entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        entries
            .into_iter()
            .map(|(term, count)| {
                let (tid, tname, tkind) = rank_missing_word_suggestion(ont, &term);
                json!({
                    "term": term,
                    "count": count,
                    "suggestedTargetId": tid,
                    "suggestedTargetName": tname,
                    "suggestedTargetKind": tkind,
                })
            })
            .collect()
    }

    /// `GET /v1/app/snapshot`: returns active ontology, conflicts, missing words, checkpoints,
    /// and AI/MCP metadata with strictly 0 Fabric DAX queries.
    pub async fn app_snapshot(&self, http_base: &str) -> Result<Value, AppApiError> {
        let (ont, etag, source, source_path, checkpoints) =
            self.load_app_state(false, true).await?;
        let conflicts = ontology::detect_app_conflicts(&ont);
        let missing_words = self.build_missing_words_json(&ont);
        let workspace = self
            .workspace_filter
            .clone()
            .or_else(|| ont.models.first().map(|m| m.workspace_name.clone()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Workspace".to_string());

        let ai_mode = match std::env::var("OFO_AI_MODE")
            .unwrap_or_default()
            .trim()
            .to_lowercase()
            .as_str()
        {
            "off" => "off",
            _ => "fabric_local",
        };
        let udf_configured = self
            .fabric_local_ai
            .udf_url
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
            || std::env::var("OFO_UDF_URL")
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        let notebook_configured = self.fabric_local_ai.queue_dir.is_some()
            || std::env::var("OFO_NOTEBOOK_URL")
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        let mcp_endpoint = format!("{}/mcp", http_base.trim_end_matches('/'));

        Ok(json!({
            "etag": etag,
            "version": ont.version,
            "source": source,
            "sourcePath": source_path,
            "workspace": workspace,
            "ontology": ont,
            "conflicts": conflicts,
            "missingWords": missing_words,
            "checkpoints": checkpoints,
            "ai": {
                "mode": ai_mode,
                "udfConfigured": udf_configured,
                "notebookConfigured": notebook_configured,
                "externalMcpTools": 7,
                "capabilities": {
                    "semanticSearch": ai_mode != "off" && udf_configured,
                    "piiCheck": true,
                    "executiveBriefs": ai_mode != "off" && notebook_configured,
                    "sayItSeeIt": true,
                },
            },
            "mcp": {
                "httpEndpoint": mcp_endpoint,
                "tools": [
                    "discover",
                    "peek",
                    "query",
                    "explain",
                    "ontology_search",
                    "ontology_resolve",
                    "ontology_lineage"
                ],
            }
        }))
    }

    /// `POST /v1/ontology/plan-draft`: applies allowlisted patches to a clone of the current
    /// ontology, validates, computes change plan + plain summary, and stages the exact candidate
    /// in a bounded (max 64) in-memory store for `publish_draft`.
    pub async fn plan_draft(
        &self,
        base_etag: &str,
        patches: Vec<ontology::OntologyDraftPatch>,
    ) -> Result<Value, AppApiError> {
        let (base_ont, current_etag, _, _, _) = self.load_app_state(true, false).await?;
        let req_etag = normalize_etag(base_etag);
        if !req_etag.is_empty() && req_etag != current_etag {
            return Err(AppApiError::PreconditionFailed {
                message: "Someone published a newer version".to_string(),
                current_etag,
            });
        }

        let candidate = ontology::apply_draft_patches(&base_ont, &patches)
            .map_err(|e| AppApiError::BadRequest(e.to_string()))?;
        let validation = ontology::validate_ontology(&candidate);
        let plan = ontology::plan_ontology_change(&base_ont, &candidate);
        let plan_sha256 = plan["plan_sha256"].as_str().unwrap_or("").to_string();
        let candidate_sha256 = compute_ontology_etag(&candidate);
        let (affected_ids, affected_models, protected_hits, plain_summary) =
            ontology::summarize_plan_plain(&plan, &candidate);

        if validation.ok {
            let mut guard = self.staged_drafts.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= MAX_STAGED_DRAFTS && !guard.contains_key(&candidate_sha256) {
                if let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, v)| v.created_at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_key);
                }
            }
            guard.insert(
                candidate_sha256.clone(),
                StagedDraftCandidate {
                    candidate_sha256: candidate_sha256.clone(),
                    base_etag: current_etag.clone(),
                    plan_sha256: plan_sha256.clone(),
                    candidate_ontology: candidate,
                    plan: plan.clone(),
                    created_at: Instant::now(),
                },
            );
        }

        Ok(json!({
            "ok": validation.ok,
            "base_etag": current_etag,
            "candidate_sha256": candidate_sha256,
            "plan_sha256": plan_sha256,
            "validation": {
                "ok": validation.ok,
                "errors": validation.errors,
                "warnings": validation.warnings,
            },
            "plan": plan,
            "affected_ids": affected_ids,
            "affected_models": affected_models,
            "protected_hits": protected_hits,
            "plain_summary": plain_summary,
        }))
    }

    /// `POST /v1/ontology/publish-draft`: publishes the EXACT reviewed candidate staged by
    /// `plan_draft`. Enforces strict `409` on unknown/mismatched hashes, `412` on stale
    /// `base_etag` (never silently adopts a newer ETag), and `423` on locked items without
    /// `force_locked: true`.
    pub async fn publish_draft(&self, req: PublishDraftRequest) -> Result<Value, AppApiError> {
        let cand_sha = req.candidate_sha256.trim().to_string();
        let plan_sha = req.plan_sha256.trim().to_string();
        if cand_sha.is_empty() || plan_sha.is_empty() {
            return Err(AppApiError::Conflict(
                "candidate_sha256 and plan_sha256 are required.".to_string(),
            ));
        }

        let staged = {
            let guard = self.staged_drafts.lock().unwrap_or_else(|e| e.into_inner());
            guard.get(&cand_sha).cloned()
        }
        .ok_or_else(|| {
            AppApiError::Conflict(
                "Draft candidate not found or expired. Re-run plan-draft before publishing."
                    .to_string(),
            )
        })?;

        if staged.plan_sha256 != plan_sha {
            return Err(AppApiError::Conflict(
                "plan_sha256 does not match the reviewed draft plan.".to_string(),
            ));
        }

        let (cur_ont, current_etag, _, _, _) = self.load_app_state(true, false).await?;
        let req_etag = normalize_etag(&req.base_etag);
        if req_etag.is_empty() || req_etag != current_etag || staged.base_etag != current_etag {
            return Err(AppApiError::PreconditionFailed {
                message: "Someone published a newer version".to_string(),
                current_etag,
            });
        }

        let validation = ontology::validate_ontology(&staged.candidate_ontology);
        if !validation.ok {
            return Err(AppApiError::BadRequest(format!(
                "Draft failed validation: {}",
                validation.errors.join("; ")
            )));
        }

        let fresh_plan = ontology::plan_ontology_change(&cur_ont, &staged.candidate_ontology);
        let mut locked_items: Vec<String> = staged.plan["locked_violations"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(fresh_plan["locked_violations"].as_array().into_iter().flatten())
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
        locked_items.sort();
        locked_items.dedup();
        if !locked_items.is_empty() && !req.force_locked {
            return Err(AppApiError::Locked {
                message: format!(
                    "{} protected item(s) modified or removed. Confirm force_locked to publish.",
                    locked_items.len()
                ),
                locked_items,
            });
        }

        let cp_name = req
            .checkpoint_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(validate_local_checkpoint_name)
            .transpose()
            .map_err(AppApiError::BadRequest)?;
        let cp_note = req
            .checkpoint_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let cp_creator = req
            .creator
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let ont = staged.candidate_ontology;
        let ont_sha = compute_ontology_etag(&ont);
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

        let (new_etag, recorded_cp): (String, Option<onelake::CheckpointMeta>) =
            match &self.ontology_source {
                Some(OntologySource::LocalFile(path)) => {
                    atomic_write_ontology_file(path, &ont)
                        .map_err(|e| AppApiError::Internal(e.to_string()))?;
                    let cp_meta = if let Some(name) = cp_name {
                        let meta = onelake::CheckpointMeta {
                            name,
                            version: ont.version.clone(),
                            sha256: ont_sha.clone(),
                            created_at: now.clone(),
                            creator: cp_creator.or_else(|| Some("Steward".to_string())),
                            description: cp_note,
                        };
                        upsert_local_checkpoint(path, meta.clone(), ont.clone())
                            .map_err(|e| AppApiError::Internal(e.to_string()))?;
                        Some(meta)
                    } else {
                        None
                    };
                    let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
                    let _ = self.cache.index_ontology_scoped("shared", &ont);
                    self.ontology_state.write().await.insert(
                        "shared".to_string(),
                        CachedOntologyEntry {
                            version: ont.version.clone(),
                            ontology: ont.clone(),
                            mtime,
                            etag: Some(ont_sha.clone()),
                            checked_at: Instant::now(),
                        },
                    );
                    (ont_sha.clone(), cp_meta)
                }
                Some(OntologySource::OneLakeBase { base_url }) => {
                    let receipt = onelake::publish_onelake_v1_with_checkpoint(
                        self.fabric.http(),
                        self.fabric.auth(),
                        base_url,
                        &ont,
                        None,
                        cp_creator.as_deref().unwrap_or("open-fabric-ontology-app"),
                        cp_name.as_deref(),
                        cp_note.as_deref(),
                        cp_creator.as_deref(),
                    )
                    .await
                    .map_err(|e| {
                        let msg = e.to_string();
                        if msg.contains("412") {
                            AppApiError::PreconditionFailed {
                                message: "Someone published a newer version".to_string(),
                                current_etag: current_etag.clone(),
                            }
                        } else {
                            AppApiError::Internal(msg)
                        }
                    })?;
                    let raw_et = receipt["etag"].as_str().map(ToString::to_string);
                    let norm_et = raw_et
                        .as_deref()
                        .map(normalize_etag)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| ont_sha.clone());
                    let _ = self.cache.index_ontology_scoped("shared", &ont);
                    self.ontology_state.write().await.insert(
                        "shared".to_string(),
                        CachedOntologyEntry {
                            version: ont.version.clone(),
                            ontology: ont.clone(),
                            mtime: None,
                            etag: raw_et,
                            checked_at: Instant::now(),
                        },
                    );
                    let cp_meta = receipt
                        .get("checkpoint")
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    (norm_et, cp_meta)
                }
                Some(OntologySource::OneLakeFile { .. }) | Some(OntologySource::HttpJson { .. }) => {
                    return Err(AppApiError::BadRequest(
                        "Single remote JSON URL is read-only; point --ontology to a OneLake v1 folder or local file to publish.".to_string(),
                    ));
                }
                None => {
                    let scope = self.app_scope_key().await;
                    let _ = self.cache.index_ontology_scoped(&scope, &ont);
                    self.ontology_state.write().await.insert(
                        scope,
                        CachedOntologyEntry {
                            version: ont.version.clone(),
                            ontology: ont.clone(),
                            mtime: None,
                            etag: Some(ont_sha.clone()),
                            checked_at: Instant::now(),
                        },
                    );
                    let cp_meta = if let Some(name) = cp_name {
                        let meta = onelake::CheckpointMeta {
                            name,
                            version: ont.version.clone(),
                            sha256: ont_sha.clone(),
                            created_at: now.clone(),
                            creator: cp_creator.or_else(|| Some("Steward".to_string())),
                            description: cp_note,
                        };
                        let mut cps = self.mem_checkpoints.write().await;
                        cps.retain(|c| !c.meta.name.eq_ignore_ascii_case(&meta.name));
                        cps.push(LocalCheckpointRecord {
                            meta: meta.clone(),
                            ontology: ont.clone(),
                        });
                        if cps.len() > MAX_LOCAL_CHECKPOINTS {
                            let drop_n = cps.len() - MAX_LOCAL_CHECKPOINTS;
                            cps.drain(0..drop_n);
                        }
                        Some(meta)
                    } else {
                        None
                    };
                    (ont_sha.clone(), cp_meta)
                }
            };

        {
            let mut guard = self.staged_drafts.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(&cand_sha);
        }

        Ok(json!({
            "ok": true,
            "version": ont.version,
            "etag": new_etag,
            "sha256": ont_sha,
            "checkpoint": recorded_cp,
        }))
    }

    /// `POST /v1/app/restore`: restores a named checkpoint (local file sibling store,
    /// OneLake `rollback_onelake_v1`, or in-memory store) with strict `base_etag` check.
    pub async fn restore_checkpoint(
        &self,
        checkpoint_name: &str,
        base_etag: &str,
    ) -> Result<Value, AppApiError> {
        let cp_name = checkpoint_name.trim();
        if cp_name.is_empty() {
            return Err(AppApiError::BadRequest(
                "checkpoint_name cannot be empty.".to_string(),
            ));
        }

        let (_, current_etag, _, _, _) = self.load_app_state(true, false).await?;
        let req_etag = normalize_etag(base_etag);
        if !req_etag.is_empty() && req_etag != current_etag {
            return Err(AppApiError::PreconditionFailed {
                message: "Someone published a newer version".to_string(),
                current_etag,
            });
        }

        match &self.ontology_source {
            Some(OntologySource::LocalFile(path)) => {
                let records = read_local_checkpoints(path);
                let rec = records
                    .iter()
                    .find(|r| r.meta.name == cp_name)
                    .or_else(|| records.iter().find(|r| r.meta.name.eq_ignore_ascii_case(cp_name)))
                    .ok_or_else(|| {
                        AppApiError::NotFound(format!("Checkpoint '{cp_name}' not found."))
                    })?;
                let restored = rec.ontology.clone();
                let matched_name = rec.meta.name.clone();
                atomic_write_ontology_file(path, &restored)
                    .map_err(|e| AppApiError::Internal(e.to_string()))?;
                let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
                let new_etag = compute_ontology_etag(&restored);
                let _ = self.cache.index_ontology_scoped("shared", &restored);
                self.ontology_state.write().await.insert(
                    "shared".to_string(),
                    CachedOntologyEntry {
                        version: restored.version.clone(),
                        ontology: restored.clone(),
                        mtime,
                        etag: Some(new_etag.clone()),
                        checked_at: Instant::now(),
                    },
                );
                Ok(json!({
                    "ok": true,
                    "restored_from": matched_name,
                    "version": restored.version,
                    "etag": new_etag,
                }))
            }
            Some(OntologySource::OneLakeBase { base_url }) => {
                let (restored, receipt) = onelake::rollback_onelake_v1(
                    self.fabric.http(),
                    self.fabric.auth(),
                    base_url,
                    Some(cp_name),
                    "open-fabric-ontology-app",
                )
                .await
                .map_err(|e| {
                    let msg = e.to_string();
                    if msg.contains("412") {
                        AppApiError::PreconditionFailed {
                            message: "Someone published a newer version".to_string(),
                            current_etag: current_etag.clone(),
                        }
                    } else if msg.contains("not readable") || msg.contains("not found") {
                        AppApiError::NotFound(msg)
                    } else {
                        AppApiError::Internal(msg)
                    }
                })?;
                let raw_et = receipt["etag"].as_str().map(ToString::to_string);
                let new_etag = raw_et
                    .as_deref()
                    .map(normalize_etag)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| compute_ontology_etag(&restored));
                let _ = self.cache.index_ontology_scoped("shared", &restored);
                self.ontology_state.write().await.insert(
                    "shared".to_string(),
                    CachedOntologyEntry {
                        version: restored.version.clone(),
                        ontology: restored.clone(),
                        mtime: None,
                        etag: raw_et,
                        checked_at: Instant::now(),
                    },
                );
                Ok(json!({
                    "ok": true,
                    "restored_from": receipt["restored_from_checkpoint"]
                        .as_str()
                        .unwrap_or(cp_name),
                    "version": restored.version,
                    "etag": new_etag,
                }))
            }
            Some(OntologySource::OneLakeFile { .. }) | Some(OntologySource::HttpJson { .. }) => {
                Err(AppApiError::BadRequest(
                    "Single remote JSON URL is read-only and does not support checkpoint restore."
                        .to_string(),
                ))
            }
            None => {
                let rec_opt = {
                    let cps = self.mem_checkpoints.read().await;
                    cps.iter()
                        .find(|r| r.meta.name == cp_name)
                        .or_else(|| cps.iter().find(|r| r.meta.name.eq_ignore_ascii_case(cp_name)))
                        .cloned()
                };
                let rec = rec_opt.ok_or_else(|| {
                    AppApiError::NotFound(format!("Checkpoint '{cp_name}' not found."))
                })?;
                let restored = rec.ontology;
                let new_etag = compute_ontology_etag(&restored);
                let scope = self.app_scope_key().await;
                let _ = self.cache.index_ontology_scoped(&scope, &restored);
                self.ontology_state.write().await.insert(
                    scope,
                    CachedOntologyEntry {
                        version: restored.version.clone(),
                        ontology: restored.clone(),
                        mtime: None,
                        etag: Some(new_etag.clone()),
                        checked_at: Instant::now(),
                    },
                );
                Ok(json!({
                    "ok": true,
                    "restored_from": rec.meta.name,
                    "version": restored.version,
                    "etag": new_etag,
                }))
            }
        }
    }

    /// `POST /v1/app/live-figure`: on-click live DAX measure lookup for a single ontology metric.
    pub async fn app_live_figure(&self, metric_id: &str) -> Result<Value, AppApiError> {
        let mid = metric_id.trim();
        if mid.is_empty() {
            return Err(AppApiError::BadRequest("metric_id is required.".to_string()));
        }
        let (ont, _, _, _, _) = self.load_app_state(false, false).await?;
        let metric = ont
            .metrics
            .iter()
            .find(|m| m.id == mid)
            .or_else(|| ont.metrics.iter().find(|m| m.name.eq_ignore_ascii_case(mid)))
            .ok_or_else(|| AppApiError::NotFound(format!("Metric '{mid}' not found.")))?;
        let binding = metric
            .bindings
            .iter()
            .find(|b| b.role.eq_ignore_ascii_case("canonical"))
            .or_else(|| {
                metric.owner_model_id.as_deref().and_then(|oid| {
                    metric
                        .bindings
                        .iter()
                        .find(|b| b.model_id.eq_ignore_ascii_case(oid))
                })
            })
            .or_else(|| metric.bindings.first())
            .ok_or_else(|| {
                AppApiError::BadRequest(format!("Metric '{}' has no model binding.", metric.id))
            })?;

        let model_name = ont
            .models
            .iter()
            .find(|m| m.model_id.eq_ignore_ascii_case(&binding.model_id))
            .map(|m| m.name.clone())
            .unwrap_or_else(|| binding.model_id.clone());

        let spec = SingleQuerySpec {
            model: model_name.clone(),
            measures: vec![binding.measure.clone()],
            ..Default::default()
        };
        let batch = self
            .query_batch(vec![spec])
            .await
            .map_err(|e| AppApiError::BadRequest(e.to_string()))?;

        let first_res = batch
            .get("results")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .unwrap_or(&batch);
        if let Some(err_msg) = first_res.get("error").and_then(|v| v.as_str()) {
            return Err(AppApiError::BadRequest(err_msg.to_string()));
        }
        if first_res.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            return Err(AppApiError::BadRequest("Live query failed".to_string()));
        }

        let val = first_res
            .get("rows")
            .and_then(|v| v.as_array())
            .and_then(|rows| rows.first())
            .and_then(|row| extract_measure_value(row, &binding.measure))
            .unwrap_or(Value::Null);
        let formatted = format_live_figure(&val, metric.unit.as_deref());
        let checked_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

        Ok(json!({
            "ok": true,
            "metric_id": metric.id,
            "value": val,
            "formatted": formatted,
            "model_name": model_name,
            "measure": binding.measure,
            "checked_at": checked_at,
        }))
    }

    /// `POST /v1/app/compare-live`: on-click concurrent live comparison of two ontology metrics.
    pub async fn app_compare_live(
        &self,
        left_metric_id: &str,
        right_metric_id: &str,
    ) -> Result<Value, AppApiError> {
        let (left_res, right_res) = tokio::join!(
            self.app_live_figure(left_metric_id),
            self.app_live_figure(right_metric_id)
        );
        let left = left_res?;
        let right = right_res?;
        Ok(json!({
            "ok": true,
            "left": left,
            "right": right,
            "note": "Live figures checked under your access permissions. Exact variance attribution requires a reconciliation measure.",
        }))
    }

    /// `POST /v1/app/missing-word`: increments anonymous term count (zero PII) and ranks the
    /// closest existing metric or concept locally (zero DAX queries).
    pub async fn record_missing_word(&self, term: &str) -> Result<Value, AppApiError> {
        let normalized = term.trim().to_lowercase();
        if normalized.is_empty() {
            return Err(AppApiError::BadRequest("term cannot be empty.".to_string()));
        }
        if normalized.len() > 120 {
            return Err(AppApiError::BadRequest(
                "term exceeds 120-character limit.".to_string(),
            ));
        }
        let count = {
            let mut guard = self.missing_words.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard.entry(normalized.clone()).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };
        let (ont, _, _, _, _) = self.load_app_state(false, false).await?;
        let missing_words = self.build_missing_words_json(&ont);
        Ok(json!({
            "ok": true,
            "term": normalized,
            "count": count,
            "missingWords": missing_words,
        }))
    }

    /// `POST /v1/app/graph-path`: returns shortest semantic path between two ontology objects
    /// with exact predicates, inverse predicates, cross-model filterability, and descriptions.
    pub async fn app_graph_path(
        &self,
        from: &str,
        to: &str,
        max_hops: Option<usize>,
    ) -> Result<Value, AppApiError> {
        let from_t = from.trim();
        let to_t = to.trim();
        if from_t.is_empty() || to_t.is_empty() {
            return Err(AppApiError::BadRequest(
                "Both 'from' and 'to' are required.".to_string(),
            ));
        }
        let (ont, _, _, _, _) = self.load_app_state(false, false).await?;
        let graph = ontology::OntologyGraph::build(&ont);
        let raw = graph.shortest_path(&ont, from_t, to_t, max_hops.unwrap_or(4));
        if !raw["reachable"].as_bool().unwrap_or(false) {
            return Ok(json!({
                "found": false,
                "hops": 0,
                "nodes": [],
                "edges": [],
            }));
        }

        let mut nodes: Vec<Value> = Vec::new();
        let mut seen_nodes: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(f_node) = raw.get("from").filter(|v| v.is_object()) {
            if let Some(id) = f_node["id"].as_str() {
                seen_nodes.insert(id.to_string());
            }
            nodes.push(f_node.clone());
        }

        let mut edges: Vec<Value> = Vec::new();
        if let Some(steps) = raw.get("path").and_then(|v| v.as_array()) {
            for step in steps {
                let s_from = step["from"].as_str().unwrap_or("");
                let s_to = step["to"].as_str().unwrap_or("");
                let s_from_name = step["from_name"].as_str().unwrap_or(s_from);
                let s_to_name = step["to_name"].as_str().unwrap_or(s_to);
                let s_pred = step["predicate"].as_str().unwrap_or("related_to");
                let s_kind = step["edge_kind"].as_str().unwrap_or("");
                let link_id = step["link_id"].as_str();

                if !s_to.is_empty() && seen_nodes.insert(s_to.to_string()) {
                    let kind = infer_node_kind(&ont, s_to);
                    nodes.push(json!({
                        "id": s_to,
                        "kind": kind,
                        "name": s_to_name,
                    }));
                }

                let (inverse_predicate, can_filter_cross_model, description) = if let Some(lid) =
                    link_id
                {
                    if let Some(link) = ont.links.iter().find(|l| l.id == lid) {
                        let is_reverse = link
                            .to_concept_id
                            .as_deref()
                            .map(|tc| tc == s_from)
                            .unwrap_or(false)
                            && link
                                .from_concept_id
                                .as_deref()
                                .map(|fc| fc == s_to)
                                .unwrap_or(false);
                        let inv = if is_reverse {
                            link.predicate
                                .clone()
                                .unwrap_or_else(|| "related_to".to_string())
                        } else {
                            link.inverse_predicate
                                .clone()
                                .unwrap_or_else(|| default_inverse_predicate(s_pred))
                        };
                        let desc = if link.description.trim().is_empty() {
                            format!("{s_from_name} {s_pred} {s_to_name}")
                        } else {
                            link.description.clone()
                        };
                        (inv, link.join_safety == "safe_treatas", desc)
                    } else {
                        (
                            default_inverse_predicate(s_pred),
                            false,
                            format!("{s_from_name} {s_pred} {s_to_name}"),
                        )
                    }
                } else {
                    let inv = match (s_kind, s_pred) {
                        ("inheritance", "extends") => "specialized_by".to_string(),
                        ("inheritance", "specialized_by") => "extends".to_string(),
                        ("binding", "measured_by") => "measures".to_string(),
                        ("binding", "measures") => "measured_by".to_string(),
                        ("binding", "bound_in") => "contains".to_string(),
                        ("rule", "governed_by") => "governs".to_string(),
                        ("rule", "governs") => "governed_by".to_string(),
                        _ => default_inverse_predicate(s_pred),
                    };
                    (inv, false, format!("{s_from_name} {s_pred} {s_to_name}"))
                };

                edges.push(json!({
                    "from": s_from,
                    "to": s_to,
                    "predicate": s_pred,
                    "inverse_predicate": inverse_predicate,
                    "can_filter_cross_model": can_filter_cross_model,
                    "description": description,
                }));
            }
        }

        Ok(json!({
            "found": true,
            "hops": edges.len(),
            "nodes": nodes,
            "edges": edges,
        }))
    }

    /// `GET /v1/app/export?format=turtle|owl`: returns raw W3C Turtle or OWL RDF/XML of active ontology.
    pub async fn app_export_rdf(&self, format: &str) -> Result<(String, &'static str), AppApiError> {
        let (ont, _, _, _, _) = self.load_app_state(false, false).await?;
        match format.trim().to_lowercase().as_str() {
            "" | "turtle" | "ttl" => Ok((
                ontology::export_turtle(&ont),
                "text/turtle; charset=utf-8",
            )),
            "owl" | "rdf" | "xml" => Ok((
                ontology::export_owl_xml(&ont),
                "application/rdf+xml; charset=utf-8",
            )),
            other => Err(AppApiError::BadRequest(format!(
                "Unsupported export format '{other}'. Use 'turtle' or 'owl'."
            ))),
        }
    }

    /// `POST /v1/app/ai/search`: semantic search powered by a configured Fabric User Data Function
    /// (4s timeout, metadata-only payload, strictly grounded to active ontology IDs) with instant
    /// automatic fallback to local FTS5 + token/slang/trigram similarity search.
    pub async fn app_ai_search(&self, query: &str, limit: usize) -> Result<Value, AppApiError> {
        let q = query.trim();
        let lim = if limit == 0 { 6 } else { limit.min(25) };
        if q.is_empty() {
            return Ok(json!({
                "ok": true,
                "source": "local_spotlight",
                "matches": [],
            }));
        }

        let (ont, _, _, _, _) = self.load_app_state(false, false).await?;

        let mut item_meta: std::collections::HashMap<String, (String, String)> =
            std::collections::HashMap::new();
        let mut items_payload: Vec<Value> = Vec::new();
        for m in &ont.metrics {
            item_meta.insert(m.id.clone(), ("metric".to_string(), m.name.clone()));
            items_payload.push(json!({
                "id": m.id,
                "kind": "metric",
                "name": m.name,
                "description": m.description,
                "synonyms": m.synonyms,
            }));
        }
        for c in &ont.concepts {
            item_meta.insert(c.id.clone(), ("concept".to_string(), c.name.clone()));
            items_payload.push(json!({
                "id": c.id,
                "kind": "concept",
                "name": c.name,
                "description": c.description,
                "synonyms": c.synonyms,
            }));
        }
        for r in &ont.rules {
            item_meta.insert(r.id.clone(), ("rule".to_string(), r.name.clone()));
            items_payload.push(json!({
                "id": r.id,
                "kind": "rule",
                "name": r.name,
                "description": r.statement,
                "synonyms": r.tags,
            }));
        }
        for sp in &ont.shared_properties {
            item_meta.insert(
                sp.id.clone(),
                ("shared_property".to_string(), sp.name.clone()),
            );
            items_payload.push(json!({
                "id": sp.id,
                "kind": "shared_property",
                "name": sp.name,
                "description": sp.description,
                "synonyms": sp.synonyms,
            }));
        }

        if let Some(udf_url) = self
            .fabric_local_ai
            .udf_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let payload = json!({
                "op": "semantic_search",
                "query": q,
                "limit": lim,
                "items": items_payload,
            });
            if let Ok(resp) = self
                .fabric
                .http()
                .post(udf_url)
                .timeout(Duration::from_secs(4))
                .json(&payload)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.json::<Value>().await {
                        if let Some(arr) = body.get("matches").and_then(|v| v.as_array()) {
                            let mut grounded: Vec<Value> = Vec::new();
                            let mut seen: std::collections::HashSet<String> =
                                std::collections::HashSet::new();
                            for item in arr {
                                let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
                                    continue;
                                };
                                let Some((kind, name)) = item_meta.get(id) else {
                                    continue;
                                };
                                if !seen.insert(id.to_string()) {
                                    continue;
                                }
                                let score = item
                                    .get("score")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.5)
                                    .clamp(0.0, 1.0);
                                let reason = item
                                    .get("reason")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("Related meaning");
                                grounded.push(json!({
                                    "id": id,
                                    "kind": kind,
                                    "name": name,
                                    "score": (score * 100.0).round() / 100.0,
                                    "reason": reason,
                                }));
                                if grounded.len() >= lim {
                                    break;
                                }
                            }
                            return Ok(json!({
                                "ok": true,
                                "source": "fabric_udf",
                                "matches": grounded,
                            }));
                        }
                    }
                }
            }
        }

        // Local FTS5 + token/slang/trigram similarity fallback
        let scope = self.app_scope_key().await;
        let _ = self.cache.index_ontology_scoped(&scope, &ont);
        let fts_hits = self
            .cache
            .search_ontology_fts_scoped(&scope, q, None, lim * 2)
            .unwrap_or_default();
        let fts_ids: std::collections::HashSet<String> = fts_hits
            .iter()
            .filter_map(|v| v.get("id").and_then(|x| x.as_str()).map(ToString::to_string))
            .collect();

        let matches = rank_local_spotlight_matches(&ont, q, &fts_ids, lim);
        Ok(json!({
            "ok": true,
            "source": "local_spotlight",
            "matches": matches,
        }))
    }

    /// `POST /v1/app/ai/brief`: returns an audited plain-English brief for a staged change plan
    /// (`kind: "ripple"`) or KPI conflict pair (`kind: "conflict"`). When a Fabric Local AI
    /// Notebook queue directory is configured, checks `outbox/<key>.json`, audits it strictly with
    /// `audit_grounded_ai_text`, and returns `source: "fabric_notebook"` if approved. When missing
    /// from outbox, atomically writes an `inbox/<key>.json` job (`queued: true`) and immediately
    /// returns the deterministic template so readers never wait.
    pub async fn app_ai_brief(&self, req: AiBriefRequest) -> Result<Value, AppApiError> {
        let (ont, _, _, _, _) = self.load_app_state(false, false).await?;
        let kind_norm = req.kind.trim().to_lowercase();
        let is_conflict = kind_norm == "conflict"
            || (kind_norm.is_empty()
                && req.left_id.is_some()
                && req.right_id.is_some()
                && req.plan_sha256.is_none()
                && req.candidate_sha256.is_none());

        let audience = req
            .audience
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let (
            resolved_kind,
            queue_key,
            alt_outbox_key,
            deterministic_text,
            allowed_names,
            expected_counts,
            plan_sha_out,
        ) = if is_conflict {
            let left_id = req
                .left_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppApiError::BadRequest("left_id is required for conflict briefs.".to_string())
                })?;
            let right_id = req
                .right_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppApiError::BadRequest("right_id is required for conflict briefs.".to_string())
                })?;

            let left_m = ont
                .metrics
                .iter()
                .find(|m| m.id == left_id)
                .ok_or_else(|| AppApiError::NotFound(format!("Metric '{left_id}' not found.")))?;
            let right_m = ont
                .metrics
                .iter()
                .find(|m| m.id == right_id)
                .ok_or_else(|| AppApiError::NotFound(format!("Metric '{right_id}' not found.")))?;

            let model_name_for = |m: &ontology::OntologyMetric| -> String {
                m.owner_model_id
                    .as_deref()
                    .or_else(|| m.bindings.first().map(|b| b.model_id.as_str()))
                    .and_then(|mid| ont.models.iter().find(|x| x.model_id == mid))
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| "a semantic model".to_string())
            };
            let left_model = model_name_for(left_m);
            let right_model = model_name_for(right_m);

            let mut model_set: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for b in left_m.bindings.iter().chain(right_m.bindings.iter()) {
                model_set.insert(b.model_id.as_str());
            }
            let official_count = [left_m, right_m]
                .iter()
                .filter(|m| m.state == "certified")
                .count();
            let protected_count = [left_m, right_m].iter().filter(|m| m.locked).count();

            let template = format!(
                "Two metrics named {} exist across {} and {}. Pick one official metric or give each a distinct name.",
                left_m.name, left_model, right_model
            );
            let mut allowed = vec![
                left_m.id.clone(),
                left_m.name.clone(),
                right_m.id.clone(),
                right_m.name.clone(),
                left_model,
                right_model,
            ];
            for ns in &ont.namespaces {
                allowed.push(ns.id.clone());
                allowed.push(ns.name.clone());
            }
            let counts = vec![
                ("official metric".to_string(), official_count),
                ("metric".to_string(), 2usize),
                ("model".to_string(), model_set.len().max(1)),
                ("protected".to_string(), protected_count),
            ];
            let base_key = format!(
                "conflict_{}",
                &sha256_hex(&format!("{left_id}|{right_id}"))[..24]
            );
            let key = match &audience {
                Some(aud) => format!("{base_key}_{}", sanitize_queue_key(aud)),
                None => base_key.clone(),
            };
            (
                "conflict".to_string(),
                key,
                Some(base_key),
                template,
                allowed,
                counts,
                None,
            )
        } else {
            let cand_sha_req = req
                .candidate_sha256
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let plan_sha_req = req
                .plan_sha256
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let staged = {
                let guard = self.staged_drafts.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(csha) = cand_sha_req {
                    guard.get(csha).cloned()
                } else if let Some(psha) = plan_sha_req {
                    guard.values().find(|s| s.plan_sha256 == psha).cloned()
                } else {
                    None
                }
            };

            let staged = staged.ok_or_else(|| {
                AppApiError::NotFound(
                    "Staged draft plan not found. Run plan-draft before requesting a brief."
                        .to_string(),
                )
            })?;

            let (affected_ids, affected_models, protected_hits, plain_summary) =
                ontology::summarize_plan_plain(&staged.plan, &staged.candidate_ontology);
            let official_metrics_hit = staged
                .candidate_ontology
                .metrics
                .iter()
                .filter(|m| m.state == "certified" && affected_ids.contains(&m.id))
                .count();
            let total_metrics_hit = staged
                .candidate_ontology
                .metrics
                .iter()
                .filter(|m| affected_ids.contains(&m.id))
                .count();

            let mut allowed: Vec<String> = Vec::new();
            for m in &staged.candidate_ontology.metrics {
                allowed.push(m.id.clone());
                allowed.push(m.name.clone());
            }
            for c in &staged.candidate_ontology.concepts {
                allowed.push(c.id.clone());
                allowed.push(c.name.clone());
            }
            for r in &staged.candidate_ontology.rules {
                allowed.push(r.id.clone());
                allowed.push(r.name.clone());
            }
            for l in &staged.candidate_ontology.links {
                allowed.push(l.id.clone());
            }
            for ns in &staged.candidate_ontology.namespaces {
                allowed.push(ns.id.clone());
                allowed.push(ns.name.clone());
            }
            for sp in &staged.candidate_ontology.shared_properties {
                allowed.push(sp.id.clone());
                allowed.push(sp.name.clone());
            }
            for md in &staged.candidate_ontology.models {
                allowed.push(md.model_id.clone());
                allowed.push(md.name.clone());
            }

            let counts = vec![
                ("official metric".to_string(), official_metrics_hit),
                ("metric".to_string(), total_metrics_hit),
                ("model".to_string(), affected_models.len()),
                ("protected".to_string(), protected_hits.len()),
            ];

            let base_key = sanitize_queue_key(&staged.plan_sha256);
            let key = match &audience {
                Some(aud) => format!("{base_key}_{}", sanitize_queue_key(aud)),
                None => base_key.clone(),
            };

            (
                "ripple".to_string(),
                key,
                Some(base_key),
                plain_summary,
                allowed,
                counts,
                Some(staged.plan_sha256),
            )
        };

        if let Some(queue_dir) = &self.fabric_local_ai.queue_dir {
            let outbox_dir = queue_dir.join("outbox");
            let primary_outbox = outbox_dir.join(format!("{queue_key}.json"));
            let fallback_outbox = alt_outbox_key
                .as_ref()
                .filter(|alt| *alt != &queue_key)
                .map(|alt| outbox_dir.join(format!("{alt}.json")));

            let outbox_hit = if primary_outbox.exists() {
                Some(primary_outbox)
            } else {
                fallback_outbox.filter(|p| p.exists())
            };

            if let Some(outbox_path) = outbox_hit {
                if let Ok(raw) = std::fs::read_to_string(&outbox_path) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        let draft_text = val
                            .get("text")
                            .and_then(|v| v.as_str())
                            .or_else(|| val.get("brief").and_then(|v| v.as_str()))
                            .unwrap_or("");
                        let audit = ontology::audit_grounded_ai_text(
                            draft_text,
                            &allowed_names,
                            &expected_counts,
                        );
                        if audit.passed {
                            return Ok(json!({
                                "ok": true,
                                "source": "fabric_notebook",
                                "suggested": true,
                                "audited": true,
                                "queued": false,
                                "queue_key": queue_key,
                                "text": draft_text.trim(),
                                "plan_sha256": plan_sha_out,
                            }));
                        } else {
                            return Ok(json!({
                                "ok": true,
                                "source": "template",
                                "suggested": false,
                                "audited": false,
                                "queued": false,
                                "queue_key": queue_key,
                                "text": deterministic_text,
                                "plan_sha256": plan_sha_out,
                                "audit_rejected": true,
                                "audit_reasons": audit.reasons,
                            }));
                        }
                    }
                }
            }

            // Missing from outbox: atomically enqueue job into inbox/<key>.json and return template immediately
            let inbox_path = queue_dir.join("inbox").join(format!("{queue_key}.json"));
            let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let job = json!({
                "key": queue_key,
                "kind": resolved_kind,
                "plan_sha256": plan_sha_out,
                "audience": audience,
                "template": deterministic_text,
                "expected_counts": expected_counts,
                "created_at": now,
            });
            let bytes = serde_json::to_vec_pretty(&job)
                .map_err(|e| AppApiError::Internal(e.to_string()))?;
            atomic_write_json_bytes(&inbox_path, &bytes)
                .map_err(|e| AppApiError::Internal(e.to_string()))?;

            return Ok(json!({
                "ok": true,
                "source": "template",
                "suggested": false,
                "audited": false,
                "queued": true,
                "queue_key": queue_key,
                "text": deterministic_text,
                "plan_sha256": plan_sha_out,
            }));
        }

        Ok(json!({
            "ok": true,
            "source": "template",
            "suggested": false,
            "audited": false,
            "queued": false,
            "queue_key": queue_key,
            "text": deterministic_text,
            "plan_sha256": plan_sha_out,
        }))
    }

    /// `POST /v1/app/ai/suggest-draft`: parses a plain-English steward request into grounded
    /// `OntologyDraftPatch` items and immediately computes a validated `plan_preview` in a single
    /// round-trip whenever one or more grounded patches were produced.
    pub async fn app_ai_suggest_draft(
        &self,
        base_etag: &str,
        prompt: &str,
        target_id: Option<&str>,
    ) -> Result<Value, AppApiError> {
        let (ont, current_etag, _, _, _) = self.load_app_state(true, false).await?;
        let req_etag = normalize_etag(base_etag);
        if !req_etag.is_empty() && req_etag != current_etag {
            return Err(AppApiError::PreconditionFailed {
                message: "Someone published a newer version".to_string(),
                current_etag,
            });
        }

        let parsed = ontology::parse_plain_english_draft(&ont, prompt, target_id);
        let plan_preview = if !parsed.patches.is_empty() {
            self.plan_draft(&current_etag, parsed.patches.clone()).await?
        } else {
            Value::Null
        };

        Ok(json!({
            "ok": true,
            "source": "deterministic",
            "summary": parsed.summary,
            "patches": parsed.patches,
            "unmatched": parsed.unmatched,
            "plan_preview": plan_preview,
        }))
    }

    /// `POST /v1/app/ai/pii-check`: scans steward text fields locally for emails, phone numbers,
    /// SSN/TFN-like 9-digit IDs, credit-card-like 16-digit sequences, and secret/bearer tokens,
    /// and merges optional Fabric Local AI User Data Function findings (e.g. GLiNER) when
    /// `udf_url` is configured, with automatic fallback to deterministic checks.
    pub async fn app_ai_pii_check(
        &self,
        texts: Vec<(String, String)>,
    ) -> Result<Value, AppApiError> {
        let mut findings = ontology::scan_sensitive_text(&texts);
        let mut source = "deterministic";

        if let Some(udf_url) = self
            .fabric_local_ai
            .udf_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let payload = json!({
                "op": "pii_check",
                "texts": texts
                    .iter()
                    .map(|(label, text)| json!({ "label": label, "text": text }))
                    .collect::<Vec<_>>(),
            });
            if let Ok(resp) = self
                .fabric
                .http()
                .post(udf_url)
                .timeout(Duration::from_secs(4))
                .json(&payload)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.json::<Value>().await {
                        if let Some(arr) = body.get("findings").and_then(|v| v.as_array()) {
                            source = "fabric_udf";
                            let mut seen: std::collections::HashSet<(String, String, String)> =
                                findings
                                    .iter()
                                    .map(|f| {
                                        (
                                            f.label.to_lowercase(),
                                            f.kind.to_lowercase(),
                                            f.snippet.to_lowercase(),
                                        )
                                    })
                                    .collect();
                            for item in arr {
                                let label = item
                                    .get("label")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("Draft text")
                                    .trim()
                                    .to_string();
                                let kind = item
                                    .get("kind")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("sensitive")
                                    .trim()
                                    .to_string();
                                let snippet = item
                                    .get("snippet")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim()
                                    .to_string();
                                if snippet.is_empty() {
                                    continue;
                                }
                                let suggestion = item
                                    .get("suggestion")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(
                                        "Remove personal or sensitive detail before saving to shared OneLake.",
                                    )
                                    .to_string();
                                let key = (
                                    label.to_lowercase(),
                                    kind.to_lowercase(),
                                    snippet.to_lowercase(),
                                );
                                if seen.insert(key) {
                                    findings.push(ontology::SensitiveFinding {
                                        label,
                                        kind,
                                        snippet,
                                        suggestion,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(json!({
            "ok": true,
            "source": source,
            "clean": findings.is_empty(),
            "findings": findings,
        }))
    }
}

fn compact_applicable_rules(
    ont: Option<&VirtualOntology>,
    schema: &ModelSchema,
    measures: &[String],
    columns: &[String],
) -> Vec<Value> {
    let Some(o) = ont else {
        return Vec::new();
    };
    if o.rules.is_empty() {
        return Vec::new();
    }
    ontology::matching_rules_for_query(o, &schema.model_id, &schema.model_name, measures, columns)
        .into_iter()
        .map(ontology::compact_rule_json)
        .collect()
}

/// Normalize DAX-style bracketed (`[Sales Amount]`) or table-qualified (`'Key Measures'[Sales Amount]`,
/// `Key Measures[Sales Amount]`) measure references into `(optional_table_hint, bare_measure_name)`.
fn normalize_measure_ref(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let name = inner.trim();
        if !name.is_empty() && !name.contains('[') {
            return (None, name.to_string());
        }
    }
    if trimmed.contains('[') && trimmed.ends_with(']') {
        if let Ok((tbl, col)) = split_table_column(trimmed) {
            if !tbl.is_empty() && !col.is_empty() {
                return (Some(tbl), col);
            }
        }
    }
    (None, trimmed.to_string())
}

/// Case-insensitive in-place deduplication preserving first occurrence order.
fn dedup_ci(items: &mut Vec<String>) {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::with_capacity(items.len());
    items.retain(|s| seen.insert(s.to_lowercase()));
}

/// Resolve `Table[Column]`, `'Table'[Column]`, `Table.Column`, `Table Column`, or an unambiguous
/// bare column name (`Year` -> `Date[Year]`) against `schema`, preventing unnecessary `discover` turns.
fn resolve_column_spec(schema: &ModelSchema, spec: &str) -> Result<(String, String)> {
    resolve_column_spec_with_ont(schema, spec, None)
}

fn resolve_column_spec_with_ont(
    schema: &ModelSchema,
    spec: &str,
    ont: Option<&VirtualOntology>,
) -> Result<(String, String)> {
    let trimmed = spec.trim();
    if trimmed.contains('[') {
        let (t, c) = split_table_column(trimmed)?;
        return resolve_schema_column_with_ont(schema, &t, &c, ont);
    }
    if schema.columns.is_empty() {
        bail!("Column '{spec}' must use Table[Column] format.");
    }
    let visible: Vec<&crate::fabric::ColumnMeta> = schema
        .columns
        .iter()
        .filter(|c| !c.is_hidden && !c.name.starts_with("RowNumber-"))
        .collect();
    // 1. Exact `Table.Column` or `Table Column` match
    let combined_hits: Vec<(&str, &str)> = visible
        .iter()
        .filter(|c| {
            let dot = format!("{}.{}", c.table, c.name);
            let sp = format!("{} {}", c.table, c.name);
            dot.eq_ignore_ascii_case(trimmed) || sp.eq_ignore_ascii_case(trimmed)
        })
        .map(|c| (c.table.as_str(), c.name.as_str()))
        .collect();
    if combined_hits.len() == 1 {
        return Ok((combined_hits[0].0.to_string(), combined_hits[0].1.to_string()));
    }
    // 2. Unambiguous bare column name (`Year` -> `Date[Year]`, `Category` -> `Product[Category]`)
    let bare_hits: Vec<(&str, &str)> = visible
        .iter()
        .filter(|c| c.name.eq_ignore_ascii_case(trimmed))
        .map(|c| (c.table.as_str(), c.name.as_str()))
        .collect();
    if bare_hits.len() == 1 {
        return Ok((bare_hits[0].0.to_string(), bare_hits[0].1.to_string()));
    }
    if bare_hits.len() > 1 {
        let opts: Vec<String> = bare_hits
            .iter()
            .map(|(t, c)| format!("{}[{c}]", quote_table(t)))
            .collect();
        bail!(
            "Column '{trimmed}' is ambiguous in '{}': specify one of {}.",
            schema.model_name,
            opts.join(", ")
        );
    }
    // 3. Ontology-aware fallback: Concept.Property / Concept.Column, steward property, or bare concept
    if let Some(o) = ont {
        if let Some((left, right)) = trimmed.rsplit_once('.') {
            if !left.trim().is_empty() && !right.trim().is_empty() {
                match ontology::resolve_concept_column_on_model(
                    o,
                    &schema.model_id,
                    Some(left.trim()),
                    right.trim(),
                ) {
                    Ok(Some((ot, oc))) => {
                        if let Ok(resolved) = resolve_schema_column(schema, &ot, &oc) {
                            return Ok(resolved);
                        }
                    }
                    Err(msg) => bail!("{msg}"),
                    Ok(None) => {}
                }
            }
        }
        match ontology::resolve_concept_column_on_model(o, &schema.model_id, None, trimmed) {
            Ok(Some((ot, oc))) => {
                if let Ok(resolved) = resolve_schema_column(schema, &ot, &oc) {
                    return Ok(resolved);
                }
            }
            Err(msg) => bail!("{msg}"),
            Ok(None) => {}
        }
    }
    let avail: Vec<String> = visible
        .iter()
        .map(|c| format!("{}[{}]", c.table, c.name))
        .collect();
    let avail_refs: Vec<&str> = avail.iter().map(String::as_str).collect();
    bail!(
        "{}",
        format_not_found("Column", trimmed, &schema.model_name, &avail_refs)
    )
}

fn resolve_schema_column(schema: &ModelSchema, table: &str, column: &str) -> Result<(String, String)> {
    resolve_schema_column_with_ont(schema, table, column, None)
}

fn resolve_schema_column_with_ont(
    schema: &ModelSchema,
    table: &str,
    column: &str,
    ont: Option<&VirtualOntology>,
) -> Result<(String, String)> {
    if schema.columns.is_empty() {
        return Ok((table.trim().to_string(), column.trim().to_string()));
    }
    if let Some(cm) = schema
        .columns
        .iter()
        .find(|c| c.table.eq_ignore_ascii_case(table.trim()) && c.name.eq_ignore_ascii_case(column.trim()))
    {
        return Ok((cm.table.clone(), cm.name.clone()));
    }
    if let Some(o) = ont {
        match ontology::resolve_concept_column_on_model(
            o,
            &schema.model_id,
            Some(table.trim()),
            column.trim(),
        ) {
            Ok(Some((ot, oc))) => {
                if let Some(cm) = schema
                    .columns
                    .iter()
                    .find(|c| c.table.eq_ignore_ascii_case(&ot) && c.name.eq_ignore_ascii_case(&oc))
                {
                    return Ok((cm.table.clone(), cm.name.clone()));
                }
            }
            Err(msg) => bail!("{msg}"),
            Ok(None) => {}
        }
    }
    let table_cols: Vec<&str> = schema
        .columns
        .iter()
        .filter(|c| !c.is_hidden && c.table.eq_ignore_ascii_case(table.trim()))
        .map(|c| c.name.as_str())
        .collect();
    if !table_cols.is_empty() {
        let ctx = format!("table '{}' of '{}'", table, schema.model_name);
        bail!("{}", format_not_found("Column", column, &ctx, &table_cols));
    }
    let avail_tables: Vec<&str> = schema
        .tables
        .iter()
        .filter(|t| !t.is_hidden)
        .map(|t| t.name.as_str())
        .collect();
    bail!("{}", format_not_found("Table", table, &schema.model_name, &avail_tables));
}

fn format_not_found(kind: &str, requested: &str, scope: &str, candidates: &[&str]) -> String {
    let suggestions = vector::suggest_similar(requested, candidates, 3);
    let has_suggestions = !suggestions.is_empty();
    let hint = if !has_suggestions {
        String::new()
    } else {
        let quoted: Vec<String> = suggestions.into_iter().map(|s| format!("'{s}'")).collect();
        format!(" Did you mean: {}?", quoted.join(", "))
    };
    let label = match kind {
        "Model" => "live models",
        "Measure" => "measures",
        "Column" => "columns",
        "Table" => "tables",
        _ => "options",
    };
    let cap = if has_suggestions { 10usize } else { 25usize };
    let listed = if candidates.len() > cap {
        format!("{}, ... (+{} more)", candidates[..cap].join(", "), candidates.len() - cap)
    } else {
        candidates.join(", ")
    };
    if kind == "Model" {
        format!("Model '{requested}' not found.{hint} Available {label}: {listed}")
    } else if kind == "Column" {
        format!("Column '{requested}' not found in {scope}.{hint} Available {label}: {listed}")
    } else {
        format!("{kind} '{requested}' not found in '{scope}'.{hint} Available {label}: {listed}")
    }
}

fn match_filter_value<'a>(v: &str, real_strs: &[&'a str]) -> Option<&'a str> {
    if real_strs.contains(&v) {
        return None;
    }
    let vl = v.to_lowercase();
    // 1. Unique case-insensitive exact match ("north" -> "North")
    let exact_ci: Vec<&str> = real_strs
        .iter()
        .copied()
        .filter(|r| r.to_lowercase() == vl)
        .collect();
    if exact_ci.len() == 1 {
        return Some(exact_ci[0]);
    }
    // 2. Unique substring match ("2009" -> "CY 2009", "cameras" -> "Cameras and camcorders")
    let sub: Vec<&str> = real_strs
        .iter()
        .copied()
        .filter(|r| r.to_lowercase().contains(&vl))
        .collect();
    if sub.len() == 1 {
        return Some(sub[0]);
    }
    // 3. Vector Spotlight trigram fuzzy match ("regin-a" -> "Region-A", strictly user-scoped RLS cache)
    vector::best_vector_value_match(v, real_strs)
}

fn ws_name_matches(workspace_name: &str, ws_filter: Option<&str>) -> bool {
    match ws_filter.filter(|s| !s.trim().is_empty()) {
        Some(f) => workspace_name.to_lowercase().contains(&f.to_lowercase()),
        None => true,
    }
}

fn compact_error_line(e: &anyhow::Error) -> String {
    let flat: String = e.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 220 {
        flat
    } else {
        let mut out: String = flat.chars().take(217).collect();
        out.push_str("...");
        out
    }
}

fn filter_by_ws(models: Vec<ModelSchema>, ws_filter: Option<&str>) -> Vec<ModelSchema> {
    match ws_filter.filter(|s| !s.trim().is_empty()) {
        Some(f) => {
            let fl = f.to_lowercase();
            models
                .into_iter()
                .filter(|m| m.workspace_id.to_lowercase() == fl || m.workspace_name.to_lowercase().contains(&fl))
                .collect()
        }
        None => models,
    }
}

/// Canonical business concept for deduplicating auto-picked `explain` dimensions across tables
/// (e.g. `Cost Region`, `F0 Region`, `Region without default` all map to `"region"`).
fn dim_concept(col_name: &str) -> String {
    let tokens: Vec<String> = col_name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(ToString::to_string)
        .collect();
    if tokens.is_empty() {
        return col_name.to_lowercase();
    }
    let head = if tokens.len() >= 2 && tokens.last().map(String::as_str) == Some("name") {
        &tokens[..tokens.len() - 1]
    } else {
        &tokens[..]
    };
    for concept in [
        "region",
        "country",
        "state",
        "continent",
        "city",
        "category",
        "subcategory",
        "segment",
        "department",
        "channel",
        "brand",
        "status",
        "sku",
        "workspace",
        "operation",
        "capacity",
    ] {
        if head.last().map(String::as_str) == Some(concept)
            || head.first().map(String::as_str) == Some(concept)
        {
            return concept.to_string();
        }
    }
    if matches!(head.last().map(String::as_str), Some("type" | "kind")) {
        return head.join(" ");
    }
    head.join(" ")
}

/// Deterministic ascending sort for `peek` values (numeric order for numbers, lexicographical otherwise)
/// so `values`, `min`, and `max` are always ordered cleanly even when VertiPaq returns dictionary order.
fn sort_peek_values(values: &mut [Value]) {
    values.sort_by(|a, b| match (a.as_f64(), b.as_f64()) {
        (Some(na), Some(nb)) => na.partial_cmp(&nb).unwrap_or(std::cmp::Ordering::Equal),
        _ => {
            let sa = a.as_str().map(str::to_string).unwrap_or_else(|| a.to_string());
            let sb = b.as_str().map(str::to_string).unwrap_or_else(|| b.to_string());
            sa.cmp(&sb)
        }
    });
}

/// Look up a column value in a DAX `ROW(...)` result accepting either bare (`"min"`) or bracketed (`"[min]"`) keys.
fn find_dax_col(row: &Map<String, Value>, name: &str) -> Option<Value> {
    let bracketed = format!("[{name}]");
    for (k, v) in row {
        if k.eq_ignore_ascii_case(name) || k.eq_ignore_ascii_case(&bracketed) {
            return Some(v.clone());
        }
    }
    None
}

/// Compact huge `TREATAS({...})` literal lists in returned JSON `"dax"` previews (never altering
/// the executed DAX or cache hash!) so cross-model filters with hundreds of bridged keys do not
/// blow 40KB+ into an AI agent's context window.
fn compact_dax_preview(dax: &str) -> String {
    if dax.len() <= 800 || !dax.contains("TREATAS({") {
        return dax.to_string();
    }
    let mut out = String::with_capacity(dax.len().min(1024));
    let mut rest = dax;
    while let Some(pos) = rest.find("TREATAS({") {
        let head_end = pos + "TREATAS({".len();
        out.push_str(&rest[..head_end]);
        let after = &rest[head_end..];
        let mut depth = 0usize;
        let mut in_str = false;
        let mut close_idx: Option<usize> = None;
        let mut item_ends: Vec<usize> = Vec::new();
        let bytes = after.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if b == b'"' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                        i += 2;
                        continue;
                    }
                    in_str = false;
                }
            } else {
                match b {
                    b'"' => in_str = true,
                    b'(' => depth += 1,
                    b')' => depth = depth.saturating_sub(1),
                    b',' if depth == 0 => item_ends.push(i),
                    b'}' if depth == 0 => {
                        close_idx = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        if let Some(cidx) = close_idx {
            let total_items = item_ends.len() + 1;
            if total_items > 6 {
                let cut = item_ends[4];
                out.push_str(&after[..cut]);
                out.push_str(&format!(", /* ... +{} more */ }}", total_items - 5));
            } else {
                out.push_str(&after[..=cidx]);
            }
            rest = &after[cidx + 1..];
        } else {
            out.push_str(after);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn elapsed_ms(t0: Instant) -> f64 {
    (t0.elapsed().as_secs_f64() * 10000.0).round() / 10.0
}

fn val_as_key(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn first_cell_value(res: &Value) -> Value {
    res["rows"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|r| r.as_object())
        .and_then(|o| o.values().next())
        .cloned()
        .unwrap_or(Value::Null)
}

fn is_time_column(schema: &ModelSchema, col_spec: &str) -> bool {
    let Ok((tbl, col)) = split_table_column(col_spec) else {
        return false;
    };
    if let Some(cm) = schema
        .columns
        .iter()
        .find(|c| c.table.eq_ignore_ascii_case(&tbl) && c.name.eq_ignore_ascii_case(&col))
    {
        let dt = cm.data_type.to_lowercase();
        if dt.contains("date") || dt.contains("time") {
            return true;
        }
    }
    let tl = tbl.to_lowercase();
    let cl = col.to_lowercase();
    tl.contains("date")
        || tl.contains("calendar")
        || tl.contains("time")
        || matches!(
            cl.as_str(),
            "date"
                | "year"
                | "quarter"
                | "month"
                | "monthname"
                | "month name"
                | "month_name"
                | "day name"
                | "day_name"
                | "weekday"
                | "yearmonth"
                | "year month"
                | "year_month"
                | "week"
                | "period"
        )
        || cl.ends_with("date")
        || cl.ends_with("month")
        || cl.ends_with("quarter")
        || cl.starts_with("fiscal ")
        || cl.starts_with("fiscal_")
}

/// Cyclic-safe multi-hop BFS over `(parent, child)` edges returning sorted descendant IDs within `max_hops`.
/// Uses a fast frontier scan (skipping SipHash overhead on small frontiers).
pub fn bfs_chain_ids(edges: &[(String, String)], start_id: &str, max_hops: usize) -> Vec<String> {
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::with_capacity(64);
    let mut frontier: Vec<&str> = vec![start_id];
    let mut out: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    seen.insert(start_id);

    for _ in 0..max_hops {
        if frontier.is_empty() {
            break;
        }
        let mut next: Vec<&str> = Vec::new();
        if frontier.len() <= 16 {
            for (p, c) in edges {
                let ps = p.as_str();
                if frontier.contains(&ps) && seen.insert(c.as_str()) {
                    out.insert(c.clone());
                    next.push(c.as_str());
                }
            }
        } else {
            let fset: std::collections::HashSet<&str> = frontier.iter().copied().collect();
            for (p, c) in edges {
                if fset.contains(p.as_str()) && seen.insert(c.as_str()) {
                    out.insert(c.clone());
                    next.push(c.as_str());
                }
            }
        }
        frontier = next;
    }
    out.into_iter().collect()
}

enum FusedExplainOutcome {
    Hit(FusedExplainResult),
    BlankCurrent,
    Fallback,
}

/// Heuristic predicting whether a `peek` column is likely high-cardinality (>50 distinct values)
/// so its full-column `MIN`/`MAX`/`DISTINCTCOUNT` bounds query runs in parallel with `TOPN(...)`
/// (cutting cold latency ~45-50%) while keeping small executive dimensions at 1 HTTP call.
fn likely_high_cardinality_column(col_name: &str, data_type: &str) -> bool {
    let dl = data_type.to_lowercase();
    let nl = col_name.to_lowercase();
    if dl.contains("date") || dl.contains("time") {
        return true;
    }
    if matches!(
        dl.as_str(),
        "int64" | "integer" | "double" | "decimal" | "currency" | "whole number"
    ) {
        let small_num = ["year", "quarter", "month", "week", "day", "flag", "tier", "level", "rating"]
            .iter()
            .any(|k| nl.contains(k));
        return !small_num;
    }
    if matches!(
        nl.as_str(),
        "category"
            | "subcategory"
            | "region"
            | "segment"
            | "continent"
            | "country"
            | "state"
            | "channel"
            | "status"
            | "type"
            | "class"
            | "department"
            | "brand"
            | "gender"
            | "day name"
            | "month name"
    ) {
        return false;
    }
    [
        "date", "time", "city", "customer", "client", "product", "sku", "email", "order",
        "invoice", "account", "suburb", "postal", "zip", "address", "street", "employee",
        "vendor", "supplier", "merchant", "asset", "device", "code", "number",
    ]
    .iter()
    .any(|k| nl.contains(k))
        || nl.ends_with("id")
        || nl.ends_with("key")
}

struct FusedExplainResult {
    cur_total: Value,
    prev_total: Value,
    single_results: Vec<(String, Value)>,
    var_results: Vec<(String, Value, Value)>,
}

fn parse_fused_explain_rows(
    rows: &[serde_json::Map<String, Value>],
    measure_name: &str,
    candidates: &[String],
    is_yoy: bool,
    cap: usize,
) -> Option<FusedExplainResult> {
    let mut saw_marker = false;
    let mut cur_total: Option<Value> = None;
    let mut prev_total: Option<Value> = None;
    let mut cur_dims: std::collections::HashMap<String, Vec<(String, Value)>> =
        std::collections::HashMap::new();
    let mut prev_dims: std::collections::HashMap<String, Vec<(String, Value)>> =
        std::collections::HashMap::new();

    for r in rows {
        let period = r.get("P").and_then(|v| v.as_str())?;
        let dim = r.get("D").and_then(|v| v.as_str())?;
        if !matches!(period, "C" | "P") {
            continue;
        }
        saw_marker = true;
        let val = r.get("V").cloned().unwrap_or(Value::Null);
        if dim == "__TOTAL__" {
            if period == "C" {
                cur_total = Some(val);
            } else {
                prev_total = Some(val);
            }
            continue;
        }
        let member = r
            .get("M")
            .and_then(|v| v.as_str())
            .unwrap_or("(Blank)")
            .to_string();
        if period == "C" {
            cur_dims.entry(dim.to_string()).or_default().push((member, val));
        } else {
            prev_dims.entry(dim.to_string()).or_default().push((member, val));
        }
    }

    if !saw_marker {
        return None;
    }
    let cur_val = cur_total?;
    let cur_num = cur_val.as_f64()?;
    if !cur_num.is_finite() {
        return None;
    }

    let prev_val = if is_yoy {
        let pv = prev_total?;
        let pn = pv.as_f64()?;
        if !pn.is_finite() {
            return None;
        }
        pv
    } else {
        Value::Null
    };
    let prev_num = prev_val.as_f64().unwrap_or(0.0);

    // Negative-total safety: if the fused query ran TOPN DESC and a negative-total period
    // hit `cap` rows on any candidate dimension, fall back so TOPN ASC captures true shortfalls.
    if cur_num < 0.0 && cur_dims.values().any(|v| v.len() >= cap) {
        return None;
    }
    if is_yoy && prev_num < 0.0 && prev_dims.values().any(|v| v.len() >= cap) {
        return None;
    }

    let sort_and_pack = |dim: &str, mut pairs: Vec<(String, Value)>, descending: bool| -> Value {
        pairs.sort_by(|a, b| {
            let va = a.1.as_f64().unwrap_or(0.0);
            let vb = b.1.as_f64().unwrap_or(0.0);
            let ord = if descending {
                vb.partial_cmp(&va)
            } else {
                va.partial_cmp(&vb)
            }
            .unwrap_or(std::cmp::Ordering::Equal);
            ord.then_with(|| a.0.cmp(&b.0))
        });
        let (_, col_only) = split_table_column(dim).unwrap_or_else(|_| (String::new(), dim.to_string()));
        let packed: Vec<Value> = pairs
            .into_iter()
            .map(|(m, v)| {
                let mut obj = serde_json::Map::new();
                obj.insert(col_only.clone(), Value::String(m));
                obj.insert(measure_name.to_string(), v);
                Value::Object(obj)
            })
            .collect();
        json!({ "ok": true, "rows": packed })
    };

    let mut single_results = Vec::new();
    let mut var_results = Vec::new();
    if is_yoy {
        for dim in candidates {
            let rc = sort_and_pack(dim, cur_dims.remove(dim).unwrap_or_default(), cur_num >= 0.0);
            let rp = sort_and_pack(dim, prev_dims.remove(dim).unwrap_or_default(), prev_num >= 0.0);
            var_results.push((dim.clone(), rc, rp));
        }
    } else {
        for dim in candidates {
            let rc = sort_and_pack(dim, cur_dims.remove(dim).unwrap_or_default(), cur_num >= 0.0);
            single_results.push((dim.clone(), rc));
        }
    }

    Some(FusedExplainResult {
        cur_total: cur_val,
        prev_total: prev_val,
        single_results,
        var_results,
    })
}

fn compute_ontology_etag(ont: &VirtualOntology) -> String {
    if let Some(sha) = ont.sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return sha.to_string();
    }
    sha256_hex(&serde_json::to_string(ont).unwrap_or_default())
}

pub fn normalize_etag(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("W/").or_else(|| s.strip_prefix("w/")) {
        s = rest.trim();
    }
    s.trim_matches('"').trim().to_string()
}

fn validate_local_checkpoint_name(raw: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Checkpoint name cannot be empty.".to_string());
    }
    if trimmed.len() > 80 {
        return Err(format!("Checkpoint name '{trimmed}' exceeds 80-character limit."));
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(format!(
            "Invalid checkpoint name '{trimmed}': must not contain '/', '\\\\', '..', or control characters."
        ));
    }
    Ok(trimmed.to_string())
}

fn checkpoint_sidecar_path(ont_path: &std::path::Path) -> PathBuf {
    let mut os = ont_path.as_os_str().to_os_string();
    os.push(".checkpoints.json");
    PathBuf::from(os)
}

fn atomic_write_json_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let nonce = LOCAL_WRITE_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".tmp-{}-{nonce}", std::process::id()));
    let tmp_path = PathBuf::from(tmp_os);
    std::fs::write(&tmp_path, bytes)?;
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    Ok(())
}

fn atomic_write_ontology_file(path: &std::path::Path, ont: &VirtualOntology) -> Result<()> {
    let val = serde_json::to_value(ont)?;
    onelake::assert_metadata_only(&val)?;
    let bytes = serde_json::to_vec_pretty(ont)?;
    atomic_write_json_bytes(path, &bytes)
}

fn read_local_checkpoints(ont_path: &std::path::Path) -> Vec<LocalCheckpointRecord> {
    let cp_path = checkpoint_sidecar_path(ont_path);
    let Ok(raw) = std::fs::read_to_string(&cp_path) else {
        return Vec::new();
    };
    serde_json::from_str::<LocalCheckpointStore>(&raw)
        .map(|s| s.checkpoints)
        .unwrap_or_default()
}

fn upsert_local_checkpoint(
    ont_path: &std::path::Path,
    meta: onelake::CheckpointMeta,
    ontology: VirtualOntology,
) -> Result<()> {
    let cp_path = checkpoint_sidecar_path(ont_path);
    let mut store = LocalCheckpointStore {
        checkpoints: read_local_checkpoints(ont_path),
    };
    store
        .checkpoints
        .retain(|c| !c.meta.name.eq_ignore_ascii_case(&meta.name));
    store
        .checkpoints
        .push(LocalCheckpointRecord { meta, ontology });
    if store.checkpoints.len() > MAX_LOCAL_CHECKPOINTS {
        let drop_n = store.checkpoints.len() - MAX_LOCAL_CHECKPOINTS;
        store.checkpoints.drain(0..drop_n);
    }
    let bytes = serde_json::to_vec_pretty(&store)?;
    atomic_write_json_bytes(&cp_path, &bytes)
}

fn rank_missing_word_suggestion(
    ont: &VirtualOntology,
    term: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let q = term.trim().to_lowercase();
    if q.is_empty() {
        return (None, None, None);
    }

    // 1. Direct deterministic ontology resolution if already known
    let resolved = ontology::resolve_term(ont, &q, None);
    if resolved["found"].as_bool().unwrap_or(false) {
        if let Some(obj) = resolved.get("resolved").filter(|v| v.is_object()) {
            if let (Some(id), Some(name)) = (obj["id"].as_str(), obj["name"].as_str()) {
                let kind = resolved["kind"].as_str().unwrap_or("metric").to_string();
                return (Some(id.to_string()), Some(name.to_string()), Some(kind));
            }
        }
    }

    // 2. Local token, substring, trigram, and business-slang scoring across metrics and concepts
    let slang_hints: &[(&str, &[&str])] = &[
        ("takings", &["sales", "revenue", "income"]),
        ("turnover", &["sales", "revenue"]),
        ("topline", &["sales", "revenue"]),
        ("top line", &["sales", "revenue"]),
        ("spend", &["cost", "expense", "opex"]),
        ("outgoings", &["cost", "expense"]),
        ("opex", &["cost", "expense"]),
        ("profit", &["margin", "ebitda", "net income"]),
        ("bottom line", &["margin", "profit", "net income"]),
        ("client", &["customer", "account"]),
        ("buyer", &["customer", "account"]),
        ("sku", &["product", "item"]),
    ];
    let expanded_terms: Vec<&str> = slang_hints
        .iter()
        .find(|(k, _)| *k == q.as_str())
        .map(|(_, hints)| hints.to_vec())
        .unwrap_or_default();

    let q_tokens = vector::tokenize(&q);
    let score_text = |name: &str, synonyms: &[String], desc: &str, certified: bool| -> f64 {
        let nl = name.to_lowercase();
        let mut score = 0.0f64;
        if nl == q {
            score += 100.0;
        } else if nl.contains(&q) || q.contains(&nl) {
            score += 45.0;
        }
        for s in synonyms {
            let sl = s.to_lowercase();
            if sl == q {
                score += 90.0;
            } else if sl.contains(&q) || q.contains(&sl) {
                score += 35.0;
            }
        }
        let hay = format!("{} {} {}", name, synonyms.join(" "), desc);
        let hay_tokens = vector::tokenize(&hay);
        for qt in &q_tokens {
            if hay_tokens.iter().any(|ht| ht == qt) {
                score += 20.0;
            } else if hay_tokens.iter().any(|ht| ht.starts_with(qt) || qt.starts_with(ht)) {
                score += 10.0;
            }
        }
        for hint in &expanded_terms {
            if nl.contains(hint) || hay.to_lowercase().contains(hint) {
                score += 30.0;
            }
        }
        score += trigram_dice(&q, &nl) * 25.0;
        if certified && score > 0.0 {
            score += 3.0;
        }
        score
    };

    let mut best: Option<(f64, String, String, String)> = None;
    for m in &ont.metrics {
        let sc = score_text(&m.name, &m.synonyms, &m.description, m.state == "certified");
        if best.as_ref().map(|b| sc > b.0).unwrap_or(true) {
            best = Some((sc, m.id.clone(), m.name.clone(), "metric".to_string()));
        }
    }
    for c in &ont.concepts {
        let sc = score_text(&c.name, &c.synonyms, &c.description, c.state == "certified") * 0.95;
        if best.as_ref().map(|b| sc > b.0).unwrap_or(true) {
            best = Some((sc, c.id.clone(), c.name.clone(), "concept".to_string()));
        }
    }

    if let Some((sc, id, name, kind)) = best {
        if sc > 0.0 {
            return (Some(id), Some(name), Some(kind));
        }
    }
    if let Some(m) = ont
        .metrics
        .iter()
        .find(|m| m.state == "certified")
        .or_else(|| ont.metrics.first())
    {
        return (
            Some(m.id.clone()),
            Some(m.name.clone()),
            Some("metric".to_string()),
        );
    }
    (None, None, None)
}

fn trigram_dice(a: &str, b: &str) -> f64 {
    let make = |s: &str| -> std::collections::HashSet<String> {
        let chars: Vec<char> = s.chars().collect();
        if chars.len() < 3 {
            let mut set = std::collections::HashSet::new();
            if !s.is_empty() {
                set.insert(s.to_string());
            }
            return set;
        }
        chars.windows(3).map(|w| w.iter().collect()).collect()
    };
    let sa = make(a);
    let sb = make(b);
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count() as f64;
    (2.0 * inter) / ((sa.len() + sb.len()) as f64)
}

fn extract_measure_value(row: &Value, measure: &str) -> Option<Value> {
    let obj = row.as_object()?;
    let bracketed = format!("[{measure}]");
    if let Some(v) = obj.get(&bracketed).or_else(|| obj.get(measure)) {
        return Some(v.clone());
    }
    for (k, v) in obj {
        let stripped = k.trim_matches(|c| c == '[' || c == ']');
        if stripped.eq_ignore_ascii_case(measure) {
            return Some(v.clone());
        }
    }
    obj.values().find(|v| v.is_number()).cloned()
}

fn format_live_figure(val: &Value, unit: Option<&str>) -> String {
    let Some(num) = val.as_f64() else {
        return match val {
            Value::Null => "Blank".to_string(),
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
    };
    if let Some(u) = unit {
        let ul = u.to_lowercase();
        if ul.contains("percent") || ul == "%" {
            let pct = if num.abs() <= 1.0 { num * 100.0 } else { num };
            return format!("{pct:.1}%");
        }
    }
    let neg = num < 0.0;
    let abs = num.abs();
    let is_int_like = (abs - abs.round()).abs() < 1e-6;
    let (int_part, frac_part) = if is_int_like {
        (format!("{:.0}", abs.round()), String::new())
    } else {
        let s = format!("{abs:.2}");
        let mut parts = s.splitn(2, '.');
        (
            parts.next().unwrap_or("0").to_string(),
            format!(".{}", parts.next().unwrap_or("00")),
        )
    };
    let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3);
    for (i, ch) in int_part.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let grouped_fwd: String = grouped.chars().rev().collect();
    if neg {
        format!("-{grouped_fwd}{frac_part}")
    } else {
        format!("{grouped_fwd}{frac_part}")
    }
}

fn infer_node_kind(ont: &VirtualOntology, id: &str) -> &'static str {
    if ont.concepts.iter().any(|c| c.id == id) {
        "concept"
    } else if ont.metrics.iter().any(|m| m.id == id) {
        "metric"
    } else if ont.models.iter().any(|m| m.model_id == id) {
        "model"
    } else if ont.rules.iter().any(|r| r.id == id) {
        "rule"
    } else {
        "concept"
    }
}

fn default_inverse_predicate(pred: &str) -> String {
    match pred.trim().to_lowercase().as_str() {
        "places" => "is placed by".to_string(),
        "contains" => "is contained in".to_string(),
        "owns" => "is owned by".to_string(),
        "belongs_to" | "belongs to" => "has".to_string(),
        "filters" => "is filtered by".to_string(),
        "extends" => "specialized_by".to_string(),
        "specialized_by" => "extends".to_string(),
        other => format!("inverse of {other}"),
    }
}

fn sanitize_queue_key(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('_');
            prev_sep = true;
        }
        if out.len() >= 80 {
            break;
        }
    }
    let trimmed = out.trim_end_matches('_');
    if trimmed.is_empty() {
        "brief".to_string()
    } else {
        trimmed.to_string()
    }
}

fn rank_local_spotlight_matches(
    ont: &VirtualOntology,
    query: &str,
    fts_ids: &std::collections::HashSet<String>,
    limit: usize,
) -> Vec<Value> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }

    let slang_hints: &[(&str, &[&str])] = &[
        ("takings", &["sales", "revenue", "income"]),
        ("turnover", &["sales", "revenue"]),
        ("topline", &["sales", "revenue"]),
        ("top line", &["sales", "revenue"]),
        ("spend", &["cost", "expense", "opex"]),
        ("outgoings", &["cost", "expense"]),
        ("opex", &["cost", "expense"]),
        ("profit", &["margin", "ebitda", "net income"]),
        ("bottom line", &["margin", "profit", "net income"]),
        ("client", &["customer", "account"]),
        ("buyer", &["customer", "account"]),
        ("sku", &["product", "item"]),
    ];
    let expanded_terms: Vec<&str> = slang_hints
        .iter()
        .find(|(k, _)| *k == q.as_str())
        .map(|(_, hints)| hints.to_vec())
        .unwrap_or_default();

    let q_tokens = vector::tokenize(&q);
    let score_item = |id: &str,
                      name: &str,
                      synonyms: &[String],
                      desc: &str,
                      certified: bool|
     -> (f64, &'static str) {
        let nl = name.to_lowercase();
        let mut score = 0.0f64;
        let mut reason = "Related meaning";

        if fts_ids.contains(id) {
            score += 35.0;
            reason = "Matched indexed words";
        }
        if nl == q {
            score += 100.0;
            reason = "Exact name match";
        } else if nl.contains(&q) || q.contains(&nl) {
            score += 50.0;
            reason = "Matched name";
        }
        for s in synonyms {
            let sl = s.to_lowercase();
            if sl == q {
                score += 90.0;
                reason = "Exact synonym match";
            } else if sl.contains(&q) || q.contains(&sl) {
                score += 38.0;
                reason = "Matched synonym";
            }
        }
        let hay = format!("{} {} {}", name, synonyms.join(" "), desc);
        let hay_l = hay.to_lowercase();
        let hay_tokens = vector::tokenize(&hay);
        for qt in &q_tokens {
            if hay_tokens.iter().any(|ht| ht == qt) {
                score += 22.0;
            } else if hay_tokens
                .iter()
                .any(|ht| ht.starts_with(qt) || qt.starts_with(ht))
            {
                score += 10.0;
            }
        }
        for hint in &expanded_terms {
            if nl.contains(hint) || hay_l.contains(hint) {
                score += 32.0;
                reason = "Related business meaning";
            }
        }
        score += trigram_dice(&q, &nl) * 20.0;
        if certified && score > 0.0 {
            score += 3.0;
        }
        (score, reason)
    };

    let mut ranked: Vec<(f64, Value)> = Vec::new();
    for m in &ont.metrics {
        let (sc, reason) = score_item(&m.id, &m.name, &m.synonyms, &m.description, m.state == "certified");
        if sc > 8.0 {
            let norm = (sc / 100.0).clamp(0.1, 0.99);
            ranked.push((
                sc,
                json!({
                    "id": m.id,
                    "kind": "metric",
                    "name": m.name,
                    "score": (norm * 100.0).round() / 100.0,
                    "reason": reason,
                }),
            ));
        }
    }
    for c in &ont.concepts {
        let (sc, reason) = score_item(&c.id, &c.name, &c.synonyms, &c.description, c.state == "certified");
        if sc > 8.0 {
            let norm = (sc / 100.0).clamp(0.1, 0.99);
            ranked.push((
                sc,
                json!({
                    "id": c.id,
                    "kind": "concept",
                    "name": c.name,
                    "score": (norm * 100.0).round() / 100.0,
                    "reason": reason,
                }),
            ));
        }
    }
    for r in &ont.rules {
        let (sc, reason) = score_item(&r.id, &r.name, &r.tags, &r.statement, r.state == "certified");
        if sc > 10.0 {
            let norm = (sc / 100.0).clamp(0.1, 0.99);
            ranked.push((
                sc,
                json!({
                    "id": r.id,
                    "kind": "rule",
                    "name": r.name,
                    "score": (norm * 100.0).round() / 100.0,
                    "reason": reason,
                }),
            ));
        }
    }
    for sp in &ont.shared_properties {
        let (sc, reason) = score_item(&sp.id, &sp.name, &sp.synonyms, &sp.description, sp.state == "certified");
        if sc > 10.0 {
            let norm = (sc / 100.0).clamp(0.1, 0.99);
            ranked.push((
                sc,
                json!({
                    "id": sp.id,
                    "kind": "shared_property",
                    "name": sp.name,
                    "score": (norm * 100.0).round() / 100.0,
                    "reason": reason,
                }),
            ));
        }
    }

    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    ranked.into_iter().take(limit).map(|(_, v)| v).collect()
}
