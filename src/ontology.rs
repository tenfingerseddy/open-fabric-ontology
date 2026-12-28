//! Open Virtual Ontology v1 engine: auto-drafting (preserving certified steward edits),
//! NVIDIA shifted-value dense-key coincidence guard, dual-axis additivity classification,
//! deterministic search/resolve/lineage, and stateless Apache Ossie YAML export.

use crate::auth::sha256_hex;
use crate::dax::{detect_kpi_conflicts, discover_parent_chains, discover_shared_keys};
use crate::fabric::ModelSchema;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::Instant;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn deserialize_string_or_null<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyNamespace {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_team: Option<String>,
    pub state: String, // auto | certified | conflicted
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedProperty {
    pub id: String,
    pub name: String,
    pub data_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub state: String, // auto | certified | conflicted
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertyBinding {
    pub model_id: String,
    pub table: String,
    pub column: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityProperty {
    pub name: String,
    pub data_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_property_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<PropertyBinding>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveProperty {
    pub name: String,
    pub data_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_property_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherited_from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<PropertyBinding>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub source: String, // router_auto | steward | semanticus | local_ai_confirmed
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision_ref: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelQuality {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness_grade: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness_score: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyModel {
    pub model_id: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub status: String, // certified | promoted | working | deprecated
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_date_column: Option<String>,
    pub schema_hash: String,
    pub refresh_gen: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<ModelQuality>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptBinding {
    pub model_id: String,
    pub table: String,
    #[serde(
        default,
        deserialize_with = "deserialize_string_or_null",
        skip_serializing_if = "String::is_empty"
    )]
    pub key_column: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_column: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_column: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_binding: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyConcept {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub keyless: bool,
    #[serde(
        default,
        deserialize_with = "deserialize_string_or_null",
        skip_serializing_if = "String::is_empty"
    )]
    pub key_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<EntityProperty>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_property_refs: Vec<String>,
    #[serde(default)]
    pub bindings: Vec<ConceptBinding>,
    pub state: String, // auto | certified | conflicted
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricSafety {
    pub additivity: String, // additive | semi_additive_time | non_additive
    #[serde(default)]
    pub blocked_ops: Vec<String>,
    pub detected_by: String, // dax_ast | format_or_name | dual_axis_math | steward
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricBinding {
    pub model_id: String,
    pub table: String,
    pub measure: String,
    pub role: String, // canonical | alternate
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_date_axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dax_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyMetric {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polarity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_team: Option<String>,
    pub safety: MetricSafety,
    pub bindings: Vec<MetricBinding>,
    pub state: String, // auto | certified | conflicted
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnRef {
    pub model_id: String,
    pub table: String,
    pub column: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkVerification {
    pub overlap_pct: f64,
    pub from_unique_pct: f64,
    pub to_unique_pct: f64,
    pub null_key_pct: f64,
    pub coincidence_passed: bool,
    pub verified_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkXref {
    pub model_id: String,
    pub table: String,
    pub from_column: String,
    pub to_column: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrainRule {
    pub from_grain: String,
    pub to_grain: String,
    pub align_column: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyLink {
    pub id: String,
    pub concept_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inverse_predicate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_concept_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_concept_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>, // cross_model (default when omitted) | intra_model
    #[serde(default, skip_serializing_if = "is_false")]
    pub join_table_free: bool,
    #[serde(
        default,
        deserialize_with = "deserialize_string_or_null",
        skip_serializing_if = "String::is_empty"
    )]
    pub description: String,
    pub from: ColumnRef,
    pub to: ColumnRef,
    pub cardinality: String, // 1:1 | 1:N | N:1 | M:N
    pub join_safety: String, // safe_treatas | steward_only
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xref: Option<LinkXref>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain_rule: Option<GrainRule>,
    pub verification: LinkVerification,
    pub state: String, // auto | certified | conflicted
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyRule {
    pub id: String,
    pub name: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub scope: String, // global | namespace | model | concept | metric | link
    #[serde(default)]
    pub targets: Vec<String>,
    pub severity: String, // info | guidance | must
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub state: String, // auto | certified | conflicted
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualOntology {
    pub schema_version: String,
    pub version: String,
    pub generated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub namespaces: Vec<OntologyNamespace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_properties: Vec<SharedProperty>,
    pub models: Vec<OntologyModel>,
    pub concepts: Vec<OntologyConcept>,
    pub metrics: Vec<OntologyMetric>,
    pub links: Vec<OntologyLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<OntologyRule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyGap {
    pub id: String,
    pub kind: String,     // kpi_conflict | unmatched_slang | missing_description | borderline_link | stale_binding
    pub severity: String, // low | medium | high
    pub impact_score: f64,
    pub model_ids: Vec<String>,
    pub affected_refs: Vec<String>,
    pub prompt_plain: String,
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_patch: Option<Value>,
    pub evidence_count: usize,
    pub status: String, // open | confirmed | edited | ignored | auto_resolved
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_ref: Option<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GapQueue {
    pub schema_version: String,
    pub updated_at: String,
    pub gaps: Vec<OntologyGap>,
}

pub fn load_ontology_file(path: &Path) -> Result<VirtualOntology> {
    let raw = std::fs::read_to_string(path)?;
    let val: Value = serde_json::from_str(&raw)?;
    crate::onelake::assert_metadata_only(&val)?;
    Ok(serde_json::from_value(val)?)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('_');
            prev_dash = true;
        }
    }
    out.trim_end_matches('_').to_string()
}

fn infer_model_status(name: &str) -> &'static str {
    let nl = name.to_lowercase();
    if nl.contains("deprecated") || nl.contains("archive") || nl.contains("legacy") {
        "deprecated"
    } else if nl.contains("working") || nl.contains("draft") || nl.contains("dev") || nl.contains("test") {
        "working"
    } else {
        "promoted"
    }
}

fn detect_default_date_column(m: &ModelSchema) -> Option<String> {
    for c in &m.columns {
        if !c.is_hidden && c.data_type.eq_ignore_ascii_case("date") {
            return Some(format!("'{}'[{}]", c.table, c.name));
        }
    }
    for c in &m.columns {
        let nl = c.name.to_lowercase();
        if !c.is_hidden && (nl == "year" || nl == "yearmonth" || nl == "date") {
            return Some(format!("'{}'[{}]", c.table, c.name));
        }
    }
    None
}

fn schema_hash(m: &ModelSchema) -> String {
    let mut parts: Vec<String> = m
        .measures
        .iter()
        .map(|x| format!("M:{}:{}:{}", x.table, x.name, x.expression))
        .chain(
            m.columns
                .iter()
                .map(|c| format!("C:{}:{}:{}", c.table, c.name, c.data_type)),
        )
        .collect();
    parts.sort();
    sha256_hex(&parts.join("|"))
}

/// NVIDIA Auto Ontology shifted-value dense-key coincidence guard.
/// Stops dense integer surrogate keys (`1..500`) from falsely linking across models by chance.
pub fn verify_link_overlap(
    from_vals: &[Option<String>],
    to_vals: &[Option<String>],
) -> (LinkVerification, String, bool) {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let from_non_null: Vec<&str> = from_vals.iter().filter_map(|v| v.as_deref()).filter(|s| !s.is_empty()).collect();
    let to_non_null: Vec<&str> = to_vals.iter().filter_map(|v| v.as_deref()).filter(|s| !s.is_empty()).collect();

    let total_rows = (from_vals.len() + to_vals.len()).max(1) as f64;
    let null_rows = (from_vals.len() - from_non_null.len()) + (to_vals.len() - to_non_null.len());
    let null_key_pct = ((null_rows as f64 / total_rows) * 1000.0).round() / 10.0;

    let from_set: HashSet<&str> = from_non_null.iter().copied().collect();
    let to_set: HashSet<&str> = to_non_null.iter().copied().collect();
    let from_unique_pct = if from_non_null.is_empty() {
        0.0
    } else {
        ((from_set.len() as f64 / from_non_null.len() as f64) * 1000.0).round() / 10.0
    };
    let to_unique_pct = if to_non_null.is_empty() {
        0.0
    } else {
        ((to_set.len() as f64 / to_non_null.len() as f64) * 1000.0).round() / 10.0
    };

    let denom = from_set.len().min(to_set.len()).max(1) as f64;
    let exact_hits = from_set.iter().filter(|k| to_set.contains(*k)).count();
    let overlap_pct = ((exact_hits as f64 / denom) * 1000.0).round() / 10.0;

    // Shifted-value coincidence test for integer keys (+/-1..+/-5)
    let from_ints: Vec<i64> = from_set.iter().filter_map(|s| s.parse::<i64>().ok()).collect();
    let to_ints: HashSet<i64> = to_set.iter().filter_map(|s| s.parse::<i64>().ok()).collect();
    let coincidence_passed = if !from_set.is_empty()
        && (from_ints.len() as f64 / from_set.len() as f64) >= 0.8
        && !to_ints.is_empty()
    {
        let mut max_shifted_pct = 0.0f64;
        for shift in [-5_i64, -4, -3, -2, -1, 1, 2, 3, 4, 5] {
            let hits = from_ints
                .iter()
                .filter(|&&x| to_ints.contains(&(x.saturating_add(shift))))
                .count();
            let pct = (hits as f64 / denom) * 100.0;
            if pct > max_shifted_pct {
                max_shifted_pct = pct;
            }
        }
        // Real non-dense keys beat shifted coincidence by >= 3x
        overlap_pct >= (max_shifted_pct * 3.0).max(1.0)
    } else {
        true
    };

    let unique_ok = from_unique_pct >= 99.5 || to_unique_pct >= 99.5;
    let join_safety = if unique_ok && overlap_pct >= 95.0 && coincidence_passed {
        "safe_treatas".to_string()
    } else {
        "steward_only".to_string()
    };
    let is_borderline = coincidence_passed && (70.0..95.0).contains(&overlap_pct);

    (
        LinkVerification {
            overlap_pct,
            from_unique_pct,
            to_unique_pct,
            null_key_pct,
            coincidence_passed,
            verified_at: now,
        },
        join_safety,
        is_borderline,
    )
}

/// Dual-axis additivity verification (entity axis + time axis).
/// Distinguishes `additive`, `semi_additive_time` (e.g. ending inventory/balances), and `non_additive`.
pub fn classify_dual_axis_additivity(
    total: f64,
    entity_parts: &[f64],
    time_parts: &[f64],
) -> MetricSafety {
    let tol = 0.05;
    let matches = |parts: &[f64]| -> bool {
        if parts.is_empty() || total.abs() <= 1e-9 {
            return true;
        }
        let sum: f64 = parts.iter().sum();
        ((sum - total).abs() / total.abs()) <= tol
    };
    let entity_ok = matches(entity_parts);
    let time_ok = matches(time_parts);

    if entity_ok && time_ok {
        MetricSafety {
            additivity: "additive".into(),
            blocked_ops: vec![],
            detected_by: "dual_axis_math".into(),
        }
    } else if entity_ok && !time_ok {
        MetricSafety {
            additivity: "semi_additive_time".into(),
            blocked_ops: vec!["sum_over_time".into()],
            detected_by: "dual_axis_math".into(),
        }
    } else {
        MetricSafety {
            additivity: "non_additive".into(),
            blocked_ops: vec!["sum".into(), "driver_share".into()],
            detected_by: "dual_axis_math".into(),
        }
    }
}

fn is_steward_preserved(state: &str, locked: bool, prov: &Provenance) -> bool {
    state == "certified"
        || locked
        || prov.source == "steward"
        || prov.source == "semanticus"
        || prov.source == "local_ai_confirmed"
}

fn draft_concept_properties(
    live_models: &[ModelSchema],
    bindings: &[ConceptBinding],
) -> Vec<EntityProperty> {
    const MAX_DRAFTED_PROPS: usize = 12;
    let mut by_name: HashMap<String, EntityProperty> = HashMap::new();
    for b in bindings {
        let Some(m) = live_models.iter().find(|lm| lm.model_id == b.model_id) else {
            continue;
        };
        for col in &m.columns {
            if col.is_hidden
                || col.table != b.table
                || col.name.starts_with("RowNumber-")
                || col.is_key
                || (!b.key_column.is_empty() && col.name.eq_ignore_ascii_case(&b.key_column))
            {
                continue;
            }
            let key = col.name.to_lowercase();
            let pb = PropertyBinding {
                model_id: m.model_id.clone(),
                table: col.table.clone(),
                column: col.name.clone(),
            };
            let entry = by_name.entry(key).or_insert_with(|| EntityProperty {
                name: col.name.clone(),
                data_type: if col.data_type.trim().is_empty() {
                    "String".to_string()
                } else {
                    col.data_type.clone()
                },
                description: col.description.trim().to_string(),
                synonyms: Vec::new(),
                shared_property_id: None,
                bindings: Vec::new(),
            });
            if entry.description.is_empty() && !col.description.trim().is_empty() {
                entry.description = col.description.trim().to_string();
            }
            if !entry.bindings.contains(&pb) {
                entry.bindings.push(pb);
            }
        }
    }
    let is_fk_like = |name: &str| -> bool {
        let nl = name.to_lowercase();
        nl.ends_with("key") || nl.ends_with("_id") || (nl.ends_with("id") && nl.len() > 2)
    };
    let is_high_signal = |name: &str| -> bool {
        let nl = name.to_lowercase();
        [
            "name", "label", "code", "region", "country", "city", "category", "segment", "tier",
            "status", "type", "class", "group", "currency", "email", "owner", "channel",
        ]
        .iter()
        .any(|kw| nl.contains(kw))
    };
    let mut props: Vec<EntityProperty> = by_name.into_values().collect();
    props.sort_by(|a, b| {
        b.bindings
            .len()
            .cmp(&a.bindings.len())
            .then_with(|| is_fk_like(&a.name).cmp(&is_fk_like(&b.name)))
            .then_with(|| is_high_signal(&b.name).cmp(&is_high_signal(&a.name)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    props.truncate(MAX_DRAFTED_PROPS);
    props
}

/// Auto-draft a schema-valid `VirtualOntology` + companion `GapQueue` from live models,
/// preserving any human-`certified` concepts, metrics, links, rules, namespaces, and sharedProperties from `existing`.
pub fn draft_from_models(
    live_models: &[ModelSchema],
    existing: Option<&VirtualOntology>,
) -> (VirtualOntology, GapQueue) {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let prov = Provenance {
        source: "router_auto".into(),
        updated_at: now.clone(),
        actor: None,
        decision_ref: None,
    };

    let existing_models: HashMap<&str, &OntologyModel> = existing
        .map(|e| e.models.iter().map(|m| (m.model_id.as_str(), m)).collect())
        .unwrap_or_default();
    let existing_concepts: HashMap<&str, &OntologyConcept> = existing
        .map(|e| e.concepts.iter().map(|c| (c.id.as_str(), c)).collect())
        .unwrap_or_default();
    let existing_metrics: HashMap<&str, &OntologyMetric> = existing
        .map(|e| e.metrics.iter().map(|m| (m.id.as_str(), m)).collect())
        .unwrap_or_default();
    let existing_links: HashMap<&str, &OntologyLink> = existing
        .map(|e| e.links.iter().map(|l| (l.id.as_str(), l)).collect())
        .unwrap_or_default();

    let mut gaps: Vec<OntologyGap> = Vec::new();
    let mut models_out: Vec<OntologyModel> = Vec::new();
    let mut model_hashes: HashMap<String, String> = HashMap::new();

    for m in live_models {
        let sh = schema_hash(m);
        model_hashes.insert(m.model_id.clone(), sh.clone());
        let prev = existing_models.get(m.model_id.as_str()).copied();
        let status = prev
            .filter(|p| p.status == "certified" || p.locked)
            .map(|p| p.status.clone())
            .unwrap_or_else(|| infer_model_status(&m.model_name).to_string());
        models_out.push(OntologyModel {
            model_id: m.model_id.clone(),
            workspace_id: m.workspace_id.clone(),
            workspace_name: m.workspace_name.clone(),
            name: m.model_name.clone(),
            domain: prev
                .map(|p| p.domain.clone())
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| m.workspace_name.clone()),
            namespace: prev.and_then(|p| p.namespace.clone()),
            status,
            default_date_column: prev
                .and_then(|p| p.default_date_column.clone())
                .or_else(|| detect_default_date_column(m)),
            schema_hash: sh,
            refresh_gen: m.refresh_gen.clone(),
            locked: prev.map(|p| p.locked).unwrap_or(false),
            quality: prev.and_then(|p| p.quality.clone()),
        });
    }

    // Build concepts[] and links[] from shared keys & parent chains
    let shared_keys = discover_shared_keys(live_models);
    let chains = discover_parent_chains(live_models);
    let mut concepts_out: Vec<OntologyConcept> = Vec::new();
    let mut links_out: Vec<OntologyLink> = Vec::new();
    let mut used_concept_ids: HashSet<String> = HashSet::new();
    let mut used_link_ids: HashSet<String> = HashSet::new();

    for key_col in shared_keys.keys() {
        let concept_name = key_col
            .trim_end_matches("Id")
            .trim_end_matches("Key")
            .trim_end_matches("Code");
        let cname = if concept_name.is_empty() { key_col.as_str() } else { concept_name };
        let base_cid = format!("concept.{}", slug(cname));
        let mut cid = base_cid.clone();
        let mut c_seq = 2usize;
        while !used_concept_ids.insert(cid.clone()) {
            cid = format!("{base_cid}_{c_seq}");
            c_seq += 1;
        }

        if let Some(cert) = existing_concepts
            .get(cid.as_str())
            .filter(|c| c.state == "certified" || c.locked)
        {
            concepts_out.push((*cert).clone());
            continue;
        }

        let mut bindings: Vec<ConceptBinding> = Vec::new();
        let mut key_type = "String".to_string();
        for m in live_models {
            if let Some(col) = m
                .columns
                .iter()
                .find(|c| !c.is_hidden && c.name.eq_ignore_ascii_case(key_col))
            {
                key_type = col.data_type.clone();
                let parent_col = chains
                    .iter()
                    .find(|ch| ch.model == m.model_name && ch.table == col.table && ch.key_column == col.name)
                    .map(|ch| ch.parent_column.clone());
                let label_col = m
                    .columns
                    .iter()
                    .find(|c2| {
                        c2.table == col.table
                            && !c2.is_hidden
                            && (c2.name.to_lowercase().contains("name") || c2.name.to_lowercase() == "region")
                    })
                    .map(|c2| c2.name.clone());
                bindings.push(ConceptBinding {
                    model_id: m.model_id.clone(),
                    table: col.table.clone(),
                    key_column: col.name.clone(),
                    label_column: label_col,
                    parent_column: parent_col,
                    source_binding: None,
                });
            }
        }

        if bindings.len() >= 2 {
            // Pairwise auto links anchored to first model binding
            let anchor = &bindings[0];
            for other in bindings.iter().skip(1) {
                let base_lid = format!("link.{}.{}.{}", slug(cname), slug(&anchor.model_id), slug(&other.model_id));
                let mut lid = base_lid.clone();
                let mut l_seq = 2usize;
                while !used_link_ids.insert(lid.clone()) {
                    lid = format!("{base_lid}_{l_seq}");
                    l_seq += 1;
                }
                if let Some(cert_link) = existing_links
                    .get(lid.as_str())
                    .filter(|l| is_steward_preserved(&l.state, l.locked, &l.provenance))
                {
                    links_out.push((*cert_link).clone());
                } else {
                    let prev_l = existing_links.get(lid.as_str()).copied();
                    links_out.push(OntologyLink {
                        id: lid.clone(),
                        concept_id: cid.clone(),
                        namespace: prev_l.and_then(|p| p.namespace.clone()),
                        predicate: prev_l.and_then(|p| p.predicate.clone()),
                        inverse_predicate: prev_l.and_then(|p| p.inverse_predicate.clone()),
                        from_concept_id: prev_l.and_then(|p| p.from_concept_id.clone()),
                        to_concept_id: prev_l.and_then(|p| p.to_concept_id.clone()),
                        scope: prev_l.and_then(|p| p.scope.clone()),
                        join_table_free: prev_l.map(|p| p.join_table_free).unwrap_or(false),
                        description: prev_l.map(|p| p.description.clone()).unwrap_or_default(),
                        from: ColumnRef {
                            model_id: anchor.model_id.clone(),
                            table: anchor.table.clone(),
                            column: anchor.key_column.clone(),
                        },
                        to: ColumnRef {
                            model_id: other.model_id.clone(),
                            table: other.table.clone(),
                            column: other.key_column.clone(),
                        },
                        cardinality: "1:N".into(),
                        join_safety: "safe_treatas".into(),
                        xref: None,
                        grain_rule: None,
                        verification: LinkVerification {
                            overlap_pct: 100.0,
                            from_unique_pct: 100.0,
                            to_unique_pct: 100.0,
                            null_key_pct: 0.0,
                            coincidence_passed: true,
                            verified_at: now.clone(),
                        },
                        state: "auto".into(),
                        locked: false,
                        provenance: prov.clone(),
                    });
                }
            }
        }

        if !bindings.is_empty() {
            let prev_c = existing_concepts.get(cid.as_str()).copied();
            let properties = draft_concept_properties(live_models, &bindings);
            concepts_out.push(OntologyConcept {
                id: cid,
                name: cname.to_string(),
                description: format!("Shared {} concept linked across {} Semantic Models.", cname, bindings.len()),
                synonyms: vec![key_col.clone()],
                namespace: prev_c.and_then(|p| p.namespace.clone()),
                extends: prev_c.and_then(|p| p.extends.clone()),
                keyless: prev_c.map(|p| p.keyless).unwrap_or(false),
                key_type,
                properties,
                shared_property_refs: prev_c
                    .map(|p| p.shared_property_refs.clone())
                    .unwrap_or_default(),
                bindings,
                state: "auto".into(),
                locked: false,
                provenance: prov.clone(),
            });
        }
    }

    // Preserve custom steward/certified/locked concepts not discovered by shared_keys
    // (e.g., abstract parent concepts, keyless entities, or single-model steward concepts)
    if let Some(ex) = existing {
        for c in &ex.concepts {
            if is_steward_preserved(&c.state, c.locked, &c.provenance)
                && used_concept_ids.insert(c.id.clone())
            {
                concepts_out.push(c.clone());
            }
        }
    }

    // Preserve custom steward/certified/locked semantic links (including intra-model and concept-to-concept links)
    let mut seen_intra_edges: HashSet<(String, String, String, String, String)> = HashSet::new();
    let mut existing_intra_by_edge: HashMap<(String, String, String, String, String), &OntologyLink> =
        HashMap::new();
    if let Some(ex) = existing {
        for l in &ex.links {
            let is_intra = l.from.model_id.eq_ignore_ascii_case(&l.to.model_id)
                || l.scope.as_deref() == Some("intra_model");
            if is_intra {
                let edge_key = (
                    l.from.model_id.to_lowercase(),
                    l.from.table.to_lowercase(),
                    l.from.column.to_lowercase(),
                    l.to.table.to_lowercase(),
                    l.to.column.to_lowercase(),
                );
                existing_intra_by_edge.entry(edge_key.clone()).or_insert(l);
                if is_steward_preserved(&l.state, l.locked, &l.provenance) {
                    seen_intra_edges.insert(edge_key);
                }
            }
            if is_steward_preserved(&l.state, l.locked, &l.provenance)
                && used_link_ids.insert(l.id.clone())
            {
                links_out.push(l.clone());
            }
        }
    }

    // Auto-draft active intra-model Semantic Model relationships (`is_active == true`) connecting drafted concepts,
    // capped at 64 per model and deduplicated by (model_id, from_table, from_column, to_table, to_column).
    const MAX_INTRA_LINKS_PER_MODEL: usize = 64;
    let mut concept_by_model_table: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    for c in &concepts_out {
        for b in &c.bindings {
            concept_by_model_table
                .entry((b.model_id.to_lowercase(), b.table.to_lowercase()))
                .or_default()
                .push((c.id.clone(), b.key_column.to_lowercase()));
        }
    }
    for entries in concept_by_model_table.values_mut() {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let find_table_concept = |model_id: &str, table: &str, col: &str| -> Option<String> {
        let entries = concept_by_model_table.get(&(model_id.to_lowercase(), table.to_lowercase()))?;
        let col_l = col.to_lowercase();
        entries
            .iter()
            .find(|(_, kc)| !kc.is_empty() && *kc == col_l)
            .or_else(|| entries.first())
            .map(|(cid, _)| cid.clone())
    };
    struct IntraCandidate<'a> {
        both: bool,
        rel: &'a crate::fabric::RelationshipMeta,
        from_cid: Option<String>,
        to_cid: Option<String>,
        edge_key: (String, String, String, String, String),
    }
    for m in live_models {
        let mut candidates: Vec<IntraCandidate<'_>> = Vec::new();
        for r in &m.relationships {
            if !r.is_active
                || r.from_table.trim().is_empty()
                || r.from_column.trim().is_empty()
                || r.to_table.trim().is_empty()
                || r.to_column.trim().is_empty()
            {
                continue;
            }
            if r.from_table.eq_ignore_ascii_case(&r.to_table)
                && r.from_column.eq_ignore_ascii_case(&r.to_column)
            {
                continue;
            }
            let edge_key = (
                m.model_id.to_lowercase(),
                r.from_table.to_lowercase(),
                r.from_column.to_lowercase(),
                r.to_table.to_lowercase(),
                r.to_column.to_lowercase(),
            );
            if seen_intra_edges.contains(&edge_key) {
                continue;
            }
            let from_cid = find_table_concept(&m.model_id, &r.from_table, &r.from_column);
            let to_cid = find_table_concept(&m.model_id, &r.to_table, &r.to_column);
            if from_cid.is_none() && to_cid.is_none() {
                continue;
            }
            let both = from_cid.is_some() && to_cid.is_some();
            candidates.push(IntraCandidate {
                both,
                rel: r,
                from_cid,
                to_cid,
                edge_key,
            });
        }
        candidates.sort_by(|a, b| {
            b.both
                .cmp(&a.both)
                .then_with(|| a.edge_key.1.cmp(&b.edge_key.1))
                .then_with(|| a.edge_key.2.cmp(&b.edge_key.2))
                .then_with(|| a.edge_key.3.cmp(&b.edge_key.3))
                .then_with(|| a.edge_key.4.cmp(&b.edge_key.4))
        });
        let mut drafted_for_model = 0usize;
        for cand in candidates {
            let IntraCandidate {
                rel: r,
                from_cid,
                to_cid,
                edge_key,
                ..
            } = cand;
            if drafted_for_model >= MAX_INTRA_LINKS_PER_MODEL {
                break;
            }
            if !seen_intra_edges.insert(edge_key.clone()) {
                continue;
            }
            let concept_id = from_cid
                .clone()
                .or_else(|| to_cid.clone())
                .unwrap_or_default();
            let base_lid = format!(
                "link.intra.{}.{}.{}",
                slug(&m.model_id),
                slug(&r.from_table),
                slug(&r.to_table)
            );
            let mut lid = base_lid.clone();
            let mut l_seq = 2usize;
            while !used_link_ids.insert(lid.clone()) {
                lid = format!("{base_lid}_{l_seq}");
                l_seq += 1;
            }
            let prev_l = existing_links
                .get(lid.as_str())
                .copied()
                .or_else(|| existing_intra_by_edge.get(&edge_key).copied());
            let is_bidir = r.cross_filtering.to_lowercase().contains("both");
            let from_is_dim = r.from_table.to_lowercase().starts_with("dim")
                && r.to_table.to_lowercase().starts_with("fact");
            let (inferred_pred, inferred_inv) = if is_bidir {
                ("relates_to", "relates_to")
            } else if from_is_dim {
                ("filters", "filtered_by")
            } else {
                ("relates_to", "filters")
            };
            links_out.push(OntologyLink {
                id: lid,
                concept_id,
                namespace: prev_l.and_then(|p| p.namespace.clone()),
                predicate: prev_l
                    .and_then(|p| p.predicate.clone())
                    .or_else(|| Some(inferred_pred.to_string())),
                inverse_predicate: prev_l
                    .and_then(|p| p.inverse_predicate.clone())
                    .or_else(|| Some(inferred_inv.to_string())),
                from_concept_id: prev_l
                    .and_then(|p| p.from_concept_id.clone())
                    .or(from_cid),
                to_concept_id: prev_l
                    .and_then(|p| p.to_concept_id.clone())
                    .or(to_cid),
                scope: Some("intra_model".into()),
                join_table_free: true,
                description: prev_l.map(|p| p.description.clone()).unwrap_or_default(),
                from: ColumnRef {
                    model_id: m.model_id.clone(),
                    table: r.from_table.clone(),
                    column: r.from_column.clone(),
                },
                to: ColumnRef {
                    model_id: m.model_id.clone(),
                    table: r.to_table.clone(),
                    column: r.to_column.clone(),
                },
                cardinality: "N:1".into(),
                join_safety: "safe_treatas".into(),
                xref: None,
                grain_rule: None,
                verification: LinkVerification {
                    overlap_pct: 100.0,
                    from_unique_pct: 100.0,
                    to_unique_pct: 100.0,
                    null_key_pct: 0.0,
                    coincidence_passed: true,
                    verified_at: now.clone(),
                },
                state: "auto".into(),
                locked: false,
                provenance: prov.clone(),
            });
            drafted_for_model += 1;
        }
    }

    // Build metrics[] + detect conflicts, missing descriptions, and stale certified hashes
    let conflicts = detect_kpi_conflicts(live_models);
    let conflict_names: HashSet<String> = conflicts.iter().map(|c| c.measure_name.to_lowercase()).collect();
    let mut grouped_measures: BTreeMap<String, Vec<(&ModelSchema, &crate::fabric::MeasureMeta)>> = BTreeMap::new();
    for m in live_models {
        for mea in &m.measures {
            if !mea.is_hidden {
                grouped_measures
                    .entry(mea.name.to_lowercase())
                    .or_default()
                    .push((m, mea));
            }
        }
    }

    // Count base metric slug collisions (e.g. "# New Customers" vs "% New Customers",
    // "Sales YoY" vs "Sales YoY %" vs "# Sales YoY %") so auto-drafted ontologies NEVER emit duplicate IDs.
    let mut slug_counts: HashMap<String, usize> = HashMap::new();
    for entries in grouped_measures.values() {
        let s = slug(&entries[0].1.name);
        *slug_counts.entry(s).or_insert(0) += 1;
    }

    let mut used_metric_ids: HashSet<String> = HashSet::new();
    let mut metrics_out: Vec<OntologyMetric> = Vec::new();
    for (mkey, entries) in grouped_measures {
        let canonical_name = entries[0].1.name.clone();
        let base_slug = slug(&canonical_name);
        let mut slug_suffix = base_slug.clone();
        if slug_counts.get(&base_slug).copied().unwrap_or(0) > 1 {
            if canonical_name.contains('#') {
                slug_suffix.push_str("_count");
            }
            if canonical_name.contains('%') {
                slug_suffix.push_str("_pct");
            }
            if canonical_name.contains('$') {
                slug_suffix.push_str("_amt");
            }
        }
        let candidate_mid = format!("metric.{slug_suffix}");
        let mut mid = candidate_mid.clone();
        let mut m_seq = 2usize;
        while !used_metric_ids.insert(mid.clone()) {
            mid = format!("{candidate_mid}_{m_seq}");
            m_seq += 1;
        }
        let gap_slug = mid.strip_prefix("metric.").unwrap_or(&slug_suffix).to_string();
        let is_conflict = conflict_names.contains(&mkey);

        // Preserve human-certified or locked metric and check for DAX/schema hash drift!
        if let Some(cert) = existing_metrics
            .get(mid.as_str())
            .filter(|x| x.state == "certified" || x.locked)
        {
            for b in &cert.bindings {
                if let Some((live_m, live_mea)) = entries.iter().find(|(lm, _)| lm.model_id == b.model_id) {
                    let cur_dax_hash = sha256_hex(&live_mea.expression);
                    if let Some(prev_hash) = &b.dax_hash {
                        if prev_hash != &cur_dax_hash {
                            gaps.push(OntologyGap {
                                id: format!("gap.stale.{gap_slug}"),
                                kind: "stale_binding".into(),
                                severity: "high".into(),
                                impact_score: 85.0,
                                model_ids: vec![live_m.model_id.clone()],
                                affected_refs: vec![mid.clone()],
                                prompt_plain: format!(
                                    "The formula for certified '{}' changed in {}. Re-confirm or update the official definition.",
                                    canonical_name, live_m.model_name
                                ),
                                options: vec!["Re-confirm updated formula".into(), "Keep previous note".into()],
                                proposed_patch: None,
                                evidence_count: 1,
                                status: "open".into(),
                                decision_ref: None,
                                updated_at: now.clone(),
                            });
                        }
                    }
                }
            }
            metrics_out.push((*cert).clone());
            continue;
        }

        let all_additive = entries
            .iter()
            .all(|(_, mea)| crate::dax::is_measure_additive(mea));
        let first_desc = entries
            .iter()
            .find_map(|(_, mea)| (!mea.description.trim().is_empty()).then(|| mea.description.clone()))
            .unwrap_or_default();

        if first_desc.is_empty() {
            gaps.push(OntologyGap {
                id: format!("gap.desc.{gap_slug}"),
                kind: "missing_description".into(),
                severity: "low".into(),
                impact_score: 20.0,
                model_ids: entries.iter().map(|(m, _)| m.model_id.clone()).collect(),
                affected_refs: vec![mid.clone()],
                prompt_plain: format!(
                    "'{}' has no plain-English description yet. Add one sentence so AI answers match how your team uses it.",
                    canonical_name
                ),
                options: vec!["Add description".into(), "Ignore".into()],
                proposed_patch: None,
                evidence_count: 1,
                status: "open".into(),
                decision_ref: None,
                updated_at: now.clone(),
            });
        }

        if is_conflict {
            let model_names: Vec<String> = entries.iter().map(|(m, _)| m.model_name.clone()).collect();
            let mut opts: Vec<String> = model_names.iter().map(|mn| format!("Use {mn} as official")).collect();
            opts.push("Keep both separate".into());
            gaps.push(OntologyGap {
                id: format!("gap.conflict.{gap_slug}"),
                kind: "kpi_conflict".into(),
                severity: "high".into(),
                impact_score: 95.0,
                model_ids: entries.iter().map(|(m, _)| m.model_id.clone()).collect(),
                affected_refs: vec![mid.clone()],
                prompt_plain: format!(
                    "{} models define '{}' differently ({}). Pick which one is official.",
                    model_names.len(),
                    canonical_name,
                    model_names.join(" vs ")
                ),
                options: opts,
                proposed_patch: None,
                evidence_count: entries.len(),
                status: "open".into(),
                decision_ref: None,
                updated_at: now.clone(),
            });
        }

        let bindings: Vec<MetricBinding> = entries
            .iter()
            .enumerate()
            .map(|(idx, (m, mea))| MetricBinding {
                model_id: m.model_id.clone(),
                table: mea.table.clone(),
                measure: mea.name.clone(),
                role: if idx == 0 { "canonical".into() } else { "alternate".into() },
                grain: None,
                default_date_axis: detect_default_date_column(m),
                dax_hash: Some(sha256_hex(&mea.expression)),
                model_hash: model_hashes.get(&m.model_id).cloned(),
                evidence_tier: Some("L1".into()),
                formula_summary: (!mea.description.is_empty()).then(|| mea.description.clone()),
                verified_at: Some(now.clone()),
            })
            .collect();

        let safety = if all_additive {
            MetricSafety {
                additivity: "additive".into(),
                blocked_ops: vec![],
                detected_by: if entries[0].1.expression.is_empty() {
                    "format_or_name".into()
                } else {
                    "dax_ast".into()
                },
            }
        } else {
            MetricSafety {
                additivity: "non_additive".into(),
                blocked_ops: vec!["sum".into(), "driver_share".into()],
                detected_by: if entries[0].1.expression.is_empty() {
                    "format_or_name".into()
                } else {
                    "dax_ast".into()
                },
            }
        };

        let prev_m = existing_metrics.get(mid.as_str()).copied();
        metrics_out.push(OntologyMetric {
            id: mid,
            name: canonical_name,
            description: first_desc,
            synonyms: vec![],
            namespace: prev_m.and_then(|p| p.namespace.clone()),
            unit: None,
            polarity: None,
            owner_model_id: Some(entries[0].0.model_id.clone()),
            owner_team: None,
            safety,
            bindings,
            state: if is_conflict { "conflicted".into() } else { "auto".into() },
            locked: false,
            provenance: prov.clone(),
        });
    }

    // Preserve steward-authored, certified, and locked namespaces, sharedProperties, and business rules across re-drafts
    let namespaces_out: Vec<OntologyNamespace> = existing
        .map(|e| {
            e.namespaces
                .iter()
                .filter(|n| is_steward_preserved(&n.state, n.locked, &n.provenance))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let shared_properties_out: Vec<SharedProperty> = existing
        .map(|e| {
            e.shared_properties
                .iter()
                .filter(|p| is_steward_preserved(&p.state, p.locked, &p.provenance))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let rules_out: Vec<OntologyRule> = existing
        .map(|e| {
            e.rules
                .iter()
                .filter(|r| is_steward_preserved(&r.state, r.locked, &r.provenance))
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    let mut ont = VirtualOntology {
        schema_version: "1.0".into(),
        version: format!("v1-{}", chrono::Utc::now().format("%Y%m%d%H%M%S")),
        generated_at: now.clone(),
        sha256: None,
        namespaces: namespaces_out,
        shared_properties: shared_properties_out,
        models: models_out,
        concepts: concepts_out,
        metrics: metrics_out,
        links: links_out,
        rules: rules_out,
    };
    let digest = sha256_hex(&serde_json::to_string(&ont).unwrap_or_default());
    ont.sha256 = Some(digest);

    let queue = GapQueue {
        schema_version: "1.0".into(),
        updated_at: now,
        gaps,
    };
    (ont, queue)
}

/// Stateless one-way export to portable Apache Ossie YAML (zero raw data rows).
pub fn export_ossie_yaml(ont: &VirtualOntology) -> String {
    let mut y = String::new();
    y.push_str("version: \"1.0\"\n");
    y.push_str("source: \"open-fabric-ontology\"\n");
    y.push_str(&format!("generated_at: \"{}\"\n", ont.generated_at));
    if !ont.namespaces.is_empty() {
        y.push_str("namespaces:\n");
        for ns in &ont.namespaces {
            y.push_str(&format!("  - id: {}\n", yaml_str(&ns.id)));
            y.push_str(&format!("    name: {}\n", yaml_str(&ns.name)));
            y.push_str(&format!("    state: {}\n", yaml_str(&ns.state)));
            if !ns.description.is_empty() {
                y.push_str(&format!("    description: {}\n", yaml_str(&ns.description)));
            }
            if let Some(team) = &ns.owner_team {
                y.push_str(&format!("    owner_team: {}\n", yaml_str(team)));
            }
        }
    }
    if !ont.shared_properties.is_empty() {
        y.push_str("shared_properties:\n");
        for sp in &ont.shared_properties {
            y.push_str(&format!("  - id: {}\n", yaml_str(&sp.id)));
            y.push_str(&format!("    name: {}\n", yaml_str(&sp.name)));
            y.push_str(&format!("    data_type: {}\n", yaml_str(&sp.data_type)));
            y.push_str(&format!("    state: {}\n", yaml_str(&sp.state)));
            if let Some(unit) = &sp.unit {
                y.push_str(&format!("    unit: {}\n", yaml_str(unit)));
            }
            if !sp.description.is_empty() {
                y.push_str(&format!("    description: {}\n", yaml_str(&sp.description)));
            }
        }
    }
    y.push_str("semantic_models:\n");
    for m in &ont.models {
        y.push_str(&format!("  - id: {}\n", yaml_str(&m.model_id)));
        y.push_str(&format!("    name: {}\n", yaml_str(&m.name)));
        y.push_str(&format!("    workspace: {}\n", yaml_str(&m.workspace_name)));
        y.push_str(&format!("    status: {}\n", yaml_str(&m.status)));
        if let Some(ns) = &m.namespace {
            y.push_str(&format!("    namespace: {}\n", yaml_str(ns)));
        }
    }
    y.push_str("entities:\n");
    for c in &ont.concepts {
        y.push_str(&format!("  - id: {}\n", yaml_str(&c.id)));
        y.push_str(&format!("    name: {}\n", yaml_str(&c.name)));
        y.push_str(&format!("    state: {}\n", yaml_str(&c.state)));
        if let Some(ns) = &c.namespace {
            y.push_str(&format!("    namespace: {}\n", yaml_str(ns)));
        }
        if let Some(ext) = &c.extends {
            y.push_str(&format!("    extends: {}\n", yaml_str(ext)));
        }
        if c.keyless {
            y.push_str("    keyless: true\n");
        }
        if !c.shared_property_refs.is_empty() {
            y.push_str("    shared_property_refs:\n");
            for sp_ref in &c.shared_property_refs {
                y.push_str(&format!("      - {}\n", yaml_str(sp_ref)));
            }
        }
        if !c.properties.is_empty() {
            y.push_str("    properties:\n");
            for p in &c.properties {
                y.push_str(&format!("      - name: {}\n", yaml_str(&p.name)));
                y.push_str(&format!("        data_type: {}\n", yaml_str(&p.data_type)));
                if let Some(sp_id) = &p.shared_property_id {
                    y.push_str(&format!("        shared_property_id: {}\n", yaml_str(sp_id)));
                }
            }
        }
        y.push_str("    bindings:\n");
        for b in &c.bindings {
            y.push_str(&format!(
                "      - model: {}\n        table: {}\n",
                yaml_str(&b.model_id),
                yaml_str(&b.table),
            ));
            if !b.key_column.is_empty() {
                y.push_str(&format!("        key: {}\n", yaml_str(&b.key_column)));
            }
        }
    }
    y.push_str("metrics:\n");
    for m in &ont.metrics {
        y.push_str(&format!("  - id: {}\n", yaml_str(&m.id)));
        y.push_str(&format!("    name: {}\n", yaml_str(&m.name)));
        y.push_str(&format!("    additivity: {}\n", yaml_str(&m.safety.additivity)));
        y.push_str(&format!("    state: {}\n", yaml_str(&m.state)));
        if let Some(ns) = &m.namespace {
            y.push_str(&format!("    namespace: {}\n", yaml_str(ns)));
        }
        if let Some(canon) = m.bindings.iter().find(|b| b.role == "canonical").or_else(|| m.bindings.first()) {
            y.push_str(&format!(
                "    canonical_binding:\n      model: {}\n      table: {}\n      measure: {}\n",
                yaml_str(&canon.model_id),
                yaml_str(&canon.table),
                yaml_str(&canon.measure)
            ));
        }
    }
    y.push_str("relationships:\n");
    for l in &ont.links {
        y.push_str(&format!("  - id: {}\n", yaml_str(&l.id)));
        y.push_str(&format!("    concept: {}\n", yaml_str(&l.concept_id)));
        if let Some(ns) = &l.namespace {
            y.push_str(&format!("    namespace: {}\n", yaml_str(ns)));
        }
        if let Some(pred) = &l.predicate {
            y.push_str(&format!("    predicate: {}\n", yaml_str(pred)));
        }
        if let Some(inv) = &l.inverse_predicate {
            y.push_str(&format!("    inverse_predicate: {}\n", yaml_str(inv)));
        }
        if let Some(fc) = &l.from_concept_id {
            y.push_str(&format!("    from_concept: {}\n", yaml_str(fc)));
        }
        if let Some(tc) = &l.to_concept_id {
            y.push_str(&format!("    to_concept: {}\n", yaml_str(tc)));
        }
        if let Some(sc) = &l.scope {
            y.push_str(&format!("    scope: {}\n", yaml_str(sc)));
        }
        if l.join_table_free {
            y.push_str("    join_table_free: true\n");
        }
        if !l.description.is_empty() {
            y.push_str(&format!("    description: {}\n", yaml_str(&l.description)));
        }
        y.push_str(&format!("    from: \"{}.{}.{}\"\n", l.from.model_id, l.from.table, l.from.column));
        y.push_str(&format!("    to: \"{}.{}.{}\"\n", l.to.model_id, l.to.table, l.to.column));
        y.push_str(&format!("    join_safety: {}\n", yaml_str(&l.join_safety)));
    }
    if !ont.rules.is_empty() {
        y.push_str("rules:\n");
        for r in &ont.rules {
            y.push_str(&format!("  - id: {}\n", yaml_str(&r.id)));
            y.push_str(&format!("    name: {}\n", yaml_str(&r.name)));
            y.push_str(&format!("    scope: {}\n", yaml_str(&r.scope)));
            if let Some(ns) = &r.namespace {
                y.push_str(&format!("    namespace: {}\n", yaml_str(ns)));
            }
            y.push_str(&format!("    severity: {}\n", yaml_str(&r.severity)));
            y.push_str(&format!("    state: {}\n", yaml_str(&r.state)));
            y.push_str(&format!("    statement: {}\n", yaml_str(&r.statement)));
            if !r.targets.is_empty() {
                y.push_str("    targets:\n");
                for t in &r.targets {
                    y.push_str(&format!("      - {}\n", yaml_str(t)));
                }
            }
            if !r.tags.is_empty() {
                y.push_str("    tags:\n");
                for tag in &r.tags {
                    y.push_str(&format!("      - {}\n", yaml_str(tag)));
                }
            }
        }
    }
    y
}

fn yaml_str(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
    )
}

/// Strip DAX-style brackets (`[Sales Amount]`) or table qualification (`'Key Measures'[Sales Amount]`,
/// `Key Measures[Sales Amount]`) so `ontology_resolve` and `ontology_lineage` accept the same syntax LLMs use in DAX.
fn normalize_lookup_term(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let bare = inner.trim();
        if !bare.is_empty() && !bare.contains('[') {
            return bare.to_lowercase();
        }
    }
    if let Some(open) = trimmed.rfind('[') {
        if trimmed.ends_with(']') && open + 1 < trimmed.len() - 1 {
            let bare = trimmed[open + 1..trimmed.len() - 1].trim();
            if !bare.is_empty() {
                return bare.to_lowercase();
            }
        }
    }
    trimmed.to_lowercase()
}

fn rule_severity_rank(sev: &str) -> u8 {
    match sev {
        "must" => 0,
        "guidance" => 1,
        "info" => 2,
        _ => 3,
    }
}

fn rule_state_rank(state: &str) -> u8 {
    match state {
        "certified" => 0,
        "auto" => 1,
        "conflicted" => 2,
        _ => 3,
    }
}

fn sort_matched_rules(rules: &mut Vec<&OntologyRule>) {
    rules.sort_by(|a, b| {
        rule_severity_rank(&a.severity)
            .cmp(&rule_severity_rank(&b.severity))
            .then_with(|| rule_state_rank(&a.state).cmp(&rule_state_rank(&b.state)))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Compact inline representation of an applicable business rule for live `query`, `explain`,
/// and `ontology_resolve` payloads (`{id, name, severity, statement}`).
pub fn compact_rule_json(r: &OntologyRule) -> Value {
    json!({
        "id": r.id,
        "name": r.name,
        "severity": r.severity,
        "statement": r.statement,
    })
}

/// Parse a column reference (`'Table'[Col]`, `Table[Col]`, `Table.Col`, or bare `Col`)
/// into `(optional_table_lower, col_lower)`.
fn parse_col_ref(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim();
    if let Some(open) = trimmed.rfind('[') {
        if trimmed.ends_with(']') && open + 1 < trimmed.len() - 1 {
            let col = trimmed[open + 1..trimmed.len() - 1].trim().to_lowercase();
            let tbl_raw = trimmed[..open].trim();
            if tbl_raw.is_empty() {
                return (None, col);
            }
            let tbl = tbl_raw
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .map(|s| s.replace("''", "'"))
                .unwrap_or_else(|| tbl_raw.to_string())
                .trim()
                .to_lowercase();
            return (Some(tbl), col);
        }
    }
    if let Some((t, c)) = trimmed.split_once('.') {
        let tl = t.trim().trim_matches('\'').to_lowercase();
        let cl = c.trim().to_lowercase();
        if !tl.is_empty() && !cl.is_empty() {
            return (Some(tl), cl);
        }
    }
    (None, trimmed.to_lowercase())
}

/// Walk `concept.extends` up to the root ancestor (cycle-safe; returns `[parent, grandparent, ...]`).
pub fn concept_ancestors<'a>(
    ont: &'a VirtualOntology,
    concept: &'a OntologyConcept,
) -> Vec<&'a OntologyConcept> {
    let by_id: HashMap<&str, &OntologyConcept> = ont
        .concepts
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let mut visited: HashSet<&str> = HashSet::new();
    visited.insert(concept.id.as_str());
    let mut ancestors = Vec::new();
    let mut cur = concept;
    while let Some(parent_id) = cur.extends.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if !visited.insert(parent_id) {
            break;
        }
        let Some(parent) = by_id.get(parent_id).copied() else {
            break;
        };
        ancestors.push(parent);
        cur = parent;
    }
    ancestors
}

/// Compute effective properties for a concept across its `extends` inheritance chain
/// (own `properties` + referenced `sharedProperties` + ancestor properties; child overrides parent by name).
pub fn effective_concept_properties(
    ont: &VirtualOntology,
    concept: &OntologyConcept,
) -> Vec<EffectiveProperty> {
    let sp_by_id: HashMap<&str, &SharedProperty> = ont
        .shared_properties
        .iter()
        .map(|sp| (sp.id.as_str(), sp))
        .collect();
    let ancestors = concept_ancestors(ont, concept);
    let mut chain: Vec<&OntologyConcept> = ancestors.into_iter().rev().collect();
    chain.push(concept);

    let mut out: Vec<EffectiveProperty> = Vec::new();
    let mut index_by_name: HashMap<String, usize> = HashMap::new();

    let mut upsert = |prop: EffectiveProperty| {
        let key = prop.name.to_lowercase();
        if let Some(&idx) = index_by_name.get(&key) {
            let prev = &out[idx];
            let mut merged = prop;
            if merged.description.is_empty() {
                merged.description = prev.description.clone();
            }
            if merged.unit.is_none() {
                merged.unit = prev.unit.clone();
            }
            if merged.shared_property_id.is_none() {
                merged.shared_property_id = prev.shared_property_id.clone();
            }
            if merged.bindings.is_empty() {
                merged.bindings = prev.bindings.clone();
            }
            if merged.synonyms.is_empty() {
                merged.synonyms = prev.synonyms.clone();
            }
            out[idx] = merged;
        } else {
            index_by_name.insert(key, out.len());
            out.push(prop);
        }
    };

    for c in chain {
        let inherited_from = if c.id != concept.id {
            Some(c.id.clone())
        } else {
            None
        };
        for sp_id in &c.shared_property_refs {
            if let Some(sp) = sp_by_id.get(sp_id.as_str()) {
                upsert(EffectiveProperty {
                    name: sp.name.clone(),
                    data_type: sp.data_type.clone(),
                    description: sp.description.clone(),
                    synonyms: sp.synonyms.clone(),
                    unit: sp.unit.clone(),
                    shared_property_id: Some(sp.id.clone()),
                    inherited_from: inherited_from.clone(),
                    bindings: Vec::new(),
                });
            }
        }
        for p in &c.properties {
            let sp_opt = p
                .shared_property_id
                .as_deref()
                .and_then(|id| sp_by_id.get(id).copied());
            let mut syns = p.synonyms.clone();
            if let Some(sp) = sp_opt {
                for s in &sp.synonyms {
                    if !syns.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                        syns.push(s.clone());
                    }
                }
            }
            upsert(EffectiveProperty {
                name: p.name.clone(),
                data_type: if !p.data_type.is_empty() {
                    p.data_type.clone()
                } else {
                    sp_opt.map(|sp| sp.data_type.clone()).unwrap_or_default()
                },
                description: if !p.description.is_empty() {
                    p.description.clone()
                } else {
                    sp_opt.map(|sp| sp.description.clone()).unwrap_or_default()
                },
                synonyms: syns,
                unit: sp_opt.and_then(|sp| sp.unit.clone()),
                shared_property_id: p.shared_property_id.clone(),
                inherited_from: inherited_from.clone(),
                bindings: p.bindings.clone(),
            });
        }
    }

    out
}

/// Expand a namespace identifier into all lowercase aliases (id, `ns.`-stripped short name, and display name).
fn expand_namespace_aliases(ont: &VirtualOntology, ns_ref: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let trimmed = ns_ref.trim();
    if trimmed.is_empty() {
        return out;
    }
    let low = trimmed.to_lowercase();
    out.insert(low.clone());
    if let Some(short) = low.strip_prefix("ns.") {
        if !short.is_empty() {
            out.insert(short.to_string());
        }
    }
    for ns in &ont.namespaces {
        let nid = ns.id.to_lowercase();
        let nname = ns.name.to_lowercase();
        let nshort = nid.strip_prefix("ns.").unwrap_or("").to_string();
        if low == nid || low == nname || (!nshort.is_empty() && low == nshort) {
            out.insert(nid);
            if !nname.is_empty() {
                out.insert(nname);
            }
            if !nshort.is_empty() {
                out.insert(nshort);
            }
        }
    }
    out
}

/// Parse optional namespace-qualified lookup syntax (`"finance.Revenue"`, `"ns.finance.Revenue"`,
/// `"finance:Net Sales"`) into `(optional_namespace_aliases, normalized_term)`.
/// Never splits exact object IDs (`metric.*`, `concept.*`, `rule.*`, `ns.*`, `prop.*`) or DAX `[...]` refs.
fn split_namespace_term(ont: &VirtualOntology, raw: &str) -> (Option<HashSet<String>>, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, String::new());
    }
    let raw_lower = trimmed.to_lowercase();
    let is_exact_id = ont.metrics.iter().any(|m| m.id.to_lowercase() == raw_lower)
        || ont.concepts.iter().any(|c| c.id.to_lowercase() == raw_lower)
        || ont.models.iter().any(|m| m.model_id.to_lowercase() == raw_lower)
        || ont.rules.iter().any(|r| r.id.to_lowercase() == raw_lower)
        || ont.namespaces.iter().any(|n| n.id.to_lowercase() == raw_lower)
        || ont
            .shared_properties
            .iter()
            .any(|p| p.id.to_lowercase() == raw_lower);
    if is_exact_id {
        return (None, raw_lower);
    }

    let mut alias_map: HashMap<String, HashSet<String>> = HashMap::new();
    let mut register_ns = |ns_str: &str| {
        let aliases = expand_namespace_aliases(ont, ns_str);
        for a in &aliases {
            alias_map
                .entry(a.clone())
                .or_default()
                .extend(aliases.iter().cloned());
        }
    };
    for ns in &ont.namespaces {
        register_ns(&ns.id);
    }
    for m in &ont.models {
        if let Some(ns) = &m.namespace {
            register_ns(ns);
        }
    }
    for c in &ont.concepts {
        if let Some(ns) = &c.namespace {
            register_ns(ns);
        }
    }
    for m in &ont.metrics {
        if let Some(ns) = &m.namespace {
            register_ns(ns);
        }
    }
    for l in &ont.links {
        if let Some(ns) = &l.namespace {
            register_ns(ns);
        }
    }
    for r in &ont.rules {
        if let Some(ns) = &r.namespace {
            register_ns(ns);
        }
    }

    if let Some((prefix, rest)) = trimmed.split_once(':') {
        let p = prefix.trim();
        let r = rest.trim();
        if !p.is_empty() && !r.is_empty() && !p.contains(' ') && !p.contains('[') && !p.contains('\'') {
            let pl = p.to_lowercase();
            let ns_set = alias_map
                .get(&pl)
                .cloned()
                .unwrap_or_else(|| expand_namespace_aliases(ont, p));
            return (Some(ns_set), normalize_lookup_term(r));
        }
    }

    if !alias_map.is_empty() && trimmed.contains('.') {
        let mut keys: Vec<&String> = alias_map.keys().collect();
        keys.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        for alias in keys {
            if raw_lower.starts_with(alias.as_str())
                && raw_lower.as_bytes().get(alias.len()) == Some(&b'.')
            {
                let rest = trimmed[alias.len() + 1..].trim();
                if !rest.is_empty() {
                    return (Some(alias_map[alias].clone()), normalize_lookup_term(rest));
                }
            }
        }
    }

    (None, normalize_lookup_term(trimmed))
}

fn item_matches_namespace_filter(
    ont: &VirtualOntology,
    item_ns: Option<&str>,
    bound_model_ids: &[&str],
    filter: &HashSet<String>,
) -> bool {
    if let Some(ns) = item_ns.map(str::trim).filter(|s| !s.is_empty()) {
        return !expand_namespace_aliases(ont, ns).is_disjoint(filter);
    }
    for mid in bound_model_ids {
        if let Some(om) = ont.models.iter().find(|m| m.model_id.eq_ignore_ascii_case(mid)) {
            if let Some(ns) = om.namespace.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !expand_namespace_aliases(ont, ns).is_disjoint(filter) {
                    return true;
                }
            }
        }
    }
    false
}

/// Return all applicable business rules for a live query or explain call, ordered
/// strictly `must -> guidance -> info` (then `certified -> auto -> conflicted`, then `id`).
/// Matches `global` rules, `namespace` rules for any touched model/metric/concept/ancestor/link namespace,
/// `model` rules for `(model_id, model_name)`, `metric` rules targeting any queried metric ID/name/synonym/measure,
/// `concept` rules targeting any queried concept (including inherited ancestor concepts via `extends`),
/// property binding, or table/column ref, and `link` rules touching a queried linked column on this model.
pub fn matching_rules_for_query<'a>(
    ont: &'a VirtualOntology,
    model_id: &str,
    model_name: &str,
    measure_names: &[String],
    columns: &[String],
) -> Vec<&'a OntologyRule> {
    if ont.rules.is_empty() {
        return Vec::new();
    }
    let mid_l = model_id.trim().to_lowercase();
    let mname_l = model_name.trim().to_lowercase();

    let mut matched_namespaces: HashSet<String> = HashSet::new();
    for om in &ont.models {
        if (!mid_l.is_empty() && om.model_id.to_lowercase() == mid_l)
            || (!mname_l.is_empty() && om.name.to_lowercase() == mname_l)
        {
            if let Some(ns) = &om.namespace {
                matched_namespaces.extend(expand_namespace_aliases(ont, ns));
            }
        }
    }

    let mut parsed_measures: Vec<(Option<HashSet<String>>, String)> = Vec::new();
    let mut queried_measures: HashSet<String> = HashSet::new();
    for m in measure_names {
        let (ns_opt, bare) = split_namespace_term(ont, m);
        if !bare.is_empty() {
            if let Some(ref ns_set) = ns_opt {
                matched_namespaces.extend(ns_set.iter().cloned());
            }
            queried_measures.insert(bare.clone());
            parsed_measures.push((ns_opt, bare));
        }
    }

    let mut matched_metric_keys: HashSet<String> = queried_measures.clone();
    if !parsed_measures.is_empty() {
        for m in &ont.metrics {
            let bound_to_model = mid_l.is_empty()
                || m.bindings.is_empty()
                || m.bindings.iter().any(|b| b.model_id.to_lowercase() == mid_l)
                || m.owner_model_id
                    .as_deref()
                    .map(|o| o.to_lowercase() == mid_l)
                    .unwrap_or(false);
            let m_model_ids: Vec<&str> = m.bindings.iter().map(|b| b.model_id.as_str()).collect();
            let hit = parsed_measures.iter().any(|(ns_opt, qm)| {
                if let Some(ns_filter) = ns_opt {
                    if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &m_model_ids, ns_filter) {
                        return false;
                    }
                }
                let hit_binding = m.bindings.iter().any(|b| {
                    (mid_l.is_empty() || b.model_id.to_lowercase() == mid_l)
                        && b.measure.to_lowercase() == *qm
                });
                let hit_name = bound_to_model
                    && (m.name.to_lowercase() == *qm
                        || m.id.to_lowercase() == *qm
                        || m.synonyms.iter().any(|s| s.to_lowercase() == *qm));
                hit_binding || hit_name
            });
            if hit {
                matched_metric_keys.insert(m.id.to_lowercase());
                matched_metric_keys.insert(m.name.to_lowercase());
                for s in &m.synonyms {
                    matched_metric_keys.insert(s.to_lowercase());
                }
                for b in &m.bindings {
                    if mid_l.is_empty() || b.model_id.to_lowercase() == mid_l {
                        matched_metric_keys.insert(b.measure.to_lowercase());
                    }
                }
                if let Some(ns) = &m.namespace {
                    matched_namespaces.extend(expand_namespace_aliases(ont, ns));
                }
            }
        }
    }

    let mut queried_col_pairs: HashSet<(String, String)> = HashSet::new();
    let mut queried_tables: HashSet<String> = HashSet::new();
    let mut queried_bare_cols: HashSet<String> = HashSet::new();
    for c in columns {
        let (tbl_opt, col_l) = parse_col_ref(c);
        if !col_l.is_empty() {
            queried_bare_cols.insert(col_l.clone());
            if let Some(tbl_l) = tbl_opt {
                queried_tables.insert(tbl_l.clone());
                queried_col_pairs.insert((tbl_l, col_l));
            }
        }
    }

    let mut matched_concept_keys: HashSet<String> = HashSet::new();
    if !queried_bare_cols.is_empty() || !queried_tables.is_empty() {
        for c in &ont.concepts {
            let cname_l = c.name.to_lowercase();
            let hit_name_or_syn = queried_tables.contains(&cname_l)
                || queried_bare_cols.contains(&cname_l)
                || c.synonyms.iter().any(|s| {
                    let sl = s.to_lowercase();
                    queried_tables.contains(&sl) || queried_bare_cols.contains(&sl)
                });
            let hit_binding = c.bindings.iter().any(|b| {
                if !mid_l.is_empty() && b.model_id.to_lowercase() != mid_l {
                    return false;
                }
                let bt = b.table.to_lowercase();
                let bk = b.key_column.to_lowercase();
                let bl = b.label_column.as_deref().map(str::to_lowercase);
                let bp = b.parent_column.as_deref().map(str::to_lowercase);
                let key_hit = !bk.is_empty()
                    && (queried_col_pairs.contains(&(bt.clone(), bk.clone()))
                        || queried_bare_cols.contains(&bk));
                let col_hit = key_hit
                    || bl
                        .as_deref()
                        .map(|x| {
                            !x.is_empty()
                                && (queried_col_pairs.contains(&(bt.clone(), x.to_string()))
                                    || queried_bare_cols.contains(x))
                        })
                        .unwrap_or(false)
                    || bp
                        .as_deref()
                        .map(|x| {
                            !x.is_empty()
                                && (queried_col_pairs.contains(&(bt.clone(), x.to_string()))
                                    || queried_bare_cols.contains(x))
                        })
                        .unwrap_or(false);
                let dim_table_hit = queried_tables.contains(&bt)
                    && (c.keyless || bt == cname_l || bt.ends_with(&cname_l) || bt.starts_with("dim"));
                col_hit || dim_table_hit
            });
            let hit_prop_binding = c.properties.iter().any(|p| {
                p.bindings.iter().any(|pb| {
                    if !mid_l.is_empty() && pb.model_id.to_lowercase() != mid_l {
                        return false;
                    }
                    let pt = pb.table.to_lowercase();
                    let pc = pb.column.to_lowercase();
                    queried_col_pairs.contains(&(pt, pc.clone())) || queried_bare_cols.contains(&pc)
                })
            });
            if hit_name_or_syn || hit_binding || hit_prop_binding {
                matched_concept_keys.insert(c.id.to_lowercase());
                matched_concept_keys.insert(cname_l);
                for s in &c.synonyms {
                    matched_concept_keys.insert(s.to_lowercase());
                }
                if let Some(ns) = &c.namespace {
                    matched_namespaces.extend(expand_namespace_aliases(ont, ns));
                }
                // Inherit rules from ancestor concepts along the `extends` chain
                for anc in concept_ancestors(ont, c) {
                    matched_concept_keys.insert(anc.id.to_lowercase());
                    matched_concept_keys.insert(anc.name.to_lowercase());
                    for s in &anc.synonyms {
                        matched_concept_keys.insert(s.to_lowercase());
                    }
                    if let Some(ns) = &anc.namespace {
                        matched_namespaces.extend(expand_namespace_aliases(ont, ns));
                    }
                }
            }
        }
    }

    let mut matched_link_ids: HashSet<String> = HashSet::new();
    if !queried_bare_cols.is_empty() {
        for l in &ont.links {
            let side_matches = |cr: &ColumnRef| -> bool {
                if !mid_l.is_empty() && cr.model_id.to_lowercase() != mid_l {
                    return false;
                }
                let tl = cr.table.to_lowercase();
                let cl = cr.column.to_lowercase();
                queried_col_pairs.contains(&(tl, cl.clone())) || queried_bare_cols.contains(&cl)
            };
            if side_matches(&l.from) || side_matches(&l.to) {
                matched_link_ids.insert(l.id.to_lowercase());
                if let Some(ns) = &l.namespace {
                    matched_namespaces.extend(expand_namespace_aliases(ont, ns));
                }
            }
        }
    }

    let mut out: Vec<&OntologyRule> = Vec::new();
    for r in &ont.rules {
        let matches = match r.scope.as_str() {
            "global" => true,
            "namespace" => {
                if !r.targets.is_empty() {
                    r.targets.iter().any(|t| {
                        let aliases = expand_namespace_aliases(ont, t);
                        !aliases.is_disjoint(&matched_namespaces)
                    })
                } else if let Some(ns) = &r.namespace {
                    !expand_namespace_aliases(ont, ns).is_disjoint(&matched_namespaces)
                } else {
                    false
                }
            }
            "model" => r.targets.iter().any(|t| {
                let tl = t.trim().to_lowercase();
                (!mid_l.is_empty() && tl == mid_l) || (!mname_l.is_empty() && tl == mname_l)
            }),
            "metric" => r.targets.iter().any(|t| {
                let tl = t.trim().to_lowercase();
                matched_metric_keys.contains(&tl)
                    || matched_metric_keys.contains(&normalize_lookup_term(t))
            }),
            "concept" => r.targets.iter().any(|t| {
                let tl = t.trim().to_lowercase();
                if matched_concept_keys.contains(&tl) {
                    return true;
                }
                let (tt_opt, tc) = parse_col_ref(t);
                if let Some(tt) = tt_opt {
                    queried_col_pairs.contains(&(tt, tc))
                } else {
                    queried_bare_cols.contains(&tc) || queried_tables.contains(&tc)
                }
            }),
            "link" => r
                .targets
                .iter()
                .any(|t| matched_link_ids.contains(&t.trim().to_lowercase())),
            _ => false,
        };
        if matches {
            out.push(r);
        }
    }
    sort_matched_rules(&mut out);
    out
}

fn matching_rules_for_metric<'a>(ont: &'a VirtualOntology, m: &OntologyMetric) -> Vec<&'a OntologyRule> {
    if ont.rules.is_empty() {
        return Vec::new();
    }
    let mut model_keys: HashSet<String> = HashSet::new();
    let mut ns_keys: HashSet<String> = HashSet::new();
    if let Some(ns) = &m.namespace {
        ns_keys.extend(expand_namespace_aliases(ont, ns));
    }
    if let Some(oid) = &m.owner_model_id {
        model_keys.insert(oid.to_lowercase());
    }
    for b in &m.bindings {
        model_keys.insert(b.model_id.to_lowercase());
    }
    for om in &ont.models {
        if model_keys.contains(&om.model_id.to_lowercase()) {
            model_keys.insert(om.name.to_lowercase());
            if m.namespace.is_none() {
                if let Some(ns) = &om.namespace {
                    ns_keys.extend(expand_namespace_aliases(ont, ns));
                }
            }
        }
    }
    let mut metric_keys: HashSet<String> = HashSet::new();
    metric_keys.insert(m.id.to_lowercase());
    metric_keys.insert(m.name.to_lowercase());
    for s in &m.synonyms {
        metric_keys.insert(s.to_lowercase());
    }
    for b in &m.bindings {
        metric_keys.insert(b.measure.to_lowercase());
    }
    let mut out: Vec<&OntologyRule> = ont
        .rules
        .iter()
        .filter(|r| match r.scope.as_str() {
            "global" => true,
            "namespace" => {
                if !r.targets.is_empty() {
                    r.targets
                        .iter()
                        .any(|t| !expand_namespace_aliases(ont, t).is_disjoint(&ns_keys))
                } else if let Some(ns) = &r.namespace {
                    !expand_namespace_aliases(ont, ns).is_disjoint(&ns_keys)
                } else {
                    false
                }
            }
            "model" => r.targets.iter().any(|t| model_keys.contains(&t.trim().to_lowercase())),
            "metric" => r.targets.iter().any(|t| {
                let tl = t.trim().to_lowercase();
                metric_keys.contains(&tl) || metric_keys.contains(&normalize_lookup_term(t))
            }),
            _ => false,
        })
        .collect();
    sort_matched_rules(&mut out);
    out
}

fn matching_rules_for_concept<'a>(ont: &'a VirtualOntology, c: &OntologyConcept) -> Vec<&'a OntologyRule> {
    if ont.rules.is_empty() {
        return Vec::new();
    }
    let ancestors = concept_ancestors(ont, c);
    let mut chain: Vec<&OntologyConcept> = Vec::with_capacity(ancestors.len() + 1);
    chain.push(c);
    chain.extend(ancestors);

    let mut model_keys: HashSet<String> = HashSet::new();
    let mut col_pairs: HashSet<(String, String)> = HashSet::new();
    let mut tables: HashSet<String> = HashSet::new();
    let mut bare_cols: HashSet<String> = HashSet::new();
    let mut concept_keys: HashSet<String> = HashSet::new();
    let mut chain_ids: HashSet<&str> = HashSet::new();
    let mut ns_keys: HashSet<String> = HashSet::new();

    for item in &chain {
        chain_ids.insert(item.id.as_str());
        concept_keys.insert(item.id.to_lowercase());
        concept_keys.insert(item.name.to_lowercase());
        for s in &item.synonyms {
            concept_keys.insert(s.to_lowercase());
        }
        if let Some(ns) = &item.namespace {
            ns_keys.extend(expand_namespace_aliases(ont, ns));
        }
        for b in &item.bindings {
            model_keys.insert(b.model_id.to_lowercase());
            let tl = b.table.to_lowercase();
            tables.insert(tl.clone());
            let kl = b.key_column.to_lowercase();
            if !kl.is_empty() {
                bare_cols.insert(kl.clone());
                col_pairs.insert((tl.clone(), kl));
            }
            if let Some(lc) = &b.label_column {
                let ll = lc.to_lowercase();
                if !ll.is_empty() {
                    bare_cols.insert(ll.clone());
                    col_pairs.insert((tl.clone(), ll));
                }
            }
            if let Some(pc) = &b.parent_column {
                let pl = pc.to_lowercase();
                if !pl.is_empty() {
                    bare_cols.insert(pl.clone());
                    col_pairs.insert((tl.clone(), pl));
                }
            }
        }
        for p in &item.properties {
            for pb in &p.bindings {
                model_keys.insert(pb.model_id.to_lowercase());
                let pt = pb.table.to_lowercase();
                let pc = pb.column.to_lowercase();
                tables.insert(pt.clone());
                bare_cols.insert(pc.clone());
                col_pairs.insert((pt, pc));
            }
        }
    }

    for om in &ont.models {
        if model_keys.contains(&om.model_id.to_lowercase()) {
            model_keys.insert(om.name.to_lowercase());
            if c.namespace.is_none() {
                if let Some(ns) = &om.namespace {
                    ns_keys.extend(expand_namespace_aliases(ont, ns));
                }
            }
        }
    }

    let link_ids: HashSet<String> = ont
        .links
        .iter()
        .filter(|l| chain_ids.contains(l.concept_id.as_str()))
        .map(|l| l.id.to_lowercase())
        .collect();
    let mut out: Vec<&OntologyRule> = ont
        .rules
        .iter()
        .filter(|r| match r.scope.as_str() {
            "global" => true,
            "namespace" => {
                if !r.targets.is_empty() {
                    r.targets
                        .iter()
                        .any(|t| !expand_namespace_aliases(ont, t).is_disjoint(&ns_keys))
                } else if let Some(ns) = &r.namespace {
                    !expand_namespace_aliases(ont, ns).is_disjoint(&ns_keys)
                } else {
                    false
                }
            }
            "model" => r.targets.iter().any(|t| model_keys.contains(&t.trim().to_lowercase())),
            "concept" => r.targets.iter().any(|t| {
                let tl = t.trim().to_lowercase();
                if concept_keys.contains(&tl) {
                    return true;
                }
                let (tt_opt, tc) = parse_col_ref(t);
                if let Some(tt) = tt_opt {
                    col_pairs.contains(&(tt, tc))
                } else {
                    bare_cols.contains(&tc) || tables.contains(&tc)
                }
            }),
            "link" => r.targets.iter().any(|t| link_ids.contains(&t.trim().to_lowercase())),
            _ => false,
        })
        .collect();
    sort_matched_rules(&mut out);
    out
}

fn matching_rules_for_model<'a>(ont: &'a VirtualOntology, om: &OntologyModel) -> Vec<&'a OntologyRule> {
    if ont.rules.is_empty() {
        return Vec::new();
    }
    let mid_l = om.model_id.to_lowercase();
    let mname_l = om.name.to_lowercase();
    let ns_keys: HashSet<String> = om
        .namespace
        .as_deref()
        .map(|ns| expand_namespace_aliases(ont, ns))
        .unwrap_or_default();
    let mut out: Vec<&OntologyRule> = ont
        .rules
        .iter()
        .filter(|r| match r.scope.as_str() {
            "global" => true,
            "namespace" => {
                if !r.targets.is_empty() {
                    r.targets
                        .iter()
                        .any(|t| !expand_namespace_aliases(ont, t).is_disjoint(&ns_keys))
                } else if let Some(ns) = &r.namespace {
                    !expand_namespace_aliases(ont, ns).is_disjoint(&ns_keys)
                } else {
                    false
                }
            }
            "model" => r.targets.iter().any(|t| {
                let tl = t.trim().to_lowercase();
                tl == mid_l || tl == mname_l
            }),
            _ => false,
        })
        .collect();
    sort_matched_rules(&mut out);
    out
}

/// Deterministic resolve of a business term/synonym against the Virtual Ontology.
/// Supports namespace-qualified lookup (`"finance.Revenue"`, `"finance:Net Sales"`),
/// entity inheritance (`extends` + `effectiveProperties` + inherited rules), keyless concepts,
/// and enriches bindings with human-readable `modelName`, `modelStatus`, and `defaultDateColumn`.
pub fn resolve_term(ont: &VirtualOntology, term: &str, kind_filter: Option<&str>) -> Value {
    let (ns_filter, q) = split_namespace_term(ont, term);
    if q.is_empty() {
        return json!({
            "term": term,
            "resolved": Value::Null,
            "ambiguous": false,
            "alternatives": [],
        });
    }
    let model_info: HashMap<&str, &OntologyModel> = ont
        .models
        .iter()
        .map(|m| (m.model_id.as_str(), m))
        .collect();
    let enrich_binding = |mut bval: Value, model_id: &str| -> Value {
        if let Some(m) = model_info.get(model_id) {
            if let Some(obj) = bval.as_object_mut() {
                obj.insert("modelName".into(), json!(m.name));
                obj.insert("modelStatus".into(), json!(m.status));
                if let Some(dc) = &m.default_date_column {
                    obj.insert("defaultDateColumn".into(), json!(dc));
                }
            }
        }
        bval
    };
    let mut matches: Vec<(u8, Value)> = Vec::new();

    if kind_filter.is_none() || kind_filter == Some("metric") {
        for m in &ont.metrics {
            if let Some(ref nsf) = ns_filter {
                let mids: Vec<&str> = m.bindings.iter().map(|b| b.model_id.as_str()).collect();
                if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &mids, nsf) {
                    continue;
                }
            }
            let exact_name = m.name.to_lowercase() == q || m.id.to_lowercase() == q;
            let exact_syn = m.synonyms.iter().any(|s| s.to_lowercase() == q);
            let sub = m.name.to_lowercase().contains(&q)
                || m.synonyms.iter().any(|s| s.to_lowercase().contains(&q));
            if exact_name || exact_syn || sub {
                let score = if exact_name && m.state == "certified" {
                    100
                } else if exact_name {
                    90
                } else if exact_syn && m.state == "certified" {
                    85
                } else if exact_syn {
                    75
                } else {
                    50
                };
                let enriched_bindings: Vec<Value> = m
                    .bindings
                    .iter()
                    .map(|b| enrich_binding(json!(b), &b.model_id))
                    .collect();
                let mut item = json!({
                    "kind": "metric",
                    "id": m.id,
                    "name": m.name,
                    "state": m.state,
                    "safety": m.safety,
                    "ownerModelId": m.owner_model_id,
                    "bindings": enriched_bindings,
                });
                if let Some(ns) = &m.namespace {
                    item["namespace"] = json!(ns);
                }
                matches.push((score, item));
            }
        }
    }

    if kind_filter.is_none() || kind_filter == Some("concept") {
        for c in &ont.concepts {
            if let Some(ref nsf) = ns_filter {
                let mids: Vec<&str> = c.bindings.iter().map(|b| b.model_id.as_str()).collect();
                if !item_matches_namespace_filter(ont, c.namespace.as_deref(), &mids, nsf) {
                    continue;
                }
            }
            let exact_name = c.name.to_lowercase() == q || c.id.to_lowercase() == q;
            let exact_syn = c.synonyms.iter().any(|s| s.to_lowercase() == q);
            let sub = c.name.to_lowercase().contains(&q)
                || c.synonyms.iter().any(|s| s.to_lowercase().contains(&q));
            if exact_name || exact_syn || sub {
                let score = if exact_name && c.state == "certified" {
                    98
                } else if exact_name {
                    88
                } else if exact_syn {
                    78
                } else {
                    48
                };
                let enriched_bindings: Vec<Value> = c
                    .bindings
                    .iter()
                    .map(|b| enrich_binding(json!(b), &b.model_id))
                    .collect();
                let mut item = json!({
                    "kind": "concept",
                    "id": c.id,
                    "name": c.name,
                    "state": c.state,
                    "bindings": enriched_bindings,
                });
                if let Some(ns) = &c.namespace {
                    item["namespace"] = json!(ns);
                }
                if let Some(ext) = &c.extends {
                    item["extends"] = json!(ext);
                }
                let anc_ids: Vec<&str> = concept_ancestors(ont, c).into_iter().map(|a| a.id.as_str()).collect();
                if !anc_ids.is_empty() {
                    item["ancestors"] = json!(anc_ids);
                }
                if c.keyless {
                    item["keyless"] = json!(true);
                }
                let eff_props = effective_concept_properties(ont, c);
                if !eff_props.is_empty() {
                    item["effectiveProperties"] = json!(eff_props);
                }
                matches.push((score, item));
            }
        }
    }

    matches.sort_by_key(|a| std::cmp::Reverse(a.0));
    let top_state = matches.first().and_then(|(_, v)| v["state"].as_str()).unwrap_or("");
    let tied_different_ns = matches.len() >= 2
        && matches[0].0 == matches[1].0
        && matches[0].1.get("namespace") != matches[1].1.get("namespace");
    let ambiguous = top_state == "conflicted"
        || (matches.len() >= 2
            && matches[0].0 == matches[1].0
            && (top_state != "certified" || tied_different_ns));

    let resolved = matches.first().map(|(_, v)| v.clone());
    let alternatives: Vec<Value> = matches.into_iter().skip(1).take(5).map(|(_, v)| v).collect();

    let mut out = json!({
        "term": term,
        "resolved": resolved,
        "ambiguous": ambiguous,
        "alternatives": alternatives,
    });

    if !ont.rules.is_empty() {
        if let Some(res_obj) = out["resolved"].as_object() {
            let r_kind = res_obj.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let r_id = res_obj.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let matched_rules = match r_kind {
                "metric" => ont
                    .metrics
                    .iter()
                    .find(|m| m.id == r_id)
                    .map(|m| matching_rules_for_metric(ont, m))
                    .unwrap_or_default(),
                "concept" => ont
                    .concepts
                    .iter()
                    .find(|c| c.id == r_id)
                    .map(|c| matching_rules_for_concept(ont, c))
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            if !matched_rules.is_empty() {
                out["rules"] = json!(matched_rules.into_iter().map(compact_rule_json).collect::<Vec<_>>());
            }
        }
    }

    out
}

/// Return full provenance, bindings, verified cross-model links, effective inherited properties,
/// matching rules (including inherited & namespace rules), and hashes for any ontology object.
pub fn get_lineage(ont: &VirtualOntology, id_or_name: &str) -> Value {
    get_lineage_with_graph(ont, id_or_name, None, None)
}

/// Lineage inspection with optional `< 2 ms` in-memory multi-hop ontology graph traversal:
/// - Always backward-compatible with `get_lineage(ont, id_or_name)`.
/// - When `target` is supplied, computes `shortest_path` from `id_or_name` to `target`.
/// - When relationships or concept inheritance exist, attaches a compact `graph` summary
///   (`reachable_count`, `hops`, `impact`) bounded by `max_hops` (default 3, clamped 1..=6).
pub fn get_lineage_with_graph(
    ont: &VirtualOntology,
    id_or_name: &str,
    target: Option<&str>,
    max_hops: Option<usize>,
) -> Value {
    let mut out = get_lineage_base(ont, id_or_name);
    let hops = max_hops.unwrap_or(3).clamp(1, 6);
    let target_clean = target.map(str::trim).filter(|s| !s.is_empty());
    let has_graph_edges = !ont.links.is_empty() || ont.concepts.iter().any(|c| c.extends.is_some());

    if target_clean.is_some() || (out["found"] == true && (has_graph_edges || max_hops.is_some())) {
        let graph = OntologyGraph::build(ont);
        if let Some(tgt) = target_clean {
            out["shortest_path"] = graph.shortest_path(ont, id_or_name, tgt, hops);
        }
        if out["found"] == true && (has_graph_edges || max_hops.is_some()) {
            let kind = out["kind"].as_str().unwrap_or("");
            if matches!(kind, "concept" | "metric" | "model" | "rule") {
                let reach = graph.reachable_neighborhood(ont, id_or_name, hops);
                let imp = graph.impact_graph(ont, id_or_name, hops);
                let rc = reach["reachable_count"].as_u64().unwrap_or(0);
                let ic = imp["impact_count"].as_u64().unwrap_or(0);
                if rc > 0 || ic > 0 || max_hops.is_some() || target_clean.is_some() {
                    out["graph"] = json!({
                        "max_hops": hops,
                        "reachable_count": rc,
                        "hops": reach["hops"],
                        "impact": {
                            "impact_count": ic,
                            "concepts": imp["concepts"],
                            "metrics": imp["metrics"],
                            "models": imp["models"],
                            "rules": imp["rules"],
                        }
                    });
                }
            }
        }
    }
    out
}

fn get_lineage_base(ont: &VirtualOntology, id_or_name: &str) -> Value {
    let (ns_filter, q) = split_namespace_term(ont, id_or_name);
    if q.is_empty() {
        return json!({ "found": false, "query": id_or_name });
    }
    if let Some(m) = ont.metrics.iter().find(|m| {
        if let Some(ref nsf) = ns_filter {
            let mids: Vec<&str> = m.bindings.iter().map(|b| b.model_id.as_str()).collect();
            if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &mids, nsf) {
                return false;
            }
        }
        m.id.to_lowercase() == q
            || m.name.to_lowercase() == q
            || m.synonyms.iter().any(|s| s.to_lowercase() == q)
    }) {
        let model_ids: HashSet<&str> = m.bindings.iter().map(|b| b.model_id.as_str()).collect();
        let rel_links: Vec<&OntologyLink> = ont
            .links
            .iter()
            .filter(|l| model_ids.contains(l.from.model_id.as_str()) || model_ids.contains(l.to.model_id.as_str()))
            .collect();
        let rel_rules = matching_rules_for_metric(ont, m);
        let mut out = json!({
            "found": true,
            "kind": "metric",
            "object": m,
            "relatedLinks": rel_links,
        });
        if !rel_rules.is_empty() {
            out["rules"] = json!(rel_rules);
        }
        return out;
    }
    if let Some(c) = ont.concepts.iter().find(|c| {
        if let Some(ref nsf) = ns_filter {
            let mids: Vec<&str> = c.bindings.iter().map(|b| b.model_id.as_str()).collect();
            if !item_matches_namespace_filter(ont, c.namespace.as_deref(), &mids, nsf) {
                return false;
            }
        }
        c.id.to_lowercase() == q
            || c.name.to_lowercase() == q
            || c.synonyms.iter().any(|s| s.to_lowercase() == q)
    }) {
        let ancestors = concept_ancestors(ont, c);
        let anc_ids: Vec<&str> = ancestors.iter().map(|a| a.id.as_str()).collect();
        let chain_ids: HashSet<&str> = std::iter::once(c.id.as_str())
            .chain(anc_ids.iter().copied())
            .collect();
        let rel_links: Vec<&OntologyLink> = ont
            .links
            .iter()
            .filter(|l| {
                chain_ids.contains(l.concept_id.as_str())
                    || l.from_concept_id
                        .as_deref()
                        .map(|id| chain_ids.contains(id))
                        .unwrap_or(false)
                    || l.to_concept_id
                        .as_deref()
                        .map(|id| chain_ids.contains(id))
                        .unwrap_or(false)
            })
            .collect();
        let rel_rules = matching_rules_for_concept(ont, c);
        let eff_props = effective_concept_properties(ont, c);
        let mut out = json!({
            "found": true,
            "kind": "concept",
            "object": c,
            "relatedLinks": rel_links,
        });
        if !anc_ids.is_empty() {
            out["ancestors"] = json!(anc_ids);
        }
        if !eff_props.is_empty() {
            out["effectiveProperties"] = json!(eff_props);
        }
        if !rel_rules.is_empty() {
            out["rules"] = json!(rel_rules);
        }
        return out;
    }
    if let Some(om) = ont.models.iter().find(|m| {
        if let Some(ref nsf) = ns_filter {
            if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &[], nsf) {
                return false;
            }
        }
        m.model_id.to_lowercase() == q || m.name.to_lowercase() == q
    }) {
        let rel_links: Vec<&OntologyLink> = ont
            .links
            .iter()
            .filter(|l| l.from.model_id == om.model_id || l.to.model_id == om.model_id)
            .collect();
        let rel_rules = matching_rules_for_model(ont, om);
        let mut out = json!({
            "found": true,
            "kind": "model",
            "object": om,
            "relatedLinks": rel_links,
        });
        if !rel_rules.is_empty() {
            out["rules"] = json!(rel_rules);
        }
        return out;
    }
    if ns_filter.is_none() {
        if let Some(r) = ont
            .rules
            .iter()
            .find(|r| r.id.to_lowercase() == q || r.name.to_lowercase() == q)
        {
            return json!({
                "found": true,
                "kind": "rule",
                "object": r,
                "relatedLinks": [],
            });
        }
        if let Some(ns) = ont
            .namespaces
            .iter()
            .find(|n| n.id.to_lowercase() == q || n.name.to_lowercase() == q)
        {
            let ns_aliases = expand_namespace_aliases(ont, &ns.id);
            let mut rel_rules: Vec<&OntologyRule> = ont
                .rules
                .iter()
                .filter(|r| {
                    r.scope == "namespace"
                        && r.targets
                            .iter()
                            .any(|t| !expand_namespace_aliases(ont, t).is_disjoint(&ns_aliases))
                })
                .collect();
            sort_matched_rules(&mut rel_rules);
            let mut out = json!({
                "found": true,
                "kind": "namespace",
                "object": ns,
                "relatedLinks": [],
            });
            if !rel_rules.is_empty() {
                out["rules"] = json!(rel_rules);
            }
            return out;
        }
        if let Some(sp) = ont.shared_properties.iter().find(|p| {
            p.id.to_lowercase() == q
                || p.name.to_lowercase() == q
                || p.synonyms.iter().any(|s| s.to_lowercase() == q)
        }) {
            let referencing_concepts: Vec<&str> = ont
                .concepts
                .iter()
                .filter(|c| {
                    c.shared_property_refs.iter().any(|r| r == &sp.id)
                        || c.properties
                            .iter()
                            .any(|p| p.shared_property_id.as_deref() == Some(sp.id.as_str()))
                })
                .map(|c| c.id.as_str())
                .collect();
            return json!({
                "found": true,
                "kind": "shared_property",
                "object": sp,
                "referencingConcepts": referencing_concepts,
                "relatedLinks": [],
            });
        }
    }
    json!({ "found": false, "query": id_or_name })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OntologyValidationReport {
    pub ok: bool,
    pub version: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub namespaces: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shared_properties: usize,
    pub models: usize,
    pub concepts: usize,
    pub metrics: usize,
    pub links: usize,
    pub rules: usize,
    pub certified_models: usize,
    pub certified_concepts: usize,
    pub certified_metrics: usize,
    pub certified_links: usize,
    pub certified_rules: usize,
    pub errors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Deterministic structural & enum validation for an Open Fabric Ontology v1 snapshot.
/// Checks schemaVersion, duplicate IDs, namespaces, sharedProperties, inheritance cycles (`extends`),
/// keyless concepts, dangling model/concept/rule references, valid enums, and SHA-256 format.
pub fn validate_ontology(ont: &VirtualOntology) -> OntologyValidationReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    if ont.schema_version != "1.0" {
        errors.push(format!(
            "Unsupported schemaVersion '{}' (expected '1.0')",
            ont.schema_version
        ));
    }
    if ont.version.trim().is_empty() {
        errors.push("version must not be empty".to_string());
    }
    if let Some(sha) = &ont.sha256 {
        let valid_hex = sha.len() == 64 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !valid_hex {
            errors.push(format!("sha256 '{sha}' must be 64 lowercase hex characters"));
        }
    }

    let mut namespace_ids: HashSet<&str> = HashSet::new();
    let mut namespace_aliases_ci: HashSet<String> = HashSet::new();
    for ns in &ont.namespaces {
        if ns.id.trim().is_empty() {
            errors.push("Namespace id must not be empty".to_string());
        } else if !namespace_ids.insert(ns.id.as_str()) {
            errors.push(format!("Duplicate namespace id '{}'", ns.id));
        } else {
            let nid_l = ns.id.to_lowercase();
            namespace_aliases_ci.insert(nid_l.clone());
            if let Some(short) = nid_l.strip_prefix("ns.") {
                if !short.is_empty() {
                    namespace_aliases_ci.insert(short.to_string());
                }
            }
        }
        if ns.name.trim().is_empty() {
            errors.push(format!("Namespace '{}' name must not be empty", ns.id));
        } else {
            namespace_aliases_ci.insert(ns.name.to_lowercase());
        }
        if !matches!(ns.state.as_str(), "auto" | "certified" | "conflicted") {
            errors.push(format!("Invalid state '{}' on namespace '{}'", ns.state, ns.id));
        }
    }
    let has_declared_namespaces = !ont.namespaces.is_empty();
    let check_ns_ref = |errs: &mut Vec<String>, kind: &str, obj_id: &str, ns_opt: &Option<String>| {
        if let Some(ns_ref) = ns_opt.as_deref() {
            let trimmed = ns_ref.trim();
            if trimmed.is_empty() {
                errs.push(format!("{kind} '{obj_id}' has empty namespace"));
            } else if has_declared_namespaces && !namespace_ids.contains(trimmed) {
                errs.push(format!(
                    "{kind} '{obj_id}' references unknown namespace '{trimmed}'"
                ));
            }
        }
    };

    let mut shared_prop_ids: HashSet<&str> = HashSet::new();
    for sp in &ont.shared_properties {
        if sp.id.trim().is_empty() {
            errors.push("SharedProperty id must not be empty".to_string());
        } else if !shared_prop_ids.insert(sp.id.as_str()) {
            errors.push(format!("Duplicate sharedProperty id '{}'", sp.id));
        }
        if sp.name.trim().is_empty() {
            errors.push(format!("SharedProperty '{}' name must not be empty", sp.id));
        }
        if sp.data_type.trim().is_empty() {
            errors.push(format!(
                "SharedProperty '{}' dataType must not be empty",
                sp.id
            ));
        }
        if !matches!(sp.state.as_str(), "auto" | "certified" | "conflicted") {
            errors.push(format!(
                "Invalid state '{}' on sharedProperty '{}'",
                sp.state, sp.id
            ));
        }
    }

    let mut model_ids: HashSet<&str> = HashSet::new();
    for m in &ont.models {
        if !model_ids.insert(m.model_id.as_str()) {
            errors.push(format!("Duplicate modelId '{}'", m.model_id));
        }
        if !matches!(m.status.as_str(), "certified" | "promoted" | "working" | "deprecated") {
            errors.push(format!("Invalid status '{}' on model '{}'", m.status, m.model_id));
        }
        check_ns_ref(&mut errors, "Model", &m.model_id, &m.namespace);
    }

    let mut concept_ids: HashSet<&str> = HashSet::new();
    let mut extends_map: HashMap<&str, &str> = HashMap::new();
    for c in &ont.concepts {
        if !concept_ids.insert(c.id.as_str()) {
            errors.push(format!("Duplicate concept id '{}'", c.id));
        }
        if !matches!(c.state.as_str(), "auto" | "certified" | "conflicted") {
            errors.push(format!("Invalid state '{}' on concept '{}'", c.state, c.id));
        }
        check_ns_ref(&mut errors, "Concept", &c.id, &c.namespace);
        if let Some(ext) = c.extends.as_deref() {
            let trimmed = ext.trim();
            if trimmed.is_empty() {
                errors.push(format!("Concept '{}' extends must not be empty", c.id));
            } else {
                extends_map.insert(c.id.as_str(), trimmed);
            }
        }
        for sp_ref in &c.shared_property_refs {
            if !shared_prop_ids.contains(sp_ref.as_str()) {
                errors.push(format!(
                    "Concept '{}' sharedPropertyRefs references unknown sharedProperty '{}'",
                    c.id, sp_ref
                ));
            }
        }
        for prop in &c.properties {
            if prop.name.trim().is_empty() {
                errors.push(format!("Concept '{}' contains a property with empty name", c.id));
            }
            if prop.data_type.trim().is_empty() {
                errors.push(format!(
                    "Concept '{}' property '{}' dataType must not be empty",
                    c.id, prop.name
                ));
            }
            if let Some(sp_id) = prop.shared_property_id.as_deref() {
                if !shared_prop_ids.contains(sp_id) {
                    errors.push(format!(
                        "Concept '{}' property '{}' references unknown sharedPropertyId '{}'",
                        c.id, prop.name, sp_id
                    ));
                }
            }
            for pb in &prop.bindings {
                if !model_ids.contains(pb.model_id.as_str()) {
                    errors.push(format!(
                        "Concept '{}' property '{}' binding references unknown modelId '{}'",
                        c.id, prop.name, pb.model_id
                    ));
                }
            }
        }
        for b in &c.bindings {
            if !model_ids.contains(b.model_id.as_str()) {
                errors.push(format!(
                    "Concept '{}' binding references unknown modelId '{}'",
                    c.id, b.model_id
                ));
            }
            if !c.keyless && b.key_column.trim().is_empty() {
                errors.push(format!(
                    "Concept '{}' binding on '{}.{}' requires non-empty keyColumn (or set keyless: true)",
                    c.id, b.model_id, b.table
                ));
            }
        }
    }

    // Second pass on concepts: validate `extends` target existence & detect inheritance cycles (e.g., A -> B -> A)
    for c in &ont.concepts {
        let Some(&parent_id) = extends_map.get(c.id.as_str()) else {
            continue;
        };
        if parent_id == c.id {
            errors.push(format!(
                "Concept '{}' cannot extend itself (inheritance cycle: {} -> {})",
                c.id, c.id, c.id
            ));
            continue;
        }
        if !concept_ids.contains(parent_id) {
            errors.push(format!(
                "Concept '{}' extends unknown parent concept '{}'",
                c.id, parent_id
            ));
            continue;
        }
        let mut path: Vec<&str> = vec![c.id.as_str()];
        let mut seen: HashSet<&str> = HashSet::new();
        seen.insert(c.id.as_str());
        let mut cur = parent_id;
        loop {
            path.push(cur);
            if !seen.insert(cur) {
                errors.push(format!(
                    "Concept '{}' has an inheritance cycle: {}",
                    c.id,
                    path.join(" -> ")
                ));
                break;
            }
            match extends_map.get(cur) {
                Some(&next) if concept_ids.contains(next) => cur = next,
                _ => break,
            }
        }
    }

    let mut metric_ids: HashSet<&str> = HashSet::new();
    for m in &ont.metrics {
        if !metric_ids.insert(m.id.as_str()) {
            errors.push(format!("Duplicate metric id '{}'", m.id));
        }
        if !matches!(m.state.as_str(), "auto" | "certified" | "conflicted") {
            errors.push(format!("Invalid state '{}' on metric '{}'", m.state, m.id));
        }
        check_ns_ref(&mut errors, "Metric", &m.id, &m.namespace);
        if !matches!(
            m.safety.additivity.as_str(),
            "additive" | "semi_additive_time" | "non_additive"
        ) {
            errors.push(format!(
                "Invalid additivity '{}' on metric '{}'",
                m.safety.additivity, m.id
            ));
        }
        if let Some(owner) = &m.owner_model_id {
            if !model_ids.contains(owner.as_str()) {
                errors.push(format!(
                    "Metric '{}' ownerModelId '{}' does not exist in models",
                    m.id, owner
                ));
            }
        }
        for b in &m.bindings {
            if !model_ids.contains(b.model_id.as_str()) {
                errors.push(format!(
                    "Metric '{}' binding references unknown modelId '{}'",
                    m.id, b.model_id
                ));
            }
        }
    }

    let mut link_ids: HashSet<&str> = HashSet::new();
    for l in &ont.links {
        if !link_ids.insert(l.id.as_str()) {
            errors.push(format!("Duplicate link id '{}'", l.id));
        }
        check_ns_ref(&mut errors, "Link", &l.id, &l.namespace);
        if !concept_ids.contains(l.concept_id.as_str()) {
            errors.push(format!(
                "Link '{}' references unknown conceptId '{}'",
                l.id, l.concept_id
            ));
        }
        if let Some(sc) = l.scope.as_deref() {
            if !matches!(sc, "cross_model" | "intra_model") {
                errors.push(format!(
                    "Invalid scope '{}' on link '{}' (expected 'cross_model' or 'intra_model')",
                    sc, l.id
                ));
            }
        }
        if let Some(fc) = l.from_concept_id.as_deref() {
            if fc.trim().is_empty() {
                errors.push(format!("Link '{}' fromConceptId must not be empty", l.id));
            } else if !concept_ids.contains(fc) {
                errors.push(format!(
                    "Link '{}' fromConceptId references unknown concept '{}'",
                    l.id, fc
                ));
            }
        }
        if let Some(tc) = l.to_concept_id.as_deref() {
            if tc.trim().is_empty() {
                errors.push(format!("Link '{}' toConceptId must not be empty", l.id));
            } else if !concept_ids.contains(tc) {
                errors.push(format!(
                    "Link '{}' toConceptId references unknown concept '{}'",
                    l.id, tc
                ));
            }
        }
        if let Some(pred) = l.predicate.as_deref() {
            if pred.trim().is_empty() {
                errors.push(format!("Link '{}' predicate must not be empty", l.id));
            }
        }
        if let Some(inv) = l.inverse_predicate.as_deref() {
            if inv.trim().is_empty() {
                errors.push(format!("Link '{}' inversePredicate must not be empty", l.id));
            }
        }
        if !model_ids.contains(l.from.model_id.as_str()) {
            errors.push(format!(
                "Link '{}' from.modelId '{}' does not exist in models",
                l.id, l.from.model_id
            ));
        }
        if !model_ids.contains(l.to.model_id.as_str()) {
            errors.push(format!(
                "Link '{}' to.modelId '{}' does not exist in models",
                l.id, l.to.model_id
            ));
        }
        if !matches!(l.cardinality.as_str(), "1:1" | "1:N" | "N:1" | "M:N") {
            errors.push(format!("Invalid cardinality '{}' on link '{}'", l.cardinality, l.id));
        }
        if !matches!(l.join_safety.as_str(), "safe_treatas" | "steward_only") {
            errors.push(format!("Invalid joinSafety '{}' on link '{}'", l.join_safety, l.id));
        }
        if !matches!(l.state.as_str(), "auto" | "certified" | "conflicted") {
            errors.push(format!("Invalid state '{}' on link '{}'", l.state, l.id));
        }
    }

    let model_names_ci: HashSet<String> = ont.models.iter().map(|m| m.name.to_lowercase()).collect();
    let model_ids_ci: HashSet<String> = ont.models.iter().map(|m| m.model_id.to_lowercase()).collect();
    let mut rule_ids: HashSet<&str> = HashSet::new();
    for r in &ont.rules {
        if r.id.trim().is_empty() {
            errors.push("Rule id must not be empty".to_string());
        } else if !rule_ids.insert(r.id.as_str()) {
            errors.push(format!("Duplicate rule id '{}'", r.id));
        }
        if r.name.trim().is_empty() {
            errors.push(format!("Rule '{}' name must not be empty", r.id));
        }
        if r.statement.trim().is_empty() {
            errors.push(format!("Rule '{}' statement must not be empty", r.id));
        }
        check_ns_ref(&mut errors, "Rule", &r.id, &r.namespace);
        if !matches!(
            r.scope.as_str(),
            "global" | "namespace" | "model" | "concept" | "metric" | "link"
        ) {
            errors.push(format!("Invalid scope '{}' on rule '{}'", r.scope, r.id));
        }
        if !matches!(r.severity.as_str(), "info" | "guidance" | "must") {
            errors.push(format!("Invalid severity '{}' on rule '{}'", r.severity, r.id));
        }
        if !matches!(r.state.as_str(), "auto" | "certified" | "conflicted") {
            errors.push(format!("Invalid state '{}' on rule '{}'", r.state, r.id));
        }
        if r.scope != "global" && r.targets.is_empty() {
            warnings.push(format!(
                "Rule '{}' has scope '{}' with empty targets; it will not match any specific object",
                r.id, r.scope
            ));
        }
        for t in &r.targets {
            let trimmed = t.trim();
            if trimmed.is_empty() {
                errors.push(format!("Rule '{}' contains an empty target", r.id));
                continue;
            }
            if trimmed.starts_with("metric.") && !metric_ids.contains(trimmed) {
                errors.push(format!(
                    "Rule '{}' references unknown metric target '{}'",
                    r.id, trimmed
                ));
            } else if trimmed.starts_with("concept.") && !concept_ids.contains(trimmed) {
                errors.push(format!(
                    "Rule '{}' references unknown concept target '{}'",
                    r.id, trimmed
                ));
            } else if trimmed.starts_with("link.") && !link_ids.contains(trimmed) {
                errors.push(format!(
                    "Rule '{}' references unknown link target '{}'",
                    r.id, trimmed
                ));
            } else if trimmed.starts_with("ns.") && !namespace_ids.contains(trimmed) {
                errors.push(format!(
                    "Rule '{}' references unknown namespace target '{}'",
                    r.id, trimmed
                ));
            } else if r.scope == "namespace" && has_declared_namespaces {
                let tl = trimmed.to_lowercase();
                if !namespace_ids.contains(trimmed) && !namespace_aliases_ci.contains(&tl) {
                    errors.push(format!(
                        "Rule '{}' (scope 'namespace') references unknown namespace target '{}'",
                        r.id, trimmed
                    ));
                }
            } else if r.scope == "model" {
                let tl = trimmed.to_lowercase();
                if !model_ids_ci.contains(&tl) && !model_names_ci.contains(&tl) {
                    errors.push(format!(
                        "Rule '{}' (scope 'model') references unknown model target '{}'",
                        r.id, trimmed
                    ));
                }
            } else if r.scope == "link" && !link_ids.contains(trimmed) {
                errors.push(format!(
                    "Rule '{}' (scope 'link') references unknown link target '{}'",
                    r.id, trimmed
                ));
            }
        }
    }

    OntologyValidationReport {
        ok: errors.is_empty(),
        version: ont.version.clone(),
        namespaces: ont.namespaces.len(),
        shared_properties: ont.shared_properties.len(),
        models: ont.models.len(),
        concepts: ont.concepts.len(),
        metrics: ont.metrics.len(),
        links: ont.links.len(),
        rules: ont.rules.len(),
        certified_models: ont.models.iter().filter(|m| m.status == "certified").count(),
        certified_concepts: ont.concepts.iter().filter(|c| c.state == "certified").count(),
        certified_metrics: ont.metrics.iter().filter(|m| m.state == "certified").count(),
        certified_links: ont.links.iter().filter(|l| l.state == "certified").count(),
        certified_rules: ont.rules.iter().filter(|r| r.state == "certified").count(),
        errors,
        warnings,
    }
}

/// Compute a deterministic structural diff between two Open Fabric Ontology v1 snapshots,
/// highlighting added/removed/changed items and flagging breaking changes to certified definitions.
pub fn diff_ontologies(old: &VirtualOntology, new: &VirtualOntology) -> Value {
    let mut breaking_changes = Vec::new();

    let old_namespaces: HashMap<&str, &OntologyNamespace> =
        old.namespaces.iter().map(|n| (n.id.as_str(), n)).collect();
    let new_namespaces: HashMap<&str, &OntologyNamespace> =
        new.namespaces.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut namespaces_added = Vec::new();
    let mut namespaces_removed = Vec::new();
    let mut namespaces_changed = Vec::new();
    for (id, nn) in &new_namespaces {
        if let Some(on) = old_namespaces.get(id) {
            let mut diffs = Vec::new();
            if on.name != nn.name {
                diffs.push(format!("name: {} -> {}", on.name, nn.name));
            }
            if on.description != nn.description {
                diffs.push("description changed".to_string());
            }
            if on.owner_team != nn.owner_team {
                diffs.push(format!("ownerTeam: {:?} -> {:?}", on.owner_team, nn.owner_team));
            }
            if on.state != nn.state {
                diffs.push(format!("state: {} -> {}", on.state, nn.state));
            }
            if !diffs.is_empty() {
                namespaces_changed.push(json!({ "id": id, "name": nn.name, "changes": diffs }));
                if on.state == "certified" && nn.state != "certified" {
                    breaking_changes.push(format!(
                        "Certified namespace '{}' ({}) changed state to '{}'",
                        on.name, id, nn.state
                    ));
                }
            }
        } else {
            namespaces_added.push(json!({ "id": id, "name": nn.name, "state": nn.state }));
        }
    }
    for (id, on) in &old_namespaces {
        if !new_namespaces.contains_key(id) {
            namespaces_removed.push(json!({ "id": id, "name": on.name, "state": on.state }));
            if on.state == "certified" {
                breaking_changes.push(format!("Certified namespace '{}' ({}) removed", on.name, id));
            }
        }
    }

    let old_shared_props: HashMap<&str, &SharedProperty> = old
        .shared_properties
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let new_shared_props: HashMap<&str, &SharedProperty> = new
        .shared_properties
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let mut shared_props_added = Vec::new();
    let mut shared_props_removed = Vec::new();
    let mut shared_props_changed = Vec::new();
    for (id, np) in &new_shared_props {
        if let Some(op) = old_shared_props.get(id) {
            let mut diffs = Vec::new();
            if op.name != np.name {
                diffs.push(format!("name: {} -> {}", op.name, np.name));
            }
            if op.data_type != np.data_type {
                diffs.push(format!("dataType: {} -> {}", op.data_type, np.data_type));
            }
            if op.unit != np.unit {
                diffs.push(format!("unit: {:?} -> {:?}", op.unit, np.unit));
            }
            if op.synonyms != np.synonyms {
                diffs.push(format!("synonyms: {:?} -> {:?}", op.synonyms, np.synonyms));
            }
            if op.state != np.state {
                diffs.push(format!("state: {} -> {}", op.state, np.state));
            }
            if !diffs.is_empty() {
                shared_props_changed.push(json!({ "id": id, "name": np.name, "changes": diffs }));
                if op.state == "certified" && np.state != "certified" {
                    breaking_changes.push(format!(
                        "Certified sharedProperty '{}' ({}) changed state to '{}'",
                        op.name, id, np.state
                    ));
                }
                if op.state == "certified" && op.data_type != np.data_type {
                    breaking_changes.push(format!(
                        "Certified sharedProperty '{}' ({}) dataType changed from '{}' to '{}'",
                        op.name, id, op.data_type, np.data_type
                    ));
                }
            }
        } else {
            shared_props_added.push(json!({
                "id": id,
                "name": np.name,
                "dataType": np.data_type,
                "state": np.state
            }));
        }
    }
    for (id, op) in &old_shared_props {
        if !new_shared_props.contains_key(id) {
            shared_props_removed.push(json!({
                "id": id,
                "name": op.name,
                "dataType": op.data_type,
                "state": op.state
            }));
            if op.state == "certified" {
                breaking_changes.push(format!(
                    "Certified sharedProperty '{}' ({}) removed",
                    op.name, id
                ));
            }
            let still_referenced = new.concepts.iter().any(|c| {
                c.shared_property_refs.iter().any(|r| r == *id)
                    || c.properties
                        .iter()
                        .any(|p| p.shared_property_id.as_deref() == Some(*id))
            });
            if still_referenced {
                breaking_changes.push(format!(
                    "SharedProperty '{}' ({}) removed while still referenced by concepts",
                    op.name, id
                ));
            }
        }
    }

    let old_models: HashMap<&str, &OntologyModel> = old.models.iter().map(|m| (m.model_id.as_str(), m)).collect();
    let new_models: HashMap<&str, &OntologyModel> = new.models.iter().map(|m| (m.model_id.as_str(), m)).collect();
    let mut models_added = Vec::new();
    let mut models_removed = Vec::new();
    let mut models_changed = Vec::new();

    for (id, nm) in &new_models {
        if let Some(om) = old_models.get(id) {
            if om.status != nm.status || om.name != nm.name || om.namespace != nm.namespace {
                models_changed.push(json!({
                    "modelId": id,
                    "name": nm.name,
                    "statusFrom": om.status,
                    "statusTo": nm.status,
                }));
                if om.status == "certified" && nm.status != "certified" {
                    breaking_changes.push(format!(
                        "Certified model '{}' ({}) downgraded from 'certified' to '{}'",
                        om.name, id, nm.status
                    ));
                }
            }
        } else {
            models_added.push(json!({ "modelId": id, "name": nm.name, "status": nm.status }));
        }
    }
    for (id, om) in &old_models {
        if !new_models.contains_key(id) {
            models_removed.push(json!({ "modelId": id, "name": om.name, "status": om.status }));
            if om.status == "certified" {
                breaking_changes.push(format!("Certified model '{}' ({}) removed", om.name, id));
            }
        }
    }

    let old_metrics: HashMap<&str, &OntologyMetric> = old.metrics.iter().map(|m| (m.id.as_str(), m)).collect();
    let new_metrics: HashMap<&str, &OntologyMetric> = new.metrics.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut metrics_added = Vec::new();
    let mut metrics_removed = Vec::new();
    let mut metrics_changed = Vec::new();

    for (id, nm) in &new_metrics {
        if let Some(om) = old_metrics.get(id) {
            let mut diffs = Vec::new();
            if om.state != nm.state {
                diffs.push(format!("state: {} -> {}", om.state, nm.state));
            }
            if om.namespace != nm.namespace {
                diffs.push(format!("namespace: {:?} -> {:?}", om.namespace, nm.namespace));
            }
            if om.safety.additivity != nm.safety.additivity {
                diffs.push(format!(
                    "additivity: {} -> {}",
                    om.safety.additivity, nm.safety.additivity
                ));
            }
            if om.synonyms != nm.synonyms {
                diffs.push(format!("synonyms: {:?} -> {:?}", om.synonyms, nm.synonyms));
            }
            if om.bindings.len() != nm.bindings.len() {
                diffs.push(format!("bindings: {} -> {}", om.bindings.len(), nm.bindings.len()));
            }
            if !diffs.is_empty() {
                metrics_changed.push(json!({ "id": id, "name": nm.name, "changes": diffs }));
                if om.state == "certified" && nm.state != "certified" {
                    breaking_changes.push(format!(
                        "Certified metric '{}' ({}) changed state to '{}'",
                        om.name, id, nm.state
                    ));
                }
            }
        } else {
            metrics_added.push(json!({ "id": id, "name": nm.name, "state": nm.state }));
        }
    }
    for (id, om) in &old_metrics {
        if !new_metrics.contains_key(id) {
            metrics_removed.push(json!({ "id": id, "name": om.name, "state": om.state }));
            if om.state == "certified" {
                breaking_changes.push(format!("Certified metric '{}' ({}) removed", om.name, id));
            }
        }
    }

    let old_concepts: HashMap<&str, &OntologyConcept> = old.concepts.iter().map(|c| (c.id.as_str(), c)).collect();
    let new_concepts: HashMap<&str, &OntologyConcept> = new.concepts.iter().map(|c| (c.id.as_str(), c)).collect();
    let concepts_added: Vec<Value> = new_concepts
        .iter()
        .filter(|(id, _)| !old_concepts.contains_key(*id))
        .map(|(id, c)| json!({ "id": id, "name": c.name }))
        .collect();
    let mut concepts_removed = Vec::new();
    let mut concepts_changed = Vec::new();
    for (id, nc) in &new_concepts {
        if let Some(oc) = old_concepts.get(id) {
            let mut diffs = Vec::new();
            if oc.state != nc.state {
                diffs.push(format!("state: {} -> {}", oc.state, nc.state));
            }
            if oc.namespace != nc.namespace {
                diffs.push(format!("namespace: {:?} -> {:?}", oc.namespace, nc.namespace));
            }
            if oc.extends != nc.extends {
                diffs.push(format!("extends: {:?} -> {:?}", oc.extends, nc.extends));
            }
            if oc.keyless != nc.keyless {
                diffs.push(format!("keyless: {} -> {}", oc.keyless, nc.keyless));
            }
            if oc.properties != nc.properties {
                diffs.push(format!("properties: {} -> {}", oc.properties.len(), nc.properties.len()));
            }
            if oc.shared_property_refs != nc.shared_property_refs {
                diffs.push(format!(
                    "sharedPropertyRefs: {:?} -> {:?}",
                    oc.shared_property_refs, nc.shared_property_refs
                ));
            }
            if !diffs.is_empty() {
                concepts_changed.push(json!({ "id": id, "name": nc.name, "changes": diffs }));
                if oc.state == "certified" && nc.state != "certified" {
                    breaking_changes.push(format!(
                        "Certified concept '{}' ({}) changed state to '{}'",
                        oc.name, id, nc.state
                    ));
                }
            }
        }
    }
    for (id, oc) in &old_concepts {
        if !new_concepts.contains_key(id) {
            concepts_removed.push(json!({ "id": id, "name": oc.name }));
            if oc.state == "certified" {
                breaking_changes.push(format!("Certified concept '{}' ({}) removed", oc.name, id));
            }
            if new.concepts.iter().any(|c| c.extends.as_deref() == Some(*id)) {
                breaking_changes.push(format!(
                    "Parent concept '{}' ({}) removed while still extended by child concepts",
                    oc.name, id
                ));
            }
        }
    }

    let old_links: HashMap<&str, &OntologyLink> = old.links.iter().map(|l| (l.id.as_str(), l)).collect();
    let new_links: HashMap<&str, &OntologyLink> = new.links.iter().map(|l| (l.id.as_str(), l)).collect();
    let links_added: Vec<&str> = new_links
        .keys()
        .copied()
        .filter(|id| !old_links.contains_key(id))
        .collect();
    let mut links_removed = Vec::new();
    for (id, ol) in &old_links {
        if !new_links.contains_key(id) {
            links_removed.push(*id);
            if ol.state == "certified" {
                breaking_changes.push(format!("Certified link '{id}' removed"));
            }
        }
    }

    let old_rules: HashMap<&str, &OntologyRule> = old.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let new_rules: HashMap<&str, &OntologyRule> = new.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut rules_added = Vec::new();
    let mut rules_removed = Vec::new();
    let mut rules_changed = Vec::new();
    for (id, nr) in &new_rules {
        if let Some(or) = old_rules.get(id) {
            let mut diffs = Vec::new();
            if or.name != nr.name {
                diffs.push(format!("name: {} -> {}", or.name, nr.name));
            }
            if or.statement != nr.statement {
                diffs.push("statement changed".to_string());
            }
            if or.namespace != nr.namespace {
                diffs.push(format!("namespace: {:?} -> {:?}", or.namespace, nr.namespace));
            }
            if or.scope != nr.scope {
                diffs.push(format!("scope: {} -> {}", or.scope, nr.scope));
            }
            if or.targets != nr.targets {
                diffs.push(format!("targets: {:?} -> {:?}", or.targets, nr.targets));
            }
            if or.severity != nr.severity {
                diffs.push(format!("severity: {} -> {}", or.severity, nr.severity));
            }
            if or.tags != nr.tags {
                diffs.push(format!("tags: {:?} -> {:?}", or.tags, nr.tags));
            }
            if or.state != nr.state {
                diffs.push(format!("state: {} -> {}", or.state, nr.state));
            }
            if !diffs.is_empty() {
                rules_changed.push(json!({ "id": id, "name": nr.name, "changes": diffs }));
                if or.state == "certified" && nr.state != "certified" {
                    breaking_changes.push(format!(
                        "Certified rule '{}' ({}) changed state to '{}'",
                        or.name, id, nr.state
                    ));
                }
                if or.state == "certified" && or.severity == "must" && nr.severity != "must" {
                    breaking_changes.push(format!(
                        "Certified 'must' rule '{}' ({}) severity downgraded to '{}'",
                        or.name, id, nr.severity
                    ));
                }
            }
        } else {
            rules_added.push(json!({
                "id": id,
                "name": nr.name,
                "scope": nr.scope,
                "severity": nr.severity,
                "state": nr.state
            }));
        }
    }
    for (id, or) in &old_rules {
        if !new_rules.contains_key(id) {
            rules_removed.push(json!({
                "id": id,
                "name": or.name,
                "scope": or.scope,
                "severity": or.severity,
                "state": or.state
            }));
            if or.state == "certified" {
                breaking_changes.push(format!("Certified rule '{}' ({}) removed", or.name, id));
            }
        }
    }

    breaking_changes.sort();
    breaking_changes.dedup();
    json!({
        "from_version": old.version,
        "to_version": new.version,
        "has_breaking_changes": !breaking_changes.is_empty(),
        "breaking_changes": breaking_changes,
        "namespaces": { "added": namespaces_added, "removed": namespaces_removed, "changed": namespaces_changed },
        "shared_properties": { "added": shared_props_added, "removed": shared_props_removed, "changed": shared_props_changed },
        "models": { "added": models_added, "removed": models_removed, "changed": models_changed },
        "metrics": { "added": metrics_added, "removed": metrics_removed, "changed": metrics_changed },
        "concepts": { "added": concepts_added, "removed": concepts_removed, "changed": concepts_changed },
        "links": { "added": links_added, "removed": links_removed },
        "rules": { "added": rules_added, "removed": rules_removed, "changed": rules_changed },
    })
}

/// Compute a deterministic Terraform-style change plan between two Open Fabric Ontology v1 snapshots:
/// risk score (0..100), risk level, locked ID violation checks (including namespaces & sharedProperties),
/// downstream blast radius (models, metrics, concepts with inheritance ripple, sharedProperties, namespaces,
/// synonyms, links, rules), and a verifiable SHA-256 plan receipt.
pub fn plan_ontology_change(old: &VirtualOntology, new: &VirtualOntology) -> Value {
    let diff = diff_ontologies(old, new);
    let mut breaking_changes: Vec<String> = diff["breaking_changes"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut locked_violations: Vec<String> = Vec::new();
    let mut affected_namespaces: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_shared_properties: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_models: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_concepts: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_metrics: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_synonyms: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_links: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_rules: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut impacted_model_ids: HashSet<String> = HashSet::new();
    let mut impacted_concept_ids: HashSet<String> = HashSet::new();
    let mut impacted_namespace_ids: HashSet<String> = HashSet::new();

    let model_name_by_id: HashMap<&str, &str> = old
        .models
        .iter()
        .chain(new.models.iter())
        .map(|m| (m.model_id.as_str(), m.name.as_str()))
        .collect();
    let model_label = |id: &str| -> String {
        model_name_by_id
            .get(id)
            .map(|n| format!("{n} ({id})"))
            .unwrap_or_else(|| id.to_string())
    };

    let mut cert_modified = 0usize;
    let mut auto_removed = 0usize;
    let mut link_safety_changes = 0usize;
    let mut added_count = 0usize;
    let mut removed_count = 0usize;
    let mut changed_count = 0usize;

    // 1. Namespaces
    let old_namespaces: HashMap<&str, &OntologyNamespace> =
        old.namespaces.iter().map(|n| (n.id.as_str(), n)).collect();
    let new_namespaces: HashMap<&str, &OntologyNamespace> =
        new.namespaces.iter().map(|n| (n.id.as_str(), n)).collect();
    for (id, on) in &old_namespaces {
        match new_namespaces.get(id) {
            None => {
                removed_count += 1;
                if on.state != "certified" {
                    auto_removed += 1;
                }
                affected_namespaces.insert((*id).to_string());
                impacted_namespace_ids.insert((*id).to_string());
                if on.locked {
                    locked_violations.push(format!("Locked namespace '{}' ({id}) removed", on.name));
                }
            }
            Some(nn) => {
                let changed = on.name != nn.name
                    || on.description != nn.description
                    || on.owner_team != nn.owner_team
                    || on.state != nn.state
                    || on.locked != nn.locked;
                if changed {
                    changed_count += 1;
                    affected_namespaces.insert((*id).to_string());
                    impacted_namespace_ids.insert((*id).to_string());
                    if on.locked {
                        locked_violations.push(format!("Locked namespace '{}' ({id}) modified", on.name));
                    } else if on.state == "certified" && nn.state == "certified" {
                        cert_modified += 1;
                    }
                }
            }
        }
    }
    for id in new_namespaces.keys() {
        if !old_namespaces.contains_key(id) {
            added_count += 1;
            affected_namespaces.insert((*id).to_string());
        }
    }

    // 2. Shared Properties
    let old_shared_props: HashMap<&str, &SharedProperty> = old
        .shared_properties
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let new_shared_props: HashMap<&str, &SharedProperty> = new
        .shared_properties
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let mut impacted_shared_prop_ids: HashSet<String> = HashSet::new();
    for (id, op) in &old_shared_props {
        match new_shared_props.get(id) {
            None => {
                removed_count += 1;
                if op.state != "certified" {
                    auto_removed += 1;
                }
                affected_shared_properties.insert((*id).to_string());
                impacted_shared_prop_ids.insert((*id).to_string());
                for s in &op.synonyms {
                    affected_synonyms.insert(s.clone());
                }
                if op.locked {
                    locked_violations.push(format!("Locked sharedProperty '{}' ({id}) removed", op.name));
                }
            }
            Some(np) => {
                let changed = op.name != np.name
                    || op.data_type != np.data_type
                    || op.description != np.description
                    || op.synonyms != np.synonyms
                    || op.unit != np.unit
                    || op.state != np.state
                    || op.locked != np.locked;
                if changed {
                    changed_count += 1;
                    affected_shared_properties.insert((*id).to_string());
                    impacted_shared_prop_ids.insert((*id).to_string());
                    for s in op.synonyms.iter().chain(np.synonyms.iter()) {
                        affected_synonyms.insert(s.clone());
                    }
                    if op.locked {
                        locked_violations.push(format!("Locked sharedProperty '{}' ({id}) modified", op.name));
                    } else if op.state == "certified" && np.state == "certified" {
                        cert_modified += 1;
                    }
                }
            }
        }
    }
    for id in new_shared_props.keys() {
        if !old_shared_props.contains_key(id) {
            added_count += 1;
            affected_shared_properties.insert((*id).to_string());
        }
    }

    // 3. Models
    let old_models: HashMap<&str, &OntologyModel> = old.models.iter().map(|m| (m.model_id.as_str(), m)).collect();
    let new_models: HashMap<&str, &OntologyModel> = new.models.iter().map(|m| (m.model_id.as_str(), m)).collect();
    for (id, om) in &old_models {
        if om
            .namespace
            .as_deref()
            .map(|ns| impacted_namespace_ids.contains(ns))
            .unwrap_or(false)
        {
            affected_models.insert(model_label(id));
            impacted_model_ids.insert((*id).to_string());
        }
        match new_models.get(id) {
            None => {
                removed_count += 1;
                if om.status != "certified" {
                    auto_removed += 1;
                }
                affected_models.insert(model_label(id));
                impacted_model_ids.insert((*id).to_string());
                if om.locked {
                    locked_violations.push(format!("Locked model '{}' ({id}) removed", om.name));
                }
            }
            Some(nm) => {
                let changed = om.status != nm.status
                    || om.name != nm.name
                    || om.namespace != nm.namespace
                    || om.default_date_column != nm.default_date_column
                    || om.locked != nm.locked;
                if changed {
                    changed_count += 1;
                    affected_models.insert(model_label(id));
                    if om.status != nm.status {
                        impacted_model_ids.insert((*id).to_string());
                    }
                    if om.locked {
                        locked_violations.push(format!("Locked model '{}' ({id}) modified", om.name));
                    } else if om.status == "certified" && nm.status == "certified" {
                        cert_modified += 1;
                    }
                }
            }
        }
    }
    for (id, nm) in &new_models {
        if !old_models.contains_key(id) {
            added_count += 1;
            affected_models.insert(format!("{} ({id})", nm.name));
        }
    }

    // 4. Metrics
    let old_metrics: HashMap<&str, &OntologyMetric> = old.metrics.iter().map(|m| (m.id.as_str(), m)).collect();
    let new_metrics: HashMap<&str, &OntologyMetric> = new.metrics.iter().map(|m| (m.id.as_str(), m)).collect();
    for (id, om) in &old_metrics {
        let bound_to_impacted = om
            .bindings
            .iter()
            .any(|b| impacted_model_ids.contains(&b.model_id))
            || om
                .namespace
                .as_deref()
                .map(|ns| impacted_namespace_ids.contains(ns))
                .unwrap_or(false);
        if bound_to_impacted {
            affected_metrics.insert(om.name.clone());
            for s in &om.synonyms {
                affected_synonyms.insert(s.clone());
            }
        }
        match new_metrics.get(id) {
            None => {
                removed_count += 1;
                if om.state != "certified" {
                    auto_removed += 1;
                }
                affected_metrics.insert(om.name.clone());
                for s in &om.synonyms {
                    affected_synonyms.insert(s.clone());
                }
                for b in &om.bindings {
                    affected_models.insert(model_label(&b.model_id));
                }
                if om.locked {
                    locked_violations.push(format!("Locked metric '{}' ({id}) removed", om.name));
                }
            }
            Some(nm) => {
                let bindings_changed = serde_json::to_string(&om.bindings).ok()
                    != serde_json::to_string(&nm.bindings).ok();
                let changed = om.name != nm.name
                    || om.state != nm.state
                    || om.namespace != nm.namespace
                    || om.safety.additivity != nm.safety.additivity
                    || om.owner_model_id != nm.owner_model_id
                    || om.synonyms != nm.synonyms
                    || om.locked != nm.locked
                    || bindings_changed;
                if changed {
                    changed_count += 1;
                    affected_metrics.insert(nm.name.clone());
                    for s in om.synonyms.iter().chain(nm.synonyms.iter()) {
                        affected_synonyms.insert(s.clone());
                    }
                    for b in om.bindings.iter().chain(nm.bindings.iter()) {
                        affected_models.insert(model_label(&b.model_id));
                    }
                    if om.locked {
                        locked_violations.push(format!("Locked metric '{}' ({id}) modified", om.name));
                    } else if om.state == "certified" && nm.state == "certified" {
                        cert_modified += 1;
                    }
                    if om.safety.additivity != "additive" && nm.safety.additivity == "additive" {
                        breaking_changes.push(format!(
                            "Metric '{}' ({id}) safety weakened from '{}' to 'additive'",
                            om.name, om.safety.additivity
                        ));
                    }
                }
            }
        }
    }
    for (id, nm) in &new_metrics {
        if !old_metrics.contains_key(id) {
            added_count += 1;
            affected_metrics.insert(nm.name.clone());
        }
    }

    // 5. Concepts (with sharedProperty & inheritance ripple across `extends`)
    let old_concepts: HashMap<&str, &OntologyConcept> = old.concepts.iter().map(|c| (c.id.as_str(), c)).collect();
    let new_concepts: HashMap<&str, &OntologyConcept> = new.concepts.iter().map(|c| (c.id.as_str(), c)).collect();
    for (id, oc) in &old_concepts {
        let touches_impacted_ns = oc
            .namespace
            .as_deref()
            .map(|ns| impacted_namespace_ids.contains(ns))
            .unwrap_or(false);
        let touches_impacted_sp = oc
            .shared_property_refs
            .iter()
            .any(|r| impacted_shared_prop_ids.contains(r))
            || oc.properties.iter().any(|p| {
                p.shared_property_id
                    .as_deref()
                    .map(|r| impacted_shared_prop_ids.contains(r))
                    .unwrap_or(false)
            });
        if touches_impacted_ns || touches_impacted_sp {
            impacted_concept_ids.insert((*id).to_string());
            affected_concepts.insert((*id).to_string());
        }
        match new_concepts.get(id) {
            None => {
                removed_count += 1;
                if oc.state != "certified" {
                    auto_removed += 1;
                }
                impacted_concept_ids.insert((*id).to_string());
                affected_concepts.insert((*id).to_string());
                for s in &oc.synonyms {
                    affected_synonyms.insert(s.clone());
                }
                for b in &oc.bindings {
                    affected_models.insert(model_label(&b.model_id));
                }
                if oc.locked {
                    locked_violations.push(format!("Locked concept '{}' ({id}) removed", oc.name));
                }
            }
            Some(nc) => {
                let bindings_changed = serde_json::to_string(&oc.bindings).ok()
                    != serde_json::to_string(&nc.bindings).ok();
                let changed = oc.name != nc.name
                    || oc.state != nc.state
                    || oc.namespace != nc.namespace
                    || oc.extends != nc.extends
                    || oc.keyless != nc.keyless
                    || oc.key_type != nc.key_type
                    || oc.properties != nc.properties
                    || oc.shared_property_refs != nc.shared_property_refs
                    || oc.synonyms != nc.synonyms
                    || oc.locked != nc.locked
                    || bindings_changed;
                if changed {
                    changed_count += 1;
                    impacted_concept_ids.insert((*id).to_string());
                    affected_concepts.insert((*id).to_string());
                    for s in oc.synonyms.iter().chain(nc.synonyms.iter()) {
                        affected_synonyms.insert(s.clone());
                    }
                    for b in oc.bindings.iter().chain(nc.bindings.iter()) {
                        affected_models.insert(model_label(&b.model_id));
                    }
                    if oc.locked {
                        locked_violations.push(format!("Locked concept '{}' ({id}) modified", oc.name));
                    } else if oc.state == "certified" && nc.state == "certified" {
                        cert_modified += 1;
                    }
                }
            }
        }
    }
    for (id, nc) in &new_concepts {
        if !old_concepts.contains_key(id) {
            added_count += 1;
            affected_concepts.insert((*id).to_string());
        }
        let touches_impacted_sp = nc
            .shared_property_refs
            .iter()
            .any(|r| impacted_shared_prop_ids.contains(r))
            || nc.properties.iter().any(|p| {
                p.shared_property_id
                    .as_deref()
                    .map(|r| impacted_shared_prop_ids.contains(r))
                    .unwrap_or(false)
            });
        if touches_impacted_sp {
            impacted_concept_ids.insert((*id).to_string());
            affected_concepts.insert((*id).to_string());
        }
    }

    // Propagate concept blast radius transitively down `extends` inheritance chains (cycle-safe BFS)
    let mut children_by_parent: HashMap<&str, Vec<&OntologyConcept>> = HashMap::new();
    for c in old.concepts.iter().chain(new.concepts.iter()) {
        if let Some(parent_id) = c.extends.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            children_by_parent.entry(parent_id).or_default().push(c);
        }
    }
    let mut queue: std::collections::VecDeque<String> = impacted_concept_ids.iter().cloned().collect();
    let mut visited_desc: HashSet<String> = impacted_concept_ids.clone();
    while let Some(parent_id) = queue.pop_front() {
        if let Some(children) = children_by_parent.get(parent_id.as_str()) {
            for child in children {
                if visited_desc.insert(child.id.clone()) {
                    affected_concepts.insert(child.id.clone());
                    for s in &child.synonyms {
                        affected_synonyms.insert(s.clone());
                    }
                    for b in &child.bindings {
                        affected_models.insert(model_label(&b.model_id));
                    }
                    queue.push_back(child.id.clone());
                }
            }
        }
    }

    // 6. Links
    let old_links: HashMap<&str, &OntologyLink> = old.links.iter().map(|l| (l.id.as_str(), l)).collect();
    let new_links: HashMap<&str, &OntologyLink> = new.links.iter().map(|l| (l.id.as_str(), l)).collect();
    for (id, ol) in &old_links {
        if impacted_model_ids.contains(&ol.from.model_id)
            || impacted_model_ids.contains(&ol.to.model_id)
            || visited_desc.contains(&ol.concept_id)
            || ol
                .from_concept_id
                .as_deref()
                .map(|id| visited_desc.contains(id))
                .unwrap_or(false)
            || ol
                .to_concept_id
                .as_deref()
                .map(|id| visited_desc.contains(id))
                .unwrap_or(false)
            || ol
                .namespace
                .as_deref()
                .map(|ns| impacted_namespace_ids.contains(ns))
                .unwrap_or(false)
        {
            affected_links.insert((*id).to_string());
        }
        match new_links.get(id) {
            None => {
                removed_count += 1;
                if ol.state != "certified" {
                    auto_removed += 1;
                }
                affected_links.insert((*id).to_string());
                affected_models.insert(model_label(&ol.from.model_id));
                affected_models.insert(model_label(&ol.to.model_id));
                if ol.locked {
                    locked_violations.push(format!("Locked link '{id}' removed"));
                }
            }
            Some(nl) => {
                let changed = ol.join_safety != nl.join_safety
                    || ol.cardinality != nl.cardinality
                    || ol.namespace != nl.namespace
                    || ol.predicate != nl.predicate
                    || ol.inverse_predicate != nl.inverse_predicate
                    || ol.from_concept_id != nl.from_concept_id
                    || ol.to_concept_id != nl.to_concept_id
                    || ol.scope != nl.scope
                    || ol.join_table_free != nl.join_table_free
                    || ol.description != nl.description
                    || ol.state != nl.state
                    || ol.locked != nl.locked
                    || ol.from.model_id != nl.from.model_id
                    || ol.from.table != nl.from.table
                    || ol.from.column != nl.from.column
                    || ol.to.model_id != nl.to.model_id
                    || ol.to.table != nl.to.table
                    || ol.to.column != nl.to.column;
                if changed {
                    changed_count += 1;
                    affected_links.insert((*id).to_string());
                    affected_models.insert(model_label(&ol.from.model_id));
                    affected_models.insert(model_label(&ol.to.model_id));
                    if ol.locked {
                        locked_violations.push(format!("Locked link '{id}' modified"));
                    } else if ol.state == "certified" && nl.state == "certified" {
                        cert_modified += 1;
                    }
                    if ol.join_safety != nl.join_safety {
                        link_safety_changes += 1;
                        if ol.join_safety == "safe_treatas" && nl.join_safety == "steward_only" {
                            breaking_changes.push(format!(
                                "Link '{id}' joinSafety downgraded from 'safe_treatas' to 'steward_only'"
                            ));
                        }
                    }
                }
            }
        }
    }
    for (id, nl) in &new_links {
        if !old_links.contains_key(id) {
            added_count += 1;
            affected_links.insert((*id).to_string());
            affected_models.insert(model_label(&nl.from.model_id));
            affected_models.insert(model_label(&nl.to.model_id));
        }
    }

    // 7. Rules
    let old_rules: HashMap<&str, &OntologyRule> = old.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let new_rules: HashMap<&str, &OntologyRule> = new.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let propagate_rule_targets = |r: &OntologyRule,
                                  aff_models: &mut std::collections::BTreeSet<String>,
                                  aff_metrics: &mut std::collections::BTreeSet<String>,
                                  aff_concepts: &mut std::collections::BTreeSet<String>,
                                  aff_namespaces: &mut std::collections::BTreeSet<String>,
                                  aff_links: &mut std::collections::BTreeSet<String>| {
        for t in &r.targets {
            if model_name_by_id.contains_key(t.as_str()) {
                aff_models.insert(model_label(t));
            }
            if let Some(m) = old_metrics.get(t.as_str()).or_else(|| new_metrics.get(t.as_str())) {
                aff_metrics.insert(m.name.clone());
                for b in &m.bindings {
                    aff_models.insert(model_label(&b.model_id));
                }
            }
            if old_concepts.contains_key(t.as_str()) || new_concepts.contains_key(t.as_str()) {
                aff_concepts.insert(t.clone());
            }
            if old_namespaces.contains_key(t.as_str()) || new_namespaces.contains_key(t.as_str()) {
                aff_namespaces.insert(t.clone());
            }
            if old_links.contains_key(t.as_str()) || new_links.contains_key(t.as_str()) {
                aff_links.insert(t.clone());
            }
        }
    };
    for (id, or) in &old_rules {
        if (or.scope == "model" && or.targets.iter().any(|t| impacted_model_ids.contains(t)))
            || (or.scope == "namespace" && or.targets.iter().any(|t| impacted_namespace_ids.contains(t)))
            || (or.scope == "concept" && or.targets.iter().any(|t| visited_desc.contains(t)))
            || or
                .namespace
                .as_deref()
                .map(|ns| impacted_namespace_ids.contains(ns))
                .unwrap_or(false)
        {
            affected_rules.insert((*id).to_string());
        }
        match new_rules.get(id) {
            None => {
                removed_count += 1;
                if or.state != "certified" {
                    auto_removed += 1;
                }
                affected_rules.insert((*id).to_string());
                propagate_rule_targets(
                    or,
                    &mut affected_models,
                    &mut affected_metrics,
                    &mut affected_concepts,
                    &mut affected_namespaces,
                    &mut affected_links,
                );
                if or.locked {
                    locked_violations.push(format!("Locked rule '{}' ({id}) removed", or.name));
                }
            }
            Some(nr) => {
                let changed = or.name != nr.name
                    || or.statement != nr.statement
                    || or.namespace != nr.namespace
                    || or.scope != nr.scope
                    || or.targets != nr.targets
                    || or.severity != nr.severity
                    || or.tags != nr.tags
                    || or.state != nr.state
                    || or.locked != nr.locked;
                if changed {
                    changed_count += 1;
                    affected_rules.insert((*id).to_string());
                    propagate_rule_targets(
                        or,
                        &mut affected_models,
                        &mut affected_metrics,
                        &mut affected_concepts,
                        &mut affected_namespaces,
                        &mut affected_links,
                    );
                    propagate_rule_targets(
                        nr,
                        &mut affected_models,
                        &mut affected_metrics,
                        &mut affected_concepts,
                        &mut affected_namespaces,
                        &mut affected_links,
                    );
                    if or.locked {
                        locked_violations.push(format!("Locked rule '{}' ({id}) modified", or.name));
                    } else if or.state == "certified" && nr.state == "certified" {
                        cert_modified += 1;
                    }
                    if or.severity == "must" && nr.severity != "must" {
                        breaking_changes.push(format!(
                            "Rule '{}' ({id}) severity weakened from 'must' to '{}'",
                            or.name, nr.severity
                        ));
                    }
                }
            }
        }
    }
    for (id, nr) in &new_rules {
        if !old_rules.contains_key(id) {
            added_count += 1;
            affected_rules.insert((*id).to_string());
            propagate_rule_targets(
                nr,
                &mut affected_models,
                &mut affected_metrics,
                &mut affected_concepts,
                &mut affected_namespaces,
                &mut affected_links,
            );
        }
    }

    breaking_changes.sort();
    breaking_changes.dedup();
    locked_violations.sort();
    locked_violations.dedup();

    // Deterministic risk score (0..100):
    // Any locked violation immediately jumps to >= 75 (critical); breaking changes add +25 each.
    let mut risk: usize = 0;
    if !locked_violations.is_empty() {
        risk += 75 + (locked_violations.len().saturating_sub(1) * 15);
    }
    risk += breaking_changes.len() * 25;
    risk += cert_modified * 10;
    risk += auto_removed * 10;
    risk += link_safety_changes * 15;
    risk += (added_count * 2).min(20);
    let risk_score = risk.min(100);
    let risk_level = match risk_score {
        0..=24 => "low",
        25..=49 => "medium",
        50..=74 => "high",
        _ => "critical",
    };

    let has_breaking = !breaking_changes.is_empty();
    let safe_to_apply = !has_breaking && locked_violations.is_empty();

    let mut plan = json!({
        "from_version": old.version,
        "to_version": new.version,
        "safe_to_apply": safe_to_apply,
        "risk_score": risk_score,
        "risk_level": risk_level,
        "has_breaking_changes": has_breaking,
        "breaking_changes": breaking_changes,
        "locked_violations": locked_violations,
        "blast_radius": {
            "affected_namespaces": affected_namespaces.into_iter().collect::<Vec<_>>(),
            "affected_shared_properties": affected_shared_properties.into_iter().collect::<Vec<_>>(),
            "affected_models": affected_models.into_iter().collect::<Vec<_>>(),
            "affected_concepts": affected_concepts.into_iter().collect::<Vec<_>>(),
            "affected_metrics": affected_metrics.into_iter().collect::<Vec<_>>(),
            "affected_synonyms": affected_synonyms.into_iter().collect::<Vec<_>>(),
            "affected_links": affected_links.into_iter().collect::<Vec<_>>(),
            "affected_rules": affected_rules.into_iter().collect::<Vec<_>>(),
        },
        "summary": {
            "added": added_count,
            "removed": removed_count,
            "changed": changed_count,
            "breaking_count": breaking_changes.len(),
            "locked_violation_count": locked_violations.len(),
        },
        "diff": diff,
    });
    let plan_sha256 = sha256_hex(&serde_json::to_string(&plan).unwrap_or_default());
    plan["plan_sha256"] = json!(plan_sha256);
    plan
}

/// Node in the `< 2 ms` in-memory Open Fabric Ontology property graph.
#[derive(Clone, Debug)]
pub struct GraphNode {
    pub id: String,
    pub kind: &'static str, // "concept" | "metric" | "model" | "rule"
    pub name: String,
}

/// Compact zero-allocation predicate reference for `< 1 ms` graph builds at 1,000+ nodes.
#[derive(Clone, Copy, Debug)]
enum EdgePred {
    Static(&'static str),
    LinkFwd(usize),
    LinkRev(usize),
    ModelLinkFwd(usize),
    ModelLinkRev(usize),
}

/// Directed (or reverse-traversable) labeled edge in the in-memory ontology graph.
#[derive(Clone, Copy, Debug)]
pub struct GraphEdge {
    pub to: usize,
    pred: EdgePred,
    pub edge_kind: &'static str, // "link" | "inheritance" | "binding" | "rule"
    pub link_idx: Option<usize>,
    pub reverse: bool,
}

impl GraphEdge {
    fn predicate_str<'a>(&self, ont: &'a VirtualOntology) -> std::borrow::Cow<'a, str> {
        match self.pred {
            EdgePred::Static(s) => std::borrow::Cow::Borrowed(s),
            EdgePred::LinkFwd(li) => std::borrow::Cow::Borrowed(
                ont.links[li]
                    .predicate
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("relates_to"),
            ),
            EdgePred::LinkRev(li) => {
                let l = &ont.links[li];
                if let Some(inv) = l.inverse_predicate.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    std::borrow::Cow::Borrowed(inv)
                } else {
                    let fwd = l
                        .predicate
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("relates_to");
                    std::borrow::Cow::Owned(default_inverse_predicate(fwd))
                }
            }
            EdgePred::ModelLinkFwd(li) => std::borrow::Cow::Borrowed(
                ont.links[li]
                    .predicate
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("links_to"),
            ),
            EdgePred::ModelLinkRev(li) => {
                let l = &ont.links[li];
                if let Some(inv) = l.inverse_predicate.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    std::borrow::Cow::Borrowed(inv)
                } else {
                    let fwd = l
                        .predicate
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("links_to");
                    std::borrow::Cow::Owned(default_inverse_predicate(fwd))
                }
            }
        }
    }

    fn link_id<'a>(&self, ont: &'a VirtualOntology) -> Option<&'a str> {
        self.link_idx.map(|li| ont.links[li].id.as_str())
    }
}

/// Unified O(V + E) in-memory labeled property graph over concepts, metrics, models, rules,
/// inheritance (`extends` / `specialized_by`), semantic links (`predicate` / `inversePredicate`),
/// and model/metric bindings (`bound_to` / `measured_by` / `owned_by`).
#[derive(Clone, Debug)]
pub struct OntologyGraph {
    pub nodes: Vec<GraphNode>,
    pub adj: Vec<Vec<GraphEdge>>,
    id_to_idx: HashMap<String, usize>,
    name_to_idx: HashMap<String, Option<usize>>,
    node_namespaces: Vec<Option<String>>,
    ns_rules: HashMap<String, Vec<usize>>,
    global_rule_indices: Vec<usize>,
}

fn default_inverse_predicate(pred: &str) -> String {
    match pred {
        "places" => "placed_by".into(),
        "placed_by" => "places".into(),
        "contains" => "contained_in".into(),
        "contained_in" => "contains".into(),
        "supplies" => "supplied_by".into(),
        "supplied_by" => "supplies".into(),
        "filters" => "filtered_by".into(),
        "filtered_by" => "filters".into(),
        "belongs_to" => "contains".into(),
        "measures" => "measured_by".into(),
        "measured_by" => "measures".into(),
        "owns" => "owned_by".into(),
        "owned_by" => "owns".into(),
        "extends" => "specialized_by".into(),
        "links_to" => "linked_from".into(),
        "relates_to" => "relates_to".into(),
        other => format!("inverse_{other}"),
    }
}

fn elapsed_graph_ms(t0: Instant) -> f64 {
    ((t0.elapsed().as_secs_f64() * 1000.0) * 1000.0).round() / 1000.0
}

impl OntologyGraph {
    /// Build an O(V + E) integer-indexed ontology graph in memory (typically < 1 ms even at 1,000+ nodes).
    pub fn build(ont: &VirtualOntology) -> Self {
        let cap = ont.concepts.len() + ont.metrics.len() + ont.models.len() + ont.rules.len();
        let mut nodes: Vec<GraphNode> = Vec::with_capacity(cap);
        let mut adj: Vec<Vec<GraphEdge>> = Vec::with_capacity(cap);
        let mut id_to_idx: HashMap<String, usize> = HashMap::with_capacity(cap * 2);
        let mut exact_id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(cap * 2);
        let mut name_to_idx: HashMap<String, Option<usize>> = HashMap::with_capacity(cap * 2);
        let mut node_namespaces: Vec<Option<String>> = Vec::with_capacity(cap);
        let mut ns_rules: HashMap<String, Vec<usize>> = HashMap::new();
        let mut global_rule_indices: Vec<usize> = Vec::new();

        macro_rules! register_node {
            ($id:expr, $kind:expr, $name:expr, $ns:expr) => {{
                let id_s: &str = $id;
                let name_s: &str = $name;
                let idx = nodes.len();
                nodes.push(GraphNode {
                    id: id_s.to_string(),
                    kind: $kind,
                    name: name_s.to_string(),
                });
                adj.push(Vec::new());
                node_namespaces.push($ns.map(|s: &str| s.to_lowercase()));
                exact_id_to_idx.entry(id_s).or_insert(idx);
                id_to_idx.entry(id_s.to_lowercase()).or_insert(idx);
                let nl = name_s.to_lowercase();
                name_to_idx
                    .entry(nl)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(idx));
                idx
            }};
        }

        // 1. Register all nodes (concepts, metrics, models, rules)
        for c in &ont.concepts {
            register_node!(&c.id, "concept", &c.name, c.namespace.as_deref());
        }
        for m in &ont.metrics {
            register_node!(&m.id, "metric", &m.name, m.namespace.as_deref());
        }
        for om in &ont.models {
            register_node!(&om.model_id, "model", &om.name, om.namespace.as_deref());
        }
        for r in &ont.rules {
            let r_idx = register_node!(&r.id, "rule", &r.name, r.namespace.as_deref());
            if r.scope == "global" {
                global_rule_indices.push(r_idx);
            } else if r.scope == "namespace" {
                for t in &r.targets {
                    let tl = t.trim().to_lowercase();
                    if !tl.is_empty() {
                        ns_rules.entry(tl.clone()).or_default().push(r_idx);
                        if let Some(short) = tl.strip_prefix("ns.") {
                            if !short.is_empty() {
                                ns_rules.entry(short.to_string()).or_default().push(r_idx);
                            }
                        }
                    }
                }
            }
        }

        let lookup_id = |raw: &str| -> Option<usize> {
            exact_id_to_idx
                .get(raw)
                .copied()
                .or_else(|| id_to_idx.get(&raw.to_lowercase()).copied())
        };

        // Fast model-name -> model_idx map for model-scoped rules
        let mut model_name_to_idx: HashMap<String, usize> = HashMap::with_capacity(ont.models.len());
        for om in &ont.models {
            if let Some(idx) = lookup_id(&om.model_id) {
                model_name_to_idx.insert(om.name.to_lowercase(), idx);
            }
        }

        // 2. Inheritance edges (`extends` / `specialized_by`) & concept -> model bindings
        for (ci, c) in ont.concepts.iter().enumerate() {
            let c_idx = ci;
            if let Some(parent_id) = c.extends.as_deref() {
                if let Some(p_idx) = lookup_id(parent_id) {
                    if p_idx != c_idx {
                        adj[c_idx].push(GraphEdge {
                            to: p_idx,
                            pred: EdgePred::Static("extends"),
                            edge_kind: "inheritance",
                            link_idx: None,
                            reverse: false,
                        });
                        adj[p_idx].push(GraphEdge {
                            to: c_idx,
                            pred: EdgePred::Static("specialized_by"),
                            edge_kind: "inheritance",
                            link_idx: None,
                            reverse: true,
                        });
                    }
                }
            }
            if !c.bindings.is_empty() {
                let mut seen_models: Vec<usize> = Vec::with_capacity(c.bindings.len());
                for b in &c.bindings {
                    if let Some(m_idx) = lookup_id(&b.model_id) {
                        if !seen_models.contains(&m_idx) {
                            seen_models.push(m_idx);
                            adj[c_idx].push(GraphEdge {
                                to: m_idx,
                                pred: EdgePred::Static("bound_to"),
                                edge_kind: "binding",
                                link_idx: None,
                                reverse: false,
                            });
                            adj[m_idx].push(GraphEdge {
                                to: c_idx,
                                pred: EdgePred::Static("binds_concept"),
                                edge_kind: "binding",
                                link_idx: None,
                                reverse: true,
                            });
                        }
                    }
                }
            }
        }

        // 3. Metric <-> Model bindings (`owned_by` / `measured_by`)
        let metric_offset = ont.concepts.len();
        for (mi, m) in ont.metrics.iter().enumerate() {
            let met_idx = metric_offset + mi;
            let mut seen_models: Vec<usize> = Vec::with_capacity(m.bindings.len());
            for b in &m.bindings {
                if let Some(mod_idx) = lookup_id(&b.model_id) {
                    if !seen_models.contains(&mod_idx) {
                        seen_models.push(mod_idx);
                        adj[met_idx].push(GraphEdge {
                            to: mod_idx,
                            pred: EdgePred::Static("owned_by"),
                            edge_kind: "binding",
                            link_idx: None,
                            reverse: false,
                        });
                        adj[mod_idx].push(GraphEdge {
                            to: met_idx,
                            pred: EdgePred::Static("measured_by"),
                            edge_kind: "binding",
                            link_idx: None,
                            reverse: false,
                        });
                    }
                }
            }
        }

        // 4. Semantic & cross-model links (`predicate` / `inversePredicate`) — zero heap allocs per edge!
        let need_link_endpoints = ont
            .rules
            .iter()
            .any(|r| r.scope == "link" || r.targets.iter().any(|t| t.starts_with("link.")));
        let mut link_endpoints: HashMap<String, (usize, Vec<usize>)> = if need_link_endpoints {
            HashMap::with_capacity(ont.links.len())
        } else {
            HashMap::new()
        };

        for (li, l) in ont.links.iter().enumerate() {
            let mut endpoints: Vec<usize> = Vec::new();
            if let (Some(fc), Some(tc)) = (l.from_concept_id.as_deref(), l.to_concept_id.as_deref())
            {
                if let (Some(f_idx), Some(t_idx)) = (lookup_id(fc), lookup_id(tc)) {
                    if need_link_endpoints {
                        endpoints.push(f_idx);
                        endpoints.push(t_idx);
                    }
                    if f_idx != t_idx {
                        adj[f_idx].push(GraphEdge {
                            to: t_idx,
                            pred: EdgePred::LinkFwd(li),
                            edge_kind: "link",
                            link_idx: Some(li),
                            reverse: false,
                        });
                        adj[t_idx].push(GraphEdge {
                            to: f_idx,
                            pred: EdgePred::LinkRev(li),
                            edge_kind: "link",
                            link_idx: Some(li),
                            reverse: true,
                        });
                    }
                }
            } else if need_link_endpoints {
                if let Some(c_idx) = lookup_id(&l.concept_id) {
                    endpoints.push(c_idx);
                }
            }

            if !l.from.model_id.eq_ignore_ascii_case(&l.to.model_id) {
                if let (Some(fm_idx), Some(tm_idx)) =
                    (lookup_id(&l.from.model_id), lookup_id(&l.to.model_id))
                {
                    if need_link_endpoints {
                        endpoints.push(fm_idx);
                        endpoints.push(tm_idx);
                    }
                    adj[fm_idx].push(GraphEdge {
                        to: tm_idx,
                        pred: EdgePred::ModelLinkFwd(li),
                        edge_kind: "link",
                        link_idx: Some(li),
                        reverse: false,
                    });
                    adj[tm_idx].push(GraphEdge {
                        to: fm_idx,
                        pred: EdgePred::ModelLinkRev(li),
                        edge_kind: "link",
                        link_idx: Some(li),
                        reverse: true,
                    });
                }
            }
            if need_link_endpoints && !endpoints.is_empty() {
                link_endpoints.insert(l.id.to_lowercase(), (li, endpoints));
            }
        }

        // 5. Direct rule governance edges (`governed_by` / `governs`)
        let rule_offset = ont.concepts.len() + ont.metrics.len() + ont.models.len();
        for (ri, r) in ont.rules.iter().enumerate() {
            if r.scope == "global" || r.scope == "namespace" {
                continue;
            }
            let r_idx = rule_offset + ri;
            let mut linked_targets: HashSet<usize> = HashSet::new();
            for t in &r.targets {
                let t_trimmed = t.trim();
                let tl = t_trimmed.to_lowercase();
                if let Some(t_idx) = lookup_id(t_trimmed).or_else(|| model_name_to_idx.get(&tl).copied()) {
                    if linked_targets.insert(t_idx) {
                        adj[t_idx].push(GraphEdge {
                            to: r_idx,
                            pred: EdgePred::Static("governed_by"),
                            edge_kind: "rule",
                            link_idx: None,
                            reverse: false,
                        });
                        adj[r_idx].push(GraphEdge {
                            to: t_idx,
                            pred: EdgePred::Static("governs"),
                            edge_kind: "rule",
                            link_idx: None,
                            reverse: true,
                        });
                    }
                } else if let Some((li, eps)) = link_endpoints.get(&tl) {
                    for &ep_idx in eps {
                        if linked_targets.insert(ep_idx) {
                            adj[ep_idx].push(GraphEdge {
                                to: r_idx,
                                pred: EdgePred::Static("governed_by"),
                                edge_kind: "rule",
                                link_idx: Some(*li),
                                reverse: false,
                            });
                            adj[r_idx].push(GraphEdge {
                                to: ep_idx,
                                pred: EdgePred::Static("governs"),
                                edge_kind: "rule",
                                link_idx: Some(*li),
                                reverse: true,
                            });
                        }
                    }
                }
            }
        }

        // Also map declared namespace display names -> ns_rules
        for ns in &ont.namespaces {
            let nid_l = ns.id.to_lowercase();
            let nname_l = ns.name.to_lowercase();
            let mut merged: Vec<usize> = Vec::new();
            if let Some(v) = ns_rules.get(&nid_l) {
                merged.extend(v.iter().copied());
            }
            if let Some(short) = nid_l.strip_prefix("ns.") {
                if let Some(v) = ns_rules.get(short) {
                    merged.extend(v.iter().copied());
                }
            }
            if let Some(v) = ns_rules.get(&nname_l) {
                merged.extend(v.iter().copied());
            }
            if !merged.is_empty() {
                merged.sort_unstable();
                merged.dedup();
                ns_rules.insert(nid_l.clone(), merged.clone());
                ns_rules.insert(nname_l, merged);
            }
        }

        Self {
            nodes,
            adj,
            id_to_idx,
            name_to_idx,
            node_namespaces,
            ns_rules,
            global_rule_indices,
        }
    }

    /// Resolve an object ID, display name, synonym, DAX `[Name]`, or namespace-qualified term
    /// (`finance.Revenue`) to its node index in O(1) for direct IDs/unique names.
    pub fn resolve_node(&self, ont: &VirtualOntology, raw: &str) -> Option<usize> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_lowercase();
        if let Some(&idx) = self.id_to_idx.get(&lower) {
            return Some(idx);
        }
        if let Some(Some(idx)) = self.name_to_idx.get(&lower) {
            return Some(*idx);
        }
        let (ns_filter, q) = split_namespace_term(ont, trimmed);
        if q.is_empty() {
            return None;
        }
        if let Some(m) = ont.metrics.iter().find(|m| {
            if let Some(ref nsf) = ns_filter {
                let mids: Vec<&str> = m.bindings.iter().map(|b| b.model_id.as_str()).collect();
                if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &mids, nsf) {
                    return false;
                }
            }
            m.id.to_lowercase() == q
                || m.name.to_lowercase() == q
                || m.synonyms.iter().any(|s| s.to_lowercase() == q)
        }) {
            return self.id_to_idx.get(&m.id.to_lowercase()).copied();
        }
        if let Some(c) = ont.concepts.iter().find(|c| {
            if let Some(ref nsf) = ns_filter {
                let mids: Vec<&str> = c.bindings.iter().map(|b| b.model_id.as_str()).collect();
                if !item_matches_namespace_filter(ont, c.namespace.as_deref(), &mids, nsf) {
                    return false;
                }
            }
            c.id.to_lowercase() == q
                || c.name.to_lowercase() == q
                || c.synonyms.iter().any(|s| s.to_lowercase() == q)
        }) {
            return self.id_to_idx.get(&c.id.to_lowercase()).copied();
        }
        if let Some(om) = ont.models.iter().find(|m| {
            if let Some(ref nsf) = ns_filter {
                if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &[], nsf) {
                    return false;
                }
            }
            m.model_id.to_lowercase() == q || m.name.to_lowercase() == q
        }) {
            return self.id_to_idx.get(&om.model_id.to_lowercase()).copied();
        }
        if ns_filter.is_none() {
            if let Some(r) = ont
                .rules
                .iter()
                .find(|r| r.id.to_lowercase() == q || r.name.to_lowercase() == q)
            {
                return self.id_to_idx.get(&r.id.to_lowercase()).copied();
            }
        }
        None
    }

    fn node_json(&self, idx: usize) -> Value {
        let n = &self.nodes[idx];
        json!({ "id": n.id, "kind": n.kind, "name": n.name })
    }

    fn implicit_rules_for(&self, idx: usize) -> Vec<usize> {
        if self.nodes[idx].kind == "rule"
            || (self.global_rule_indices.is_empty() && self.ns_rules.is_empty())
        {
            return Vec::new();
        }
        let mut out: Vec<usize> = self.global_rule_indices.clone();
        if let Some(ns) = self.node_namespaces[idx].as_deref() {
            if let Some(rs) = self.ns_rules.get(ns) {
                out.extend(rs.iter().copied());
            } else if let Some(short) = ns.strip_prefix("ns.") {
                if let Some(rs) = self.ns_rules.get(short) {
                    out.extend(rs.iter().copied());
                }
            }
        }
        out
    }

    fn run_bfs_path(
        &self,
        start: usize,
        target: usize,
        max_hops: usize,
        concept_semantic_only: bool,
        forward_only: bool,
    ) -> Option<Vec<(usize, usize)>> {
        let n = self.nodes.len();
        let mut visited = vec![false; n];
        let mut parent: Vec<Option<(usize, usize)>> = vec![None; n];
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        visited[start] = true;
        queue.push_back((start, 0));

        while let Some((cur, dist)) = queue.pop_front() {
            if dist >= max_hops {
                continue;
            }
            for (ei, edge) in self.adj[cur].iter().enumerate() {
                if concept_semantic_only {
                    if !matches!(edge.edge_kind, "link" | "inheritance") {
                        continue;
                    }
                    if self.nodes[edge.to].kind != "concept" {
                        continue;
                    }
                    if forward_only && edge.reverse {
                        continue;
                    }
                } else if edge.edge_kind == "rule" && edge.reverse && cur != start {
                    // Never bounce off a rule to unrelated objects unless starting at that rule
                    continue;
                }
                if visited[edge.to] {
                    continue;
                }
                visited[edge.to] = true;
                parent[edge.to] = Some((cur, ei));
                if edge.to == target {
                    let mut steps = Vec::with_capacity(dist + 1);
                    let mut node = target;
                    while let Some((p, edge_idx)) = parent[node] {
                        steps.push((p, edge_idx));
                        node = p;
                    }
                    steps.reverse();
                    return Some(steps);
                }
                queue.push_back((edge.to, dist + 1));
            }
        }
        None
    }

    /// Compute the shortest semantic path between two ontology objects in `< 2 ms`.
    pub fn shortest_path(
        &self,
        ont: &VirtualOntology,
        from_id_or_name: &str,
        to_id_or_name: &str,
        max_hops: usize,
    ) -> Value {
        let t0 = Instant::now();
        let max_h = max_hops.min(64);
        let Some(start) = self.resolve_node(ont, from_id_or_name) else {
            return json!({
                "found": false,
                "reachable": false,
                "error": format!("Source node '{}' not found in ontology", from_id_or_name),
                "path": [],
                "elapsed_ms": elapsed_graph_ms(t0),
            });
        };
        let Some(target) = self.resolve_node(ont, to_id_or_name) else {
            return json!({
                "found": false,
                "reachable": false,
                "from": self.node_json(start),
                "error": format!("Target node '{}' not found in ontology", to_id_or_name),
                "path": [],
                "elapsed_ms": elapsed_graph_ms(t0),
            });
        };
        if start == target {
            return json!({
                "from": self.node_json(start),
                "to": self.node_json(target),
                "reachable": true,
                "hops": 0,
                "max_hops": max_h,
                "path": [],
                "elapsed_ms": elapsed_graph_ms(t0),
            });
        }

        let both_concepts =
            self.nodes[start].kind == "concept" && self.nodes[target].kind == "concept";
        let steps_opt = if both_concepts {
            // Prefer directed forward semantic path first; fall back to reverse-traversable semantic path
            self.run_bfs_path(start, target, max_h, true, true)
                .or_else(|| self.run_bfs_path(start, target, max_h, true, false))
        } else {
            self.run_bfs_path(start, target, max_h, false, false)
        };

        match steps_opt {
            Some(steps) => {
                let path: Vec<Value> = steps
                    .iter()
                    .map(|&(u, ei)| {
                        let e = &self.adj[u][ei];
                        let pred = e.predicate_str(ont);
                        let mut step = json!({
                            "from": self.nodes[u].id,
                            "from_name": self.nodes[u].name,
                            "predicate": pred.as_ref(),
                            "to": self.nodes[e.to].id,
                            "to_name": self.nodes[e.to].name,
                            "edge_kind": e.edge_kind,
                        });
                        if let Some(lid) = e.link_id(ont) {
                            step["link_id"] = json!(lid);
                        }
                        step
                    })
                    .collect();
                json!({
                    "from": self.node_json(start),
                    "to": self.node_json(target),
                    "reachable": true,
                    "hops": path.len(),
                    "max_hops": max_h,
                    "path": path,
                    "elapsed_ms": elapsed_graph_ms(t0),
                })
            }
            None => json!({
                "from": self.node_json(start),
                "to": self.node_json(target),
                "reachable": false,
                "hops": Value::Null,
                "max_hops": max_h,
                "path": [],
                "elapsed_ms": elapsed_graph_ms(t0),
            }),
        }
    }

    /// Multi-hop reachable neighborhood grouped by hop distance (`1..=max_hops`) in `< 2 ms`.
    pub fn reachable_neighborhood(
        &self,
        ont: &VirtualOntology,
        start_id_or_name: &str,
        max_hops: usize,
    ) -> Value {
        let t0 = Instant::now();
        let max_h = max_hops.clamp(1, 16);
        let Some(start) = self.resolve_node(ont, start_id_or_name) else {
            return json!({
                "found": false,
                "query": start_id_or_name,
                "reachable_count": 0,
                "hops": {},
                "elapsed_ms": elapsed_graph_ms(t0),
            });
        };

        let start_is_concept = self.nodes[start].kind == "concept";
        let mut visited = vec![false; self.nodes.len()];
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        visited[start] = true;
        queue.push_back((start, 0));

        #[derive(Default)]
        struct HopBucket {
            concepts: Vec<Value>,
            metrics: Vec<Value>,
            models: Vec<Value>,
            rules: Vec<Value>,
        }
        let mut by_hop: BTreeMap<usize, HopBucket> = BTreeMap::new();
        let mut all_concepts: Vec<String> = Vec::new();
        let mut all_metrics: Vec<String> = Vec::new();
        let mut all_models: Vec<String> = Vec::new();
        let mut all_rules: Vec<String> = Vec::new();

        let mut record_visit =
            |idx: usize, hop: usize, via: &str, edge_kind: &str, link_id: Option<&str>| {
                let node = &self.nodes[idx];
                let mut item = json!({
                    "id": node.id,
                    "name": node.name,
                    "via": via,
                    "edge_kind": edge_kind,
                });
                if let Some(lid) = link_id {
                    item["link_id"] = json!(lid);
                }
                let bucket = by_hop.entry(hop).or_default();
                match node.kind {
                    "concept" => {
                        bucket.concepts.push(item);
                        all_concepts.push(node.id.clone());
                    }
                    "metric" => {
                        bucket.metrics.push(item);
                        all_metrics.push(node.id.clone());
                    }
                    "model" => {
                        bucket.models.push(item);
                        all_models.push(node.id.clone());
                    }
                    "rule" => {
                        bucket.rules.push(item);
                        all_rules.push(node.id.clone());
                    }
                    _ => {}
                }
            };

        while let Some((cur, dist)) = queue.pop_front() {
            if dist >= max_h {
                continue;
            }
            let next_dist = dist + 1;
            for edge in &self.adj[cur] {
                if start_is_concept
                    && edge.edge_kind == "binding"
                    && edge.reverse
                    && self.nodes[cur].kind == "model"
                {
                    // Prevent concept -> shared_model -> unrelated concept leakage
                    continue;
                }
                if edge.edge_kind == "rule" && edge.reverse && cur != start {
                    // Prevent bouncing off a shared rule into unrelated objects
                    continue;
                }
                if visited[edge.to] {
                    continue;
                }
                visited[edge.to] = true;
                let pred = edge.predicate_str(ont);
                record_visit(
                    edge.to,
                    next_dist,
                    pred.as_ref(),
                    edge.edge_kind,
                    edge.link_id(ont),
                );
                queue.push_back((edge.to, next_dist));
            }
            for r_idx in self.implicit_rules_for(cur) {
                if !visited[r_idx] {
                    visited[r_idx] = true;
                    record_visit(r_idx, next_dist, "governed_by", "rule", None);
                }
            }
        }

        let mut hops_map = serde_json::Map::new();
        for (hop, b) in by_hop {
            hops_map.insert(
                hop.to_string(),
                json!({
                    "concepts": b.concepts,
                    "metrics": b.metrics,
                    "models": b.models,
                    "rules": b.rules,
                }),
            );
        }
        let reachable_count =
            all_concepts.len() + all_metrics.len() + all_models.len() + all_rules.len();
        json!({
            "found": true,
            "start": self.node_json(start),
            "max_hops": max_h,
            "reachable_count": reachable_count,
            "hops": Value::Object(hops_map),
            "concepts": all_concepts,
            "metrics": all_metrics,
            "models": all_models,
            "rules": all_rules,
            "elapsed_ms": elapsed_graph_ms(t0),
        })
    }

    /// Downstream dependency / impact graph across inheritance (`specialized_by`), links,
    /// model/metric bindings, and governing rules (cycle-safe, `< 2 ms`).
    pub fn impact_graph(
        &self,
        ont: &VirtualOntology,
        start_id_or_name: &str,
        max_hops: usize,
    ) -> Value {
        let t0 = Instant::now();
        let max_h = max_hops.clamp(1, 16);
        let Some(start) = self.resolve_node(ont, start_id_or_name) else {
            return json!({
                "found": false,
                "query": start_id_or_name,
                "impact_count": 0,
                "concepts": [],
                "metrics": [],
                "models": [],
                "rules": [],
                "edges": [],
                "elapsed_ms": elapsed_graph_ms(t0),
            });
        };

        let start_kind = self.nodes[start].kind;
        let mut visited = vec![false; self.nodes.len()];
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        visited[start] = true;
        queue.push_back((start, 0));

        let mut aff_concepts: Vec<String> = Vec::new();
        let mut aff_metrics: Vec<String> = Vec::new();
        let mut aff_models: Vec<String> = Vec::new();
        let mut aff_rules: Vec<String> = Vec::new();
        let mut impact_edges: Vec<Value> = Vec::new();
        const MAX_IMPACT_EDGES: usize = 200;

        let mut push_node = |idx: usize| match self.nodes[idx].kind {
            "concept" => aff_concepts.push(self.nodes[idx].id.clone()),
            "metric" => aff_metrics.push(self.nodes[idx].id.clone()),
            "model" => aff_models.push(self.nodes[idx].id.clone()),
            "rule" => aff_rules.push(self.nodes[idx].id.clone()),
            _ => {}
        };

        while let Some((cur, dist)) = queue.pop_front() {
            if dist >= max_h {
                continue;
            }
            let cur_kind = self.nodes[cur].kind;
            let next_dist = dist + 1;

            for edge in &self.adj[cur] {
                let allow = match cur_kind {
                    "concept" => match edge.edge_kind {
                        // Changing a parent impacts its specialized child concepts
                        "inheritance" => edge.reverse,
                        // Downstream semantic links (and dimension->fact `filters`)
                        "link" => !edge.reverse || edge.predicate_str(ont) == "filters",
                        // Concept -> bound model
                        "binding" => !edge.reverse,
                        // Governing rules
                        "rule" => !edge.reverse,
                        _ => false,
                    },
                    "model" => match edge.edge_kind {
                        // Cross-model links propagate impact when starting from a model
                        "link" => start_kind == "model",
                        "binding" => {
                            if start_kind == "metric" {
                                false
                            } else if edge.reverse {
                                // model -> concept only when starting from a model
                                start_kind == "model"
                            } else {
                                // model -> metric (`measured_by`)
                                true
                            }
                        }
                        "rule" => !edge.reverse,
                        _ => false,
                    },
                    "metric" => match edge.edge_kind {
                        "binding" => !edge.reverse,
                        "rule" => !edge.reverse,
                        _ => false,
                    },
                    "rule" => edge.edge_kind == "rule" && edge.reverse && cur == start,
                    _ => false,
                };
                if !allow || visited[edge.to] {
                    continue;
                }
                visited[edge.to] = true;
                push_node(edge.to);
                if impact_edges.len() < MAX_IMPACT_EDGES {
                    let pred = edge.predicate_str(ont);
                    let mut ej = json!({
                        "from": self.nodes[cur].id,
                        "predicate": pred.as_ref(),
                        "to": self.nodes[edge.to].id,
                        "edge_kind": edge.edge_kind,
                    });
                    if let Some(lid) = edge.link_id(ont) {
                        ej["link_id"] = json!(lid);
                    }
                    impact_edges.push(ej);
                }
                queue.push_back((edge.to, next_dist));
            }

            for r_idx in self.implicit_rules_for(cur) {
                if !visited[r_idx] {
                    visited[r_idx] = true;
                    push_node(r_idx);
                    if impact_edges.len() < MAX_IMPACT_EDGES {
                        impact_edges.push(json!({
                            "from": self.nodes[cur].id,
                            "predicate": "governed_by",
                            "to": self.nodes[r_idx].id,
                            "edge_kind": "rule",
                        }));
                    }
                }
            }
        }

        let impact_count =
            aff_concepts.len() + aff_metrics.len() + aff_models.len() + aff_rules.len();
        json!({
            "found": true,
            "start": self.node_json(start),
            "max_hops": max_h,
            "impact_count": impact_count,
            "concepts": aff_concepts,
            "metrics": aff_metrics,
            "models": aff_models,
            "rules": aff_rules,
            "edges": impact_edges,
            "elapsed_ms": elapsed_graph_ms(t0),
        })
    }
}

/// Top-level convenience wrapper: `< 2 ms` shortest semantic path between two ontology objects.
pub fn shortest_path(
    ont: &VirtualOntology,
    from_id_or_name: &str,
    to_id_or_name: &str,
    max_hops: usize,
) -> Value {
    let graph = OntologyGraph::build(ont);
    graph.shortest_path(ont, from_id_or_name, to_id_or_name, max_hops)
}

/// Top-level convenience wrapper: `< 2 ms` multi-hop reachable neighborhood grouped by hop distance.
pub fn reachable_neighborhood(
    ont: &VirtualOntology,
    start_id_or_name: &str,
    max_hops: usize,
) -> Value {
    let graph = OntologyGraph::build(ont);
    graph.reachable_neighborhood(ont, start_id_or_name, max_hops)
}

/// Top-level convenience wrapper: `< 2 ms` downstream impact graph across inheritance, links, metrics, models, and rules.
pub fn impact_graph(
    ont: &VirtualOntology,
    start_id_or_name: &str,
    max_hops: usize,
) -> Value {
    let graph = OntologyGraph::build(ont);
    graph.impact_graph(ont, start_id_or_name, max_hops)
}
