//! Optional local HTTP JSON sidecar (`--http`) and single-binary embedded UI host (`--ui`).

use crate::dax::FilterSpec;
use crate::engine::{
    normalize_etag, AiBriefRequest, AppApiError, PublishDraftRequest, RouterEngine, SingleQuerySpec,
};
use crate::mcp::{handle_rpc, LATEST_PROTOCOL_VERSION};
use crate::ontology::OntologyDraftPatch;
use anyhow::Result;
use axum::{
    extract::{Query, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;

const EMBEDDED_UI_HTML: &str = include_str!("../ui/bundle/index.html");

#[derive(Clone, Debug)]
pub struct HttpServerOptions {
    pub serve_root_ui: bool,
    pub require_bearer_auth: bool,
    pub public_base_url: Option<String>,
}

impl Default for HttpServerOptions {
    fn default() -> Self {
        Self {
            serve_root_ui: true,
            require_bearer_auth: false,
            public_base_url: None,
        }
    }
}

#[derive(Clone)]
struct HttpAppState {
    engine: RouterEngine,
    opts: HttpServerOptions,
}

pub fn build_router(engine: RouterEngine) -> Router {
    build_router_with_options(engine, HttpServerOptions::default())
}

pub fn build_router_with_options(engine: RouterEngine, opts: HttpServerOptions) -> Router {
    let serve_root_ui = opts.serve_root_ui;
    let state = HttpAppState { engine, opts };
    let mut router = Router::new()
        .route("/ui", get(serve_embedded_ui))
        .route("/health", get(health))
        .route("/mcp", post(http_mcp).delete(http_mcp_delete))
        .route("/v1/discover", post(http_discover))
        .route("/v1/peek", post(http_peek))
        .route("/v1/query", post(http_query))
        .route("/v1/explain", post(http_explain))
        .route("/v1/spotlight", post(http_spotlight))
        .route("/v1/ontology/search", post(http_ont_search))
        .route("/v1/ontology/resolve", post(http_ont_resolve))
        .route("/v1/ontology/lineage", post(http_ont_lineage))
        .route("/v1/ontology/draft", post(http_ont_draft))
        .route("/v1/ontology/publish", post(http_ont_publish))
        .route("/v1/ontology/rollback", post(http_ont_rollback))
        .route("/v1/ontology/checkpoints", post(http_ont_checkpoints))
        .route("/v1/app/snapshot", get(http_app_snapshot))
        .route("/v1/ontology/plan-draft", post(http_ont_plan_draft))
        .route("/v1/ontology/publish-draft", post(http_ont_publish_draft))
        .route("/v1/app/restore", post(http_app_restore))
        .route("/v1/app/live-figure", post(http_app_live_figure))
        .route("/v1/app/compare-live", post(http_app_compare_live))
        .route("/v1/app/missing-word", post(http_app_missing_word))
        .route("/v1/app/graph-path", post(http_app_graph_path))
        .route("/v1/app/export", get(http_app_export))
        .route("/v1/app/ai/search", post(http_app_ai_search))
        .route("/v1/app/ai/brief", post(http_app_ai_brief))
        .route("/v1/app/ai/suggest-draft", post(http_app_ai_suggest_draft))
        .route("/v1/app/ai/pii-check", post(http_app_ai_pii_check));

    if serve_root_ui {
        router = router.route("/", get(serve_embedded_ui));
    }

    router
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_guard_middleware,
        ))
        .with_state(state)
}

pub fn parse_bind_addr(bind_addr: &str) -> Result<(SocketAddr, bool)> {
    let trimmed = bind_addr.trim();
    if let Some(port_str) = trimmed
        .strip_prefix("localhost:")
        .or_else(|| trimmed.strip_prefix("LOCALHOST:"))
    {
        let addr: SocketAddr = format!("127.0.0.1:{port_str}").parse()?;
        return Ok((addr, true));
    }
    let addr: SocketAddr = trimmed.parse()?;
    let is_loopback = addr.ip().is_loopback();
    Ok((addr, is_loopback))
}

pub async fn serve_http(engine: RouterEngine, bind_addr: &str) -> Result<()> {
    serve_http_inner(engine, bind_addr, false).await
}

pub async fn serve_ui(engine: RouterEngine, bind_addr: &str) -> Result<()> {
    serve_http_inner(engine, bind_addr, true).await
}

async fn serve_http_inner(engine: RouterEngine, bind_addr: &str, serve_root_ui: bool) -> Result<()> {
    let (addr, is_loopback) = parse_bind_addr(bind_addr)?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    let opts = HttpServerOptions {
        serve_root_ui,
        require_bearer_auth: !is_loopback,
        public_base_url: Some(format!("http://{local_addr}")),
    };
    if serve_root_ui {
        eprintln!("open-fabric-ontology UI & HTTP sidecar listening on http://{local_addr}");
    } else {
        eprintln!("open-fabric-ontology HTTP sidecar listening on http://{local_addr} (UI at /ui)");
    }
    if opts.require_bearer_auth {
        eprintln!(
            "Non-loopback bind detected: Authorization: Bearer <token> is required on /v1/* and /mcp"
        );
    }
    axum::serve(listener, build_router_with_options(engine, opts)).await?;
    Ok(())
}

async fn security_guard_middleware(
    State(st): State<HttpAppState>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let method = req.method();
    let headers = req.headers();

    // 1. Non-loopback auth guard: require Bearer token on /v1/* and /mcp
    if st.opts.require_bearer_auth
        && (path == "/mcp" || path.starts_with("/v1/"))
        && extract_bearer(headers).is_none()
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "ok": false,
                "error": "unauthorized",
                "message": "Authorization: Bearer <token> header is required when serving on a non-loopback address."
            })),
        )
            .into_response();
    }

    // 2. Same-origin CSRF guard on mutating app endpoints
    if method == Method::POST && is_csrf_protected_path(path) {
        if let Some(origin_raw) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            let host_raw = headers
                .get(header::HOST)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !origin_matches_host(origin_raw, host_raw) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "ok": false,
                        "error": "csrf_rejected",
                        "message": "Cross-origin request rejected."
                    })),
                )
                    .into_response();
            }
        }
    }

    next.run(req).await
}

fn is_csrf_protected_path(path: &str) -> bool {
    matches!(
        path,
        "/v1/ontology/plan-draft"
            | "/v1/ontology/publish-draft"
            | "/v1/app/restore"
            | "/v1/app/missing-word"
            | "/v1/app/ai/search"
            | "/v1/app/ai/brief"
            | "/v1/app/ai/suggest-draft"
            | "/v1/app/ai/pii-check"
    )
}

fn parse_host_port(authority: &str, default_port: u16) -> Option<(String, u16)> {
    let a = authority.trim();
    if a.is_empty() || a.contains('/') || a.contains('?') || a.contains('#') || a.contains('@') {
        return None;
    }
    if let Some(rest) = a.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = format!("[{}]", rest[..close].to_lowercase());
        let after = &rest[close + 1..];
        let port = if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>().ok()?
        } else if after.is_empty() {
            default_port
        } else {
            return None;
        };
        return Some((host, port));
    }
    if let Some(colon) = a.rfind(':') {
        let host = a[..colon].to_lowercase();
        let port = a[colon + 1..].parse::<u16>().ok()?;
        if host.is_empty() {
            return None;
        }
        Some((host, port))
    } else {
        Some((a.to_lowercase(), default_port))
    }
}

fn is_loopback_hostname(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn origin_matches_host(origin: &str, host_header: &str) -> bool {
    let trimmed = origin.trim();
    let (default_port, authority) = if let Some(rest) = trimmed.strip_prefix("http://") {
        (80u16, rest)
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        (443u16, rest)
    } else {
        return false;
    };
    let Some((o_host, o_port)) = parse_host_port(authority, default_port) else {
        return false;
    };
    let Some((h_host, h_port)) = parse_host_port(host_header, default_port) else {
        return false;
    };
    if o_port != h_port {
        return false;
    }
    o_host == h_host || (is_loopback_hostname(&o_host) && is_loopback_hostname(&h_host))
}

async fn serve_embedded_ui() -> Response {
    let mut resp = (StatusCode::OK, EMBEDDED_UI_HTML).into_response();
    let hdrs = resp.headers_mut();
    hdrs.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    hdrs.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    hdrs.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "service": "open-fabric-ontology", "version": env!("CARGO_PKG_VERSION") }))
}

/// Stateless MCP Streamable HTTP endpoint (`POST /mcp`) with per-request OBO `Authorization: Bearer`
/// RLS isolation, `MCP-Protocol-Version` header echo, and `202 Accepted` on notifications.
async fn http_mcp(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    let proto = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(LATEST_PROTOCOL_VERSION)
        .to_string();
    let proto_hdr = HeaderName::from_static("mcp-protocol-version");
    let proto_val = HeaderValue::from_str(&proto)
        .unwrap_or_else(|_| HeaderValue::from_static(LATEST_PROTOCOL_VERSION));

    let req: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            let mut resp = (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                })),
            )
                .into_response();
            resp.headers_mut().insert(proto_hdr, proto_val);
            return resp;
        }
    };

    match handle_rpc(&eng, &req).await {
        Some(rpc_resp) => {
            let resp_proto_val = rpc_resp
                .get("result")
                .and_then(|r| r.get("protocolVersion"))
                .and_then(|v| v.as_str())
                .and_then(|s| HeaderValue::from_str(s).ok())
                .unwrap_or(proto_val);
            let mut resp = (StatusCode::OK, Json(rpc_resp)).into_response();
            resp.headers_mut().insert(proto_hdr, resp_proto_val);
            resp
        }
        None => {
            let mut resp = StatusCode::ACCEPTED.into_response();
            resp.headers_mut().insert(proto_hdr, proto_val);
            resp
        }
    }
}

async fn http_mcp_delete() -> StatusCode {
    StatusCode::NO_CONTENT
}

fn err_resp(e: anyhow::Error) -> (StatusCode, Json<Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "ok": false, "error": e.to_string() })),
    )
}

fn app_err_resp(e: AppApiError) -> Response {
    match e {
        AppApiError::BadRequest(msg) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "bad_request", "message": msg })),
        )
            .into_response(),
        AppApiError::NotFound(msg) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "not_found", "message": msg })),
        )
            .into_response(),
        AppApiError::Conflict(msg) => (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "error": "draft_mismatch", "message": msg })),
        )
            .into_response(),
        AppApiError::PreconditionFailed {
            message,
            current_etag,
        } => (
            StatusCode::PRECONDITION_FAILED,
            Json(json!({
                "error": "conflict",
                "message": message,
                "current_etag": current_etag,
            })),
        )
            .into_response(),
        AppApiError::Locked {
            message,
            locked_items,
        } => (
            StatusCode::LOCKED,
            Json(json!({
                "ok": false,
                "error": "locked",
                "message": message,
                "locked_items": locked_items,
            })),
        )
            .into_response(),
        AppApiError::Internal(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": "internal", "message": msg })),
        )
            .into_response(),
    }
}

fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = raw.trim();
    if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
        let tok = trimmed[7..].trim();
        if !tok.is_empty() {
            return Some(tok);
        }
    }
    None
}

fn scoped_engine(eng: &RouterEngine, headers: &HeaderMap) -> RouterEngine {
    if let Some(tok) = extract_bearer(headers) {
        return eng.with_bearer_token(tok);
    }
    eng.clone()
}

fn request_base_url(st: &HttpAppState, headers: &HeaderMap) -> String {
    if let Some(host) = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("http://{host}");
    }
    st.opts
        .public_base_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:8787".to_string())
}

fn if_none_match_hits(headers: &HeaderMap, current_etag: &str) -> bool {
    let Some(raw) = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let cur = normalize_etag(current_etag);
    if cur.is_empty() {
        return false;
    }
    raw.split(',').any(|part| {
        let trimmed = part.trim();
        trimmed == "*" || normalize_etag(trimmed) == cur
    })
}

async fn http_app_snapshot(State(st): State<HttpAppState>, headers: HeaderMap) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    let base = request_base_url(&st, &headers);
    match eng.app_snapshot(&base).await {
        Ok(snap) => {
            let etag = snap["etag"].as_str().unwrap_or("").to_string();
            let quoted = format!("\"{etag}\"");
            let etag_val = HeaderValue::from_str(&quoted)
                .unwrap_or_else(|_| HeaderValue::from_static("\"\""));
            if if_none_match_hits(&headers, &etag) {
                let mut resp = StatusCode::NOT_MODIFIED.into_response();
                resp.headers_mut().insert(header::ETAG, etag_val);
                return resp;
            }
            let mut resp = (StatusCode::OK, Json(snap)).into_response();
            resp.headers_mut().insert(header::ETAG, etag_val);
            resp
        }
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct PlanDraftBody {
    #[serde(default)]
    base_etag: String,
    #[serde(default)]
    patches: Vec<OntologyDraftPatch>,
}

async fn http_ont_plan_draft(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<PlanDraftBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.plan_draft(&body.base_etag, body.patches).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

async fn http_ont_publish_draft(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<PublishDraftRequest>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.publish_draft(body).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct RestoreBody {
    checkpoint_name: String,
    #[serde(default)]
    base_etag: String,
}

async fn http_app_restore(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<RestoreBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng
        .restore_checkpoint(&body.checkpoint_name, &body.base_etag)
        .await
    {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct LiveFigureBody {
    metric_id: String,
}

async fn http_app_live_figure(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<LiveFigureBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.app_live_figure(&body.metric_id).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct CompareLiveBody {
    left_metric_id: String,
    right_metric_id: String,
}

async fn http_app_compare_live(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<CompareLiveBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng
        .app_compare_live(&body.left_metric_id, &body.right_metric_id)
        .await
    {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct MissingWordBody {
    term: String,
}

async fn http_app_missing_word(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<MissingWordBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.record_missing_word(&body.term).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct GraphPathBody {
    from: String,
    to: String,
    #[serde(default)]
    max_hops: Option<usize>,
}

async fn http_app_graph_path(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<GraphPathBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.app_graph_path(&body.from, &body.to, body.max_hops).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct ExportQuery {
    #[serde(default)]
    format: Option<String>,
}

async fn http_app_export(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    let fmt = q.format.as_deref().unwrap_or("turtle");
    match eng.app_export_rdf(fmt).await {
        Ok((body, content_type)) => {
            let mut resp = (StatusCode::OK, body).into_response();
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            resp
        }
        Err(e) => app_err_resp(e),
    }
}

fn default_ai_search_limit() -> usize {
    6
}

#[derive(Deserialize)]
struct AiSearchBody {
    query: String,
    #[serde(default = "default_ai_search_limit")]
    limit: usize,
}

async fn http_app_ai_search(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<AiSearchBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.app_ai_search(&body.query, body.limit).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

async fn http_app_ai_brief(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<AiBriefRequest>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng.app_ai_brief(body).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct AiSuggestDraftBody {
    #[serde(default)]
    base_etag: String,
    prompt: String,
    #[serde(default)]
    target_id: Option<String>,
}

async fn http_app_ai_suggest_draft(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<AiSuggestDraftBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    match eng
        .app_ai_suggest_draft(&body.base_etag, &body.prompt, body.target_id.as_deref())
        .await
    {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

#[derive(Deserialize)]
struct AiPiiTextItem {
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct AiPiiCheckBody {
    #[serde(default)]
    texts: Vec<AiPiiTextItem>,
}

async fn http_app_ai_pii_check(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<AiPiiCheckBody>,
) -> Response {
    let eng = scoped_engine(&st.engine, &headers);
    let pairs: Vec<(String, String)> = body
        .texts
        .into_iter()
        .map(|item| (item.label, item.text))
        .collect();
    match eng.app_ai_pii_check(pairs).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => app_err_resp(e),
    }
}

async fn http_discover(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    eng.discover_filtered(
        body["query"].as_str(),
        body["workspace"].as_str(),
        body["model"].as_str(),
        body["refresh"].as_bool().unwrap_or(false),
    )
    .await
    .map(Json)
    .map_err(err_resp)
}

async fn http_peek(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let model = body["model"].as_str().unwrap_or("");
    let table = body["table"].as_str().unwrap_or("");
    let column = body["column"].as_str().unwrap_or("");
    let limit = body["limit"].as_u64().unwrap_or(50) as usize;
    eng.peek(model, table, column, body["search"].as_str(), limit)
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_query(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let specs: Vec<SingleQuerySpec> = if let Some(arr) = body.get("queries") {
        serde_json::from_value(arr.clone()).map_err(|e| err_resp(e.into()))?
    } else {
        vec![serde_json::from_value(body).map_err(|e| err_resp(e.into()))?]
    };
    eng.query_batch(specs).await.map(Json).map_err(err_resp)
}

async fn http_explain(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let model = body["model"].as_str().unwrap_or("");
    let measure = body["measure"]
        .as_str()
        .or_else(|| {
            body.get("measures")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
        })
        .unwrap_or("");
    let filters: Vec<FilterSpec> = body
        .get("filters")
        .or_else(|| body.get("filter"))
        .cloned()
        .map(crate::engine::parse_filters_value)
        .transpose()
        .map_err(err_resp)?
        .unwrap_or_default();
    let compare: Vec<FilterSpec> = body
        .get("compare_filters")
        .cloned()
        .map(crate::engine::parse_filters_value)
        .transpose()
        .map_err(err_resp)?
        .unwrap_or_default();
    let top_k = body["top_k"].as_u64().unwrap_or(5) as usize;
    eng.explain(
        model,
        measure,
        filters,
        compare,
        body["decompose_by"].as_str(),
        top_k,
    )
    .await
    .map(Json)
    .map_err(err_resp)
}

async fn http_spotlight(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let model = body["model"].as_str().unwrap_or("");
    eng.export_spotlight(model)
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_ont_search(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let q = body["query"].as_str().unwrap_or("");
    let limit = body["limit"].as_u64().unwrap_or(10) as usize;
    eng.ontology_search(q, body["kind"].as_str(), limit)
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_ont_resolve(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let term = body["term"].as_str().unwrap_or("");
    eng.ontology_resolve(term, body["kind"].as_str())
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_ont_lineage(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let id_or_name = body["id_or_name"]
        .as_str()
        .or_else(|| body["name"].as_str())
        .unwrap_or("");
    let target = body["target"].as_str().filter(|s| !s.trim().is_empty());
    let max_hops = body["max_hops"].as_u64().map(|v| v as usize);
    eng.ontology_lineage_with_options(id_or_name, target, max_hops)
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_ont_draft(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    eng.draft_ontology(body["refresh"].as_bool().unwrap_or(false))
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_ont_publish(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let target = body["target"]
        .as_str()
        .or_else(|| body["base_url"].as_str())
        .unwrap_or("");
    let checkpoint_name = body["checkpoint_name"].as_str();
    let checkpoint_note = body["checkpoint_note"]
        .as_str()
        .or_else(|| body["description"].as_str())
        .or_else(|| body["note"].as_str());
    let creator = body["creator"].as_str();
    eng.publish_ontology_with_checkpoint(
        target,
        body["refresh"].as_bool().unwrap_or(false),
        checkpoint_name,
        checkpoint_note,
        creator,
    )
    .await
    .map(Json)
    .map_err(err_resp)
}

async fn http_ont_rollback(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let target = body["target"]
        .as_str()
        .or_else(|| body["base_url"].as_str())
        .unwrap_or("");
    let to_version = body["to_version"]
        .as_str()
        .or_else(|| body["checkpoint_name"].as_str())
        .or_else(|| body["checkpoint"].as_str());
    eng.rollback_ontology(target, to_version)
        .await
        .map(Json)
        .map_err(err_resp)
}

async fn http_ont_checkpoints(
    State(st): State<HttpAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let eng = scoped_engine(&st.engine, &headers);
    let target = body["target"]
        .as_str()
        .or_else(|| body["base_url"].as_str())
        .unwrap_or("");
    eng.list_checkpoints(target)
        .await
        .map(Json)
        .map_err(err_resp)
}
