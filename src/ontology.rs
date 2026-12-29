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
        let lower_k = key_col.trim().to_lowercase();
        let trimmed_k = key_col.trim();
        let concept_raw = if lower_k.ends_with("_id") && trimmed_k.len() > 3 {
            &trimmed_k[..trimmed_k.len() - 3]
        } else if lower_k.ends_with("_key") && trimmed_k.len() > 4 {
            &trimmed_k[..trimmed_k.len() - 4]
        } else if lower_k.ends_with("_code") && trimmed_k.len() > 5 {
            &trimmed_k[..trimmed_k.len() - 5]
        } else if trimmed_k.ends_with("Id") && trimmed_k.len() > 2 {
            &trimmed_k[..trimmed_k.len() - 2]
        } else if trimmed_k.ends_with("Key") && trimmed_k.len() > 3 {
            &trimmed_k[..trimmed_k.len() - 3]
        } else if trimmed_k.ends_with("Code") && trimmed_k.len() > 4 {
            &trimmed_k[..trimmed_k.len() - 4]
        } else {
            trimmed_k
        }
        .trim_end_matches('_')
        .trim();
        let cname_owned: String = if concept_raw.is_empty() {
            trimmed_k.to_string()
        } else {
            concept_raw
                .replace('_', " ")
                .split_whitespace()
                .map(|w| {
                    if w.chars().all(|c| !c.is_uppercase()) {
                        let mut chars = w.chars();
                        match chars.next() {
                            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                            None => String::new(),
                        }
                    } else {
                        w.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let cname = cname_owned.as_str();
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
                        scope: prev_l
                            .and_then(|p| p.scope.clone())
                            .or_else(|| Some("cross_model".into())),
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
            let mut synonyms = vec![key_col.clone()];
            for b in &bindings {
                if !b.table.eq_ignore_ascii_case(cname)
                    && !synonyms.iter().any(|s| s.eq_ignore_ascii_case(&b.table))
                {
                    synonyms.push(b.table.clone());
                }
            }
            concepts_out.push(OntologyConcept {
                id: cid,
                name: cname.to_string(),
                description: format!("Shared {} concept linked across {} Semantic Models.", cname, bindings.len()),
                synonyms,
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

    // Auto-draft star-schema business entities for active-relationship tables not yet bound
    // to any concept (so single-model and non-overlapping multi-model workspaces like Contoso
    // immediately surface rich business entities, typed properties, and connected semantic links
    // on Turn 1 without manual ontology authoring).
    const MAX_STAR_CONCEPTS_PER_MODEL: usize = 32;
    let mut bound_model_tables: HashSet<(String, String)> = HashSet::new();
    let mut concept_idx_by_slug: HashMap<String, usize> = HashMap::new();
    for (idx, c) in concepts_out.iter().enumerate() {
        concept_idx_by_slug.entry(slug(&c.name)).or_insert(idx);
        for b in &c.bindings {
            bound_model_tables.insert((b.model_id.to_lowercase(), b.table.to_lowercase()));
        }
    }
    let detect_model_table_prefix = |m: &ModelSchema| -> Option<String> {
        let mut names: Vec<String> = Vec::new();
        for t in &m.tables {
            let l = t.name.trim().to_lowercase();
            if !l.is_empty()
                && !l.starts_with("localdatetable_")
                && !l.starts_with("datetabletemplate_")
                && !l.starts_with('_')
            {
                names.push(l);
            }
        }
        if names.len() < 3 {
            return None;
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for n in &names {
            let parts: Vec<&str> = n.split('_').filter(|p| !p.is_empty()).collect();
            if parts.len() >= 2 {
                let p1 = format!("{}_", parts[0]);
                if p1.len() >= 3 && p1.len() <= 10 && n.len() > p1.len() + 1 {
                    *counts.entry(p1).or_insert(0) += 1;
                }
            }
            if parts.len() >= 3 {
                let p2 = format!("{}_{}_", parts[0], parts[1]);
                if p2.len() >= 5 && p2.len() <= 16 && n.len() > p2.len() + 1 {
                    *counts.entry(p2).or_insert(0) += 1;
                }
            }
        }
        let min_hits = 3usize.max((names.len() * 6).div_ceil(10));
        counts
            .into_iter()
            .filter(|(_, c)| *c >= min_hits)
            .max_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.1.cmp(&b.1)))
            .map(|(p, _)| p)
    };
    let clean_table_concept_name = |raw: &str, model_prefix: Option<&str>| -> String {
        let trimmed = raw.trim();
        let lower = trimmed.to_lowercase();
        let after_marker = ["_dim_", "_fact_", "_bridge_", "_lkp_", "_vw_", "_tbl_"]
            .iter()
            .filter_map(|m| lower.rfind(m).map(|pos| &trimmed[pos + m.len()..]))
            .filter(|rest| !rest.trim().is_empty())
            .min_by_key(|rest| rest.len());
        let stripped = if let Some(rest) = after_marker {
            rest
        } else {
            let without_model_prefix = model_prefix
                .filter(|p| lower.starts_with(*p) && trimmed.len() > p.len() + 1)
                .map(|p| &trimmed[p.len()..])
                .unwrap_or(trimmed);
            without_model_prefix
                .strip_prefix("Dim_")
                .or_else(|| without_model_prefix.strip_prefix("dim_"))
                .or_else(|| without_model_prefix.strip_prefix("Dim "))
                .or_else(|| without_model_prefix.strip_prefix("Fact_"))
                .or_else(|| without_model_prefix.strip_prefix("fact_"))
                .or_else(|| without_model_prefix.strip_prefix("Fact "))
                .or_else(|| without_model_prefix.strip_prefix("Bridge_"))
                .or_else(|| without_model_prefix.strip_prefix("bridge_"))
                .or_else(|| without_model_prefix.strip_prefix("vw_"))
                .or_else(|| without_model_prefix.strip_prefix("VW_"))
                .or_else(|| without_model_prefix.strip_prefix("tbl_"))
                .or_else(|| without_model_prefix.strip_prefix("TBL_"))
                .or_else(|| {
                    without_model_prefix
                        .strip_prefix("Dim")
                        .filter(|rest| rest.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
                })
                .or_else(|| {
                    without_model_prefix
                        .strip_prefix("Fact")
                        .filter(|rest| rest.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
                })
                .unwrap_or(without_model_prefix)
        }
        .trim();
        let cleaned = if stripped.is_empty() { trimmed } else { stripped };
        let words: Vec<String> = cleaned
            .replace('_', " ")
            .split_whitespace()
            .map(|w| {
                if w.chars().all(|c| !c.is_uppercase()) {
                    let mut chars = w.chars();
                    match chars.next() {
                        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                        None => String::new(),
                    }
                } else {
                    w.to_string()
                }
            })
            .collect();
        let titled = words.join(" ");
        if titled.eq_ignore_ascii_case("dates") {
            "Date".to_string()
        } else if titled.is_empty() {
            trimmed.to_string()
        } else {
            titled
        }
    };
    let is_technical_table = |raw: &str| -> bool {
        let lower = raw.trim().to_lowercase();
        lower.is_empty()
            || lower.starts_with("localdatetable_")
            || lower.starts_with("datetabletemplate_")
            || lower.starts_with('_')
            || lower.contains("calcgroup")
            || lower.contains("calculation group")
    };
    struct StarTableEntry<'a> {
        model: &'a ModelSchema,
        table: String,
        clean_name: String,
        key_column: String,
        key_type: String,
        label_column: Option<String>,
        parent_column: Option<String>,
    }
    const MAX_FLAT_CONCEPTS_PER_MODEL: usize = 12;
    let is_flat_utility_table = |raw: &str| -> bool {
        let l = raw.trim().to_lowercase();
        l.contains("telemetry")
            || l.contains("local_vs_cloud")
            || l.contains("benchmark")
            || l.contains("audit_log")
    };
    let mut star_groups: BTreeMap<String, Vec<StarTableEntry<'_>>> = BTreeMap::new();
    for m in live_models {
        let model_prefix = detect_model_table_prefix(m);
        let has_active_rels = m.relationships.iter().any(|r| {
            r.is_active
                && !r.from_table.trim().is_empty()
                && !r.to_table.trim().is_empty()
                && !(r.from_table.eq_ignore_ascii_case(&r.to_table)
                    && r.from_column.eq_ignore_ascii_case(&r.to_column))
        });
        let mut in_deg: HashMap<String, usize> = HashMap::new();
        let mut out_deg: HashMap<String, usize> = HashMap::new();
        let mut to_key_col: HashMap<String, String> = HashMap::new();
        let mut from_key_col: HashMap<String, String> = HashMap::new();
        let mut canonical_name: HashMap<String, String> = HashMap::new();
        for r in &m.relationships {
            if !r.is_active
                || r.from_table.trim().is_empty()
                || r.to_table.trim().is_empty()
                || (r.from_table.eq_ignore_ascii_case(&r.to_table)
                    && r.from_column.eq_ignore_ascii_case(&r.to_column))
            {
                continue;
            }
            let fl = r.from_table.to_lowercase();
            let tl = r.to_table.to_lowercase();
            *out_deg.entry(fl.clone()).or_insert(0) += 1;
            *in_deg.entry(tl.clone()).or_insert(0) += 1;
            canonical_name.entry(fl.clone()).or_insert_with(|| r.from_table.clone());
            canonical_name.entry(tl.clone()).or_insert_with(|| r.to_table.clone());
            if !r.to_column.trim().is_empty() {
                to_key_col.entry(tl).or_insert_with(|| r.to_column.clone());
            }
            if !r.from_column.trim().is_empty() {
                from_key_col.entry(fl).or_insert_with(|| r.from_column.clone());
            }
        }
        let mut ranked_tables: Vec<(usize, usize, String, String)> = canonical_name
            .into_iter()
            .filter(|(tl, orig)| {
                !is_technical_table(orig)
                    && !bound_model_tables.contains(&(m.model_id.to_lowercase(), tl.clone()))
            })
            .map(|(tl, orig)| {
                (
                    *in_deg.get(&tl).unwrap_or(&0),
                    *out_deg.get(&tl).unwrap_or(&0),
                    tl,
                    orig,
                )
            })
            .collect();
        ranked_tables.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        if ranked_tables.is_empty() && !has_active_rels {
            // Flat / Direct Lake models without explicit VertiPaq relationships: draft visible
            // business tables (>= 2 visible non-RowNumber columns, skipping utility/telemetry tables).
            let mut flat_candidates: Vec<(usize, usize, String, String)> = Vec::new();
            let mut seen_flat: HashSet<String> = HashSet::new();
            for t in &m.tables {
                if t.is_hidden || is_technical_table(&t.name) || is_flat_utility_table(&t.name) {
                    continue;
                }
                let tl = t.name.to_lowercase();
                if !seen_flat.insert(tl.clone())
                    || bound_model_tables.contains(&(m.model_id.to_lowercase(), tl.clone()))
                {
                    continue;
                }
                let vis_cols: Vec<&crate::fabric::ColumnMeta> = m
                    .columns
                    .iter()
                    .filter(|c| {
                        c.table.eq_ignore_ascii_case(&t.name)
                            && !c.is_hidden
                            && !c.name.starts_with("RowNumber-")
                    })
                    .collect();
                if vis_cols.len() < 2 {
                    continue;
                }
                let has_key_col = vis_cols.iter().any(|c| {
                    let cl = c.name.to_lowercase();
                    c.is_key || cl.ends_with("_id") || cl.ends_with("_key") || cl.ends_with("id") || cl.ends_with("key")
                });
                flat_candidates.push((usize::from(has_key_col), vis_cols.len(), tl, t.name.clone()));
            }
            flat_candidates.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.cmp(&a.1))
                    .then_with(|| a.2.cmp(&b.2))
            });
            ranked_tables = flat_candidates.into_iter().take(MAX_FLAT_CONCEPTS_PER_MODEL).collect();
        }
        let max_for_model = if has_active_rels {
            MAX_STAR_CONCEPTS_PER_MODEL
        } else {
            MAX_FLAT_CONCEPTS_PER_MODEL
        };
        let mut drafted_tables = 0usize;
        for (_, _, tl, table) in ranked_tables {
            if drafted_tables >= max_for_model {
                break;
            }
            let table_cols: Vec<&crate::fabric::ColumnMeta> = m
                .columns
                .iter()
                .filter(|c| c.table.eq_ignore_ascii_case(&table))
                .collect();
            let table_has_measures = m
                .measures
                .iter()
                .any(|mea| mea.table.eq_ignore_ascii_case(&table));
            let is_active_fact = *out_deg.get(&tl).unwrap_or(&0) > 0;
            if table_cols.is_empty()
                || (table_cols.iter().all(|c| c.is_hidden)
                    && !table_has_measures
                    && !is_active_fact)
            {
                continue;
            }
            let clean_name = clean_table_concept_name(&table, model_prefix.as_deref());
            let clean_stem = clean_name.to_lowercase().trim_end_matches('s').to_string();
            let key_col_name = to_key_col
                .get(&tl)
                .cloned()
                .or_else(|| {
                    table_cols
                        .iter()
                        .find(|c| !c.is_hidden && c.is_key)
                        .map(|c| c.name.clone())
                })
                .or_else(|| {
                    table_cols
                        .iter()
                        .find(|c| {
                            let cl = c.name.to_lowercase();
                            !c.is_hidden
                                && !clean_stem.is_empty()
                                && (cl.ends_with("key") || cl.ends_with("id") || cl.ends_with("code"))
                                && cl.starts_with(&clean_stem)
                        })
                        .map(|c| c.name.clone())
                })
                .or_else(|| {
                    table_cols
                        .iter()
                        .find(|c| {
                            let cl = c.name.to_lowercase();
                            !c.is_hidden
                                && (cl.ends_with("key") || cl.ends_with("id") || cl.ends_with("code"))
                        })
                        .map(|c| c.name.clone())
                })
                .or_else(|| from_key_col.get(&tl).cloned())
                .or_else(|| table_cols.iter().find(|c| !c.is_hidden).map(|c| c.name.clone()))
                .or_else(|| table_cols.first().map(|c| c.name.clone()))
                .unwrap_or_default();
            if key_col_name.is_empty() {
                continue;
            }
            let key_type = table_cols
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(&key_col_name))
                .map(|c| c.data_type.clone())
                .unwrap_or_else(|| "String".into());
            let label_column = table_cols
                .iter()
                .find(|c| {
                    !c.is_hidden
                        && !c.name.eq_ignore_ascii_case(&key_col_name)
                        && {
                            let cl = c.name.to_lowercase();
                            cl.contains("name")
                                || cl == "title"
                                || cl == "category"
                                || cl == "region"
                                || cl == "country"
                                || cl == "city"
                                || cl == "date"
                        }
                })
                .map(|c| c.name.clone());
            let parent_column = chains
                .iter()
                .find(|ch| {
                    ch.model == m.model_name
                        && ch.table.eq_ignore_ascii_case(&table)
                        && ch.key_column.eq_ignore_ascii_case(&key_col_name)
                })
                .map(|ch| ch.parent_column.clone());
            let cname_slug = slug(&clean_name);
            if cname_slug.is_empty() {
                continue;
            }
            bound_model_tables.insert((m.model_id.to_lowercase(), tl));
            star_groups.entry(cname_slug).or_default().push(StarTableEntry {
                model: m,
                table,
                clean_name,
                key_column: key_col_name,
                key_type,
                label_column,
                parent_column,
            });
            drafted_tables += 1;
        }
    }

    for (cname_slug, entries) in star_groups {
        let display_name = entries[0].clean_name.clone();
        let base_cid = format!("concept.{cname_slug}");
        let singular_slug = cname_slug.strip_suffix('s').unwrap_or(&cname_slug);
        if let Some(&existing_idx) = concept_idx_by_slug
            .get(&cname_slug)
            .or_else(|| (singular_slug.len() >= 3).then(|| concept_idx_by_slug.get(singular_slug)).flatten())
        {
            if !is_steward_preserved(
                &concepts_out[existing_idx].state,
                concepts_out[existing_idx].locked,
                &concepts_out[existing_idx].provenance,
            ) {
                for e in &entries {
                    if !e.table.eq_ignore_ascii_case(&concepts_out[existing_idx].name)
                        && !concepts_out[existing_idx]
                            .synonyms
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case(&e.table))
                    {
                        concepts_out[existing_idx].synonyms.push(e.table.clone());
                    }
                    let already = concepts_out[existing_idx].bindings.iter().any(|b| {
                        b.model_id.eq_ignore_ascii_case(&e.model.model_id)
                            && b.table.eq_ignore_ascii_case(&e.table)
                    });
                    if !already {
                        concepts_out[existing_idx].bindings.push(ConceptBinding {
                            model_id: e.model.model_id.clone(),
                            table: e.table.clone(),
                            key_column: e.key_column.clone(),
                            label_column: e.label_column.clone(),
                            parent_column: e.parent_column.clone(),
                            source_binding: None,
                        });
                    }
                }
                concepts_out[existing_idx].properties =
                    draft_concept_properties(live_models, &concepts_out[existing_idx].bindings);
            }
            continue;
        }
        if let Some(cert) = existing_concepts
            .get(base_cid.as_str())
            .filter(|c| is_steward_preserved(&c.state, c.locked, &c.provenance))
        {
            if used_concept_ids.insert(cert.id.clone()) {
                concepts_out.push((*cert).clone());
            }
            continue;
        }
        let mut cid = base_cid.clone();
        let mut c_seq = 2usize;
        while !used_concept_ids.insert(cid.clone()) {
            cid = format!("{base_cid}_{c_seq}");
            c_seq += 1;
        }
        let prev_c = existing_concepts.get(cid.as_str()).copied();
        let mut bindings: Vec<ConceptBinding> = Vec::new();
        let mut synonyms: Vec<String> = Vec::new();
        for e in &entries {
            if !e.table.eq_ignore_ascii_case(&display_name)
                && !synonyms.iter().any(|s| s.eq_ignore_ascii_case(&e.table))
            {
                synonyms.push(e.table.clone());
            }
            bindings.push(ConceptBinding {
                model_id: e.model.model_id.clone(),
                table: e.table.clone(),
                key_column: e.key_column.clone(),
                label_column: e.label_column.clone(),
                parent_column: e.parent_column.clone(),
                source_binding: None,
            });
        }
        let properties = draft_concept_properties(live_models, &bindings);
        let desc = if bindings.len() == 1 {
            format!(
                "Business entity from the {} semantic model ({} table).",
                entries[0].model.model_name, entries[0].table
            )
        } else {
            format!(
                "Shared {} business entity across {} Semantic Models.",
                display_name,
                bindings.len()
            )
        };
        let idx = concepts_out.len();
        concepts_out.push(OntologyConcept {
            id: cid,
            name: display_name,
            description: prev_c
                .filter(|p| !p.description.trim().is_empty())
                .map(|p| p.description.clone())
                .unwrap_or(desc),
            synonyms,
            namespace: prev_c.and_then(|p| p.namespace.clone()),
            extends: prev_c.and_then(|p| p.extends.clone()),
            keyless: prev_c.map(|p| p.keyless).unwrap_or(false),
            key_type: entries[0].key_type.clone(),
            properties,
            shared_property_refs: prev_c
                .map(|p| p.shared_property_refs.clone())
                .unwrap_or_default(),
            bindings,
            state: "auto".into(),
            locked: false,
            provenance: prov.clone(),
        });
        concept_idx_by_slug.insert(cname_slug, idx);
    }

    // Auto-draft conformed cross-model links for multi-model star-schema concepts whose bindings
    // span >= 2 distinct semantic models (e.g. conformed Date or Account across models).
    // Uses safe_treatas ONLY when key type families match (and key names match or both are dates);
    // falls back to steward_only when key types differ (e.g. DateTime vs Int64 DateKey).
    let key_type_family = |dt: &str| -> &'static str {
        let l = dt.trim().to_lowercase();
        if l.contains("int") || l.contains("whole") {
            "int"
        } else if l.contains("date") || l.contains("time") {
            "date"
        } else if l.contains("string") || l.contains("text") {
            "string"
        } else if l.contains("decimal") || l.contains("double") || l.contains("currency") {
            "num"
        } else {
            "other"
        }
    };
    let lookup_col_type = |model_id: &str, table: &str, col: &str| -> String {
        live_models
            .iter()
            .find(|m| m.model_id.eq_ignore_ascii_case(model_id))
            .and_then(|m| {
                m.columns
                    .iter()
                    .find(|c| c.table.eq_ignore_ascii_case(table) && c.name.eq_ignore_ascii_case(col))
                    .map(|c| c.data_type.clone())
            })
            .unwrap_or_default()
    };
    let lookup_model_name = |model_id: &str| -> String {
        live_models
            .iter()
            .find(|m| m.model_id.eq_ignore_ascii_case(model_id))
            .map(|m| m.model_name.clone())
            .unwrap_or_else(|| model_id.to_string())
    };
    let mut existing_cross_pairs: HashSet<(String, String, String)> = links_out
        .iter()
        .filter(|l| !l.from.model_id.eq_ignore_ascii_case(&l.to.model_id))
        .map(|l| {
            let a = l.from.model_id.to_lowercase();
            let b = l.to.model_id.to_lowercase();
            if a <= b {
                (l.concept_id.to_lowercase(), a, b)
            } else {
                (l.concept_id.to_lowercase(), b, a)
            }
        })
        .collect();
    for c in &concepts_out {
        if c.bindings.len() < 2 {
            continue;
        }
        let anchor = &c.bindings[0];
        let anchor_type = lookup_col_type(&anchor.model_id, &anchor.table, &anchor.key_column);
        let anchor_fam = key_type_family(&anchor_type);
        for other in c.bindings.iter().skip(1) {
            if anchor.model_id.eq_ignore_ascii_case(&other.model_id) {
                continue;
            }
            let (m1, m2) = if anchor.model_id.to_lowercase() <= other.model_id.to_lowercase() {
                (anchor.model_id.to_lowercase(), other.model_id.to_lowercase())
            } else {
                (other.model_id.to_lowercase(), anchor.model_id.to_lowercase())
            };
            if !existing_cross_pairs.insert((c.id.to_lowercase(), m1, m2)) {
                continue;
            }
            let base_lid = format!(
                "link.conformed.{}.{}.{}",
                slug(&c.name),
                slug(&anchor.model_id),
                slug(&other.model_id)
            );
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
                continue;
            }
            let other_type = lookup_col_type(&other.model_id, &other.table, &other.key_column);
            let other_fam = key_type_family(&other_type);
            let same_key_name = anchor.key_column.eq_ignore_ascii_case(&other.key_column);
            let safe_key_match = anchor_fam != "other"
                && anchor_fam == other_fam
                && (same_key_name || anchor_fam == "date");
            let prev_l = existing_links.get(lid.as_str()).copied();
            let desc = format!(
                "Conformed {} entity shared between {} ({}) and {} ({}).",
                c.name,
                lookup_model_name(&anchor.model_id),
                anchor.table,
                lookup_model_name(&other.model_id),
                other.table
            );
            links_out.push(OntologyLink {
                id: lid,
                concept_id: c.id.clone(),
                namespace: prev_l.and_then(|p| p.namespace.clone()),
                predicate: prev_l
                    .and_then(|p| p.predicate.clone())
                    .or_else(|| Some("conforms_to".into())),
                inverse_predicate: prev_l
                    .and_then(|p| p.inverse_predicate.clone())
                    .or_else(|| Some("conforms_to".into())),
                from_concept_id: prev_l.and_then(|p| p.from_concept_id.clone()),
                to_concept_id: prev_l.and_then(|p| p.to_concept_id.clone()),
                scope: Some("cross_model".into()),
                join_table_free: prev_l.map(|p| p.join_table_free).unwrap_or(false),
                description: prev_l
                    .filter(|p| !p.description.trim().is_empty())
                    .map(|p| p.description.clone())
                    .unwrap_or(desc),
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
                cardinality: "1:1".into(),
                join_safety: if safe_key_match {
                    "safe_treatas".into()
                } else {
                    "steward_only".into()
                },
                xref: None,
                grain_rule: None,
                verification: LinkVerification {
                    overlap_pct: 100.0,
                    from_unique_pct: 100.0,
                    to_unique_pct: 100.0,
                    null_key_pct: 0.0,
                    coincidence_passed: safe_key_match,
                    verified_at: now.clone(),
                },
                state: "auto".into(),
                locked: false,
                provenance: prov.clone(),
            });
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
                || is_technical_table(&r.from_table)
                || is_technical_table(&r.to_table)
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
            let fl = r.from_table.to_lowercase();
            let tl = r.to_table.to_lowercase();
            let from_is_dim = (fl.starts_with("dim") || fl.contains("_dim_"))
                && (tl.starts_with("fact") || tl.contains("_fact_"));
            let (inferred_pred, inferred_inv) = if is_bidir {
                ("relates_to", "relates_to")
            } else if from_is_dim {
                ("filters", "filtered_by")
            } else if tl.contains("customer") || tl.contains("client") || tl.contains("account") || tl.contains("buyer") {
                if fl.contains("order") || fl.contains("sale") || fl.contains("invoice") || fl.contains("quote") {
                    ("belongs_to", "places")
                } else {
                    ("belongs_to", "has")
                }
            } else if tl.contains("product") || tl.contains("item") || tl.contains("sku") || tl.contains("material") {
                ("includes", "included_in")
            } else if tl.contains("store") || tl.contains("branch") || tl.contains("shop") || tl.contains("channel") {
                if fl.contains("sale") || fl.contains("order") {
                    ("sold_at", "sells")
                } else {
                    ("located_at", "hosts")
                }
            } else if tl.contains("supplier") || tl.contains("vendor") || tl.contains("partner") {
                ("supplied_by", "supplies")
            } else if tl.contains("date") || tl.contains("calendar") || tl.contains("period") {
                ("recorded_on", "dates")
            } else if tl.contains("employee") || tl.contains("staff") || tl.contains("manager") || tl.contains("rep") {
                ("managed_by", "manages")
            } else if tl.contains("geography") || tl.contains("region") || tl.contains("territory") || tl.contains("country") || tl.contains("city") {
                ("located_in", "contains")
            } else if tl.contains("currency") {
                ("denominated_in", "prices")
            } else if tl.contains("promotion") || tl.contains("campaign") {
                ("promoted_by", "promotes")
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

    // For relationship-free (Direct Lake / flat) models, infer steward-only intra-model key links
    // when 2..=8 drafted concept tables share a typed key column (*_id, *_key, *_code), so entity
    // maps and multi-hop graph paths work immediately without falsely claiming VertiPaq filter safety.
    const MAX_INFERRED_FLAT_LINKS_PER_MODEL: usize = 24;
    let concept_name_by_id: HashMap<String, String> = concepts_out
        .iter()
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect();
    for m in live_models {
        if m.relationships.iter().any(|r| r.is_active) {
            continue;
        }
        let mut by_key: BTreeMap<String, Vec<(String, String, String, String)>> = BTreeMap::new();
        for c in &m.columns {
            if c.is_hidden || c.name.starts_with("RowNumber-") {
                continue;
            }
            let cl = c.name.trim().to_lowercase();
            let is_typed_key = cl.len() >= 4
                && !matches!(cl.as_str(), "id" | "key" | "code" | "type_id")
                && !cl.starts_with("stage_")
                && !cl.starts_with("row_")
                && (cl.ends_with("_id")
                    || cl.ends_with("_key")
                    || cl.ends_with("_code")
                    || (cl.len() >= 5
                        && (cl.ends_with("id") || cl.ends_with("key") || cl.ends_with("code"))));
            if !is_typed_key {
                continue;
            }
            let Some(cid) = find_table_concept(&m.model_id, &c.table, &c.name) else {
                continue;
            };
            let entry = by_key.entry(cl).or_default();
            if !entry.iter().any(|(t, _, _, _)| t.eq_ignore_ascii_case(&c.table)) {
                entry.push((
                    c.table.clone(),
                    c.name.clone(),
                    key_type_family(&c.data_type).to_string(),
                    cid,
                ));
            }
        }
        let mut inferred_count = 0usize;
        let mut seen_concept_pairs: HashSet<(String, String)> = HashSet::new();
        for (key_l, tables) in by_key {
            if inferred_count >= MAX_INFERRED_FLAT_LINKS_PER_MODEL
                || tables.len() < 2
                || tables.len() > 8
            {
                continue;
            }
            let stem = key_l
                .trim_end_matches("_id")
                .trim_end_matches("_key")
                .trim_end_matches("_code")
                .trim_end_matches("id")
                .trim_end_matches("key")
                .trim_end_matches("code")
                .trim_end_matches('_');
            let anchor_idx = tables
                .iter()
                .position(|(_, _, _, cid)| {
                    let cname = concept_name_by_id
                        .get(cid)
                        .map(|s| s.to_lowercase())
                        .unwrap_or_default();
                    !stem.is_empty() && (cname.contains(stem) || stem.contains(cname.trim_end_matches('s')))
                })
                .unwrap_or(0);
            let (anchor_tbl, anchor_col, anchor_fam, anchor_cid) = &tables[anchor_idx];
            for (idx, (from_tbl, from_col, from_fam, from_cid)) in tables.iter().enumerate() {
                if idx == anchor_idx || inferred_count >= MAX_INFERRED_FLAT_LINKS_PER_MODEL {
                    continue;
                }
                if from_cid == anchor_cid || from_fam != anchor_fam {
                    continue;
                }
                let pair_key = if from_cid <= anchor_cid {
                    (from_cid.clone(), anchor_cid.clone())
                } else {
                    (anchor_cid.clone(), from_cid.clone())
                };
                if !seen_concept_pairs.insert(pair_key) {
                    continue;
                }
                let edge_key = (
                    m.model_id.to_lowercase(),
                    from_tbl.to_lowercase(),
                    from_col.to_lowercase(),
                    anchor_tbl.to_lowercase(),
                    anchor_col.to_lowercase(),
                );
                if !seen_intra_edges.insert(edge_key.clone()) {
                    continue;
                }
                let base_lid = format!(
                    "link.inferred.{}.{}.{}",
                    slug(&m.model_id),
                    slug(from_tbl),
                    slug(anchor_tbl)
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
                let to_name_l = concept_name_by_id
                    .get(anchor_cid)
                    .map(|s| s.to_lowercase())
                    .unwrap_or_else(|| anchor_tbl.to_lowercase());
                let (pred, inv) = if to_name_l.contains("employee") || to_name_l.contains("people") {
                    ("belongs_to", "has")
                } else if to_name_l.contains("branch") || to_name_l.contains("store") || to_name_l.contains("division") {
                    ("located_at", "hosts")
                } else if to_name_l.contains("broker") || to_name_l.contains("customer") || to_name_l.contains("account") || to_name_l.contains("entit") {
                    ("belongs_to", "has")
                } else {
                    ("relates_to", "relates_to")
                };
                let desc = format!(
                    "Inferred shared-key link on {} between {} and {} (no active VertiPaq relationship; steward review recommended).",
                    from_col,
                    concept_name_by_id.get(from_cid).map(String::as_str).unwrap_or(from_tbl),
                    concept_name_by_id.get(anchor_cid).map(String::as_str).unwrap_or(anchor_tbl)
                );
                links_out.push(OntologyLink {
                    id: lid,
                    concept_id: from_cid.clone(),
                    namespace: prev_l.and_then(|p| p.namespace.clone()),
                    predicate: prev_l
                        .and_then(|p| p.predicate.clone())
                        .or_else(|| Some(pred.to_string())),
                    inverse_predicate: prev_l
                        .and_then(|p| p.inverse_predicate.clone())
                        .or_else(|| Some(inv.to_string())),
                    from_concept_id: prev_l
                        .and_then(|p| p.from_concept_id.clone())
                        .or_else(|| Some(from_cid.clone())),
                    to_concept_id: prev_l
                        .and_then(|p| p.to_concept_id.clone())
                        .or_else(|| Some(anchor_cid.clone())),
                    scope: Some("intra_model".into()),
                    join_table_free: true,
                    description: prev_l
                        .filter(|p| !p.description.trim().is_empty())
                        .map(|p| p.description.clone())
                        .unwrap_or(desc),
                    from: ColumnRef {
                        model_id: m.model_id.clone(),
                        table: from_tbl.clone(),
                        column: from_col.clone(),
                    },
                    to: ColumnRef {
                        model_id: m.model_id.clone(),
                        table: anchor_tbl.clone(),
                        column: anchor_col.clone(),
                    },
                    cardinality: "N:1".into(),
                    join_safety: "steward_only".into(),
                    xref: None,
                    grain_rule: None,
                    verification: LinkVerification {
                        overlap_pct: 0.0,
                        from_unique_pct: 0.0,
                        to_unique_pct: 0.0,
                        null_key_pct: 0.0,
                        coincidence_passed: false,
                        verified_at: now.clone(),
                    },
                    state: "auto".into(),
                    locked: false,
                    provenance: prov.clone(),
                });
                inferred_count += 1;
            }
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

/// Resolve a requested measure name, namespace-qualified name (`finance:Net Revenue`),
/// metric ID, or synonym scoped strictly to `model_id`.
/// Succeeds even when the same name/synonym exists on another model, as long as it resolves
/// unambiguously on `model_id` (preferring `certified` over `auto`).
pub fn resolve_measure_on_model(
    ont: &VirtualOntology,
    model_id: &str,
    requested: &str,
) -> Option<String> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (ns_filter, needle) = split_namespace_term(ont, trimmed);
    if needle.is_empty() {
        return None;
    }
    let mut hits: Vec<(u8, String)> = Vec::new();
    for m in &ont.metrics {
        let model_ids: Vec<&str> = m.bindings.iter().map(|b| b.model_id.as_str()).collect();
        if let Some(ref nsf) = ns_filter {
            if !item_matches_namespace_filter(ont, m.namespace.as_deref(), &model_ids, nsf) {
                continue;
            }
        }
        let matching_binding = m
            .bindings
            .iter()
            .find(|b| b.model_id.eq_ignore_ascii_case(model_id));
        let Some(binding) = matching_binding else {
            continue;
        };
        let matched = m.id.eq_ignore_ascii_case(&needle)
            || m.name.eq_ignore_ascii_case(&needle)
            || binding.measure.eq_ignore_ascii_case(&needle)
            || m.synonyms.iter().any(|s| s.eq_ignore_ascii_case(&needle));
        if matched {
            let rank = match m.state.as_str() {
                "certified" => 0u8,
                "auto" => 1u8,
                _ => 2u8,
            };
            if !hits.iter().any(|(_, mea)| mea.eq_ignore_ascii_case(&binding.measure)) {
                hits.push((rank, binding.measure.clone()));
            }
        }
    }
    if hits.is_empty() {
        return None;
    }
    hits.sort_by_key(|(r, _)| *r);
    let best_rank = hits[0].0;
    let top: Vec<&str> = hits
        .iter()
        .filter(|(r, _)| *r == best_rank)
        .map(|(_, mea)| mea.as_str())
        .collect();
    if top.len() == 1 {
        Some(top[0].to_string())
    } else {
        None
    }
}

/// Resolve an ontology concept-as-table (`Account[Segment]`, `Enterprise Customer[Tier]`)
/// or bare concept/property name (`Account`, `Tier`) into an exact `(table, column)` pair
/// bound to `model_id` (including inherited `extends` bindings and properties).
/// Returns:
/// - `Ok(Some((table, column)))` on unambiguous ontology match
/// - `Ok(None)` when no ontology concept/property matched
/// - `Err(msg)` when multiple distinct `(table, column)` bindings match ambiguously
pub fn resolve_concept_column_on_model(
    ont: &VirtualOntology,
    model_id: &str,
    concept_ref: Option<&str>,
    column_ref: &str,
) -> Result<Option<(String, String)>, String> {
    let col_t = column_ref.trim();
    if col_t.is_empty() {
        return Ok(None);
    }

    let concept_binding_on_model = |c: &OntologyConcept| -> Option<ConceptBinding> {
        if let Some(b) = c
            .bindings
            .iter()
            .find(|b| b.model_id.eq_ignore_ascii_case(model_id))
        {
            return Some(b.clone());
        }
        for anc in concept_ancestors(ont, c) {
            if let Some(b) = anc
                .bindings
                .iter()
                .find(|b| b.model_id.eq_ignore_ascii_case(model_id))
            {
                return Some(b.clone());
            }
        }
        None
    };

    let concept_matches_ref = |c: &OntologyConcept, raw_ref: &str| -> bool {
        let (ns_filter, needle) = split_namespace_term(ont, raw_ref);
        if needle.is_empty() {
            return false;
        }
        if let Some(ref nsf) = ns_filter {
            let mut mids: Vec<&str> = c.bindings.iter().map(|b| b.model_id.as_str()).collect();
            if mids.is_empty() {
                mids.push(model_id);
            }
            if !item_matches_namespace_filter(ont, c.namespace.as_deref(), &mids, nsf) {
                return false;
            }
        }
        c.id.eq_ignore_ascii_case(&needle)
            || c.name.eq_ignore_ascii_case(&needle)
            || c.synonyms.iter().any(|s| s.eq_ignore_ascii_case(&needle))
    };

    let push_unique = |out: &mut Vec<(String, String)>, t: String, c: String| {
        if !t.is_empty()
            && !c.is_empty()
            && !out
                .iter()
                .any(|(et, ec)| et.eq_ignore_ascii_case(&t) && ec.eq_ignore_ascii_case(&c))
        {
            out.push((t, c));
        }
    };

    if let Some(cref) = concept_ref.map(str::trim).filter(|s| !s.is_empty()) {
        let mut prop_hits: Vec<(String, String)> = Vec::new();
        let mut table_hits: Vec<(String, String)> = Vec::new();
        for c in &ont.concepts {
            if !concept_matches_ref(c, cref) {
                continue;
            }
            for ep in effective_concept_properties(ont, c) {
                let prop_match = ep.name.eq_ignore_ascii_case(col_t)
                    || ep.synonyms.iter().any(|s| s.eq_ignore_ascii_case(col_t));
                if prop_match {
                    for pb in ep
                        .bindings
                        .iter()
                        .filter(|b| b.model_id.eq_ignore_ascii_case(model_id))
                    {
                        push_unique(&mut prop_hits, pb.table.clone(), pb.column.clone());
                    }
                }
            }
            if let Some(cb) = concept_binding_on_model(c) {
                push_unique(&mut table_hits, cb.table, col_t.to_string());
            }
        }
        let chosen = if !prop_hits.is_empty() {
            prop_hits
        } else {
            table_hits
        };
        if chosen.len() == 1 {
            return Ok(Some(chosen.into_iter().next().unwrap()));
        }
        if chosen.len() > 1 {
            let opts: Vec<String> = chosen.iter().map(|(t, c)| format!("{t}[{c}]")).collect();
            return Err(format!(
                "Ontology column '{cref}[{col_t}]' is ambiguous on this model: specify one of {}.",
                opts.join(", ")
            ));
        }
        return Ok(None);
    }

    // Bare term: 1) Check unambiguous steward/effective property (or synonym) bound to model_id
    let mut prop_hits: Vec<(String, String)> = Vec::new();
    for c in &ont.concepts {
        for ep in effective_concept_properties(ont, c) {
            let prop_match = ep.name.eq_ignore_ascii_case(col_t)
                || ep.synonyms.iter().any(|s| s.eq_ignore_ascii_case(col_t));
            if prop_match {
                for pb in ep
                    .bindings
                    .iter()
                    .filter(|b| b.model_id.eq_ignore_ascii_case(model_id))
                {
                    push_unique(&mut prop_hits, pb.table.clone(), pb.column.clone());
                }
            }
        }
    }
    if prop_hits.len() == 1 {
        return Ok(Some(prop_hits.into_iter().next().unwrap()));
    }
    if prop_hits.len() > 1 {
        let opts: Vec<String> = prop_hits.iter().map(|(t, c)| format!("{t}[{c}]")).collect();
        return Err(format!(
            "Ontology property '{col_t}' is ambiguous on this model: specify one of {}.",
            opts.join(", ")
        ));
    }

    // 2) Check unambiguous ontology concept bound to model_id -> default label_column or key_column
    let mut concept_hits: Vec<(String, String)> = Vec::new();
    for c in &ont.concepts {
        if !concept_matches_ref(c, col_t) {
            continue;
        }
        if let Some(cb) = concept_binding_on_model(c) {
            let target_col = cb
                .label_column
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(cb.key_column.as_str())
                .trim()
                .to_string();
            push_unique(&mut concept_hits, cb.table, target_col);
        }
    }
    if concept_hits.len() == 1 {
        return Ok(Some(concept_hits.into_iter().next().unwrap()));
    }
    if concept_hits.len() > 1 {
        let opts: Vec<String> = concept_hits
            .iter()
            .map(|(t, c)| format!("{t}[{c}]"))
            .collect();
        return Err(format!(
            "Ontology concept '{col_t}' is ambiguous on this model: specify one of {}.",
            opts.join(", ")
        ));
    }
    Ok(None)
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
                    || om.description != nm.description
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
                    || oc.description != nc.description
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

// ============================================================================
// W3C RDF / Turtle (.ttl) & OWL RDF/XML (.owl) Export + Import (v1.8.0)
// Pure Rust stdlib implementation (zero external RDF/XML crate dependencies).
// ============================================================================

const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const RDFS_NS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const OWL_NS: &str = "http://www.w3.org/2002/07/owl#";
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema#";
const SKOS_NS: &str = "http://www.w3.org/2004/02/skos/core#";
const OFO_NS: &str = "https://open-fabric-ontology.org/ns#";
const SWRL_NS: &str = "http://www.w3.org/2003/11/swrl#";

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_CLASS: &str = "http://www.w3.org/2000/01/rdf-schema#Class";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_VERSION_INFO: &str = "http://www.w3.org/2002/07/owl#versionInfo";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_THING: &str = "http://www.w3.org/2002/07/owl#Thing";
const OWL_DATATYPE_PROP: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const OWL_OBJECT_PROP: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_INVERSE_OF: &str = "http://www.w3.org/2002/07/owl#inverseOf";
const SKOS_ALT_LABEL: &str = "http://www.w3.org/2004/02/skos/core#altLabel";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCounts {
    pub namespaces: usize,
    pub shared_properties: usize,
    pub concepts: usize,
    pub properties: usize,
    pub links: usize,
    pub metrics: usize,
    pub rules: usize,
    pub unsupported_axioms: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub format: String,
    pub preserved: Vec<String>,
    pub adjusted: Vec<String>,
    pub unsupported: Vec<String>,
    pub counts: ImportCounts,
}

fn rdf_local_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "item".to_string()
    } else if !trimmed.as_bytes()[0].is_ascii_alphabetic() && trimmed.as_bytes()[0] != b'_' {
        format!("n_{trimmed}")
    } else {
        trimmed
    }
}

fn rdf_xsd_local(data_type: &str) -> &'static str {
    match data_type.trim().to_lowercase().as_str() {
        "int64" | "int32" | "int" | "integer" | "long" | "short" => "integer",
        "double" | "decimal" | "float" | "currency" | "number" => "decimal",
        "datetime" | "date" | "timestamp" => "dateTime",
        "boolean" | "bool" => "boolean",
        _ => "string",
    }
}

fn rdf_data_type_from_xsd(iri: &str) -> (String, Option<String>) {
    let local = iri_local_name(iri);
    match local.to_lowercase().as_str() {
        "string" | "normalizedstring" | "token" | "anyuri" | "literal" | "language" => {
            ("String".to_string(), None)
        }
        "integer" | "int" | "long" | "short" | "byte" | "nonnegativeinteger"
        | "positiveinteger" | "unsignedint" | "unsignedlong" => ("Int64".to_string(), None),
        "decimal" => ("Decimal".to_string(), None),
        "double" | "float" => ("Double".to_string(), None),
        "datetime" | "date" | "datetimestamp" => ("DateTime".to_string(), None),
        "boolean" => ("Boolean".to_string(), None),
        _ => ("String".to_string(), Some(local)),
    }
}

fn turtle_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel_end) = s[i..].find(';') {
                let ent = &s[i + 1..i + rel_end];
                let decoded = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => ent[1..]
                        .parse::<u32>()
                        .ok()
                        .and_then(char::from_u32),
                    _ => None,
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += rel_end + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn iri_local_name(iri: &str) -> String {
    let trimmed = iri.trim();
    let split_pos = trimmed
        .rfind('#')
        .or_else(|| trimmed.rfind('/'))
        .or_else(|| trimmed.rfind(':'));
    match split_pos {
        Some(pos) if pos + 1 < trimmed.len() => trimmed[pos + 1..].to_string(),
        _ => trimmed.to_string(),
    }
}

fn build_export_ns_prefixes(ont: &VirtualOntology) -> Vec<(String, String, String)> {
    // Returns Vec<(ns.id, prefix, ns_iri)>
    let mut reserved: HashSet<String> = [
        "rdf", "rdfs", "owl", "xsd", "skos", "ofo", "xml", "xmlns", "swrl",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let mut out = Vec::with_capacity(ont.namespaces.len());
    for ns in &ont.namespaces {
        let raw_base = ns.id.strip_prefix("ns.").unwrap_or(&ns.id);
        let mut pfx = slug(raw_base);
        if pfx.is_empty()
            || !pfx.as_bytes()[0].is_ascii_alphabetic()
            || reserved.contains(&pfx)
        {
            pfx = format!("ns_{pfx}");
        }
        let mut candidate = pfx.clone();
        let mut seq = 2usize;
        while !reserved.insert(candidate.clone()) {
            candidate = format!("{pfx}_{seq}");
            seq += 1;
        }
        let iri = format!("https://open-fabric-ontology.org/ns/{candidate}#");
        out.push((ns.id.clone(), candidate, iri));
    }
    out
}

fn resolve_export_ref(
    id: &str,
    ns_opt: Option<&str>,
    ns_lookup: &HashMap<&str, (&str, &str)>,
) -> (String, String) {
    let local = rdf_local_name(id);
    if let Some(ns_id) = ns_opt {
        if let Some(&(pfx, uri)) = ns_lookup.get(ns_id) {
            return (format!("{pfx}:{local}"), format!("{uri}{local}"));
        }
    }
    (format!("ofo:{local}"), format!("{OFO_NS}{local}"))
}

/// Stateless one-way export to standard W3C RDF / Turtle (`.ttl`) with declared ontology namespaces,
/// `owl:Class` + `rdfs:subClassOf` inheritance, `owl:DatatypeProperty` shared & concept properties,
/// `owl:ObjectProperty` semantic relationships (`owl:inverseOf`), `ofo:Metric`, and `ofo:BusinessRule`.
pub fn export_turtle(ont: &VirtualOntology) -> String {
    let mut t = String::with_capacity(4096);
    let ns_entries = build_export_ns_prefixes(ont);
    let ns_lookup: HashMap<&str, (&str, &str)> = ns_entries
        .iter()
        .map(|(id, pfx, iri)| (id.as_str(), (pfx.as_str(), iri.as_str())))
        .collect();

    t.push_str(&format!("@prefix rdf: <{RDF_NS}> .\n"));
    t.push_str(&format!("@prefix rdfs: <{RDFS_NS}> .\n"));
    t.push_str(&format!("@prefix owl: <{OWL_NS}> .\n"));
    t.push_str(&format!("@prefix xsd: <{XSD_NS}> .\n"));
    t.push_str(&format!("@prefix skos: <{SKOS_NS}> .\n"));
    t.push_str(&format!("@prefix ofo: <{OFO_NS}> .\n"));
    for (_, pfx, iri) in &ns_entries {
        t.push_str(&format!("@prefix {pfx}: <{iri}> .\n"));
    }
    t.push('\n');

    // owl:Ontology header
    t.push_str("<https://open-fabric-ontology.org/ontology> a owl:Ontology ;\n");
    t.push_str(&format!("    owl:versionInfo {} ;\n", turtle_str(&ont.version)));
    t.push_str(&format!(
        "    ofo:schemaVersion {} ;\n",
        turtle_str(&ont.schema_version)
    ));
    if let Some(sha) = &ont.sha256 {
        t.push_str(&format!("    ofo:sha256 {} ;\n", turtle_str(sha)));
    }
    t.push_str(&format!(
        "    ofo:generatedAt {} .\n\n",
        turtle_str(&ont.generated_at)
    ));

    // Namespaces metadata
    for ns in &ont.namespaces {
        let local = rdf_local_name(&ns.id);
        let mut stmts = vec![
            format!("ofo:id {}", turtle_str(&ns.id)),
            format!("rdfs:label {}", turtle_str(&ns.name)),
            format!("ofo:state {}", turtle_str(&ns.state)),
        ];
        if !ns.description.is_empty() {
            stmts.push(format!("rdfs:comment {}", turtle_str(&ns.description)));
        }
        if let Some(team) = &ns.owner_team {
            stmts.push(format!("ofo:ownerTeam {}", turtle_str(team)));
        }
        if let Some(&(pfx, _)) = ns_lookup.get(ns.id.as_str()) {
            stmts.push(format!("ofo:prefix {}", turtle_str(pfx)));
        }
        t.push_str(&format!("ofo:{local} a ofo:Namespace ;\n"));
        write_ttl_stmts(&mut t, &stmts);
    }

    // Semantic Models metadata (preserves model refs on round-trip)
    for m in &ont.models {
        let (curie, _) = resolve_export_ref(&format!("model.{}", m.model_id), m.namespace.as_deref(), &ns_lookup);
        let mut stmts = vec![
            format!("ofo:modelId {}", turtle_str(&m.model_id)),
            format!("ofo:workspaceId {}", turtle_str(&m.workspace_id)),
            format!("ofo:workspaceName {}", turtle_str(&m.workspace_name)),
            format!("rdfs:label {}", turtle_str(&m.name)),
            format!("ofo:status {}", turtle_str(&m.status)),
            format!("ofo:schemaHash {}", turtle_str(&m.schema_hash)),
            format!("ofo:refreshGen {}", turtle_str(&m.refresh_gen)),
        ];
        if !m.domain.is_empty() {
            stmts.push(format!("ofo:domain {}", turtle_str(&m.domain)));
        }
        if let Some(ns) = &m.namespace {
            stmts.push(format!("ofo:namespace {}", turtle_str(ns)));
        }
        t.push_str(&format!("{curie} a ofo:SemanticModel ;\n"));
        write_ttl_stmts(&mut t, &stmts);
    }

    // Precompute concept CURIE map for inheritance, domains, and ranges
    let concept_curies: HashMap<&str, String> = ont
        .concepts
        .iter()
        .map(|c| {
            let (curie, _) = resolve_export_ref(&c.id, c.namespace.as_deref(), &ns_lookup);
            (c.id.as_str(), curie)
        })
        .collect();
    let sp_curies: HashMap<&str, String> = ont
        .shared_properties
        .iter()
        .map(|sp| {
            let local = rdf_local_name(&sp.id);
            (sp.id.as_str(), format!("ofo:{local}"))
        })
        .collect();

    // Shared properties (owl:DatatypeProperty)
    for sp in &ont.shared_properties {
        let curie = &sp_curies[sp.id.as_str()];
        let xsd = rdf_xsd_local(&sp.data_type);
        let mut stmts = vec![
            format!("ofo:id {}", turtle_str(&sp.id)),
            format!("rdfs:label {}", turtle_str(&sp.name)),
            format!("rdfs:range xsd:{xsd}"),
            format!("ofo:dataType {}", turtle_str(&sp.data_type)),
            format!("ofo:state {}", turtle_str(&sp.state)),
        ];
        if !sp.description.is_empty() {
            stmts.push(format!("rdfs:comment {}", turtle_str(&sp.description)));
        }
        for syn in &sp.synonyms {
            stmts.push(format!("skos:altLabel {}", turtle_str(syn)));
        }
        if let Some(unit) = &sp.unit {
            stmts.push(format!("ofo:unit {}", turtle_str(unit)));
        }
        t.push_str(&format!("{curie} a owl:DatatypeProperty, ofo:SharedProperty ;\n"));
        write_ttl_stmts(&mut t, &stmts);
    }

    // Concepts (owl:Class) + concept-level properties (owl:DatatypeProperty)
    for c in &ont.concepts {
        let curie = &concept_curies[c.id.as_str()];
        let mut stmts = vec![
            format!("ofo:id {}", turtle_str(&c.id)),
            format!("rdfs:label {}", turtle_str(&c.name)),
            format!("ofo:state {}", turtle_str(&c.state)),
        ];
        if !c.description.is_empty() {
            stmts.push(format!("rdfs:comment {}", turtle_str(&c.description)));
        }
        for syn in &c.synonyms {
            stmts.push(format!("skos:altLabel {}", turtle_str(syn)));
        }
        if let Some(parent_id) = &c.extends {
            if let Some(parent_curie) = concept_curies.get(parent_id.as_str()) {
                stmts.push(format!("rdfs:subClassOf {parent_curie}"));
            }
        }
        if c.keyless {
            stmts.push("ofo:keyless true".to_string());
        }
        if !c.key_type.is_empty() {
            stmts.push(format!("ofo:keyType {}", turtle_str(&c.key_type)));
        }
        if let Some(ns) = &c.namespace {
            stmts.push(format!("ofo:namespace {}", turtle_str(ns)));
        }
        for sp_ref in &c.shared_property_refs {
            if let Some(sp_c) = sp_curies.get(sp_ref.as_str()) {
                stmts.push(format!("ofo:sharedProperty {sp_c}"));
            }
        }
        t.push_str(&format!("{curie} a owl:Class ;\n"));
        write_ttl_stmts(&mut t, &stmts);

        for (pi, p) in c.properties.iter().enumerate() {
            let prop_local = rdf_local_name(&format!("prop_{}_{}_{}", c.id, p.name, pi));
            let xsd = rdf_xsd_local(&p.data_type);
            let mut p_stmts = vec![
                format!("rdfs:label {}", turtle_str(&p.name)),
                format!("rdfs:domain {curie}"),
                format!("rdfs:range xsd:{xsd}"),
                format!("ofo:dataType {}", turtle_str(&p.data_type)),
            ];
            if !p.description.is_empty() {
                p_stmts.push(format!("rdfs:comment {}", turtle_str(&p.description)));
            }
            for syn in &p.synonyms {
                p_stmts.push(format!("skos:altLabel {}", turtle_str(syn)));
            }
            if let Some(sp_id) = &p.shared_property_id {
                if let Some(sp_c) = sp_curies.get(sp_id.as_str()) {
                    p_stmts.push(format!("ofo:sharedProperty {sp_c}"));
                }
            }
            t.push_str(&format!(
                "ofo:{prop_local} a owl:DatatypeProperty, ofo:ConceptProperty ;\n"
            ));
            write_ttl_stmts(&mut t, &p_stmts);
        }
    }

    // Links (owl:ObjectProperty)
    for l in &ont.links {
        let (curie, _) = resolve_export_ref(&l.id, l.namespace.as_deref(), &ns_lookup);
        let label = l.predicate.as_deref().unwrap_or(&l.id);
        let mut stmts = vec![
            format!("ofo:id {}", turtle_str(&l.id)),
            format!("ofo:conceptId {}", turtle_str(&l.concept_id)),
            format!("rdfs:label {}", turtle_str(label)),
        ];
        if !l.description.is_empty() {
            stmts.push(format!("rdfs:comment {}", turtle_str(&l.description)));
        }
        let dom_id = l.from_concept_id.as_deref().unwrap_or(&l.concept_id);
        if let Some(dom_c) = concept_curies.get(dom_id) {
            stmts.push(format!("rdfs:domain {dom_c}"));
        }
        if let Some(rng_id) = l.to_concept_id.as_deref() {
            if let Some(rng_c) = concept_curies.get(rng_id) {
                stmts.push(format!("rdfs:range {rng_c}"));
            }
        }
        if let Some(pred) = &l.predicate {
            stmts.push(format!("ofo:predicate {}", turtle_str(pred)));
        }
        if let Some(inv) = &l.inverse_predicate {
            let inv_local = rdf_local_name(&format!("inv_{}_{}", l.id, inv));
            stmts.push(format!("owl:inverseOf ofo:{inv_local}"));
            stmts.push(format!("ofo:inversePredicate {}", turtle_str(inv)));
        }
        if let Some(ns) = &l.namespace {
            stmts.push(format!("ofo:namespace {}", turtle_str(ns)));
        }
        if let Some(sc) = &l.scope {
            stmts.push(format!("ofo:scope {}", turtle_str(sc)));
        }
        if l.join_table_free {
            stmts.push("ofo:joinTableFree true".to_string());
        }
        stmts.push(format!("ofo:cardinality {}", turtle_str(&l.cardinality)));
        stmts.push(format!("ofo:joinSafety {}", turtle_str(&l.join_safety)));
        stmts.push(format!("ofo:fromModel {}", turtle_str(&l.from.model_id)));
        stmts.push(format!("ofo:fromTable {}", turtle_str(&l.from.table)));
        stmts.push(format!("ofo:fromColumn {}", turtle_str(&l.from.column)));
        stmts.push(format!("ofo:toModel {}", turtle_str(&l.to.model_id)));
        stmts.push(format!("ofo:toTable {}", turtle_str(&l.to.table)));
        stmts.push(format!("ofo:toColumn {}", turtle_str(&l.to.column)));
        stmts.push(format!("ofo:state {}", turtle_str(&l.state)));
        t.push_str(&format!("{curie} a owl:ObjectProperty ;\n"));
        write_ttl_stmts(&mut t, &stmts);
    }

    // Metrics (ofo:Metric)
    for m in &ont.metrics {
        let (curie, _) = resolve_export_ref(&m.id, m.namespace.as_deref(), &ns_lookup);
        let mut stmts = vec![
            format!("ofo:id {}", turtle_str(&m.id)),
            format!("rdfs:label {}", turtle_str(&m.name)),
            format!("ofo:additivity {}", turtle_str(&m.safety.additivity)),
            format!("ofo:state {}", turtle_str(&m.state)),
        ];
        if !m.description.is_empty() {
            stmts.push(format!("rdfs:comment {}", turtle_str(&m.description)));
        }
        for syn in &m.synonyms {
            stmts.push(format!("skos:altLabel {}", turtle_str(syn)));
        }
        if let Some(ns) = &m.namespace {
            stmts.push(format!("ofo:namespace {}", turtle_str(ns)));
        }
        if let Some(unit) = &m.unit {
            stmts.push(format!("ofo:unit {}", turtle_str(unit)));
        }
        if let Some(pol) = &m.polarity {
            stmts.push(format!("ofo:polarity {}", turtle_str(pol)));
        }
        if let Some(owner) = &m.owner_model_id {
            stmts.push(format!("ofo:ownerModel {}", turtle_str(owner)));
        }
        t.push_str(&format!("{curie} a ofo:Metric ;\n"));
        write_ttl_stmts(&mut t, &stmts);
    }

    // Business Rules (ofo:BusinessRule)
    for r in &ont.rules {
        let (curie, _) = resolve_export_ref(&r.id, r.namespace.as_deref(), &ns_lookup);
        let mut stmts = vec![
            format!("ofo:id {}", turtle_str(&r.id)),
            format!("rdfs:label {}", turtle_str(&r.name)),
            format!("ofo:statement {}", turtle_str(&r.statement)),
            format!("ofo:scope {}", turtle_str(&r.scope)),
            format!("ofo:severity {}", turtle_str(&r.severity)),
            format!("ofo:state {}", turtle_str(&r.state)),
        ];
        if let Some(ns) = &r.namespace {
            stmts.push(format!("ofo:namespace {}", turtle_str(ns)));
        }
        for target in &r.targets {
            stmts.push(format!("ofo:target {}", turtle_str(target)));
        }
        for tag in &r.tags {
            stmts.push(format!("ofo:tag {}", turtle_str(tag)));
        }
        t.push_str(&format!("{curie} a ofo:BusinessRule ;\n"));
        write_ttl_stmts(&mut t, &stmts);
    }

    t
}

fn write_ttl_stmts(out: &mut String, stmts: &[String]) {
    for (idx, s) in stmts.iter().enumerate() {
        let sep = if idx + 1 == stmts.len() { " ." } else { " ;" };
        out.push_str(&format!("    {s}{sep}\n"));
    }
    out.push('\n');
}

/// Stateless one-way export to well-formed W3C RDF/XML OWL (`.owl`) with full XML escaping,
/// covering namespaces, semantic models, `owl:Class` + `rdfs:subClassOf`, `owl:DatatypeProperty`,
/// `owl:ObjectProperty` (`owl:inverseOf`), `ofo:Metric`, and `ofo:BusinessRule`.
pub fn export_owl_xml(ont: &VirtualOntology) -> String {
    let mut x = String::with_capacity(4096);
    let ns_entries = build_export_ns_prefixes(ont);
    let ns_lookup: HashMap<&str, (&str, &str)> = ns_entries
        .iter()
        .map(|(id, pfx, iri)| (id.as_str(), (pfx.as_str(), iri.as_str())))
        .collect();

    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<rdf:RDF\n");
    x.push_str(&format!("    xmlns:rdf=\"{RDF_NS}\"\n"));
    x.push_str(&format!("    xmlns:rdfs=\"{RDFS_NS}\"\n"));
    x.push_str(&format!("    xmlns:owl=\"{OWL_NS}\"\n"));
    x.push_str(&format!("    xmlns:xsd=\"{XSD_NS}\"\n"));
    x.push_str(&format!("    xmlns:skos=\"{SKOS_NS}\"\n"));
    x.push_str(&format!("    xmlns:ofo=\"{OFO_NS}\""));
    for (_, pfx, iri) in &ns_entries {
        x.push_str(&format!("\n    xmlns:{pfx}=\"{}\"", xml_escape(iri)));
    }
    x.push_str(">\n");

    // owl:Ontology header
    x.push_str("  <owl:Ontology rdf:about=\"https://open-fabric-ontology.org/ontology\">\n");
    x.push_str(&format!(
        "    <owl:versionInfo>{}</owl:versionInfo>\n",
        xml_escape(&ont.version)
    ));
    x.push_str(&format!(
        "    <ofo:schemaVersion>{}</ofo:schemaVersion>\n",
        xml_escape(&ont.schema_version)
    ));
    x.push_str(&format!(
        "    <ofo:generatedAt>{}</ofo:generatedAt>\n",
        xml_escape(&ont.generated_at)
    ));
    if let Some(sha) = &ont.sha256 {
        x.push_str(&format!("    <ofo:sha256>{}</ofo:sha256>\n", xml_escape(sha)));
    }
    x.push_str("  </owl:Ontology>\n");

    // Namespaces
    for ns in &ont.namespaces {
        let iri = format!("{OFO_NS}{}", rdf_local_name(&ns.id));
        x.push_str(&format!("  <ofo:Namespace rdf:about=\"{}\">\n", xml_escape(&iri)));
        x.push_str(&format!("    <ofo:id>{}</ofo:id>\n", xml_escape(&ns.id)));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&ns.name)));
        x.push_str(&format!("    <ofo:state>{}</ofo:state>\n", xml_escape(&ns.state)));
        if !ns.description.is_empty() {
            x.push_str(&format!(
                "    <rdfs:comment>{}</rdfs:comment>\n",
                xml_escape(&ns.description)
            ));
        }
        if let Some(team) = &ns.owner_team {
            x.push_str(&format!("    <ofo:ownerTeam>{}</ofo:ownerTeam>\n", xml_escape(team)));
        }
        if let Some(&(pfx, _)) = ns_lookup.get(ns.id.as_str()) {
            x.push_str(&format!("    <ofo:prefix>{}</ofo:prefix>\n", xml_escape(pfx)));
        }
        x.push_str("  </ofo:Namespace>\n");
    }

    // Semantic Models
    for m in &ont.models {
        let (_, iri) = resolve_export_ref(&format!("model.{}", m.model_id), m.namespace.as_deref(), &ns_lookup);
        x.push_str(&format!(
            "  <ofo:SemanticModel rdf:about=\"{}\">\n",
            xml_escape(&iri)
        ));
        x.push_str(&format!("    <ofo:modelId>{}</ofo:modelId>\n", xml_escape(&m.model_id)));
        x.push_str(&format!(
            "    <ofo:workspaceId>{}</ofo:workspaceId>\n",
            xml_escape(&m.workspace_id)
        ));
        x.push_str(&format!(
            "    <ofo:workspaceName>{}</ofo:workspaceName>\n",
            xml_escape(&m.workspace_name)
        ));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&m.name)));
        x.push_str(&format!("    <ofo:status>{}</ofo:status>\n", xml_escape(&m.status)));
        x.push_str(&format!(
            "    <ofo:schemaHash>{}</ofo:schemaHash>\n",
            xml_escape(&m.schema_hash)
        ));
        x.push_str(&format!(
            "    <ofo:refreshGen>{}</ofo:refreshGen>\n",
            xml_escape(&m.refresh_gen)
        ));
        if !m.domain.is_empty() {
            x.push_str(&format!("    <ofo:domain>{}</ofo:domain>\n", xml_escape(&m.domain)));
        }
        if let Some(ns) = &m.namespace {
            x.push_str(&format!("    <ofo:namespace>{}</ofo:namespace>\n", xml_escape(ns)));
        }
        x.push_str("  </ofo:SemanticModel>\n");
    }

    let concept_iris: HashMap<&str, String> = ont
        .concepts
        .iter()
        .map(|c| {
            let (_, iri) = resolve_export_ref(&c.id, c.namespace.as_deref(), &ns_lookup);
            (c.id.as_str(), iri)
        })
        .collect();
    let sp_iris: HashMap<&str, String> = ont
        .shared_properties
        .iter()
        .map(|sp| (sp.id.as_str(), format!("{OFO_NS}{}", rdf_local_name(&sp.id))))
        .collect();

    // Shared properties
    for sp in &ont.shared_properties {
        let iri = &sp_iris[sp.id.as_str()];
        let xsd_iri = format!("{XSD_NS}{}", rdf_xsd_local(&sp.data_type));
        x.push_str(&format!(
            "  <owl:DatatypeProperty rdf:about=\"{}\">\n",
            xml_escape(iri)
        ));
        x.push_str(&format!(
            "    <rdf:type rdf:resource=\"{OFO_NS}SharedProperty\"/>\n"
        ));
        x.push_str(&format!("    <ofo:id>{}</ofo:id>\n", xml_escape(&sp.id)));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&sp.name)));
        x.push_str(&format!("    <rdfs:range rdf:resource=\"{xsd_iri}\"/>\n"));
        x.push_str(&format!(
            "    <ofo:dataType>{}</ofo:dataType>\n",
            xml_escape(&sp.data_type)
        ));
        x.push_str(&format!("    <ofo:state>{}</ofo:state>\n", xml_escape(&sp.state)));
        if !sp.description.is_empty() {
            x.push_str(&format!(
                "    <rdfs:comment>{}</rdfs:comment>\n",
                xml_escape(&sp.description)
            ));
        }
        for syn in &sp.synonyms {
            x.push_str(&format!(
                "    <skos:altLabel>{}</skos:altLabel>\n",
                xml_escape(syn)
            ));
        }
        if let Some(unit) = &sp.unit {
            x.push_str(&format!("    <ofo:unit>{}</ofo:unit>\n", xml_escape(unit)));
        }
        x.push_str("  </owl:DatatypeProperty>\n");
    }

    // Concepts + Concept properties
    for c in &ont.concepts {
        let iri = &concept_iris[c.id.as_str()];
        x.push_str(&format!("  <owl:Class rdf:about=\"{}\">\n", xml_escape(iri)));
        x.push_str(&format!("    <ofo:id>{}</ofo:id>\n", xml_escape(&c.id)));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&c.name)));
        x.push_str(&format!("    <ofo:state>{}</ofo:state>\n", xml_escape(&c.state)));
        if !c.description.is_empty() {
            x.push_str(&format!(
                "    <rdfs:comment>{}</rdfs:comment>\n",
                xml_escape(&c.description)
            ));
        }
        for syn in &c.synonyms {
            x.push_str(&format!(
                "    <skos:altLabel>{}</skos:altLabel>\n",
                xml_escape(syn)
            ));
        }
        if let Some(parent_id) = &c.extends {
            if let Some(parent_iri) = concept_iris.get(parent_id.as_str()) {
                x.push_str(&format!(
                    "    <rdfs:subClassOf rdf:resource=\"{}\"/>\n",
                    xml_escape(parent_iri)
                ));
            }
        }
        if c.keyless {
            x.push_str("    <ofo:keyless>true</ofo:keyless>\n");
        }
        if !c.key_type.is_empty() {
            x.push_str(&format!(
                "    <ofo:keyType>{}</ofo:keyType>\n",
                xml_escape(&c.key_type)
            ));
        }
        if let Some(ns) = &c.namespace {
            x.push_str(&format!("    <ofo:namespace>{}</ofo:namespace>\n", xml_escape(ns)));
        }
        for sp_ref in &c.shared_property_refs {
            if let Some(sp_iri) = sp_iris.get(sp_ref.as_str()) {
                x.push_str(&format!(
                    "    <ofo:sharedProperty rdf:resource=\"{}\"/>\n",
                    xml_escape(sp_iri)
                ));
            }
        }
        x.push_str("  </owl:Class>\n");

        for (pi, p) in c.properties.iter().enumerate() {
            let p_iri = format!("{OFO_NS}{}", rdf_local_name(&format!("prop_{}_{}_{}", c.id, p.name, pi)));
            let xsd_iri = format!("{XSD_NS}{}", rdf_xsd_local(&p.data_type));
            x.push_str(&format!(
                "  <owl:DatatypeProperty rdf:about=\"{}\">\n",
                xml_escape(&p_iri)
            ));
            x.push_str(&format!(
                "    <rdf:type rdf:resource=\"{OFO_NS}ConceptProperty\"/>\n"
            ));
            x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&p.name)));
            x.push_str(&format!(
                "    <rdfs:domain rdf:resource=\"{}\"/>\n",
                xml_escape(iri)
            ));
            x.push_str(&format!("    <rdfs:range rdf:resource=\"{xsd_iri}\"/>\n"));
            x.push_str(&format!(
                "    <ofo:dataType>{}</ofo:dataType>\n",
                xml_escape(&p.data_type)
            ));
            if !p.description.is_empty() {
                x.push_str(&format!(
                    "    <rdfs:comment>{}</rdfs:comment>\n",
                    xml_escape(&p.description)
                ));
            }
            for syn in &p.synonyms {
                x.push_str(&format!(
                    "    <skos:altLabel>{}</skos:altLabel>\n",
                    xml_escape(syn)
                ));
            }
            if let Some(sp_id) = &p.shared_property_id {
                if let Some(sp_iri) = sp_iris.get(sp_id.as_str()) {
                    x.push_str(&format!(
                        "    <ofo:sharedProperty rdf:resource=\"{}\"/>\n",
                        xml_escape(sp_iri)
                    ));
                }
            }
            x.push_str("  </owl:DatatypeProperty>\n");
        }
    }

    // Links (owl:ObjectProperty)
    for l in &ont.links {
        let (_, iri) = resolve_export_ref(&l.id, l.namespace.as_deref(), &ns_lookup);
        let label = l.predicate.as_deref().unwrap_or(&l.id);
        x.push_str(&format!(
            "  <owl:ObjectProperty rdf:about=\"{}\">\n",
            xml_escape(&iri)
        ));
        x.push_str(&format!("    <ofo:id>{}</ofo:id>\n", xml_escape(&l.id)));
        x.push_str(&format!(
            "    <ofo:conceptId>{}</ofo:conceptId>\n",
            xml_escape(&l.concept_id)
        ));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(label)));
        if !l.description.is_empty() {
            x.push_str(&format!(
                "    <rdfs:comment>{}</rdfs:comment>\n",
                xml_escape(&l.description)
            ));
        }
        let dom_id = l.from_concept_id.as_deref().unwrap_or(&l.concept_id);
        if let Some(dom_iri) = concept_iris.get(dom_id) {
            x.push_str(&format!(
                "    <rdfs:domain rdf:resource=\"{}\"/>\n",
                xml_escape(dom_iri)
            ));
        }
        if let Some(rng_id) = l.to_concept_id.as_deref() {
            if let Some(rng_iri) = concept_iris.get(rng_id) {
                x.push_str(&format!(
                    "    <rdfs:range rdf:resource=\"{}\"/>\n",
                    xml_escape(rng_iri)
                ));
            }
        }
        if let Some(pred) = &l.predicate {
            x.push_str(&format!("    <ofo:predicate>{}</ofo:predicate>\n", xml_escape(pred)));
        }
        if let Some(inv) = &l.inverse_predicate {
            let inv_iri = format!("{OFO_NS}{}", rdf_local_name(&format!("inv_{}_{}", l.id, inv)));
            x.push_str(&format!(
                "    <owl:inverseOf rdf:resource=\"{}\"/>\n",
                xml_escape(&inv_iri)
            ));
            x.push_str(&format!(
                "    <ofo:inversePredicate>{}</ofo:inversePredicate>\n",
                xml_escape(inv)
            ));
        }
        if let Some(ns) = &l.namespace {
            x.push_str(&format!("    <ofo:namespace>{}</ofo:namespace>\n", xml_escape(ns)));
        }
        if let Some(sc) = &l.scope {
            x.push_str(&format!("    <ofo:scope>{}</ofo:scope>\n", xml_escape(sc)));
        }
        if l.join_table_free {
            x.push_str("    <ofo:joinTableFree>true</ofo:joinTableFree>\n");
        }
        x.push_str(&format!(
            "    <ofo:cardinality>{}</ofo:cardinality>\n",
            xml_escape(&l.cardinality)
        ));
        x.push_str(&format!(
            "    <ofo:joinSafety>{}</ofo:joinSafety>\n",
            xml_escape(&l.join_safety)
        ));
        x.push_str(&format!(
            "    <ofo:fromModel>{}</ofo:fromModel>\n",
            xml_escape(&l.from.model_id)
        ));
        x.push_str(&format!(
            "    <ofo:fromTable>{}</ofo:fromTable>\n",
            xml_escape(&l.from.table)
        ));
        x.push_str(&format!(
            "    <ofo:fromColumn>{}</ofo:fromColumn>\n",
            xml_escape(&l.from.column)
        ));
        x.push_str(&format!(
            "    <ofo:toModel>{}</ofo:toModel>\n",
            xml_escape(&l.to.model_id)
        ));
        x.push_str(&format!(
            "    <ofo:toTable>{}</ofo:toTable>\n",
            xml_escape(&l.to.table)
        ));
        x.push_str(&format!(
            "    <ofo:toColumn>{}</ofo:toColumn>\n",
            xml_escape(&l.to.column)
        ));
        x.push_str(&format!("    <ofo:state>{}</ofo:state>\n", xml_escape(&l.state)));
        x.push_str("  </owl:ObjectProperty>\n");
    }

    // Metrics
    for m in &ont.metrics {
        let (_, iri) = resolve_export_ref(&m.id, m.namespace.as_deref(), &ns_lookup);
        x.push_str(&format!("  <ofo:Metric rdf:about=\"{}\">\n", xml_escape(&iri)));
        x.push_str(&format!("    <ofo:id>{}</ofo:id>\n", xml_escape(&m.id)));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&m.name)));
        x.push_str(&format!(
            "    <ofo:additivity>{}</ofo:additivity>\n",
            xml_escape(&m.safety.additivity)
        ));
        x.push_str(&format!("    <ofo:state>{}</ofo:state>\n", xml_escape(&m.state)));
        if !m.description.is_empty() {
            x.push_str(&format!(
                "    <rdfs:comment>{}</rdfs:comment>\n",
                xml_escape(&m.description)
            ));
        }
        for syn in &m.synonyms {
            x.push_str(&format!(
                "    <skos:altLabel>{}</skos:altLabel>\n",
                xml_escape(syn)
            ));
        }
        if let Some(ns) = &m.namespace {
            x.push_str(&format!("    <ofo:namespace>{}</ofo:namespace>\n", xml_escape(ns)));
        }
        if let Some(unit) = &m.unit {
            x.push_str(&format!("    <ofo:unit>{}</ofo:unit>\n", xml_escape(unit)));
        }
        if let Some(pol) = &m.polarity {
            x.push_str(&format!("    <ofo:polarity>{}</ofo:polarity>\n", xml_escape(pol)));
        }
        if let Some(owner) = &m.owner_model_id {
            x.push_str(&format!(
                "    <ofo:ownerModel>{}</ofo:ownerModel>\n",
                xml_escape(owner)
            ));
        }
        x.push_str("  </ofo:Metric>\n");
    }

    // Business Rules
    for r in &ont.rules {
        let (_, iri) = resolve_export_ref(&r.id, r.namespace.as_deref(), &ns_lookup);
        x.push_str(&format!(
            "  <ofo:BusinessRule rdf:about=\"{}\">\n",
            xml_escape(&iri)
        ));
        x.push_str(&format!("    <ofo:id>{}</ofo:id>\n", xml_escape(&r.id)));
        x.push_str(&format!("    <rdfs:label>{}</rdfs:label>\n", xml_escape(&r.name)));
        x.push_str(&format!(
            "    <ofo:statement>{}</ofo:statement>\n",
            xml_escape(&r.statement)
        ));
        x.push_str(&format!("    <ofo:scope>{}</ofo:scope>\n", xml_escape(&r.scope)));
        x.push_str(&format!(
            "    <ofo:severity>{}</ofo:severity>\n",
            xml_escape(&r.severity)
        ));
        x.push_str(&format!("    <ofo:state>{}</ofo:state>\n", xml_escape(&r.state)));
        if let Some(ns) = &r.namespace {
            x.push_str(&format!("    <ofo:namespace>{}</ofo:namespace>\n", xml_escape(ns)));
        }
        for target in &r.targets {
            x.push_str(&format!("    <ofo:target>{}</ofo:target>\n", xml_escape(target)));
        }
        for tag in &r.tags {
            x.push_str(&format!("    <ofo:tag>{}</ofo:tag>\n", xml_escape(tag)));
        }
        x.push_str("  </ofo:BusinessRule>\n");
    }

    x.push_str("</rdf:RDF>\n");
    x
}

// ---- Intermediate RDF Graph representation ----

#[derive(Clone, Debug)]
enum RdfObj {
    Iri(String),
    Blank(String),
    Literal(String),
}

impl RdfObj {
    fn as_str(&self) -> &str {
        match self {
            Self::Iri(s) | Self::Blank(s) | Self::Literal(s) => s.as_str(),
        }
    }

    fn is_named_iri(&self) -> bool {
        matches!(self, Self::Iri(_))
    }
}

struct ParsedRdf {
    format: String,
    prefixes: Vec<(String, String)>,
    triples: Vec<(String, String, RdfObj)>,
}

// ---- Pure Rust W3C Turtle (.ttl) Parser ----

#[derive(Clone, Debug, PartialEq, Eq)]
enum TtlTok {
    AtPrefix,
    AtBase,
    Iri(String),
    Literal(String),
    Word(String),
    Dot,
    Semi,
    Comma,
    LBracket,
    RBracket,
    LParen,
    RParen,
}

fn tokenize_turtle(input: &str) -> Result<Vec<TtlTok>> {
    let mut toks = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'#' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        match b {
            b'.' => {
                toks.push(TtlTok::Dot);
                i += 1;
            }
            b';' => {
                toks.push(TtlTok::Semi);
                i += 1;
            }
            b',' => {
                toks.push(TtlTok::Comma);
                i += 1;
            }
            b'[' => {
                toks.push(TtlTok::LBracket);
                i += 1;
            }
            b']' => {
                toks.push(TtlTok::RBracket);
                i += 1;
            }
            b'(' => {
                toks.push(TtlTok::LParen);
                i += 1;
            }
            b')' => {
                toks.push(TtlTok::RParen);
                i += 1;
            }
            b'<' => {
                i += 1;
                let start = i;
                while i < len && bytes[i] != b'>' {
                    if bytes[i] == b'\n' || bytes[i] == b'\r' {
                        anyhow::bail!("Unterminated Turtle IRI literal");
                    }
                    i += 1;
                }
                if i >= len {
                    anyhow::bail!("Unterminated Turtle IRI literal");
                }
                toks.push(TtlTok::Iri(input[start..i].to_string()));
                i += 1;
            }
            b'"' | b'\'' => {
                let q = b;
                let long = i + 2 < len && bytes[i + 1] == q && bytes[i + 2] == q;
                i += if long { 3 } else { 1 };
                let mut val = String::new();
                let mut closed = false;
                while i < len {
                    if long && i + 2 < len && bytes[i] == q && bytes[i + 1] == q && bytes[i + 2] == q
                    {
                        i += 3;
                        closed = true;
                        break;
                    }
                    if !long && bytes[i] == q {
                        i += 1;
                        closed = true;
                        break;
                    }
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 1;
                        match bytes[i] {
                            b'n' => {
                                val.push('\n');
                                i += 1;
                            }
                            b'r' => {
                                val.push('\r');
                                i += 1;
                            }
                            b't' => {
                                val.push('\t');
                                i += 1;
                            }
                            b'"' => {
                                val.push('"');
                                i += 1;
                            }
                            b'\'' => {
                                val.push('\'');
                                i += 1;
                            }
                            b'\\' => {
                                val.push('\\');
                                i += 1;
                            }
                            b'u' if i + 4 < len => {
                                let hex = &input[i + 1..i + 5];
                                if let Some(ch) =
                                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                                {
                                    val.push(ch);
                                }
                                i += 5;
                            }
                            b'U' if i + 8 < len => {
                                let hex = &input[i + 1..i + 9];
                                if let Some(ch) =
                                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                                {
                                    val.push(ch);
                                }
                                i += 9;
                            }
                            _ => {
                                let ch = input[i..].chars().next().unwrap();
                                val.push(ch);
                                i += ch.len_utf8();
                            }
                        }
                    } else {
                        let ch = input[i..].chars().next().unwrap();
                        val.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if !closed {
                    anyhow::bail!("Unterminated Turtle string literal");
                }
                // Consume optional language tag (@en-US) or datatype (^^xsd:string / ^^<...>)
                if i < len && bytes[i] == b'@' {
                    i += 1;
                    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
                        i += 1;
                    }
                } else if i + 1 < len && bytes[i] == b'^' && bytes[i + 1] == b'^' {
                    i += 2;
                    if i < len && bytes[i] == b'<' {
                        while i < len && bytes[i] != b'>' {
                            i += 1;
                        }
                        if i < len {
                            i += 1;
                        }
                    } else {
                        while i < len
                            && !bytes[i].is_ascii_whitespace()
                            && !matches!(bytes[i], b';' | b',' | b']' | b')' | b'#')
                        {
                            if bytes[i] == b'.'
                                && (i + 1 >= len
                                    || !(bytes[i + 1].is_ascii_alphanumeric()
                                        || matches!(bytes[i + 1], b'_' | b'-')))
                            {
                                break;
                            }
                            i += 1;
                        }
                    }
                }
                toks.push(TtlTok::Literal(val));
            }
            b'@' => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
                    i += 1;
                }
                let dir = &input[start..i];
                if dir == "@prefix" {
                    toks.push(TtlTok::AtPrefix);
                } else if dir == "@base" {
                    toks.push(TtlTok::AtBase);
                } else {
                    toks.push(TtlTok::Word(dir.to_string()));
                }
            }
            _ => {
                let start = i;
                while i < len {
                    let c = bytes[i];
                    if c.is_ascii_whitespace()
                        || matches!(c, b';' | b',' | b'[' | b']' | b'(' | b')' | b'#' | b'<' | b'"' | b'\'')
                    {
                        break;
                    }
                    if c == b'.' {
                        let next_is_id = i + 1 < len
                            && (bytes[i + 1].is_ascii_alphanumeric()
                                || matches!(bytes[i + 1], b'_' | b'-'));
                        if !next_is_id {
                            break;
                        }
                    }
                    i += 1;
                }
                if i == start {
                    i += 1;
                } else {
                    toks.push(TtlTok::Word(input[start..i].to_string()));
                }
            }
        }
    }
    Ok(toks)
}

struct TurtleParser {
    toks: Vec<TtlTok>,
    pos: usize,
    base_iri: String,
    prefixes: HashMap<String, String>,
    declared_prefixes: Vec<(String, String)>,
    triples: Vec<(String, String, RdfObj)>,
    bnode_seq: usize,
}

impl TurtleParser {
    fn new(toks: Vec<TtlTok>) -> Self {
        let mut prefixes = HashMap::new();
        prefixes.insert("rdf".into(), RDF_NS.into());
        prefixes.insert("rdfs".into(), RDFS_NS.into());
        prefixes.insert("owl".into(), OWL_NS.into());
        prefixes.insert("xsd".into(), XSD_NS.into());
        prefixes.insert("skos".into(), SKOS_NS.into());
        prefixes.insert("ofo".into(), OFO_NS.into());
        prefixes.insert("swrl".into(), SWRL_NS.into());
        Self {
            toks,
            pos: 0,
            base_iri: OFO_NS.to_string(),
            prefixes,
            declared_prefixes: Vec::new(),
            triples: Vec::new(),
            bnode_seq: 0,
        }
    }

    fn peek(&self) -> Option<&TtlTok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<TtlTok> {
        if self.pos < self.toks.len() {
            let t = self.toks[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn next_bnode(&mut self) -> String {
        self.bnode_seq += 1;
        format!("_:b{}", self.bnode_seq)
    }

    fn resolve_iri(&self, raw: &str) -> String {
        if raw.contains("://") || raw.starts_with("urn:") {
            raw.to_string()
        } else if let Some(frag) = raw.strip_prefix('#') {
            let base = self.base_iri.trim_end_matches('#');
            format!("{base}#{frag}")
        } else {
            format!("{}{}", self.base_iri, raw)
        }
    }

    fn expand_qname(&self, word: &str) -> RdfObj {
        if word == "a" {
            return RdfObj::Iri(RDF_TYPE.to_string());
        }
        if word == "true" || word == "false" {
            return RdfObj::Literal(word.to_string());
        }
        if word.starts_with("_:") {
            return RdfObj::Blank(word.to_string());
        }
        if let Some(colon) = word.find(':') {
            let pfx = &word[..colon];
            let local = &word[colon + 1..];
            if let Some(ns_uri) = self.prefixes.get(pfx) {
                return RdfObj::Iri(format!("{ns_uri}{local}"));
            }
            return RdfObj::Iri(format!("urn:prefix:{pfx}:{local}"));
        }
        RdfObj::Literal(word.to_string())
    }

    fn parse_term(&mut self) -> Result<RdfObj> {
        match self.next() {
            Some(TtlTok::Iri(iri)) => Ok(RdfObj::Iri(self.resolve_iri(&iri))),
            Some(TtlTok::Literal(lit)) => Ok(RdfObj::Literal(lit)),
            Some(TtlTok::Word(w)) => Ok(self.expand_qname(&w)),
            Some(TtlTok::LBracket) => {
                let bn = self.next_bnode();
                if self.peek() != Some(&TtlTok::RBracket) {
                    self.parse_pred_obj_list(&bn, Some(&TtlTok::RBracket))?;
                }
                if self.peek() == Some(&TtlTok::RBracket) {
                    self.next();
                }
                Ok(RdfObj::Blank(bn))
            }
            Some(TtlTok::LParen) => {
                let list_bn = self.next_bnode();
                while let Some(tok) = self.peek() {
                    if tok == &TtlTok::RParen {
                        self.next();
                        break;
                    }
                    let item = self.parse_term()?;
                    self.triples.push((
                        list_bn.clone(),
                        format!("{RDF_NS}first"),
                        item,
                    ));
                }
                Ok(RdfObj::Blank(list_bn))
            }
            other => anyhow::bail!("Unexpected Turtle token: {other:?}"),
        }
    }

    fn parse_pred_obj_list(&mut self, subj: &str, stop_at: Option<&TtlTok>) -> Result<()> {
        loop {
            match self.peek() {
                None | Some(TtlTok::Dot) => break,
                Some(tok) if stop_at == Some(tok) => break,
                Some(TtlTok::Semi) => {
                    self.next();
                    continue;
                }
                _ => {}
            }
            let pred_obj = self.parse_term()?;
            let pred = pred_obj.as_str().to_string();
            loop {
                let obj = self.parse_term()?;
                self.triples.push((subj.to_string(), pred.clone(), obj));
                if self.peek() == Some(&TtlTok::Comma) {
                    self.next();
                    continue;
                }
                break;
            }
            if self.peek() == Some(&TtlTok::Semi) {
                self.next();
                continue;
            }
            break;
        }
        Ok(())
    }

    fn parse_all(mut self) -> Result<ParsedRdf> {
        while let Some(tok) = self.peek().cloned() {
            match tok {
                TtlTok::Dot => {
                    self.next();
                }
                TtlTok::AtPrefix => {
                    self.next();
                    let pfx = match self.next() {
                        Some(TtlTok::Word(w)) => w.trim_end_matches(':').to_string(),
                        other => anyhow::bail!("Expected prefix name after @prefix, got {other:?}"),
                    };
                    let iri = match self.next() {
                        Some(TtlTok::Iri(u)) => u,
                        other => anyhow::bail!("Expected <IRI> after @prefix {pfx}:, got {other:?}"),
                    };
                    if self.peek() == Some(&TtlTok::Dot) {
                        self.next();
                    }
                    self.prefixes.insert(pfx.clone(), iri.clone());
                    self.declared_prefixes.push((pfx, iri));
                }
                TtlTok::AtBase => {
                    self.next();
                    if let Some(TtlTok::Iri(u)) = self.next() {
                        self.base_iri = u;
                    }
                    if self.peek() == Some(&TtlTok::Dot) {
                        self.next();
                    }
                }
                TtlTok::Word(ref w) if w.eq_ignore_ascii_case("prefix") => {
                    self.next();
                    let pfx = match self.next() {
                        Some(TtlTok::Word(w2)) => w2.trim_end_matches(':').to_string(),
                        other => anyhow::bail!("Expected prefix name after PREFIX, got {other:?}"),
                    };
                    let iri = match self.next() {
                        Some(TtlTok::Iri(u)) => u,
                        other => anyhow::bail!("Expected <IRI> after PREFIX {pfx}:, got {other:?}"),
                    };
                    if self.peek() == Some(&TtlTok::Dot) {
                        self.next();
                    }
                    self.prefixes.insert(pfx.clone(), iri.clone());
                    self.declared_prefixes.push((pfx, iri));
                }
                TtlTok::Word(ref w) if w.eq_ignore_ascii_case("base") => {
                    self.next();
                    if let Some(TtlTok::Iri(u)) = self.next() {
                        self.base_iri = u;
                    }
                    if self.peek() == Some(&TtlTok::Dot) {
                        self.next();
                    }
                }
                _ => {
                    let subj_term = self.parse_term()?;
                    let subj = subj_term.as_str().to_string();
                    if self.peek() == Some(&TtlTok::Dot) {
                        self.next();
                        continue;
                    }
                    self.parse_pred_obj_list(&subj, None)?;
                    if self.peek() == Some(&TtlTok::Dot) {
                        self.next();
                    }
                }
            }
        }
        Ok(ParsedRdf {
            format: "turtle".to_string(),
            prefixes: self.declared_prefixes,
            triples: self.triples,
        })
    }
}

fn parse_turtle(content: &str) -> Result<ParsedRdf> {
    let toks = tokenize_turtle(content)?;
    TurtleParser::new(toks).parse_all()
}

// ---- Pure Rust W3C RDF/XML (OWL) Parser ----

#[derive(Debug)]
struct XmlElem {
    tag: String,
    attrs: Vec<(String, String)>,
    children: Vec<XmlElem>,
    text: String,
}

struct XmlCursor<'a> {
    s: &'a str,
    pos: usize,
}

impl<'a> XmlCursor<'a> {
    fn new(s: &'a str) -> Self {
        Self { s, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.s[self.pos..]
    }

    fn skip_ws(&mut self) {
        while self.pos < self.s.len() {
            let b = self.s.as_bytes()[self.pos];
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn skip_misc(&mut self) {
        loop {
            self.skip_ws();
            if self.rest().starts_with("<?") {
                if let Some(end) = self.rest().find("?>") {
                    self.pos += end + 2;
                    continue;
                }
            }
            if self.rest().starts_with("<!--") {
                if let Some(end) = self.rest().find("-->") {
                    self.pos += end + 3;
                    continue;
                }
            }
            if self.rest().starts_with("<!DOCTYPE") || self.rest().starts_with("<!doctype") {
                let mut depth = 0usize;
                let bytes = self.s.as_bytes();
                while self.pos < bytes.len() {
                    match bytes[self.pos] {
                        b'[' => depth += 1,
                        b']' => depth = depth.saturating_sub(1),
                        b'>' if depth == 0 => {
                            self.pos += 1;
                            break;
                        }
                        _ => {}
                    }
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn parse_name(&mut self) -> String {
        let start = self.pos;
        let bytes = self.s.as_bytes();
        while self.pos < bytes.len() {
            let b = bytes[self.pos];
            if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.') {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.s[start..self.pos].to_string()
    }

    fn parse_element(&mut self, depth: usize) -> Result<XmlElem> {
        if depth > 64 {
            anyhow::bail!("RDF/XML nesting depth limit exceeded");
        }
        self.skip_misc();
        if !self.rest().starts_with('<') || self.rest().starts_with("</") {
            anyhow::bail!("Expected XML opening tag");
        }
        self.pos += 1;
        let tag = self.parse_name();
        if tag.is_empty() {
            anyhow::bail!("Empty XML tag name");
        }
        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_ws();
            if self.rest().starts_with("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.rest().starts_with('>') {
                self.pos += 1;
                break;
            }
            if self.pos >= self.s.len() {
                anyhow::bail!("Unterminated XML tag <{tag}>");
            }
            let attr_name = self.parse_name();
            if attr_name.is_empty() {
                anyhow::bail!("Unexpected character inside XML tag <{tag}>");
            }
            self.skip_ws();
            if !self.rest().starts_with('=') {
                anyhow::bail!("Expected '=' after XML attribute '{attr_name}'");
            }
            self.pos += 1;
            self.skip_ws();
            let quote = self.s.as_bytes().get(self.pos).copied();
            if quote != Some(b'"') && quote != Some(b'\'') {
                anyhow::bail!("Expected quoted value for XML attribute '{attr_name}'");
            }
            let q = quote.unwrap() as char;
            self.pos += 1;
            let val_start = self.pos;
            let Some(rel_end) = self.rest().find(q) else {
                anyhow::bail!("Unterminated value for XML attribute '{attr_name}'");
            };
            let raw_val = &self.s[val_start..val_start + rel_end];
            self.pos += rel_end + 1;
            attrs.push((attr_name, xml_unescape(raw_val)));
        }

        let mut children = Vec::new();
        let mut text = String::new();
        if !self_closing {
            loop {
                if self.pos >= self.s.len() {
                    anyhow::bail!("Unclosed XML element <{tag}>");
                }
                if self.rest().starts_with("</") {
                    self.pos += 2;
                    let _end_tag = self.parse_name();
                    self.skip_ws();
                    if self.rest().starts_with('>') {
                        self.pos += 1;
                    }
                    break;
                }
                if self.rest().starts_with("<!--") {
                    if let Some(end) = self.rest().find("-->") {
                        self.pos += end + 3;
                        continue;
                    }
                    anyhow::bail!("Unterminated XML comment");
                }
                if self.rest().starts_with("<![CDATA[") {
                    self.pos += 9;
                    if let Some(end) = self.rest().find("]]>") {
                        text.push_str(&self.rest()[..end]);
                        self.pos += end + 3;
                        continue;
                    }
                    anyhow::bail!("Unterminated XML CDATA section");
                }
                if self.rest().starts_with('<') {
                    children.push(self.parse_element(depth + 1)?);
                } else if let Some(lt) = self.rest().find('<') {
                    text.push_str(&xml_unescape(&self.rest()[..lt]));
                    self.pos += lt;
                } else {
                    text.push_str(&xml_unescape(self.rest()));
                    self.pos = self.s.len();
                }
            }
        }
        Ok(XmlElem {
            tag,
            attrs,
            children,
            text,
        })
    }
}

fn expand_xml_qname(qname: &str, ns_map: &HashMap<String, String>) -> String {
    if qname.contains("://") {
        return qname.to_string();
    }
    if let Some(colon) = qname.find(':') {
        let pfx = &qname[..colon];
        let local = &qname[colon + 1..];
        if let Some(uri) = ns_map.get(pfx) {
            return format!("{uri}{local}");
        }
        return format!("urn:prefix:{pfx}:{local}");
    }
    if let Some(def) = ns_map.get("") {
        return format!("{def}{qname}");
    }
    format!("{OFO_NS}{qname}")
}

fn resolve_xml_iri(raw: &str, base: &str) -> String {
    let t = raw.trim();
    if t.contains("://") || t.starts_with("urn:") {
        t.to_string()
    } else if let Some(frag) = t.strip_prefix('#') {
        let clean_base = base.trim_end_matches('#');
        format!("{clean_base}#{frag}")
    } else if base.ends_with('#') || base.ends_with('/') {
        format!("{base}{t}")
    } else {
        format!("{base}#{t}")
    }
}

fn extract_xml_node(
    elem: &XmlElem,
    parent_ns: &HashMap<String, String>,
    parent_base: &str,
    declared_prefixes: &mut Vec<(String, String)>,
    triples: &mut Vec<(String, String, RdfObj)>,
    bnode_seq: &mut usize,
) -> RdfObj {
    let mut ns_map = parent_ns.clone();
    let mut base = parent_base.to_string();
    for (k, v) in &elem.attrs {
        if k == "xmlns" {
            ns_map.insert(String::new(), v.clone());
            if base == OFO_NS {
                base = v.clone();
            }
        } else if let Some(pfx) = k.strip_prefix("xmlns:") {
            ns_map.insert(pfx.to_string(), v.clone());
            if !declared_prefixes.iter().any(|(p, _)| p == pfx) {
                declared_prefixes.push((pfx.to_string(), v.clone()));
            }
        } else if k == "xml:base" {
            base = v.clone();
        }
    }

    let get_attr = |target_iri: &str| -> Option<&str> {
        elem.attrs
            .iter()
            .find(|(k, _)| expand_xml_qname(k, &ns_map) == target_iri)
            .map(|(_, v)| v.as_str())
    };

    let subj_obj = if let Some(about) = get_attr(&format!("{RDF_NS}about")) {
        RdfObj::Iri(resolve_xml_iri(about, &base))
    } else if let Some(id) = get_attr(&format!("{RDF_NS}ID")) {
        let clean_base = base.trim_end_matches('#');
        RdfObj::Iri(format!("{clean_base}#{id}"))
    } else if let Some(nid) = get_attr(&format!("{RDF_NS}nodeID")) {
        RdfObj::Blank(format!("_:{nid}"))
    } else {
        *bnode_seq += 1;
        RdfObj::Blank(format!("_:x{}", *bnode_seq))
    };
    let subj = subj_obj.as_str().to_string();

    let elem_type = expand_xml_qname(&elem.tag, &ns_map);
    if elem_type != format!("{RDF_NS}Description") {
        triples.push((subj.clone(), RDF_TYPE.to_string(), RdfObj::Iri(elem_type)));
    }

    for (k, v) in &elem.attrs {
        if k == "xmlns" || k.starts_with("xmlns:") || k.starts_with("xml:") {
            continue;
        }
        let expanded = expand_xml_qname(k, &ns_map);
        if expanded == format!("{RDF_NS}about")
            || expanded == format!("{RDF_NS}ID")
            || expanded == format!("{RDF_NS}nodeID")
            || expanded == format!("{RDF_NS}parseType")
        {
            continue;
        }
        triples.push((subj.clone(), expanded, RdfObj::Literal(v.clone())));
    }

    for child in &elem.children {
        let mut child_ns = ns_map.clone();
        let mut child_base = base.clone();
        for (k, v) in &child.attrs {
            if k == "xmlns" {
                child_ns.insert(String::new(), v.clone());
            } else if let Some(pfx) = k.strip_prefix("xmlns:") {
                child_ns.insert(pfx.to_string(), v.clone());
                if !declared_prefixes.iter().any(|(p, _)| p == pfx) {
                    declared_prefixes.push((pfx.to_string(), v.clone()));
                }
            } else if k == "xml:base" {
                child_base = v.clone();
            }
        }
        let pred = expand_xml_qname(&child.tag, &child_ns);
        let child_attr = |target_iri: &str| -> Option<&str> {
            child
                .attrs
                .iter()
                .find(|(k, _)| expand_xml_qname(k, &child_ns) == target_iri)
                .map(|(_, v)| v.as_str())
        };

        if let Some(res) = child_attr(&format!("{RDF_NS}resource")) {
            triples.push((
                subj.clone(),
                pred,
                RdfObj::Iri(resolve_xml_iri(res, &child_base)),
            ));
        } else if let Some(nid) = child_attr(&format!("{RDF_NS}nodeID")) {
            triples.push((subj.clone(), pred, RdfObj::Blank(format!("_:{nid}"))));
        } else if child_attr(&format!("{RDF_NS}parseType")) == Some("Collection") {
            *bnode_seq += 1;
            let list_bn = format!("_:xlist{}", *bnode_seq);
            triples.push((subj.clone(), pred, RdfObj::Blank(list_bn.clone())));
            for item_el in &child.children {
                let item_obj = extract_xml_node(
                    item_el,
                    &child_ns,
                    &child_base,
                    declared_prefixes,
                    triples,
                    bnode_seq,
                );
                triples.push((list_bn.clone(), format!("{RDF_NS}first"), item_obj));
            }
        } else if !child.children.is_empty() {
            for nested in &child.children {
                let nested_obj = extract_xml_node(
                    nested,
                    &child_ns,
                    &child_base,
                    declared_prefixes,
                    triples,
                    bnode_seq,
                );
                triples.push((subj.clone(), pred.clone(), nested_obj));
            }
        } else {
            let txt = child.text.trim();
            if !txt.is_empty() {
                triples.push((subj.clone(), pred, RdfObj::Literal(txt.to_string())));
            }
        }
    }

    subj_obj
}

fn parse_owl_xml(content: &str) -> Result<ParsedRdf> {
    let mut cursor = XmlCursor::new(content);
    let root = cursor.parse_element(0)?;

    let mut ns_map: HashMap<String, String> = HashMap::new();
    ns_map.insert("rdf".into(), RDF_NS.into());
    ns_map.insert("rdfs".into(), RDFS_NS.into());
    ns_map.insert("owl".into(), OWL_NS.into());
    ns_map.insert("xsd".into(), XSD_NS.into());
    ns_map.insert("skos".into(), SKOS_NS.into());
    ns_map.insert("ofo".into(), OFO_NS.into());
    ns_map.insert("swrl".into(), SWRL_NS.into());

    let mut declared_prefixes: Vec<(String, String)> = Vec::new();
    let mut base = OFO_NS.to_string();
    for (k, v) in &root.attrs {
        if k == "xmlns" {
            ns_map.insert(String::new(), v.clone());
            base = v.clone();
        } else if let Some(pfx) = k.strip_prefix("xmlns:") {
            ns_map.insert(pfx.to_string(), v.clone());
            declared_prefixes.push((pfx.to_string(), v.clone()));
        } else if k == "xml:base" {
            base = v.clone();
        }
    }

    let root_expanded = expand_xml_qname(&root.tag, &ns_map);
    let mut triples = Vec::new();
    let mut bnode_seq = 0usize;

    if root_expanded == format!("{RDF_NS}RDF") {
        for child in &root.children {
            let _ = extract_xml_node(
                child,
                &ns_map,
                &base,
                &mut declared_prefixes,
                &mut triples,
                &mut bnode_seq,
            );
        }
    } else {
        let _ = extract_xml_node(
            &root,
            &ns_map,
            &base,
            &mut declared_prefixes,
            &mut triples,
            &mut bnode_seq,
        );
    }

    Ok(ParsedRdf {
        format: "owl".to_string(),
        prefixes: declared_prefixes,
        triples,
    })
}

/// Import a W3C RDF / Turtle (`.ttl`) or OWL RDF/XML (`.owl` / `.rdf`) ontology into a validated
/// `VirtualOntology` alongside a structured `ImportReport` (`preserved` / `adjusted` / `unsupported`).
/// Auto-detects Turtle vs RDF/XML when `format_hint` is `None` or `"auto"`.
pub fn import_rdf_ontology(
    content: &str,
    format_hint: Option<&str>,
) -> Result<(VirtualOntology, ImportReport)> {
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        anyhow::bail!("RDF/OWL import content is empty");
    }

    let detected_fmt = match format_hint.map(|s| s.trim().to_lowercase()).as_deref() {
        None | Some("") | Some("auto") => {
            if trimmed.starts_with('<') {
                "owl"
            } else {
                "turtle"
            }
        }
        Some("turtle") | Some("ttl") => "turtle",
        Some("owl") | Some("rdf") | Some("rdfxml") | Some("xml") => "owl",
        Some(other) => {
            anyhow::bail!("Unsupported RDF import format '{other}'. Expected: auto, turtle (ttl), or owl (rdf)")
        }
    };

    let parsed = if detected_fmt == "owl" {
        parse_owl_xml(trimmed)?
    } else {
        parse_turtle(trimmed)?
    };

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let prov = Provenance {
        source: "steward".to_string(),
        updated_at: now.clone(),
        actor: Some(format!("rdf_{}_import", parsed.format)),
        decision_ref: None,
    };

    // Group triples by subject while preserving insertion order
    let mut subject_order: Vec<String> = Vec::new();
    let mut by_subj: HashMap<String, Vec<(String, RdfObj)>> = HashMap::new();
    for (s, p, o) in &parsed.triples {
        if !by_subj.contains_key(s) {
            subject_order.push(s.clone());
        }
        by_subj
            .entry(s.clone())
            .or_default()
            .push((p.clone(), o.clone()));
    }

    let get_lit = |subj: &str, pred: &str| -> Option<String> {
        by_subj.get(subj).and_then(|list| {
            list.iter()
                .find(|(p, _)| p == pred)
                .map(|(_, o)| o.as_str().to_string())
        })
    };
    let get_all = |subj: &str, pred: &str| -> Vec<RdfObj> {
        by_subj
            .get(subj)
            .map(|list| {
                list.iter()
                    .filter(|(p, _)| p == pred)
                    .map(|(_, o)| o.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let has_type = |subj: &str, ty: &str| -> bool {
        by_subj.get(subj).is_some_and(|list| {
            list.iter()
                .any(|(p, o)| p == RDF_TYPE && o.as_str() == ty)
        })
    };

    let mut report = ImportReport {
        format: parsed.format.clone(),
        ..Default::default()
    };
    let push_unique = |vec: &mut Vec<String>, msg: String| {
        if !vec.contains(&msg) {
            vec.push(msg);
        }
    };

    // 1. Detect unsupported OWL / SWRL axioms transparently
    let unsupported_types: &[(&str, &str)] = &[
        ("http://www.w3.org/2002/07/owl#Restriction", "owl:Restriction"),
        (
            "http://www.w3.org/2002/07/owl#AllDisjointClasses",
            "owl:AllDisjointClasses",
        ),
        (
            "http://www.w3.org/2002/07/owl#AllDifferent",
            "owl:AllDifferent",
        ),
        (
            "http://www.w3.org/2002/07/owl#NegativePropertyAssertion",
            "owl:NegativePropertyAssertion",
        ),
        (
            "http://www.w3.org/2002/07/owl#TransitiveProperty",
            "owl:TransitiveProperty",
        ),
        (
            "http://www.w3.org/2002/07/owl#SymmetricProperty",
            "owl:SymmetricProperty",
        ),
        (
            "http://www.w3.org/2002/07/owl#FunctionalProperty",
            "owl:FunctionalProperty",
        ),
        (
            "http://www.w3.org/2002/07/owl#InverseFunctionalProperty",
            "owl:InverseFunctionalProperty",
        ),
        ("http://www.w3.org/2003/11/swrl#Imp", "swrl:Imp"),
    ];
    let unsupported_preds: &[(&str, &str)] = &[
        ("http://www.w3.org/2002/07/owl#unionOf", "owl:unionOf"),
        (
            "http://www.w3.org/2002/07/owl#intersectionOf",
            "owl:intersectionOf",
        ),
        (
            "http://www.w3.org/2002/07/owl#equivalentClass",
            "owl:equivalentClass",
        ),
        (
            "http://www.w3.org/2002/07/owl#disjointWith",
            "owl:disjointWith",
        ),
        (
            "http://www.w3.org/2002/07/owl#complementOf",
            "owl:complementOf",
        ),
        ("http://www.w3.org/2002/07/owl#oneOf", "owl:oneOf"),
        (
            "http://www.w3.org/2002/07/owl#propertyChainAxiom",
            "owl:propertyChainAxiom",
        ),
        ("http://www.w3.org/2002/07/owl#hasKey", "owl:hasKey"),
        (
            "http://www.w3.org/2002/07/owl#disjointUnionOf",
            "owl:disjointUnionOf",
        ),
        ("http://www.w3.org/2002/07/owl#sameAs", "owl:sameAs"),
        (
            "http://www.w3.org/2002/07/owl#differentFrom",
            "owl:differentFrom",
        ),
    ];

    for (s, p, o) in &parsed.triples {
        if p == RDF_TYPE {
            if let Some((_, label)) = unsupported_types
                .iter()
                .find(|(iri, _)| *iri == o.as_str())
            {
                let ctx = get_lit(s, RDFS_LABEL).unwrap_or_else(|| iri_local_name(s));
                push_unique(
                    &mut report.unsupported,
                    format!("{label} on '{ctx}' (outside Semantic-Model ontology scope)"),
                );
            } else if o.as_str().starts_with(SWRL_NS) {
                let ctx = iri_local_name(o.as_str());
                push_unique(
                    &mut report.unsupported,
                    format!("swrl:{ctx} on '{}' (SWRL rules are outside Semantic-Model scope)", iri_local_name(s)),
                );
            }
        }
        if let Some((_, label)) = unsupported_preds.iter().find(|(iri, _)| *iri == p.as_str()) {
            let ctx = get_lit(s, RDFS_LABEL).unwrap_or_else(|| iri_local_name(s));
            push_unique(
                &mut report.unsupported,
                format!("{label} on '{ctx}' (OWL logical axiom not enforced in Semantic Models)"),
            );
        }
    }

    // 2. Header metadata (owl:Ontology)
    let mut ont_version = format!(
        "v1-import-{}",
        chrono::Utc::now().format("%Y%m%d%H%M%S")
    );
    let mut ont_generated_at = now.clone();
    for s in &subject_order {
        if has_type(s, OWL_ONTOLOGY) {
            if let Some(v) = get_lit(s, OWL_VERSION_INFO).filter(|v| !v.trim().is_empty()) {
                ont_version = v;
            }
            if let Some(g) = get_lit(s, &format!("{OFO_NS}generatedAt"))
                .filter(|g| !g.trim().is_empty())
            {
                ont_generated_at = g;
            }
            break;
        }
    }

    // 3. Namespaces (explicit ofo:Namespace first, then custom @prefix / xmlns declarations)
    let mut namespaces: Vec<OntologyNamespace> = Vec::new();
    let mut ns_id_set: HashSet<String> = HashSet::new();
    let mut prefix_to_ns_id: HashMap<String, String> = HashMap::new();
    let mut uri_to_ns_id: HashMap<String, String> = HashMap::new();

    for s in &subject_order {
        if has_type(s, &format!("{OFO_NS}Namespace")) {
            let id = get_lit(s, &format!("{OFO_NS}id"))
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| format!("ns.{}", slug(&iri_local_name(s))));
            if !ns_id_set.insert(id.clone()) {
                continue;
            }
            let name = get_lit(s, RDFS_LABEL)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| id.strip_prefix("ns.").unwrap_or(&id).to_string());
            let description = get_lit(s, RDFS_COMMENT).unwrap_or_default();
            let owner_team = get_lit(s, &format!("{OFO_NS}ownerTeam"));
            let state = normalize_state(get_lit(s, &format!("{OFO_NS}state")).as_deref());
            if let Some(pfx) = get_lit(s, &format!("{OFO_NS}prefix")) {
                prefix_to_ns_id.insert(pfx.clone(), id.clone());
                if let Some((_, uri)) = parsed.prefixes.iter().find(|(p, _)| p == &pfx) {
                    uri_to_ns_id.insert(uri.clone(), id.clone());
                }
            }
            namespaces.push(OntologyNamespace {
                id,
                name,
                description,
                owner_team,
                state,
                locked: false,
                provenance: prov.clone(),
            });
        }
    }

    let std_prefixes: HashSet<&str> = [
        "rdf", "rdfs", "owl", "xsd", "skos", "ofo", "xml", "swrl", "dc", "dcterms",
    ]
    .into_iter()
    .collect();
    for (pfx, uri) in &parsed.prefixes {
        let pl = pfx.trim().to_lowercase();
        if pl.is_empty()
            || std_prefixes.contains(pl.as_str())
            || uri == RDF_NS
            || uri == RDFS_NS
            || uri == OWL_NS
            || uri == XSD_NS
            || uri == SKOS_NS
            || uri == OFO_NS
            || uri == SWRL_NS
        {
            continue;
        }
        if let Some(existing_id) = prefix_to_ns_id.get(pfx) {
            uri_to_ns_id.insert(uri.clone(), existing_id.clone());
            continue;
        }
        let id = format!("ns.{}", slug(pfx));
        if ns_id_set.insert(id.clone()) {
            namespaces.push(OntologyNamespace {
                id: id.clone(),
                name: pfx.clone(),
                description: format!("Imported RDF namespace '{pfx}' ({uri})"),
                owner_team: None,
                state: "auto".to_string(),
                locked: false,
                provenance: prov.clone(),
            });
        }
        prefix_to_ns_id.insert(pfx.clone(), id.clone());
        uri_to_ns_id.insert(uri.clone(), id);
    }

    let resolve_item_ns = |subj: &str, explicit_ns: Option<String>, ns_list: &mut Vec<OntologyNamespace>, ns_ids: &mut HashSet<String>| -> Option<String> {
        if let Some(ns_val) = explicit_ns.filter(|v| !v.trim().is_empty()) {
            if !ns_list.is_empty() && !ns_ids.contains(&ns_val) {
                ns_ids.insert(ns_val.clone());
                ns_list.push(OntologyNamespace {
                    id: ns_val.clone(),
                    name: ns_val.strip_prefix("ns.").unwrap_or(&ns_val).to_string(),
                    description: "Auto-registered namespace referenced by imported RDF resource".to_string(),
                    owner_team: None,
                    state: "auto".to_string(),
                    locked: false,
                    provenance: prov.clone(),
                });
            }
            return Some(ns_val);
        }
        for (uri, ns_id) in &uri_to_ns_id {
            if subj.starts_with(uri.as_str()) {
                return Some(ns_id.clone());
            }
        }
        None
    };

    // 4. Semantic Models (ofo:SemanticModel, when round-tripping)
    let mut models: Vec<OntologyModel> = Vec::new();
    let mut model_id_set: HashSet<String> = HashSet::new();
    for s in &subject_order {
        if has_type(s, &format!("{OFO_NS}SemanticModel")) {
            let mid = get_lit(s, &format!("{OFO_NS}modelId"))
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| iri_local_name(s));
            if !model_id_set.insert(mid.clone()) {
                continue;
            }
            let status = match get_lit(s, &format!("{OFO_NS}status")).as_deref() {
                Some(st @ ("certified" | "promoted" | "working" | "deprecated")) => st.to_string(),
                _ => "working".to_string(),
            };
            let ns = resolve_item_ns(
                s,
                get_lit(s, &format!("{OFO_NS}namespace")),
                &mut namespaces,
                &mut ns_id_set,
            );
            models.push(OntologyModel {
                model_id: mid.clone(),
                workspace_id: get_lit(s, &format!("{OFO_NS}workspaceId"))
                    .unwrap_or_else(|| "ws-imported".to_string()),
                workspace_name: get_lit(s, &format!("{OFO_NS}workspaceName"))
                    .unwrap_or_else(|| "Imported".to_string()),
                name: get_lit(s, RDFS_LABEL).unwrap_or(mid),
                domain: get_lit(s, &format!("{OFO_NS}domain")).unwrap_or_default(),
                namespace: ns,
                status,
                default_date_column: None,
                schema_hash: get_lit(s, &format!("{OFO_NS}schemaHash"))
                    .unwrap_or_else(|| "imported".to_string()),
                refresh_gen: get_lit(s, &format!("{OFO_NS}refreshGen"))
                    .unwrap_or_else(|| "import-1".to_string()),
                locked: false,
                quality: None,
            });
        }
    }

    // 5. Concepts (owl:Class / rdfs:Class)
    let mut concepts: Vec<OntologyConcept> = Vec::new();
    let mut concept_iri_to_idx: HashMap<String, usize> = HashMap::new();
    let mut used_concept_ids: HashSet<String> = HashSet::new();
    let mut raw_subclass_pairs: Vec<(usize, Vec<String>)> = Vec::new();
    let mut raw_concept_sp_iris: Vec<(usize, Vec<String>)> = Vec::new();
    let mut external_keyless_count = 0usize;
    let mut synonym_count = 0usize;

    for s in &subject_order {
        if s.starts_with("_:") {
            continue;
        }
        if !has_type(s, OWL_CLASS) && !has_type(s, RDFS_CLASS) {
            continue;
        }
        let local = iri_local_name(s);
        let name = get_lit(s, RDFS_LABEL)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| local.clone());
        let has_ofo_id = get_lit(s, &format!("{OFO_NS}id")).is_some();
        let base_id = get_lit(s, &format!("{OFO_NS}id"))
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| format!("concept.{}", slug(&local)));
        let mut cid = base_id.clone();
        let mut seq = 2usize;
        while !used_concept_ids.insert(cid.clone()) {
            cid = format!("{base_id}_{seq}");
            seq += 1;
        }
        let description = get_lit(s, RDFS_COMMENT).unwrap_or_default();
        let synonyms: Vec<String> = get_all(s, SKOS_ALT_LABEL)
            .into_iter()
            .map(|o| o.as_str().to_string())
            .filter(|v| !v.trim().is_empty())
            .collect();
        synonym_count += synonyms.len();
        let explicit_keyless = get_lit(s, &format!("{OFO_NS}keyless"))
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let keyless = if has_ofo_id {
            explicit_keyless
        } else {
            external_keyless_count += 1;
            true
        };
        let key_type = get_lit(s, &format!("{OFO_NS}keyType")).unwrap_or_default();
        let state = normalize_state(get_lit(s, &format!("{OFO_NS}state")).as_deref());
        let ns = resolve_item_ns(
            s,
            get_lit(s, &format!("{OFO_NS}namespace")),
            &mut namespaces,
            &mut ns_id_set,
        );

        let parents: Vec<String> = get_all(s, RDFS_SUBCLASS_OF)
            .into_iter()
            .filter(|o| o.is_named_iri())
            .map(|o| o.as_str().to_string())
            .filter(|p| {
                p != OWL_THING
                    && !p.starts_with(OWL_NS)
                    && !p.starts_with(RDFS_NS)
                    && !p.starts_with(RDF_NS)
            })
            .collect();
        let sp_iris: Vec<String> = get_all(s, &format!("{OFO_NS}sharedProperty"))
            .into_iter()
            .map(|o| o.as_str().to_string())
            .collect();

        let idx = concepts.len();
        concept_iri_to_idx.insert(s.clone(), idx);
        raw_subclass_pairs.push((idx, parents));
        raw_concept_sp_iris.push((idx, sp_iris));
        concepts.push(OntologyConcept {
            id: cid,
            name,
            description,
            synonyms,
            namespace: ns,
            extends: None,
            keyless,
            key_type,
            properties: Vec::new(),
            shared_property_refs: Vec::new(),
            bindings: Vec::new(),
            state,
            locked: false,
            provenance: prov.clone(),
        });
    }

    if external_keyless_count > 0 {
        push_unique(
            &mut report.adjusted,
            format!(
                "Marked {external_keyless_count} external RDF class(es) keyless=true (state='auto') until bound to Semantic Model tables"
            ),
        );
    }

    // Ensure any named rdfs:subClassOf parent IRI not explicitly typed as owl:Class gets a keyless stub concept
    for (_, parents) in &raw_subclass_pairs {
        for p_iri in parents {
            if !concept_iri_to_idx.contains_key(p_iri) {
                let local = iri_local_name(p_iri);
                let base_id = format!("concept.{}", slug(&local));
                let mut cid = base_id.clone();
                let mut seq = 2usize;
                while !used_concept_ids.insert(cid.clone()) {
                    cid = format!("{base_id}_{seq}");
                    seq += 1;
                }
                let ns = resolve_item_ns(p_iri, None, &mut namespaces, &mut ns_id_set);
                let idx = concepts.len();
                concept_iri_to_idx.insert(p_iri.clone(), idx);
                concepts.push(OntologyConcept {
                    id: cid,
                    name: local.clone(),
                    description: String::new(),
                    synonyms: Vec::new(),
                    namespace: ns,
                    extends: None,
                    keyless: true,
                    key_type: String::new(),
                    properties: Vec::new(),
                    shared_property_refs: Vec::new(),
                    bindings: Vec::new(),
                    state: "auto".to_string(),
                    locked: false,
                    provenance: prov.clone(),
                });
                push_unique(
                    &mut report.adjusted,
                    format!("Created keyless base concept for referenced superclass '{local}'"),
                );
            }
        }
    }

    // Resolve single inheritance (`extends`) with cycle protection
    let mut extends_count = 0usize;
    let mut extends_idx_map: HashMap<usize, usize> = HashMap::new();
    for (idx, parents) in &raw_subclass_pairs {
        if parents.len() > 1 {
            push_unique(
                &mut report.adjusted,
                format!(
                    "Concept '{}' had {} rdfs:subClassOf parents; preserved primary parent (single-inheritance Semantic Model constraint)",
                    concepts[*idx].name,
                    parents.len()
                ),
            );
        }
        for p_iri in parents {
            let Some(&p_idx) = concept_iri_to_idx.get(p_iri) else {
                continue;
            };
            if p_idx == *idx {
                push_unique(
                    &mut report.adjusted,
                    format!("Removed self-inheritance cycle on '{}'", concepts[*idx].name),
                );
                continue;
            }
            // Check cycle before accepting edge idx -> p_idx
            let mut cur = p_idx;
            let mut creates_cycle = false;
            let mut visited = HashSet::new();
            visited.insert(*idx);
            loop {
                if !visited.insert(cur) {
                    creates_cycle = true;
                    break;
                }
                match extends_idx_map.get(&cur) {
                    Some(&next) => cur = next,
                    None => break,
                }
            }
            if creates_cycle {
                push_unique(
                    &mut report.adjusted,
                    format!(
                        "Broke rdfs:subClassOf cycle on '{}' -> '{}'",
                        concepts[*idx].name, concepts[p_idx].name
                    ),
                );
                continue;
            }
            extends_idx_map.insert(*idx, p_idx);
            concepts[*idx].extends = Some(concepts[p_idx].id.clone());
            extends_count += 1;
            break;
        }
    }

    // 6. Datatype Properties (owl:DatatypeProperty -> sharedProperties[] + concept properties[])
    let mut shared_properties: Vec<SharedProperty> = Vec::new();
    let mut sp_iri_to_id: HashMap<String, String> = HashMap::new();
    let mut used_sp_ids: HashSet<String> = HashSet::new();
    let mut attached_prop_count = 0usize;

    // Pass 6a: Explicit ofo:SharedProperty and external owl:DatatypeProperty -> sharedProperties[]
    for s in &subject_order {
        if s.starts_with("_:") || !has_type(s, OWL_DATATYPE_PROP) {
            continue;
        }
        let is_explicit_concept_prop = has_type(s, &format!("{OFO_NS}ConceptProperty"));
        if is_explicit_concept_prop {
            continue;
        }
        let local = iri_local_name(s);
        let name = get_lit(s, RDFS_LABEL)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| local.clone());
        let base_id = get_lit(s, &format!("{OFO_NS}id"))
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| format!("prop.{}", slug(&local)));
        let mut sp_id = base_id.clone();
        let mut seq = 2usize;
        while !used_sp_ids.insert(sp_id.clone()) {
            sp_id = format!("{base_id}_{seq}");
            seq += 1;
        }
        let data_type = if let Some(explicit_dt) =
            get_lit(s, &format!("{OFO_NS}dataType")).filter(|v| !v.trim().is_empty())
        {
            explicit_dt
        } else if let Some(range_obj) = get_all(s, RDFS_RANGE).into_iter().next() {
            let (dt, unmapped) = rdf_data_type_from_xsd(range_obj.as_str());
            if let Some(u) = unmapped {
                push_unique(
                    &mut report.adjusted,
                    format!("Mapped unsupported XSD datatype 'xsd:{u}' on property '{name}' to 'String'"),
                );
            }
            dt
        } else {
            "String".to_string()
        };
        let description = get_lit(s, RDFS_COMMENT).unwrap_or_default();
        let synonyms: Vec<String> = get_all(s, SKOS_ALT_LABEL)
            .into_iter()
            .map(|o| o.as_str().to_string())
            .filter(|v| !v.trim().is_empty())
            .collect();
        synonym_count += synonyms.len();
        let unit = get_lit(s, &format!("{OFO_NS}unit"));
        let state = normalize_state(get_lit(s, &format!("{OFO_NS}state")).as_deref());

        sp_iri_to_id.insert(s.clone(), sp_id.clone());
        shared_properties.push(SharedProperty {
            id: sp_id.clone(),
            name: name.clone(),
            data_type: data_type.clone(),
            description: description.clone(),
            synonyms: synonyms.clone(),
            unit,
            state,
            locked: false,
            provenance: prov.clone(),
        });

        // Attach rdfs:domain datatype properties directly onto matching concepts!
        for dom_obj in get_all(s, RDFS_DOMAIN) {
            if let Some(&c_idx) = concept_iri_to_idx.get(dom_obj.as_str()) {
                if !concepts[c_idx].shared_property_refs.contains(&sp_id) {
                    concepts[c_idx].shared_property_refs.push(sp_id.clone());
                }
                if !concepts[c_idx]
                    .properties
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&name))
                {
                    concepts[c_idx].properties.push(EntityProperty {
                        name: name.clone(),
                        data_type: data_type.clone(),
                        description: description.clone(),
                        synonyms: synonyms.clone(),
                        shared_property_id: Some(sp_id.clone()),
                        bindings: Vec::new(),
                    });
                    attached_prop_count += 1;
                }
            }
        }
    }

    // Wire concept-level ofo:sharedProperty refs (from round-tripped exports)
    for (c_idx, sp_iris) in &raw_concept_sp_iris {
        for sp_iri in sp_iris {
            if let Some(sp_id) = sp_iri_to_id.get(sp_iri) {
                if !concepts[*c_idx].shared_property_refs.contains(sp_id) {
                    concepts[*c_idx].shared_property_refs.push(sp_id.clone());
                }
            }
        }
    }

    // Pass 6b: Explicit ofo:ConceptProperty (from round-tripped exports)
    for s in &subject_order {
        if s.starts_with("_:") || !has_type(s, &format!("{OFO_NS}ConceptProperty")) {
            continue;
        }
        let name = get_lit(s, RDFS_LABEL)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| iri_local_name(s));
        let data_type = if let Some(explicit_dt) =
            get_lit(s, &format!("{OFO_NS}dataType")).filter(|v| !v.trim().is_empty())
        {
            explicit_dt
        } else if let Some(range_obj) = get_all(s, RDFS_RANGE).into_iter().next() {
            let (dt, unmapped) = rdf_data_type_from_xsd(range_obj.as_str());
            if let Some(u) = unmapped {
                push_unique(
                    &mut report.adjusted,
                    format!("Mapped unsupported XSD datatype 'xsd:{u}' on property '{name}' to 'String'"),
                );
            }
            dt
        } else {
            "String".to_string()
        };
        let description = get_lit(s, RDFS_COMMENT).unwrap_or_default();
        let synonyms: Vec<String> = get_all(s, SKOS_ALT_LABEL)
            .into_iter()
            .map(|o| o.as_str().to_string())
            .filter(|v| !v.trim().is_empty())
            .collect();
        let sp_ref = get_all(s, &format!("{OFO_NS}sharedProperty"))
            .into_iter()
            .find_map(|o| sp_iri_to_id.get(o.as_str()).cloned());

        for dom_obj in get_all(s, RDFS_DOMAIN) {
            if let Some(&c_idx) = concept_iri_to_idx.get(dom_obj.as_str()) {
                concepts[c_idx].properties.push(EntityProperty {
                    name: name.clone(),
                    data_type: data_type.clone(),
                    description: description.clone(),
                    synonyms: synonyms.clone(),
                    shared_property_id: sp_ref.clone(),
                    bindings: Vec::new(),
                });
                attached_prop_count += 1;
            }
        }
    }

    // 7. Object Properties (owl:ObjectProperty -> semantic links[])
    // Track inverse-only stubs so we don't emit duplicate reverse links
    let mut inverse_targets: HashSet<String> = HashSet::new();
    for s in &subject_order {
        if has_type(s, OWL_OBJECT_PROP) {
            for inv in get_all(s, OWL_INVERSE_OF) {
                if inv.is_named_iri() {
                    inverse_targets.insert(inv.as_str().to_string());
                }
            }
        }
    }

    let mut links: Vec<OntologyLink> = Vec::new();
    let mut used_link_ids: HashSet<String> = HashSet::new();
    let placeholder_model_id = "model.imported_rdf".to_string();
    let mut used_placeholder_model = false;

    for s in &subject_order {
        if s.starts_with("_:") || !has_type(s, OWL_OBJECT_PROP) {
            continue;
        }
        let dom_iris: Vec<String> = get_all(s, RDFS_DOMAIN)
            .into_iter()
            .filter(|o| o.is_named_iri())
            .map(|o| o.as_str().to_string())
            .collect();
        let rng_iris: Vec<String> = get_all(s, RDFS_RANGE)
            .into_iter()
            .filter(|o| o.is_named_iri())
            .map(|o| o.as_str().to_string())
            .collect();
        let explicit_id = get_lit(s, &format!("{OFO_NS}id"));
        let explicit_cid = get_lit(s, &format!("{OFO_NS}conceptId"));

        // Skip pure inverse stub declarations that carry no domain/range/ofo:id
        if dom_iris.is_empty()
            && rng_iris.is_empty()
            && explicit_id.is_none()
            && inverse_targets.contains(s)
        {
            continue;
        }

        // Helper to resolve or auto-create a concept for a domain/range IRI
        let ensure_concept_for_iri = |iri: &str,
                                      c_map: &mut HashMap<String, usize>,
                                      c_vec: &mut Vec<OntologyConcept>,
                                      c_ids: &mut HashSet<String>,
                                      ns_list: &mut Vec<OntologyNamespace>,
                                      ns_ids: &mut HashSet<String>,
                                      adj: &mut Vec<String>|
         -> Option<String> {
            if iri.starts_with(OWL_NS) || iri.starts_with(RDFS_NS) || iri.starts_with(XSD_NS) {
                return None;
            }
            if let Some(&idx) = c_map.get(iri) {
                return Some(c_vec[idx].id.clone());
            }
            let local = iri_local_name(iri);
            let base_id = format!("concept.{}", slug(&local));
            let mut cid = base_id.clone();
            let mut seq = 2usize;
            while !c_ids.insert(cid.clone()) {
                cid = format!("{base_id}_{seq}");
                seq += 1;
            }
            let ns = resolve_item_ns(iri, None, ns_list, ns_ids);
            let idx = c_vec.len();
            c_map.insert(iri.to_string(), idx);
            c_vec.push(OntologyConcept {
                id: cid.clone(),
                name: local.clone(),
                description: String::new(),
                synonyms: Vec::new(),
                namespace: ns,
                extends: None,
                keyless: true,
                key_type: String::new(),
                properties: Vec::new(),
                shared_property_refs: Vec::new(),
                bindings: Vec::new(),
                state: "auto".to_string(),
                locked: false,
                provenance: prov.clone(),
            });
            if !adj.iter().any(|x| x.contains(&local)) {
                adj.push(format!(
                    "Created keyless concept for object property endpoint '{local}'"
                ));
            }
            Some(cid)
        };

        let from_cid = dom_iris.first().and_then(|iri| {
            ensure_concept_for_iri(
                iri,
                &mut concept_iri_to_idx,
                &mut concepts,
                &mut used_concept_ids,
                &mut namespaces,
                &mut ns_id_set,
                &mut report.adjusted,
            )
        });
        let to_cid = rng_iris.first().and_then(|iri| {
            ensure_concept_for_iri(
                iri,
                &mut concept_iri_to_idx,
                &mut concepts,
                &mut used_concept_ids,
                &mut namespaces,
                &mut ns_id_set,
                &mut report.adjusted,
            )
        });

        let concept_id = explicit_cid
            .filter(|cid| used_concept_ids.contains(cid))
            .or_else(|| from_cid.clone())
            .or_else(|| to_cid.clone());
        let Some(concept_id) = concept_id else {
            push_unique(
                &mut report.adjusted,
                format!(
                    "Skipped unbound owl:ObjectProperty '{}' without rdfs:domain or rdfs:range",
                    iri_local_name(s)
                ),
            );
            continue;
        };

        let local = iri_local_name(s);
        let base_lid = explicit_id
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| format!("link.{}", slug(&local)));
        let mut lid = base_lid.clone();
        let mut seq = 2usize;
        while !used_link_ids.insert(lid.clone()) {
            lid = format!("{base_lid}_{seq}");
            seq += 1;
        }

        let predicate = get_lit(s, &format!("{OFO_NS}predicate"))
            .or_else(|| get_lit(s, RDFS_LABEL))
            .filter(|v| !v.trim().is_empty())
            .or_else(|| Some(local.clone()));
        let inverse_predicate = get_lit(s, &format!("{OFO_NS}inversePredicate"))
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                get_all(s, OWL_INVERSE_OF)
                    .into_iter()
                    .find(|o| o.is_named_iri())
                    .map(|o| {
                        get_lit(o.as_str(), RDFS_LABEL)
                            .filter(|v| !v.trim().is_empty())
                            .unwrap_or_else(|| iri_local_name(o.as_str()))
                    })
            });

        let scope = match get_lit(s, &format!("{OFO_NS}scope")).as_deref() {
            Some(sc @ ("cross_model" | "intra_model")) => Some(sc.to_string()),
            _ => Some("intra_model".to_string()),
        };
        let join_table_free = get_lit(s, &format!("{OFO_NS}joinTableFree"))
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        let cardinality = match get_lit(s, &format!("{OFO_NS}cardinality")).as_deref() {
            Some(c @ ("1:1" | "1:N" | "N:1" | "M:N")) => c.to_string(),
            _ => "1:N".to_string(),
        };
        let join_safety = match get_lit(s, &format!("{OFO_NS}joinSafety")).as_deref() {
            Some(js @ ("safe_treatas" | "steward_only")) => js.to_string(),
            _ => "steward_only".to_string(),
        };
        let state = normalize_state(get_lit(s, &format!("{OFO_NS}state")).as_deref());
        let ns = resolve_item_ns(
            s,
            get_lit(s, &format!("{OFO_NS}namespace")),
            &mut namespaces,
            &mut ns_id_set,
        );

        let raw_from_m = get_lit(s, &format!("{OFO_NS}fromModel"));
        let raw_to_m = get_lit(s, &format!("{OFO_NS}toModel"));
        let from_model = match raw_from_m {
            Some(m) if model_id_set.contains(&m) => m,
            _ => {
                used_placeholder_model = true;
                placeholder_model_id.clone()
            }
        };
        let to_model = match raw_to_m {
            Some(m) if model_id_set.contains(&m) => m,
            _ => {
                used_placeholder_model = true;
                placeholder_model_id.clone()
            }
        };
        let from_table = get_lit(s, &format!("{OFO_NS}fromTable")).unwrap_or_else(|| {
            from_cid
                .as_deref()
                .and_then(|cid| concepts.iter().find(|c| c.id == cid).map(|c| c.name.clone()))
                .unwrap_or_else(|| "UnboundFrom".to_string())
        });
        let from_column =
            get_lit(s, &format!("{OFO_NS}fromColumn")).unwrap_or_else(|| "Key".to_string());
        let to_table = get_lit(s, &format!("{OFO_NS}toTable")).unwrap_or_else(|| {
            to_cid
                .as_deref()
                .and_then(|cid| concepts.iter().find(|c| c.id == cid).map(|c| c.name.clone()))
                .unwrap_or_else(|| "UnboundTo".to_string())
        });
        let to_column =
            get_lit(s, &format!("{OFO_NS}toColumn")).unwrap_or_else(|| "Key".to_string());

        links.push(OntologyLink {
            id: lid,
            concept_id,
            namespace: ns,
            predicate,
            inverse_predicate,
            from_concept_id: from_cid,
            to_concept_id: to_cid,
            scope,
            join_table_free,
            description: get_lit(s, RDFS_COMMENT).unwrap_or_default(),
            from: ColumnRef {
                model_id: from_model,
                table: from_table,
                column: from_column,
            },
            to: ColumnRef {
                model_id: to_model,
                table: to_table,
                column: to_column,
            },
            cardinality,
            join_safety,
            xref: None,
            grain_rule: None,
            verification: LinkVerification {
                overlap_pct: 0.0,
                from_unique_pct: 0.0,
                to_unique_pct: 0.0,
                null_key_pct: 0.0,
                coincidence_passed: true,
                verified_at: now.clone(),
            },
            state,
            locked: false,
            provenance: prov.clone(),
        });
    }

    if used_placeholder_model && model_id_set.insert(placeholder_model_id.clone()) {
        models.push(OntologyModel {
            model_id: placeholder_model_id.clone(),
            workspace_id: "ws-imported".to_string(),
            workspace_name: "Imported RDF".to_string(),
            name: "Imported_RDF_Placeholder".to_string(),
            domain: "Imported".to_string(),
            namespace: None,
            status: "working".to_string(),
            default_date_column: None,
            schema_hash: "imported-rdf".to_string(),
            refresh_gen: "import-1".to_string(),
            locked: false,
            quality: None,
        });
        push_unique(
            &mut report.adjusted,
            format!(
                "Synthesized placeholder model '{placeholder_model_id}' for unbound imported owl:ObjectProperty links"
            ),
        );
    }

    // 8. Metrics (ofo:Metric)
    let mut metrics: Vec<OntologyMetric> = Vec::new();
    let mut used_metric_ids: HashSet<String> = HashSet::new();
    for s in &subject_order {
        if s.starts_with("_:") || !has_type(s, &format!("{OFO_NS}Metric")) {
            continue;
        }
        let local = iri_local_name(s);
        let name = get_lit(s, RDFS_LABEL)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| local.clone());
        let base_mid = get_lit(s, &format!("{OFO_NS}id"))
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| format!("metric.{}", slug(&local)));
        let mut mid = base_mid.clone();
        let mut seq = 2usize;
        while !used_metric_ids.insert(mid.clone()) {
            mid = format!("{base_mid}_{seq}");
            seq += 1;
        }
        let additivity = match get_lit(s, &format!("{OFO_NS}additivity")).as_deref() {
            Some(a @ ("additive" | "semi_additive_time" | "non_additive")) => a.to_string(),
            _ => "additive".to_string(),
        };
        let blocked_ops = match additivity.as_str() {
            "non_additive" => vec!["sum".to_string(), "driver_share".to_string()],
            "semi_additive_time" => vec!["sum_over_time".to_string()],
            _ => Vec::new(),
        };
        let synonyms: Vec<String> = get_all(s, SKOS_ALT_LABEL)
            .into_iter()
            .map(|o| o.as_str().to_string())
            .filter(|v| !v.trim().is_empty())
            .collect();
        synonym_count += synonyms.len();
        let owner_model_id = get_lit(s, &format!("{OFO_NS}ownerModel"))
            .filter(|om| model_id_set.contains(om));
        let ns = resolve_item_ns(
            s,
            get_lit(s, &format!("{OFO_NS}namespace")),
            &mut namespaces,
            &mut ns_id_set,
        );
        metrics.push(OntologyMetric {
            id: mid,
            name,
            description: get_lit(s, RDFS_COMMENT).unwrap_or_default(),
            synonyms,
            namespace: ns,
            unit: get_lit(s, &format!("{OFO_NS}unit")),
            polarity: get_lit(s, &format!("{OFO_NS}polarity")),
            owner_model_id,
            owner_team: None,
            safety: MetricSafety {
                additivity,
                blocked_ops,
                detected_by: "steward".to_string(),
            },
            bindings: Vec::new(),
            state: normalize_state(get_lit(s, &format!("{OFO_NS}state")).as_deref()),
            locked: false,
            provenance: prov.clone(),
        });
    }

    // 9. Business Rules (ofo:BusinessRule)
    let mut rules: Vec<OntologyRule> = Vec::new();
    let mut used_rule_ids: HashSet<String> = HashSet::new();
    let model_names_ci: HashSet<String> = models.iter().map(|m| m.name.to_lowercase()).collect();
    let model_ids_ci: HashSet<String> = models.iter().map(|m| m.model_id.to_lowercase()).collect();
    let ns_aliases_ci: HashSet<String> = namespaces
        .iter()
        .flat_map(|n| {
            let mut v = vec![n.id.to_lowercase(), n.name.to_lowercase()];
            if let Some(s) = n.id.to_lowercase().strip_prefix("ns.") {
                v.push(s.to_string());
            }
            v
        })
        .collect();

    for s in &subject_order {
        if s.starts_with("_:") || !has_type(s, &format!("{OFO_NS}BusinessRule")) {
            continue;
        }
        let local = iri_local_name(s);
        let name = get_lit(s, RDFS_LABEL)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| local.clone());
        let statement = get_lit(s, &format!("{OFO_NS}statement"))
            .or_else(|| get_lit(s, RDFS_COMMENT))
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| name.clone());
        let base_rid = get_lit(s, &format!("{OFO_NS}id"))
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| format!("rule.{}", slug(&local)));
        let mut rid = base_rid.clone();
        let mut seq = 2usize;
        while !used_rule_ids.insert(rid.clone()) {
            rid = format!("{base_rid}_{seq}");
            seq += 1;
        }
        let scope = match get_lit(s, &format!("{OFO_NS}scope")).as_deref() {
            Some(sc @ ("global" | "namespace" | "model" | "concept" | "metric" | "link")) => {
                sc.to_string()
            }
            _ => "global".to_string(),
        };
        let severity = match get_lit(s, &format!("{OFO_NS}severity")).as_deref() {
            Some(sv @ ("info" | "guidance" | "must")) => sv.to_string(),
            _ => "guidance".to_string(),
        };
        let ns = resolve_item_ns(
            s,
            get_lit(s, &format!("{OFO_NS}namespace")),
            &mut namespaces,
            &mut ns_id_set,
        );
        let raw_targets: Vec<String> = get_all(s, &format!("{OFO_NS}target"))
            .into_iter()
            .map(|o| o.as_str().trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        let mut valid_targets = Vec::new();
        for t in raw_targets {
            let ok = if t.starts_with("metric.") {
                used_metric_ids.contains(&t)
            } else if t.starts_with("concept.") {
                used_concept_ids.contains(&t)
            } else if t.starts_with("link.") {
                used_link_ids.contains(&t)
            } else if t.starts_with("ns.") {
                ns_id_set.contains(&t)
            } else if scope == "namespace" && !namespaces.is_empty() {
                ns_id_set.contains(&t) || ns_aliases_ci.contains(&t.to_lowercase())
            } else if scope == "model" {
                model_ids_ci.contains(&t.to_lowercase())
                    || model_names_ci.contains(&t.to_lowercase())
            } else if scope == "link" {
                used_link_ids.contains(&t)
            } else {
                true
            };
            if ok {
                valid_targets.push(t);
            } else {
                push_unique(
                    &mut report.adjusted,
                    format!("Dropped unresolved rule target '{t}' on rule '{rid}'"),
                );
            }
        }
        let tags: Vec<String> = get_all(s, &format!("{OFO_NS}tag"))
            .into_iter()
            .map(|o| o.as_str().to_string())
            .filter(|v| !v.trim().is_empty())
            .collect();
        rules.push(OntologyRule {
            id: rid,
            name,
            statement,
            namespace: ns,
            scope,
            targets: valid_targets,
            severity,
            tags,
            state: normalize_state(get_lit(s, &format!("{OFO_NS}state")).as_deref()),
            locked: false,
            provenance: prov.clone(),
        });
    }

    // Populate report.preserved & counts
    if !namespaces.is_empty() {
        push_unique(
            &mut report.preserved,
            format!("{} namespace(s) imported", namespaces.len()),
        );
    }
    if !concepts.is_empty() {
        push_unique(
            &mut report.preserved,
            format!("{} class(es) imported as concepts", concepts.len()),
        );
    }
    if extends_count > 0 {
        push_unique(
            &mut report.preserved,
            format!("{extends_count} rdfs:subClassOf inheritance link(s) preserved"),
        );
    }
    if !shared_properties.is_empty() || attached_prop_count > 0 {
        push_unique(
            &mut report.preserved,
            format!(
                "{} shared datatype property(ies) and {} concept property attachment(s) preserved",
                shared_properties.len(),
                attached_prop_count
            ),
        );
    }
    if !links.is_empty() {
        push_unique(
            &mut report.preserved,
            format!("{} owl:ObjectProperty semantic relationship(s) preserved", links.len()),
        );
    }
    if synonym_count > 0 {
        push_unique(
            &mut report.preserved,
            format!("{synonym_count} skos:altLabel synonym(s) preserved"),
        );
    }
    if !metrics.is_empty() {
        push_unique(
            &mut report.preserved,
            format!("{} ofo:Metric definition(s) preserved", metrics.len()),
        );
    }
    if !rules.is_empty() {
        push_unique(
            &mut report.preserved,
            format!("{} ofo:BusinessRule definition(s) preserved", rules.len()),
        );
    }

    report.counts = ImportCounts {
        namespaces: namespaces.len(),
        shared_properties: shared_properties.len(),
        concepts: concepts.len(),
        properties: concepts.iter().map(|c| c.properties.len()).sum(),
        links: links.len(),
        metrics: metrics.len(),
        rules: rules.len(),
        unsupported_axioms: report.unsupported.len(),
    };

    let mut ont = VirtualOntology {
        schema_version: "1.0".to_string(),
        version: ont_version,
        generated_at: ont_generated_at,
        sha256: None,
        namespaces,
        shared_properties,
        models,
        concepts,
        metrics,
        links,
        rules,
    };
    let digest = sha256_hex(&serde_json::to_string(&ont).unwrap_or_default());
    ont.sha256 = Some(digest);
    let val_json = serde_json::to_value(&ont)?;
    crate::onelake::assert_metadata_only(&val_json)?;

    Ok((ont, report))
}

fn normalize_state(raw: Option<&str>) -> String {
    match raw {
        Some(s @ ("auto" | "certified" | "conflicted")) => s.to_string(),
        _ => "auto".to_string(),
    }
}

// ============================================================================
// App Exact-Draft Patching, Conflict Radar, & Plain-English Plan Summary (v1.9.0)
// ============================================================================

/// Alias for the JSON change plan returned by `plan_ontology_change`.
pub type OntologyChangePlan = Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OntologyRuleDraft {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub statement: String,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub severity: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub locked: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OntologyDraftPatch {
    UpdateConcept {
        id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        namespace: Option<String>,
        #[serde(default)]
        extends: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        synonyms: Option<Vec<String>>,
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        locked: Option<bool>,
    },
    UpdateMetric {
        id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        namespace: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        synonyms: Option<Vec<String>>,
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        locked: Option<bool>,
    },
    UpsertRule {
        rule: OntologyRuleDraft,
    },
    DeleteRule {
        id: String,
    },
    AddSynonym {
        target_kind: String,
        target_id: String,
        synonym: String,
    },
    ResolveConflict {
        action: String,
        winner_id: String,
        #[serde(default)]
        loser_id: Option<String>,
        #[serde(default)]
        new_name: Option<String>,
    },
    UpdateLink {
        id: String,
        #[serde(default)]
        predicate: Option<String>,
        #[serde(default)]
        inverse_predicate: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        locked: Option<bool>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConflict {
    pub id: String,
    pub kind: String, // duplicate_metric | formula_drift
    pub title: String,
    pub left_id: String,
    pub right_id: String,
    pub summary: String,
}

fn validate_state_str(state: &str) -> Result<String> {
    let s = state.trim().to_lowercase();
    match s.as_str() {
        "auto" | "certified" | "conflicted" => Ok(s),
        _ => anyhow::bail!(
            "Invalid state '{}'; expected 'auto', 'certified', or 'conflicted'",
            state
        ),
    }
}

fn normalize_synonyms(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_lowercase()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn opt_trimmed(raw: String) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn stamp_steward_provenance(prov: &mut Provenance, now: &str) {
    prov.source = "steward".to_string();
    prov.updated_at = now.to_string();
}

/// Apply allowlisted UI/steward draft patches cleanly onto a clone of `base`,
/// updating item provenance, computing a fresh distinct `version` and 64-hex `sha256`,
/// enforcing `assert_metadata_only`, and preserving all unrelated items verbatim.
pub fn apply_draft_patches(
    base: &VirtualOntology,
    patches: &[OntologyDraftPatch],
) -> Result<VirtualOntology> {
    let mut cand = base.clone();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    for patch in patches {
        match patch {
            OntologyDraftPatch::UpdateConcept {
                id,
                name,
                namespace,
                extends,
                description,
                synonyms,
                state,
                locked,
            } => {
                let concept = cand
                    .concepts
                    .iter_mut()
                    .find(|c| c.id == *id)
                    .ok_or_else(|| anyhow::anyhow!("Concept '{}' not found", id))?;
                if let Some(n) = name {
                    let t = n.trim();
                    if t.is_empty() {
                        anyhow::bail!("Concept '{}' name cannot be empty", id);
                    }
                    concept.name = t.to_string();
                }
                if let Some(ns) = namespace {
                    concept.namespace = opt_trimmed(ns.clone());
                }
                if let Some(ext) = extends {
                    concept.extends = opt_trimmed(ext.clone());
                }
                if let Some(desc) = description {
                    concept.description = desc.trim().to_string();
                }
                if let Some(syns) = synonyms {
                    concept.synonyms = normalize_synonyms(syns.clone());
                }
                if let Some(st) = state {
                    concept.state = validate_state_str(st)?;
                }
                if let Some(lk) = locked {
                    concept.locked = *lk;
                }
                stamp_steward_provenance(&mut concept.provenance, &now);
            }
            OntologyDraftPatch::UpdateMetric {
                id,
                name,
                namespace,
                description,
                synonyms,
                state,
                locked,
            } => {
                let metric = cand
                    .metrics
                    .iter_mut()
                    .find(|m| m.id == *id)
                    .ok_or_else(|| anyhow::anyhow!("Metric '{}' not found", id))?;
                if let Some(n) = name {
                    let t = n.trim();
                    if t.is_empty() {
                        anyhow::bail!("Metric '{}' name cannot be empty", id);
                    }
                    metric.name = t.to_string();
                }
                if let Some(ns) = namespace {
                    metric.namespace = opt_trimmed(ns.clone());
                }
                if let Some(desc) = description {
                    metric.description = desc.trim().to_string();
                }
                if let Some(syns) = synonyms {
                    metric.synonyms = normalize_synonyms(syns.clone());
                }
                if let Some(st) = state {
                    metric.state = validate_state_str(st)?;
                }
                if let Some(lk) = locked {
                    metric.locked = *lk;
                }
                stamp_steward_provenance(&mut metric.provenance, &now);
            }
            OntologyDraftPatch::UpsertRule { rule } => {
                let r_name = rule.name.trim();
                let r_stmt = rule.statement.trim();
                if r_name.is_empty() {
                    anyhow::bail!("Rule name cannot be empty");
                }
                if r_stmt.is_empty() {
                    anyhow::bail!("Rule statement cannot be empty");
                }
                let r_id = if rule.id.trim().is_empty() {
                    let s = slug(r_name);
                    if s.is_empty() {
                        anyhow::bail!("Rule id cannot be empty");
                    }
                    format!("rule.{s}")
                } else {
                    rule.id.trim().to_string()
                };
                let r_scope = match rule
                    .scope
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("global")
                {
                    s @ ("global" | "namespace" | "model" | "concept" | "metric" | "link") => {
                        s.to_string()
                    }
                    other => anyhow::bail!("Invalid rule scope '{}'", other),
                };
                let r_sev = match rule
                    .severity
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("guidance")
                {
                    s @ ("info" | "guidance" | "must") => s.to_string(),
                    other => anyhow::bail!("Invalid rule severity '{}'", other),
                };
                let r_state = match rule
                    .state
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(st) => validate_state_str(st)?,
                    None => "certified".to_string(),
                };
                let targets: Vec<String> = rule
                    .targets
                    .iter()
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect();
                let tags = normalize_synonyms(rule.tags.clone());
                let ns = rule.namespace.clone().and_then(opt_trimmed);

                if let Some(existing) = cand.rules.iter_mut().find(|r| r.id == r_id) {
                    existing.name = r_name.to_string();
                    existing.statement = r_stmt.to_string();
                    existing.namespace = ns;
                    existing.scope = r_scope;
                    existing.targets = targets;
                    existing.severity = r_sev;
                    existing.tags = tags;
                    existing.state = r_state;
                    if let Some(lk) = rule.locked {
                        existing.locked = lk;
                    }
                    stamp_steward_provenance(&mut existing.provenance, &now);
                } else {
                    cand.rules.push(OntologyRule {
                        id: r_id,
                        name: r_name.to_string(),
                        statement: r_stmt.to_string(),
                        namespace: ns,
                        scope: r_scope,
                        targets,
                        severity: r_sev,
                        tags,
                        state: r_state,
                        locked: rule.locked.unwrap_or(false),
                        provenance: Provenance {
                            source: "steward".to_string(),
                            updated_at: now.clone(),
                            actor: None,
                            decision_ref: None,
                        },
                    });
                }
            }
            OntologyDraftPatch::DeleteRule { id } => {
                let before = cand.rules.len();
                cand.rules.retain(|r| r.id != *id);
                if cand.rules.len() == before {
                    anyhow::bail!("Rule '{}' not found", id);
                }
            }
            OntologyDraftPatch::AddSynonym {
                target_kind,
                target_id,
                synonym,
            } => {
                let syn = synonym.trim();
                if syn.is_empty() {
                    anyhow::bail!("Synonym cannot be empty");
                }
                match target_kind.trim().to_lowercase().as_str() {
                    "metric" => {
                        let m = cand
                            .metrics
                            .iter_mut()
                            .find(|m| m.id == *target_id)
                            .ok_or_else(|| anyhow::anyhow!("Metric '{}' not found", target_id))?;
                        if !m.synonyms.iter().any(|s| s.eq_ignore_ascii_case(syn)) {
                            m.synonyms.push(syn.to_string());
                        }
                        stamp_steward_provenance(&mut m.provenance, &now);
                    }
                    "concept" => {
                        let c = cand
                            .concepts
                            .iter_mut()
                            .find(|c| c.id == *target_id)
                            .ok_or_else(|| anyhow::anyhow!("Concept '{}' not found", target_id))?;
                        if !c.synonyms.iter().any(|s| s.eq_ignore_ascii_case(syn)) {
                            c.synonyms.push(syn.to_string());
                        }
                        stamp_steward_provenance(&mut c.provenance, &now);
                    }
                    "shared_property" | "sharedproperty" => {
                        let sp = cand
                            .shared_properties
                            .iter_mut()
                            .find(|p| p.id == *target_id)
                            .ok_or_else(|| {
                                anyhow::anyhow!("Shared property '{}' not found", target_id)
                            })?;
                        if !sp.synonyms.iter().any(|s| s.eq_ignore_ascii_case(syn)) {
                            sp.synonyms.push(syn.to_string());
                        }
                        stamp_steward_provenance(&mut sp.provenance, &now);
                    }
                    other => {
                        anyhow::bail!(
                            "Invalid add_synonym target_kind '{}'; expected 'metric', 'concept', or 'shared_property'",
                            other
                        );
                    }
                }
            }
            OntologyDraftPatch::ResolveConflict {
                action,
                winner_id,
                loser_id,
                new_name,
            } => {
                let act = action.trim().to_lowercase();
                let winner_idx = cand
                    .metrics
                    .iter()
                    .position(|m| m.id == *winner_id)
                    .ok_or_else(|| anyhow::anyhow!("Winner metric '{}' not found", winner_id))?;
                let loser_idx = match loser_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != winner_id.as_str())
                {
                    Some(lid) => Some(
                        cand.metrics
                            .iter()
                            .position(|m| m.id == lid)
                            .ok_or_else(|| anyhow::anyhow!("Loser metric '{}' not found", lid))?,
                    ),
                    None => None,
                };

                match act.as_str() {
                    "same_thing" => {
                        if let Some(li) = loser_idx {
                            let loser = cand.metrics[li].clone();
                            let w = &mut cand.metrics[winner_idx];
                            for mut b in loser.bindings {
                                let exists = w.bindings.iter().any(|wb| {
                                    wb.model_id.eq_ignore_ascii_case(&b.model_id)
                                        && wb.measure.eq_ignore_ascii_case(&b.measure)
                                });
                                if !exists {
                                    b.role = "alternate".to_string();
                                    w.bindings.push(b);
                                }
                            }
                            if !loser.name.eq_ignore_ascii_case(&w.name)
                                && !w.synonyms.iter().any(|s| s.eq_ignore_ascii_case(&loser.name))
                            {
                                w.synonyms.push(loser.name);
                            }
                            for s in loser.synonyms {
                                if !w.synonyms.iter().any(|ws| ws.eq_ignore_ascii_case(&s)) {
                                    w.synonyms.push(s);
                                }
                            }
                            w.state = "certified".to_string();
                            w.provenance.decision_ref = Some("conflict_merged".to_string());
                            stamp_steward_provenance(&mut w.provenance, &now);
                            cand.metrics.remove(li);
                        } else {
                            let w = &mut cand.metrics[winner_idx];
                            w.state = "certified".to_string();
                            w.provenance.decision_ref = Some("conflict_merged".to_string());
                            stamp_steward_provenance(&mut w.provenance, &now);
                        }
                    }
                    "keep_both" => {
                        let w = &mut cand.metrics[winner_idx];
                        w.state = "certified".to_string();
                        w.provenance.decision_ref = Some("conflict_kept_both".to_string());
                        stamp_steward_provenance(&mut w.provenance, &now);
                        if let Some(li) = loser_idx {
                            let rename_to = new_name
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string)
                                .unwrap_or_else(|| {
                                    let l = &cand.metrics[li];
                                    let suffix = l
                                        .owner_team
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .or_else(|| {
                                            l.bindings.first().map(|b| b.model_id.as_str())
                                        })
                                        .unwrap_or("Alt");
                                    format!("{} ({})", l.name, suffix)
                                });
                            let l = &mut cand.metrics[li];
                            l.name = rename_to;
                            l.state = "certified".to_string();
                            l.provenance.decision_ref = Some("conflict_kept_both".to_string());
                            stamp_steward_provenance(&mut l.provenance, &now);
                        } else if let Some(rn) = new_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            cand.metrics[winner_idx].name = rn.to_string();
                        }
                    }
                    "make_official" => {
                        let w = &mut cand.metrics[winner_idx];
                        w.state = "certified".to_string();
                        if let Some(first_b) = w.bindings.first_mut() {
                            first_b.role = "canonical".to_string();
                        }
                        w.provenance.decision_ref = Some("conflict_official".to_string());
                        stamp_steward_provenance(&mut w.provenance, &now);
                        if let Some(li) = loser_idx {
                            let l = &mut cand.metrics[li];
                            if let Some(rn) = new_name
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                l.name = rn.to_string();
                            }
                            l.state = "auto".to_string();
                            for b in &mut l.bindings {
                                b.role = "alternate".to_string();
                            }
                            l.provenance.decision_ref = Some("conflict_official".to_string());
                            stamp_steward_provenance(&mut l.provenance, &now);
                        }
                    }
                    "dismiss" => {
                        let w = &mut cand.metrics[winner_idx];
                        if w.state == "conflicted" {
                            w.state = "auto".to_string();
                        }
                        w.provenance.decision_ref = Some("conflict_dismissed".to_string());
                        stamp_steward_provenance(&mut w.provenance, &now);
                        if let Some(li) = loser_idx {
                            let l = &mut cand.metrics[li];
                            if l.state == "conflicted" {
                                l.state = "auto".to_string();
                            }
                            l.provenance.decision_ref = Some("conflict_dismissed".to_string());
                            stamp_steward_provenance(&mut l.provenance, &now);
                        }
                    }
                    other => {
                        anyhow::bail!(
                            "Invalid resolve_conflict action '{}'; expected 'same_thing', 'keep_both', 'make_official', or 'dismiss'",
                            other
                        );
                    }
                }
            }
            OntologyDraftPatch::UpdateLink {
                id,
                predicate,
                inverse_predicate,
                description,
                state,
                locked,
            } => {
                let link = cand
                    .links
                    .iter_mut()
                    .find(|l| l.id == *id)
                    .ok_or_else(|| anyhow::anyhow!("Link '{}' not found", id))?;
                if let Some(p) = predicate {
                    link.predicate = opt_trimmed(p.clone());
                }
                if let Some(ip) = inverse_predicate {
                    link.inverse_predicate = opt_trimmed(ip.clone());
                }
                if let Some(desc) = description {
                    link.description = desc.trim().to_string();
                }
                if let Some(st) = state {
                    link.state = validate_state_str(st)?;
                }
                if let Some(lk) = locked {
                    link.locked = *lk;
                }
                stamp_steward_provenance(&mut link.provenance, &now);
            }
        }
    }

    cand.generated_at = now;
    cand.sha256 = None;
    let content_seed = sha256_hex(&serde_json::to_string(&cand)?);
    let ts_tag = chrono::Utc::now().format("%Y%m%d%H%M%S");
    cand.version = format!("v1-{}-{}", ts_tag, &content_seed[..8]);
    let digest = sha256_hex(&serde_json::to_string(&cand)?);
    cand.sha256 = Some(digest);

    let val_json = serde_json::to_value(&cand)?;
    crate::onelake::assert_metadata_only(&val_json)?;
    Ok(cand)
}

fn metric_team_label(m: &OntologyMetric, ont: &VirtualOntology) -> String {
    if let Some(team) = m.owner_team.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return team.to_string();
    }
    if let Some(ns_id) = m.namespace.as_deref() {
        if let Some(ns) = ont.namespaces.iter().find(|n| n.id == ns_id) {
            return ns.name.clone();
        }
    }
    if let Some(b) = m.bindings.first() {
        if let Some(om) = ont.models.iter().find(|om| om.model_id == b.model_id) {
            return om.name.clone();
        }
        return b.model_id.clone();
    }
    m.id.clone()
}

fn metric_is_resolved_conflict(m: &OntologyMetric) -> bool {
    matches!(
        m.provenance.decision_ref.as_deref(),
        Some("conflict_dismissed" | "conflict_official" | "conflict_merged")
    )
}

/// Detect plain-English metric conflicts in `ont` (same-name metrics with different `daxHash`
/// or `state == "conflicted"`, plus single-metric formula drift across bindings).
pub fn detect_app_conflicts(ont: &VirtualOntology) -> Vec<AppConflict> {
    let mut conflicts: Vec<AppConflict> = Vec::new();
    let mut covered_ids: HashSet<String> = HashSet::new();

    // 1. Group metrics by normalized lowercase name
    let mut by_name: BTreeMap<String, Vec<&OntologyMetric>> = BTreeMap::new();
    for m in &ont.metrics {
        by_name.entry(m.name.trim().to_lowercase()).or_default().push(m);
    }

    for group in by_name.values() {
        if group.len() < 2 {
            continue;
        }
        for i in 0..group.len() {
            for j in (i + 1)..group.len() {
                let left = group[i];
                let right = group[j];
                if metric_is_resolved_conflict(left) && metric_is_resolved_conflict(right) {
                    continue;
                }
                let left_hashes: HashSet<&str> = left
                    .bindings
                    .iter()
                    .filter_map(|b| b.dax_hash.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                    .collect();
                let right_hashes: HashSet<&str> = right
                    .bindings
                    .iter()
                    .filter_map(|b| b.dax_hash.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                    .collect();
                let hashes_differ = !left_hashes.is_empty()
                    && !right_hashes.is_empty()
                    && left_hashes != right_hashes;
                let any_conflicted = left.state == "conflicted" || right.state == "conflicted";
                if hashes_differ || any_conflicted {
                    let left_label = metric_team_label(left, ont);
                    let right_label = metric_team_label(right, ont);
                    let base_id = format!("conflict.{}", slug(&left.name));
                    let cid = if conflicts.iter().any(|c| c.id == base_id) {
                        format!("{base_id}.{}_{}", slug(&left.id), slug(&right.id))
                    } else {
                        base_id
                    };
                    conflicts.push(AppConflict {
                        id: cid,
                        kind: "duplicate_metric".to_string(),
                        title: format!(
                            "Two teams use the name {} for different things",
                            left.name
                        ),
                        left_id: left.id.clone(),
                        right_id: right.id.clone(),
                        summary: format!(
                            "{} and {} define {} with different DAX formulas.",
                            left_label, right_label, left.name
                        ),
                    });
                    covered_ids.insert(left.id.clone());
                    covered_ids.insert(right.id.clone());
                }
            }
        }
    }

    // 2. Single metrics marked conflicted or having multiple differing daxHashes across bindings
    for m in &ont.metrics {
        if covered_ids.contains(&m.id) || metric_is_resolved_conflict(m) {
            continue;
        }
        let distinct_hashes: HashSet<&str> = m
            .bindings
            .iter()
            .filter_map(|b| b.dax_hash.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .collect();
        if m.state == "conflicted" || distinct_hashes.len() >= 2 {
            let team = metric_team_label(m, ont);
            let base_id = format!("conflict.{}", slug(&m.id));
            let summary = if distinct_hashes.len() >= 2 {
                format!(
                    "{} has {} different DAX formulas across connected models.",
                    m.name,
                    distinct_hashes.len()
                )
            } else {
                format!(
                    "{} in {} is flagged as conflicted and needs a steward decision.",
                    m.name, team
                )
            };
            conflicts.push(AppConflict {
                id: base_id,
                kind: "formula_drift".to_string(),
                title: format!("{} has conflicting formulas across models", m.name),
                left_id: m.id.clone(),
                right_id: m.id.clone(),
                summary,
            });
        }
    }

    conflicts.sort_by(|a, b| a.id.cmp(&b.id));
    conflicts
}

fn extract_id_from_label(raw: &str) -> String {
    if let (Some(open), Some(close)) = (raw.rfind('('), raw.rfind(')')) {
        if open + 1 < close {
            return raw[open + 1..close].trim().to_string();
        }
    }
    raw.trim().to_string()
}

/// Produce plain-English impact summary lists from `plan_ontology_change` + `OntologyGraph::impact_graph`:
/// returns `(affected_ids, affected_models, protected_hits, plain_summary)`.
pub fn summarize_plan_plain(
    plan: &OntologyChangePlan,
    ont: &VirtualOntology,
) -> (Vec<String>, Vec<String>, Vec<String>, String) {
    let mut affected_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut affected_models: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut protected_hits: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    let blast = &plan["blast_radius"];
    let push_arr = |key: &str, out: &mut std::collections::BTreeSet<String>| {
        if let Some(arr) = blast.get(key).and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    if !s.trim().is_empty() {
                        out.insert(s.trim().to_string());
                    }
                }
            }
        }
    };

    push_arr("affected_namespaces", &mut affected_ids);
    push_arr("affected_shared_properties", &mut affected_ids);
    push_arr("affected_concepts", &mut affected_ids);
    push_arr("affected_links", &mut affected_ids);
    push_arr("affected_rules", &mut affected_ids);

    // Map affected_metrics (stored by name in plan_ontology_change) back to metric IDs
    if let Some(arr) = blast.get("affected_metrics").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.as_str() {
                let mut matched = false;
                for m in &ont.metrics {
                    if m.id == name || m.name.eq_ignore_ascii_case(name) {
                        affected_ids.insert(m.id.clone());
                        matched = true;
                    }
                }
                if !matched && !name.trim().is_empty() {
                    affected_ids.insert(name.trim().to_string());
                }
            }
        }
    }

    // Extract clean model IDs from "Name (model-id)" labels
    if let Some(arr) = blast.get("affected_models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(raw) = item.as_str() {
                let mid = extract_id_from_label(raw);
                if !mid.is_empty() {
                    affected_models.insert(mid);
                }
            }
        }
    }

    // Expand downstream blast radius via < 2 ms in-memory OntologyGraph::impact_graph
    let seeds: Vec<String> = affected_ids
        .iter()
        .chain(affected_models.iter())
        .cloned()
        .collect();
    if !seeds.is_empty() {
        let graph = OntologyGraph::build(ont);
        for seed in &seeds {
            let imp = graph.impact_graph(ont, seed, 4);
            if !imp["found"].as_bool().unwrap_or(false) {
                continue;
            }
            for k in ["concepts", "metrics", "rules"] {
                if let Some(arr) = imp.get(k).and_then(|v| v.as_array()) {
                    for v in arr {
                        if let Some(s) = v.as_str() {
                            affected_ids.insert(s.to_string());
                        }
                    }
                }
            }
            if let Some(arr) = imp.get("models").and_then(|v| v.as_array()) {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        affected_models.insert(s.to_string());
                    }
                }
            }
        }
    }

    // Collect protected (locked) hits from plan.locked_violations and from locked affected items in ont
    if let Some(arr) = plan.get("locked_violations").and_then(|v| v.as_array()) {
        for v in arr {
            if let Some(msg) = v.as_str() {
                let id = extract_id_from_label(msg);
                if !id.is_empty() {
                    protected_hits.insert(id);
                }
            }
        }
    }
    let locked_ids: HashSet<&str> = ont
        .namespaces
        .iter()
        .filter(|x| x.locked)
        .map(|x| x.id.as_str())
        .chain(ont.shared_properties.iter().filter(|x| x.locked).map(|x| x.id.as_str()))
        .chain(ont.models.iter().filter(|x| x.locked).map(|x| x.model_id.as_str()))
        .chain(ont.concepts.iter().filter(|x| x.locked).map(|x| x.id.as_str()))
        .chain(ont.metrics.iter().filter(|x| x.locked).map(|x| x.id.as_str()))
        .chain(ont.links.iter().filter(|x| x.locked).map(|x| x.id.as_str()))
        .chain(ont.rules.iter().filter(|x| x.locked).map(|x| x.id.as_str()))
        .collect();
    for id in affected_ids.iter().chain(affected_models.iter()) {
        if locked_ids.contains(id.as_str()) {
            protected_hits.insert(id.clone());
        }
    }

    let official_metrics_hit = ont
        .metrics
        .iter()
        .filter(|m| m.state == "certified" && affected_ids.contains(&m.id))
        .count();
    let total_metrics_hit = ont
        .metrics
        .iter()
        .filter(|m| affected_ids.contains(&m.id))
        .count();

    let affected_ids_vec: Vec<String> = affected_ids.into_iter().collect();
    let affected_models_vec: Vec<String> = affected_models.into_iter().collect();
    let protected_hits_vec: Vec<String> = protected_hits.into_iter().collect();

    let plain_summary = if affected_ids_vec.is_empty() && affected_models_vec.is_empty() {
        "No changes detected in this draft.".to_string()
    } else {
        let mut parts: Vec<String> = Vec::new();
        if official_metrics_hit > 0 {
            let m_word = if official_metrics_hit == 1 { "metric" } else { "metrics" };
            let mod_cnt = affected_models_vec.len();
            let mod_word = if mod_cnt == 1 { "model" } else { "models" };
            if mod_cnt > 0 {
                parts.push(format!(
                    "Affects {} official {} in {} {}.",
                    official_metrics_hit, m_word, mod_cnt, mod_word
                ));
            } else {
                parts.push(format!("Affects {} official {}.", official_metrics_hit, m_word));
            }
        } else if total_metrics_hit > 0 {
            let m_word = if total_metrics_hit == 1 { "metric" } else { "metrics" };
            let mod_cnt = affected_models_vec.len();
            let mod_word = if mod_cnt == 1 { "model" } else { "models" };
            if mod_cnt > 0 {
                parts.push(format!(
                    "Affects {} {} in {} {}.",
                    total_metrics_hit, m_word, mod_cnt, mod_word
                ));
            } else {
                parts.push(format!("Affects {} {}.", total_metrics_hit, m_word));
            }
        } else {
            let n = affected_ids_vec.len().max(affected_models_vec.len());
            let item_word = if n == 1 { "item" } else { "items" };
            let mod_cnt = affected_models_vec.len();
            let mod_word = if mod_cnt == 1 { "model" } else { "models" };
            if mod_cnt > 0 {
                parts.push(format!(
                    "Affects {} ontology {} across {} {}.",
                    n, item_word, mod_cnt, mod_word
                ));
            } else {
                parts.push(format!("Affects {} ontology {}.", n, item_word));
            }
        }
        if !protected_hits_vec.is_empty() {
            let p = protected_hits_vec.len();
            let p_verb = if p == 1 { "is" } else { "are" };
            parts.push(format!("{} {} protected.", p, p_verb));
        }
        parts.join(" ")
    };

    (
        affected_ids_vec,
        affected_models_vec,
        protected_hits_vec,
        plain_summary,
    )
}

/// Built-in sample Virtual Ontology used when `--ui` starts with zero `--ontology` source
/// and no locally cached Fabric models so the interactive app works out of the box with 0 DAX queries.
pub fn sample_app_ontology() -> VirtualOntology {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let prov = Provenance {
        source: "steward".to_string(),
        updated_at: now.clone(),
        actor: Some("Sample Steward".to_string()),
        decision_ref: None,
    };
    let mut ont = VirtualOntology {
        schema_version: "1.0".to_string(),
        version: "v1-sample".to_string(),
        generated_at: now.clone(),
        sha256: None,
        namespaces: vec![
            OntologyNamespace {
                id: "ns.finance".to_string(),
                name: "Finance".to_string(),
                description: "Certified financial reporting terms and rules.".to_string(),
                owner_team: Some("Finance".to_string()),
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
            OntologyNamespace {
                id: "ns.sales".to_string(),
                name: "Sales".to_string(),
                description: "Commercial pipeline and order terms.".to_string(),
                owner_team: Some("Sales".to_string()),
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
        ],
        shared_properties: vec![SharedProperty {
            id: "prop.currency".to_string(),
            name: "Currency Code".to_string(),
            data_type: "String".to_string(),
            description: "ISO 4217 currency code for monetary figures.".to_string(),
            synonyms: vec!["currency".to_string(), "ccy".to_string()],
            unit: None,
            state: "certified".to_string(),
            locked: false,
            provenance: prov.clone(),
        }],
        models: vec![
            OntologyModel {
                model_id: "sample-finance".to_string(),
                workspace_id: "ws-sample".to_string(),
                workspace_name: "Sample Workspace".to_string(),
                name: "Finance_SM".to_string(),
                domain: "Finance".to_string(),
                namespace: Some("ns.finance".to_string()),
                status: "certified".to_string(),
                default_date_column: Some("'Calendar'[Date]".to_string()),
                schema_hash: sha256_hex("sample-finance-v1"),
                refresh_gen: now.clone(),
                locked: false,
                quality: None,
            },
            OntologyModel {
                model_id: "sample-sales".to_string(),
                workspace_id: "ws-sample".to_string(),
                workspace_name: "Sample Workspace".to_string(),
                name: "Sales_SM".to_string(),
                domain: "Sales".to_string(),
                namespace: Some("ns.sales".to_string()),
                status: "promoted".to_string(),
                default_date_column: Some("'Calendar'[Date]".to_string()),
                schema_hash: sha256_hex("sample-sales-v1"),
                refresh_gen: now.clone(),
                locked: false,
                quality: None,
            },
        ],
        concepts: vec![
            OntologyConcept {
                id: "concept.customer".to_string(),
                name: "Customer".to_string(),
                description: "An account that buys products or services.".to_string(),
                synonyms: vec!["client".to_string(), "account".to_string()],
                namespace: Some("ns.sales".to_string()),
                extends: None,
                keyless: false,
                key_type: "String".to_string(),
                properties: vec![],
                shared_property_refs: vec!["prop.currency".to_string()],
                bindings: vec![
                    ConceptBinding {
                        model_id: "sample-finance".to_string(),
                        table: "DimCustomer".to_string(),
                        key_column: "CustomerId".to_string(),
                        label_column: Some("CustomerName".to_string()),
                        parent_column: None,
                        source_binding: None,
                    },
                    ConceptBinding {
                        model_id: "sample-sales".to_string(),
                        table: "Customer".to_string(),
                        key_column: "CustomerId".to_string(),
                        label_column: Some("CustomerName".to_string()),
                        parent_column: None,
                        source_binding: None,
                    },
                ],
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
            OntologyConcept {
                id: "concept.enterprise_customer".to_string(),
                name: "Enterprise Customer".to_string(),
                description: "A large customer account with an annual contract.".to_string(),
                synonyms: vec!["enterprise".to_string(), "key account".to_string()],
                namespace: Some("ns.finance".to_string()),
                extends: Some("concept.customer".to_string()),
                keyless: false,
                key_type: "String".to_string(),
                properties: vec![],
                shared_property_refs: vec![],
                bindings: vec![ConceptBinding {
                    model_id: "sample-finance".to_string(),
                    table: "DimCustomer".to_string(),
                    key_column: "CustomerId".to_string(),
                    label_column: Some("CustomerName".to_string()),
                    parent_column: None,
                    source_binding: None,
                }],
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
            OntologyConcept {
                id: "concept.order".to_string(),
                name: "Order".to_string(),
                description: "A confirmed customer purchase order.".to_string(),
                synonyms: vec!["sales order".to_string()],
                namespace: Some("ns.sales".to_string()),
                extends: None,
                keyless: false,
                key_type: "String".to_string(),
                properties: vec![],
                shared_property_refs: vec![],
                bindings: vec![ConceptBinding {
                    model_id: "sample-sales".to_string(),
                    table: "FactOrder".to_string(),
                    key_column: "OrderId".to_string(),
                    label_column: None,
                    parent_column: None,
                    source_binding: None,
                }],
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
            OntologyConcept {
                id: "concept.product".to_string(),
                name: "Product".to_string(),
                description: "An item or service offered for sale.".to_string(),
                synonyms: vec!["sku".to_string(), "item".to_string()],
                namespace: Some("ns.sales".to_string()),
                extends: None,
                keyless: false,
                key_type: "String".to_string(),
                properties: vec![],
                shared_property_refs: vec![],
                bindings: vec![ConceptBinding {
                    model_id: "sample-sales".to_string(),
                    table: "DimProduct".to_string(),
                    key_column: "ProductId".to_string(),
                    label_column: Some("ProductName".to_string()),
                    parent_column: None,
                    source_binding: None,
                }],
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
        ],
        metrics: vec![
            OntologyMetric {
                id: "metric.net_sales_finance".to_string(),
                name: "Net Sales".to_string(),
                description: "Gross invoiced sales minus returns and rebates.".to_string(),
                synonyms: vec!["revenue".to_string(), "net revenue".to_string()],
                namespace: Some("ns.finance".to_string()),
                unit: Some("currency".to_string()),
                polarity: Some("higher_is_better".to_string()),
                owner_model_id: Some("sample-finance".to_string()),
                owner_team: Some("Finance".to_string()),
                safety: MetricSafety {
                    additivity: "additive".to_string(),
                    blocked_ops: vec![],
                    detected_by: "steward".to_string(),
                },
                bindings: vec![MetricBinding {
                    model_id: "sample-finance".to_string(),
                    table: "FactLedger".to_string(),
                    measure: "Net Sales".to_string(),
                    role: "canonical".to_string(),
                    grain: Some("day".to_string()),
                    default_date_axis: Some("'Calendar'[Date]".to_string()),
                    dax_hash: Some(sha256_hex("SUM(FactLedger[Gross]) - SUM(FactLedger[Rebates])")),
                    model_hash: None,
                    evidence_tier: Some("certified".to_string()),
                    formula_summary: Some("Gross sales minus rebates".to_string()),
                    verified_at: Some(now.clone()),
                }],
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
            OntologyMetric {
                id: "metric.net_sales_sales".to_string(),
                name: "Net Sales".to_string(),
                description: "Booked order value before rebates.".to_string(),
                synonyms: vec!["bookings".to_string()],
                namespace: Some("ns.sales".to_string()),
                unit: Some("currency".to_string()),
                polarity: Some("higher_is_better".to_string()),
                owner_model_id: Some("sample-sales".to_string()),
                owner_team: Some("Sales".to_string()),
                safety: MetricSafety {
                    additivity: "additive".to_string(),
                    blocked_ops: vec![],
                    detected_by: "steward".to_string(),
                },
                bindings: vec![MetricBinding {
                    model_id: "sample-sales".to_string(),
                    table: "FactOrder".to_string(),
                    measure: "Net Sales".to_string(),
                    role: "alternate".to_string(),
                    grain: Some("day".to_string()),
                    default_date_axis: Some("'Calendar'[Date]".to_string()),
                    dax_hash: Some(sha256_hex("SUM(FactOrder[OrderValue])")),
                    model_hash: None,
                    evidence_tier: Some("auto".to_string()),
                    formula_summary: Some("Booked order value".to_string()),
                    verified_at: Some(now.clone()),
                }],
                state: "conflicted".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
        ],
        links: vec![
            OntologyLink {
                id: "link.customer.places.order".to_string(),
                concept_id: "concept.customer".to_string(),
                namespace: Some("ns.sales".to_string()),
                predicate: Some("places".to_string()),
                inverse_predicate: Some("is placed by".to_string()),
                from_concept_id: Some("concept.customer".to_string()),
                to_concept_id: Some("concept.order".to_string()),
                scope: Some("cross_model".to_string()),
                join_table_free: false,
                description: "A customer places one or more purchase orders.".to_string(),
                from: ColumnRef {
                    model_id: "sample-finance".to_string(),
                    table: "DimCustomer".to_string(),
                    column: "CustomerId".to_string(),
                },
                to: ColumnRef {
                    model_id: "sample-sales".to_string(),
                    table: "FactOrder".to_string(),
                    column: "CustomerId".to_string(),
                },
                cardinality: "1:N".to_string(),
                join_safety: "safe_treatas".to_string(),
                xref: None,
                grain_rule: None,
                verification: LinkVerification {
                    overlap_pct: 100.0,
                    from_unique_pct: 100.0,
                    to_unique_pct: 25.0,
                    null_key_pct: 0.0,
                    coincidence_passed: true,
                    verified_at: now.clone(),
                },
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
            OntologyLink {
                id: "link.order.contains.product".to_string(),
                concept_id: "concept.order".to_string(),
                namespace: Some("ns.sales".to_string()),
                predicate: Some("contains".to_string()),
                inverse_predicate: Some("is contained in".to_string()),
                from_concept_id: Some("concept.order".to_string()),
                to_concept_id: Some("concept.product".to_string()),
                scope: Some("intra_model".to_string()),
                join_table_free: false,
                description: "Each order contains one or more products.".to_string(),
                from: ColumnRef {
                    model_id: "sample-sales".to_string(),
                    table: "FactOrder".to_string(),
                    column: "ProductId".to_string(),
                },
                to: ColumnRef {
                    model_id: "sample-sales".to_string(),
                    table: "DimProduct".to_string(),
                    column: "ProductId".to_string(),
                },
                cardinality: "N:1".to_string(),
                join_safety: "safe_treatas".to_string(),
                xref: None,
                grain_rule: None,
                verification: LinkVerification {
                    overlap_pct: 100.0,
                    from_unique_pct: 20.0,
                    to_unique_pct: 100.0,
                    null_key_pct: 0.0,
                    coincidence_passed: true,
                    verified_at: now.clone(),
                },
                state: "certified".to_string(),
                locked: false,
                provenance: prov.clone(),
            },
        ],
        rules: vec![OntologyRule {
            id: "rule.enterprise_threshold".to_string(),
            name: "Enterprise threshold".to_string(),
            statement: "An Enterprise Customer has annual revenue of at least A$250,000.".to_string(),
            namespace: Some("ns.finance".to_string()),
            scope: "concept".to_string(),
            targets: vec!["concept.enterprise_customer".to_string()],
            severity: "must".to_string(),
            tags: vec!["segmentation".to_string()],
            state: "certified".to_string(),
            locked: false,
            provenance: prov,
        }],
    };
    let digest = sha256_hex(&serde_json::to_string(&ont).unwrap_or_default());
    ont.sha256 = Some(digest);
    ont
}

// ============================================================================
// Phase 2 Deterministic AI Guardrails: PII Scanner, Brief Auditor, Draft Parser
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SensitiveFinding {
    pub label: String,
    pub kind: String,
    pub snippet: String,
    pub suggestion: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefAuditResult {
    pub passed: bool,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedDraftResult {
    pub summary: String,
    pub patches: Vec<OntologyDraftPatch>,
    pub unmatched: Vec<String>,
}

fn spans_overlap(spans: &[(usize, usize)], start: usize, end: usize) -> bool {
    spans.iter().any(|&(s, e)| start < e && s < end)
}

fn is_email_local_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')
}

fn truncate_snippet(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

/// Fast, zero-regex-crate pure-Rust scanner detecting emails, phone numbers,
/// SSN/TFN-like 9-digit IDs, credit-card-like 16-digit sequences, and secret/bearer tokens.
pub fn scan_sensitive_text(texts: &[(String, String)]) -> Vec<SensitiveFinding> {
    let mut findings: Vec<SensitiveFinding> = Vec::new();
    let mut seen_keys: HashSet<(String, String, String)> = HashSet::new();

    let mut push_finding = |label: &str, kind: &str, raw_snippet: &str, suggestion: &str| {
        let snippet = truncate_snippet(raw_snippet.trim(), 64);
        if snippet.is_empty() {
            return;
        }
        let dedup_key = (
            label.to_lowercase(),
            kind.to_lowercase(),
            snippet.to_lowercase(),
        );
        if seen_keys.insert(dedup_key) {
            findings.push(SensitiveFinding {
                label: label.to_string(),
                kind: kind.to_string(),
                snippet,
                suggestion: suggestion.to_string(),
            });
        }
    };

    for (label, text) in texts {
        let bytes = text.as_bytes();
        let n = bytes.len();
        let mut claimed: Vec<(usize, usize)> = Vec::new();

        // 1. Secret / bearer tokens: "Bearer <tok>", "eyJ...", "sk-...", "ghp_...", "glpat-...", "xoxb-...", "AIza..."
        let mut i = 0usize;
        while i < n {
            // Case-insensitive "bearer "
            if i + 7 <= n
                && text.is_char_boundary(i)
                && text.is_char_boundary(i + 7)
                && text[i..i + 7].eq_ignore_ascii_case("bearer ")
                && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            {
                let mut tok_start = i + 7;
                while tok_start < n && bytes[tok_start] == b' ' {
                    tok_start += 1;
                }
                let mut tok_end = tok_start;
                while tok_end < n && is_token_byte(bytes[tok_end]) {
                    tok_end += 1;
                }
                let tok_len = tok_end.saturating_sub(tok_start);
                if tok_len >= 10 {
                    let snippet = &text[i..tok_end];
                    claimed.push((i, tok_end));
                    push_finding(
                        label,
                        "secret",
                        snippet,
                        "Remove secret or access token before saving to shared OneLake.",
                    );
                    i = tok_end;
                    continue;
                }
            }

            // Prefix-based secrets at token boundary
            let at_boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if at_boundary && text.is_char_boundary(i) {
                let rem = &text[i..];
                let jwt_match = rem.starts_with("eyJ");
                let key_prefix = rem.starts_with("sk-")
                    || rem.starts_with("sk_live_")
                    || rem.starts_with("sk_test_")
                    || rem.starts_with("ghp_")
                    || rem.starts_with("glpat-")
                    || rem.starts_with("xoxb-")
                    || rem.starts_with("AIza");
                if jwt_match || key_prefix {
                    let mut end = i;
                    while end < n && is_token_byte(bytes[end]) {
                        end += 1;
                    }
                    let slice = &text[i..end];
                    let valid = if jwt_match {
                        slice.len() >= 16 && slice.contains('.')
                    } else {
                        slice.len() >= 12
                    };
                    if valid && !spans_overlap(&claimed, i, end) {
                        claimed.push((i, end));
                        push_finding(
                            label,
                            "secret",
                            slice,
                            "Remove secret or access token before saving to shared OneLake.",
                        );
                        i = end;
                        continue;
                    }
                }
            }
            i += 1;
        }

        // 2. Email addresses: local@domain.tld
        for at in 0..n {
            if bytes[at] != b'@' {
                continue;
            }
            let mut left = at;
            while left > 0 && is_email_local_byte(bytes[left - 1]) {
                left -= 1;
            }
            let mut right = at + 1;
            while right < n && is_email_domain_byte(bytes[right]) {
                right += 1;
            }
            while left < at && bytes[left] == b'.' {
                left += 1;
            }
            while right > at + 1 && matches!(bytes[right - 1], b'.' | b'-') {
                right -= 1;
            }
            if left == at || right <= at + 3 || spans_overlap(&claimed, left, right) {
                continue;
            }
            let domain = &text[at + 1..right];
            if let Some(dot_pos) = domain.rfind('.') {
                let tld = &domain[dot_pos + 1..];
                let host = &domain[..dot_pos];
                if !host.is_empty()
                    && !host.starts_with('.')
                    && !host.contains("..")
                    && tld.len() >= 2
                    && tld.len() <= 16
                    && tld.bytes().all(|b| b.is_ascii_alphabetic())
                {
                    claimed.push((left, right));
                    push_finding(
                        label,
                        "email",
                        &text[left..right],
                        "Remove personal email before saving to shared OneLake.",
                    );
                }
            }
        }

        // 3. Numeric personal identifiers: credit cards (16 digits), phone numbers, SSN/TFN (9 digits)
        let mut pos = 0usize;
        while pos < n {
            let b = bytes[pos];
            let starts_num = b.is_ascii_digit()
                || (b == b'+' && pos + 1 < n && bytes[pos + 1].is_ascii_digit())
                || (b == b'(' && pos + 1 < n && bytes[pos + 1].is_ascii_digit());
            if !starts_num {
                pos += 1;
                continue;
            }
            // Skip if directly preceded by alphanumeric, currency, or dot (avoid hex hashes / decimals / amounts)
            if pos > 0 {
                let prev = bytes[pos - 1];
                if prev.is_ascii_alphanumeric() || matches!(prev, b'$' | b'.' | b',' | b'_') {
                    pos += 1;
                    continue;
                }
            }

            let mut end = pos;
            let mut digits = 0usize;
            let mut has_plus = b == b'+';
            let mut has_parens = false;
            let mut has_sep = false;
            let mut open_paren = false;
            let mut last_was_sep = false;

            while end < n {
                let c = bytes[end];
                if c.is_ascii_digit() {
                    digits += 1;
                    last_was_sep = false;
                    end += 1;
                } else if c == b'+' && end == pos {
                    has_plus = true;
                    last_was_sep = true;
                    end += 1;
                } else if c == b'(' && !open_paren && digits <= 3 {
                    open_paren = true;
                    has_parens = true;
                    last_was_sep = true;
                    end += 1;
                } else if c == b')' && open_paren {
                    open_paren = false;
                    has_sep = true;
                    last_was_sep = false;
                    end += 1;
                } else if matches!(c, b'-' | b' ' | b'.') && !last_was_sep {
                    // Only continue if followed by digit or '('
                    if end + 1 < n && (bytes[end + 1].is_ascii_digit() || bytes[end + 1] == b'(') {
                        has_sep = true;
                        last_was_sep = true;
                        end += 1;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }

            // Trim trailing separators
            while end > pos && matches!(bytes[end - 1], b'-' | b' ' | b'.' | b'(') {
                end -= 1;
            }
            // Reject if immediately followed by alphanumeric (e.g. hex hash or product code)
            if end < n && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                pos = end.max(pos + 1);
                continue;
            }
            if spans_overlap(&claimed, pos, end) || digits < 8 {
                pos = end.max(pos + 1);
                continue;
            }

            let candidate = &text[pos..end];
            // Check 16-digit credit card sequence (no '+' or parens, only digits/space/hyphen)
            if digits == 16
                && !has_plus
                && !has_parens
                && !candidate.contains('.')
            {
                claimed.push((pos, end));
                push_finding(
                    label,
                    "credit_card",
                    candidate,
                    "Remove payment card number before saving to shared OneLake.",
                );
                pos = end;
                continue;
            }

            // Check phone number:
            // - international (+...) with 8..=15 digits
            // - parenthesized area code ((02) 9123 4567) with 8..=15 digits
            // - separated 10..=15 digit phone (e.g. 0412 345 678, 555-234-5678)
            // - bare 10-digit leading-zero phone (e.g. 0412345678)
            let is_phone = (has_plus && (8..=15).contains(&digits))
                || (has_parens && (8..=15).contains(&digits))
                || (has_sep && (10..=15).contains(&digits))
                || (!has_sep && digits == 10 && candidate.starts_with('0'));

            if is_phone {
                claimed.push((pos, end));
                push_finding(
                    label,
                    "phone",
                    candidate,
                    "Remove personal phone number before saving to shared OneLake.",
                );
                pos = end;
                continue;
            }

            // Check 9-digit SSN / TFN-like ID (only digits, space, or hyphen)
            if digits == 9 && !has_plus && !has_parens && !candidate.contains('.') {
                claimed.push((pos, end));
                push_finding(
                    label,
                    "tax_or_ssn_id",
                    candidate,
                    "Remove personal tax or national ID number before saving to shared OneLake.",
                );
                pos = end;
                continue;
            }

            pos = end.max(pos + 1);
        }
    }

    findings
}

fn tokenize_audit_words(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn normalize_count_key(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().replace('_', " ").as_str() {
        "official metric" | "official metrics" => "official metric",
        "metric" | "metrics" => "metric",
        "model" | "models" | "semantic model" | "semantic models" => "model",
        "protected" | "protected hit" | "protected hits" | "protected item" | "protected items" => {
            "protected"
        }
        _ => "",
    }
}

/// Deterministic proof-grounding auditor for AI-generated plain-English briefs.
/// Verifies non-empty plain English, zero markdown fences, zero em/en dashes,
/// zero banned jargon or secrets, valid ontology identifiers, and exact match on
/// any explicitly mentioned counts for official metrics, metrics, models, or protected items.
pub fn audit_grounded_ai_text(
    text: &str,
    allowed_names: &[String],
    expected_counts: &[(String, usize)],
) -> BriefAuditResult {
    let mut reasons: Vec<String> = Vec::new();
    let trimmed = text.trim();

    if trimmed.is_empty() {
        reasons.push("Brief text is empty.".to_string());
        return BriefAuditResult {
            passed: false,
            reasons,
        };
    }

    if trimmed.chars().count() > 1200 {
        reasons.push("Brief exceeds maximum plain-English length (1200 chars).".to_string());
    }

    if trimmed.contains('\u{2014}') || trimmed.contains('\u{2013}') {
        reasons.push("Brief contains disallowed em or en dash.".to_string());
    }

    if trimmed.contains("```") {
        reasons.push("Brief contains a markdown code fence.".to_string());
    }

    // Zero secrets or personal details in briefs
    let pii = scan_sensitive_text(&[("brief".to_string(), trimmed.to_string())]);
    if !pii.is_empty() {
        reasons.push(format!(
            "Brief contains sensitive text ({}).",
            pii[0].kind
        ));
    }

    // Zero banned jargon / non-Fabric-local terms
    let lower = trimmed.to_lowercase();
    let tokens = tokenize_audit_words(trimmed);
    let banned_single = ["dax", "sparql", "tmdl", "xmla", "foundry"];
    for bad in banned_single {
        if tokens.iter().any(|t| t == bad) {
            reasons.push(format!("Brief contains disallowed jargon '{bad}'."));
        }
    }
    let banned_phrases = ["rdf/xml", "json-ld", "azure ai", "azure_ai"];
    for phrase in banned_phrases {
        if lower.contains(phrase) {
            reasons.push(format!("Brief contains disallowed term '{phrase}'."));
        }
    }

    // Check explicit ontology IDs (metric.*, concept.*, rule.*, link.*, ns.*, prop.*) against allowed_names
    let allowed_ci: HashSet<String> = allowed_names
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if !allowed_ci.is_empty() {
        for raw_word in trimmed.split_whitespace() {
            let cleaned = raw_word
                .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_' && c != '-')
                .to_lowercase();
            let is_ont_id = cleaned.starts_with("metric.")
                || cleaned.starts_with("concept.")
                || cleaned.starts_with("rule.")
                || cleaned.starts_with("link.")
                || cleaned.starts_with("ns.")
                || cleaned.starts_with("prop.");
            if is_ont_id && !allowed_ci.contains(&cleaned) {
                reasons.push(format!(
                    "Brief references unknown ontology item '{cleaned}'."
                ));
            }
        }
    }

    // Build normalized expected counts map
    let mut expected_map: HashMap<&'static str, usize> = HashMap::new();
    for (k, v) in expected_counts {
        let norm = normalize_count_key(k);
        if !norm.is_empty() {
            expected_map.insert(norm, *v);
        }
    }

    // Extract explicitly mentioned counts for "official metric", "metric", "model", "protected"
    let mut mentioned: Vec<(&'static str, usize)> = Vec::new();
    for i in 0..tokens.len() {
        let Ok(num) = tokens[i].parse::<usize>() else {
            continue;
        };
        let next1 = tokens.get(i + 1).map(String::as_str).unwrap_or("");
        let next2 = tokens.get(i + 2).map(String::as_str).unwrap_or("");
        let prev1 = if i > 0 { tokens[i - 1].as_str() } else { "" };
        let prev2 = if i > 1 { tokens[i - 2].as_str() } else { "" };

        if next1 == "official" && matches!(next2, "metric" | "metrics") {
            mentioned.push(("official metric", num));
        } else if matches!(next1, "metric" | "metrics") && prev1 != "official" {
            mentioned.push(("metric", num));
        } else if matches!(next1, "model" | "models")
            || (next1 == "semantic" && matches!(next2, "model" | "models"))
        {
            mentioned.push(("model", num));
        } else if next1 == "protected"
            || (matches!(next1, "is" | "are") && next2 == "protected")
        {
            mentioned.push(("protected", num));
        } else if prev2 == "official" && matches!(prev1, "metric" | "metrics") {
            mentioned.push(("official metric", num));
        } else if matches!(prev1, "metric" | "metrics") {
            mentioned.push(("metric", num));
        } else if matches!(prev1, "model" | "models") {
            mentioned.push(("model", num));
        } else if prev1 == "protected" {
            mentioned.push(("protected", num));
        }
    }

    for (cat, found) in mentioned {
        let expected_opt = match cat {
            "official metric" => expected_map
                .get("official metric")
                .or_else(|| expected_map.get("metric"))
                .copied(),
            "metric" => expected_map
                .get("metric")
                .or_else(|| expected_map.get("official metric"))
                .copied(),
            other => expected_map.get(other).copied(),
        };
        if let Some(expected) = expected_opt {
            if found != expected {
                reasons.push(format!(
                    "Count mismatch for '{cat}': brief states {found}, plan has {expected}."
                ));
            }
        }
    }

    BriefAuditResult {
        passed: reasons.is_empty(),
        reasons,
    }
}

fn split_plain_sentences(prompt: &str) -> Vec<String> {
    let chars: Vec<char> = prompt.chars().collect();
    let mut sentences = Vec::new();
    let mut cur = String::new();
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == '\n' || ch == ';' {
            let trimmed = cur.trim().trim_end_matches(&['.', '!', '?'][..]).trim();
            if !trimmed.is_empty() {
                sentences.push(trimmed.to_string());
            }
            cur.clear();
            continue;
        }
        if ch == '.' || ch == '!' || ch == '?' {
            let next_is_sep = i + 1 == chars.len() || chars[i + 1].is_whitespace();
            if next_is_sep {
                let trimmed = cur.trim().trim_end_matches(&['.', '!', '?'][..]).trim();
                if !trimmed.is_empty() {
                    sentences.push(trimmed.to_string());
                }
                cur.clear();
                continue;
            }
        }
        cur.push(ch);
    }
    let trimmed = cur.trim().trim_end_matches(&['.', '!', '?'][..]).trim();
    if !trimmed.is_empty() {
        sentences.push(trimmed.to_string());
    }
    sentences
}

fn strip_leading_article(s: &str) -> &str {
    let t = s.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    for prefix in ["the ", "an ", "a "] {
        if t.len() > prefix.len() && t[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return t[prefix.len()..].trim();
        }
    }
    t
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.to_lowercase();
    let n = needle.to_lowercase();
    let idx = h.find(&n)?;
    if haystack.is_char_boundary(idx) && haystack.is_char_boundary(idx + needle.len()) {
        Some(idx)
    } else {
        None
    }
}

fn find_concept_grounded<'a>(
    ont: &'a VirtualOntology,
    raw: &str,
) -> Option<&'a OntologyConcept> {
    let q = strip_leading_article(raw);
    if q.is_empty() {
        return None;
    }
    ont.concepts
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(q) || c.name.eq_ignore_ascii_case(q))
        .or_else(|| {
            ont.concepts
                .iter()
                .find(|c| c.synonyms.iter().any(|s| s.eq_ignore_ascii_case(q)))
        })
}

fn find_metric_grounded<'a>(
    ont: &'a VirtualOntology,
    raw: &str,
) -> Option<&'a OntologyMetric> {
    let q = strip_leading_article(raw);
    if q.is_empty() {
        return None;
    }
    ont.metrics
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(q))
        .or_else(|| {
            ont.metrics
                .iter()
                .find(|m| m.state == "certified" && m.name.eq_ignore_ascii_case(q))
        })
        .or_else(|| ont.metrics.iter().find(|m| m.name.eq_ignore_ascii_case(q)))
        .or_else(|| {
            ont.metrics.iter().find(|m| {
                m.state == "certified" && m.synonyms.iter().any(|s| s.eq_ignore_ascii_case(q))
            })
        })
        .or_else(|| {
            ont.metrics
                .iter()
                .find(|m| m.synonyms.iter().any(|s| s.eq_ignore_ascii_case(q)))
        })
}

fn find_namespace_grounded<'a>(
    ont: &'a VirtualOntology,
    raw: &str,
) -> Option<&'a OntologyNamespace> {
    let q = strip_leading_article(raw);
    if q.is_empty() {
        return None;
    }
    ont.namespaces.iter().find(|ns| {
        ns.id.eq_ignore_ascii_case(q)
            || ns.name.eq_ignore_ascii_case(q)
            || ns
                .owner_team
                .as_deref()
                .map(|t| t.eq_ignore_ascii_case(q))
                .unwrap_or(false)
    })
}

fn resolve_target_ref(
    ont: &VirtualOntology,
    raw: &str,
) -> Option<(String, String, Option<String>)> {
    if let Some(m) = find_metric_grounded(ont, raw) {
        return Some(("metric".to_string(), m.id.clone(), m.namespace.clone()));
    }
    if let Some(c) = find_concept_grounded(ont, raw) {
        return Some(("concept".to_string(), c.id.clone(), c.namespace.clone()));
    }
    None
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.trim().chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Deterministic plain-English steward parser ("Say it, see it").
/// Grounds every emitted patch strictly to existing ontology concepts, metrics, and namespaces.
/// Unresolved entity or target names are reported in `unmatched` and never fabricated.
pub fn parse_plain_english_draft(
    ont: &VirtualOntology,
    prompt: &str,
    target_id: Option<&str>,
) -> SuggestedDraftResult {
    let mut patches: Vec<OntologyDraftPatch> = Vec::new();
    let mut unmatched: Vec<String> = Vec::new();
    let mut used_rule_ids: HashSet<String> = HashSet::new();

    let mut current_target: Option<(String, String, Option<String>)> = target_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|tid| resolve_target_ref(ont, tid));

    let sentences = split_plain_sentences(prompt);
    for sentence in sentences {
        let s = sentence.trim();
        if s.is_empty() {
            continue;
        }

        // 1. Inheritance + optional threshold rule:
        // "<Child> is a type of <Parent> [where <Field> is (at least|more than|at most|less than) <Value>]"
        let inherit_markers = [
            " is a type of ",
            " is a subtype of ",
            " is a kind of ",
            " extends ",
        ];
        if let Some((idx, marker)) = inherit_markers
            .iter()
            .find_map(|m| find_ascii_ci(s, m).map(|i| (i, *m)))
        {
            let child_raw = strip_leading_article(&s[..idx]);
            let rest = s[idx + marker.len()..].trim();
            let (parent_raw, where_opt) = if let Some(w_idx) = find_ascii_ci(rest, " where ") {
                (
                    strip_leading_article(&rest[..w_idx]),
                    Some(rest[w_idx + " where ".len()..].trim()),
                )
            } else {
                (strip_leading_article(rest), None)
            };

            let child_opt = if child_raw.eq_ignore_ascii_case("it")
                || child_raw.eq_ignore_ascii_case("this")
            {
                current_target
                    .as_ref()
                    .filter(|(k, _, _)| k == "concept")
                    .and_then(|(_, id, _)| ont.concepts.iter().find(|c| c.id == *id))
            } else {
                find_concept_grounded(ont, child_raw)
            };
            let parent_opt = find_concept_grounded(ont, parent_raw);

            if child_opt.is_none() {
                unmatched.push(child_raw.to_string());
            }
            if parent_opt.is_none() {
                unmatched.push(parent_raw.to_string());
            }

            if let (Some(child), Some(parent)) = (child_opt, parent_opt) {
                if child.id != parent.id {
                    patches.push(OntologyDraftPatch::UpdateConcept {
                        id: child.id.clone(),
                        name: None,
                        namespace: None,
                        extends: Some(parent.id.clone()),
                        description: None,
                        synonyms: None,
                        state: None,
                        locked: None,
                    });
                }
                current_target = Some((
                    "concept".to_string(),
                    child.id.clone(),
                    child.namespace.clone(),
                ));

                if let Some(where_clause) = where_opt.filter(|w| !w.is_empty()) {
                    let cmp_markers = [
                        " is at least ",
                        " at least ",
                        " is more than ",
                        " more than ",
                        " is greater than ",
                        " greater than ",
                        " is at most ",
                        " at most ",
                        " is less than ",
                        " less than ",
                        " is over ",
                        " over ",
                        " is under ",
                        " under ",
                    ];
                    let field_raw = cmp_markers
                        .iter()
                        .find_map(|cm| find_ascii_ci(where_clause, cm).map(|ci| &where_clause[..ci]))
                        .map(str::trim)
                        .filter(|f| !f.is_empty())
                        .unwrap_or("condition");

                    let mut targets = vec![child.id.clone()];
                    if let Some(matched_metric) = find_metric_grounded(ont, field_raw) {
                        if !targets.contains(&matched_metric.id) {
                            targets.push(matched_metric.id.clone());
                        }
                    }

                    let mut r_id = format!("rule.{}_{}", slug(&child.name), slug(field_raw));
                    if r_id == "rule._" || r_id.len() <= 6 {
                        r_id = format!("rule.{}_threshold", slug(&child.name));
                    }
                    if !used_rule_ids.insert(r_id.clone()) {
                        r_id = format!("{r_id}_{}", used_rule_ids.len() + 1);
                        used_rule_ids.insert(r_id.clone());
                    }

                    patches.push(OntologyDraftPatch::UpsertRule {
                        rule: OntologyRuleDraft {
                            id: r_id,
                            name: format!("{} {}", child.name, field_raw),
                            statement: format!("{} where {}.", child.name, where_clause),
                            namespace: child.namespace.clone(),
                            scope: Some("concept".to_string()),
                            targets,
                            severity: Some("must".to_string()),
                            tags: vec!["threshold".to_string()],
                            state: Some("certified".to_string()),
                            locked: None,
                        },
                    });
                }
            }
            continue;
        }

        // 2. Synonym additions:
        // "add <word> as another name for <Target>" / "add <word> as [a] synonym for <Target>"
        let syn_parsed: Option<(String, String)> = {
            let lower = s.to_lowercase();
            if lower.starts_with("add ") {
                let body = s[4..].trim();
                let markers = [
                    " as another name for ",
                    " as a synonym for ",
                    " as synonym for ",
                ];
                if let Some((idx, m)) = markers
                    .iter()
                    .find_map(|m| find_ascii_ci(body, m).map(|i| (i, *m)))
                {
                    let word = body[..idx]
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'')
                        .trim()
                        .to_string();
                    let target = strip_leading_article(&body[idx + m.len()..]).to_string();
                    Some((word, target))
                } else if lower.starts_with("add synonym ") {
                    let body2 = s["add synonym ".len()..].trim();
                    find_ascii_ci(body2, " for ").map(|idx| {
                        let word = body2[..idx]
                            .trim()
                            .trim_matches(|c| c == '"' || c == '\'')
                            .trim()
                            .to_string();
                        let target = strip_leading_article(&body2[idx + 5..]).to_string();
                        (word, target)
                    })
                } else {
                    None
                }
            } else {
                let markers = [" is another name for ", " is a synonym for "];
                markers
                    .iter()
                    .find_map(|m| find_ascii_ci(s, m).map(|i| (i, *m)))
                    .map(|(idx, m)| {
                        let word = s[..idx]
                            .trim()
                            .trim_matches(|c| c == '"' || c == '\'')
                            .trim()
                            .to_string();
                        let target = strip_leading_article(&s[idx + m.len()..]).to_string();
                        (word, target)
                    })
            }
        };

        if let Some((syn_word, target_raw)) = syn_parsed {
            if syn_word.is_empty() {
                unmatched.push(s.to_string());
                continue;
            }
            let resolved = if target_raw.eq_ignore_ascii_case("it")
                || target_raw.eq_ignore_ascii_case("this")
            {
                current_target.clone()
            } else {
                resolve_target_ref(ont, &target_raw)
            };
            if let Some((kind, id, ns)) = resolved {
                patches.push(OntologyDraftPatch::AddSynonym {
                    target_kind: kind.clone(),
                    target_id: id.clone(),
                    synonym: syn_word,
                });
                current_target = Some((kind, id, ns));
            } else {
                unmatched.push(target_raw);
            }
            continue;
        }

        // 3. Owner / namespace update:
        // "[<Target> [is]] owned by <Area>"
        if let Some(ow_idx) = find_ascii_ci(s, "owned by ") {
            let area_raw = strip_leading_article(&s[ow_idx + "owned by ".len()..]);
            let prefix = s[..ow_idx].trim();
            let prefix_clean = prefix
                .strip_suffix(" is")
                .or_else(|| prefix.strip_suffix(" IS"))
                .unwrap_or(prefix)
                .trim();

            let ns_opt = find_namespace_grounded(ont, area_raw);
            let target_opt = if prefix_clean.is_empty()
                || prefix_clean.eq_ignore_ascii_case("it")
                || prefix_clean.eq_ignore_ascii_case("this")
            {
                current_target.clone()
            } else {
                resolve_target_ref(ont, prefix_clean)
            };

            if ns_opt.is_none() {
                unmatched.push(area_raw.to_string());
            }
            if !prefix_clean.is_empty() && target_opt.is_none() {
                unmatched.push(prefix_clean.to_string());
            }

            if let (Some(ns), Some((kind, id, _))) = (ns_opt, target_opt) {
                if kind == "concept" {
                    patches.push(OntologyDraftPatch::UpdateConcept {
                        id: id.clone(),
                        name: None,
                        namespace: Some(ns.id.clone()),
                        extends: None,
                        description: None,
                        synonyms: None,
                        state: None,
                        locked: None,
                    });
                } else {
                    patches.push(OntologyDraftPatch::UpdateMetric {
                        id: id.clone(),
                        name: None,
                        namespace: Some(ns.id.clone()),
                        description: None,
                        synonyms: None,
                        state: None,
                        locked: None,
                    });
                }
                current_target = Some((kind, id, Some(ns.id.clone())));
            }
            continue;
        }

        // 4. Exclusions and mandatory business rules:
        // "exclude <clause>" / "always <clause>" / "never <clause>" / "must <clause>"
        let lower_s = s.to_lowercase();
        let is_rule_clause = lower_s.starts_with("exclude ")
            || lower_s.starts_with("always ")
            || lower_s.starts_with("never ")
            || lower_s.starts_with("must ");
        if is_rule_clause {
            let tag = if lower_s.starts_with("exclude ") {
                "exclusion"
            } else {
                "business_rule"
            };
            let base_slug = slug(s);
            let short_slug: String = base_slug.chars().take(48).collect();
            let mut r_id = format!("rule.{}", short_slug.trim_end_matches('_'));
            if r_id == "rule." {
                r_id = "rule.business_rule".to_string();
            }
            if !used_rule_ids.insert(r_id.clone()) {
                r_id = format!("{r_id}_{}", used_rule_ids.len() + 1);
                used_rule_ids.insert(r_id.clone());
            }
            let (scope, targets, namespace) = if let Some((kind, id, ns)) = &current_target {
                (Some(kind.clone()), vec![id.clone()], ns.clone())
            } else {
                (Some("global".to_string()), vec![], None)
            };
            let stmt = format!("{}.", capitalize_first(s));
            let name: String = capitalize_first(s).chars().take(64).collect();
            patches.push(OntologyDraftPatch::UpsertRule {
                rule: OntologyRuleDraft {
                    id: r_id,
                    name,
                    statement: stmt,
                    namespace,
                    scope,
                    targets,
                    severity: Some("must".to_string()),
                    tags: vec![tag.to_string()],
                    state: Some("certified".to_string()),
                    locked: None,
                },
            });
            continue;
        }

        // Unrecognized clause: report transparently instead of inventing edits
        unmatched.push(s.to_string());
    }

    let summary = if patches.is_empty() {
        if unmatched.is_empty() {
            "No edits proposed from an empty request.".to_string()
        } else {
            format!(
                "Could not match {} item(s) to the current ontology.",
                unmatched.len()
            )
        }
    } else {
        let word = if patches.len() == 1 { "edit" } else { "edits" };
        if unmatched.is_empty() {
            format!(
                "Proposed {} {} grounded to existing items.",
                patches.len(),
                word
            )
        } else {
            format!(
                "Proposed {} {} grounded to existing items ({} unmatched).",
                patches.len(),
                word,
                unmatched.len()
            )
        }
    };

    SuggestedDraftResult {
        summary,
        patches,
        unmatched,
    }
}
