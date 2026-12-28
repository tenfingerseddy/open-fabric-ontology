use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use open_fabric_ontology::auth::AuthProvider;
use open_fabric_ontology::cache::shared_cache;
use open_fabric_ontology::engine::{FabricLocalAiConfig, RouterEngine, SingleQuerySpec};
use open_fabric_ontology::fabric::FabricClient;
use open_fabric_ontology::http::{serve_http, serve_ui};
use open_fabric_ontology::mcp::serve_stdio;
use open_fabric_ontology::onelake::{
    list_onelake_checkpoints, load_ontology_from_source,
    publish_validated_ontology_file_with_checkpoint, OntologySource,
};
use open_fabric_ontology::ontology;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "open-fabric-ontology",
    version,
    about = "Open portable OneLake ontology + blazing-fast single-binary live MCP server across Microsoft Fabric Semantic Models."
)]
struct Cli {
    /// Optional workspace name or ID filter.
    #[arg(long, global = true)]
    workspace: Option<String>,

    /// Optional Virtual Ontology source: local JSON path, OneLake URI
    /// (`onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1`), or `https://...` URL.
    #[arg(long, global = true)]
    ontology: Option<String>,

    /// Optional local HTTP JSON sidecar address (e.g. 127.0.0.1:8787) instead of stdio MCP.
    #[arg(long, global = true)]
    http: Option<String>,

    /// Launch the embedded web UI and HTTP API (defaults to 127.0.0.1:8787 when passed without an address).
    #[arg(
        long,
        global = true,
        num_args = 0..=1,
        default_missing_value = "127.0.0.1:8787",
        value_name = "ADDR"
    )]
    ui: Option<String>,

    /// Optional Fabric Local AI User Data Function endpoint URL (or env FABRIC_LOCAL_AI_UDF_URL).
    #[arg(long = "fabric-ai-udf", global = true, value_name = "URL")]
    fabric_ai_udf: Option<String>,

    /// Optional Fabric Local AI Notebook queue directory with inbox/ and outbox/ (or env FABRIC_LOCAL_AI_QUEUE).
    #[arg(long = "fabric-ai-queue", global = true, value_name = "DIR")]
    fabric_ai_queue: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Sign in once with your Microsoft work account (zero Azure app registration).
    Login {
        #[arg(long, default_value = "organizations")]
        tenant: String,
    },
    /// Discover live workspaces, Semantic Models, measures, shared keys, and KPI conflicts.
    Discover {
        query: Option<String>,
        #[arg(long)]
        refresh: bool,
        /// Write auto-drafted ontology.v1.json and gaps.v1.json into this local directory.
        #[arg(long = "draft-ontology")]
        draft_ontology: Option<PathBuf>,
        /// Draft (preserving certified items) and atomically publish to a shared OneLake folder
        /// (`onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1`).
        #[arg(long = "publish-ontology")]
        publish_ontology: Option<String>,
        /// Optional named OneLake checkpoint tag to record when publishing (used with `--publish-ontology`).
        #[arg(long = "checkpoint-name")]
        checkpoint_name: Option<String>,
        /// Optional human note/description attached to the named checkpoint (used with `--checkpoint-name`).
        #[arg(long = "checkpoint-note")]
        checkpoint_note: Option<String>,
    },
    /// Export the Virtual Ontology (Ossie YAML, W3C Turtle, W3C OWL RDF/XML) or a model Vector Spotlight index (stateless, zero raw rows).
    Export {
        /// Target format: ossie (Apache Ossie YAML), turtle/ttl (W3C RDF Turtle), owl/rdf (W3C OWL RDF/XML), or spotlight (open-fabric-ontology.spotlight.v1 JSON).
        #[arg(long, default_value = "ossie")]
        format: String,
        /// Model name (required when --format spotlight).
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        refresh: bool,
    },
    /// Import a W3C RDF/Turtle (.ttl) or OWL RDF/XML (.owl/.rdf) ontology into Open Fabric Ontology v1 JSON with a migration report.
    Import {
        /// Input Turtle (.ttl) or OWL RDF/XML (.owl/.rdf) file path.
        file: PathBuf,
        /// Optional output path to write `ontology.v1.json` (when omitted, embeds the ontology in stdout JSON).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Input RDF format: auto, turtle (alias ttl), or owl (alias rdf).
        #[arg(long, default_value = "auto")]
        format: String,
    },
    /// Peek at real distinct values in a live column before querying.
    Peek {
        model: String,
        table: String,
        column: String,
        #[arg(long)]
        search: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Run a read-only DAX query or structured measure slice live.
    Query {
        model: String,
        #[arg(long)]
        dax: Option<String>,
        #[arg(long = "measure")]
        measures: Vec<String>,
        #[arg(long = "group-by")]
        group_by: Vec<String>,
        #[arg(long)]
        top: Option<usize>,
    },
    /// Explain what drove a measure or why a cell is blank.
    Explain {
        model: String,
        measure: String,
        #[arg(long = "by")]
        decompose_by: Option<String>,
        #[arg(long, default_value_t = 5)]
        top_k: usize,
    },
    /// Atomically roll back a shared OneLake Virtual Ontology (`Files/ontology/v1/`) to its previous snapshot, a version ID, or a named checkpoint.
    Rollback {
        /// OneLake base URI (e.g. `onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1`).
        target: String,
        /// Optional snapshot version ID OR named checkpoint to restore (defaults to `current.json`'s `previousVersion`).
        #[arg(long = "to-version")]
        to_version: Option<String>,
    },
    /// List named OneLake version checkpoints stored in `<target>/current.json`.
    Checkpoints {
        /// OneLake base URI (e.g. `onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1`).
        target: String,
    },
    /// Validate an Open Fabric Ontology JSON file, OneLake store, or HTTPS URL (CI gate; exits non-zero on errors).
    Validate {
        /// Local JSON path, `onelake://...`, or `https://...` URL.
        source: String,
    },
    /// Diff two Open Fabric Ontology versions (local, OneLake, or HTTPS) and flag breaking changes to certified items.
    Diff {
        /// Baseline ontology (local JSON path, `onelake://...`, or `https://...`).
        old: String,
        /// Candidate ontology (local JSON path, `onelake://...`, or `https://...`).
        new: String,
        /// Exit non-zero if any breaking change to a certified model, concept, metric, or link is detected.
        #[arg(long)]
        fail_on_breaking: bool,
    },
    /// Terraform-style change plan between two ontology versions: blast radius, risk score (0-100),
    /// locked certified ID checks, and a verifiable SHA-256 plan receipt (CI gate).
    Plan {
        /// Baseline ontology (local JSON path, `onelake://...`, or `https://...`).
        old: String,
        /// Candidate ontology (local JSON path, `onelake://...`, or `https://...`).
        new: String,
        /// Exit non-zero if any breaking change or locked ID violation is detected.
        #[arg(long)]
        fail_on_breaking: bool,
        /// Optional maximum allowed risk score (0-100); exits non-zero if exceeded.
        #[arg(long)]
        max_risk: Option<usize>,
    },
    /// Validate a reviewed local ontology JSON file and atomically publish it to a shared OneLake store (GitOps CI).
    Publish {
        /// Local reviewed `ontology.v1.json` file path.
        file: PathBuf,
        /// Target OneLake base URI (e.g. `onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1`).
        target: String,
        /// Explicitly allow modifying or removing items marked `locked: true` in the live OneLake ontology.
        #[arg(long)]
        force_locked: bool,
        /// Optional named OneLake checkpoint tag to record for this published snapshot.
        #[arg(long = "checkpoint-name")]
        checkpoint_name: Option<String>,
        /// Optional human note/description attached to the named checkpoint.
        #[arg(long = "checkpoint-note")]
        checkpoint_note: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let http = FabricClient::build_http_client()?;
    let auth = AuthProvider::new(http.clone());

    if let Some(Cmd::Login { tenant }) = &cli.cmd {
        return auth.device_code_login(tenant).await;
    }
    if let Some(Cmd::Validate { source }) = &cli.cmd {
        let src = OntologySource::parse(source)?;
        let ont = load_ontology_from_source(&http, &auth, &src).await?;
        let report = ontology::validate_ontology(&ont);
        println!("{}", serde_json::to_string_pretty(&report)?);
        if !report.ok {
            bail!("Ontology validation failed with {} error(s)", report.errors.len());
        }
        return Ok(());
    }
    if let Some(Cmd::Import { file, out, format }) = &cli.cmd {
        let raw = std::fs::read_to_string(file)?;
        let hint = if format.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(format.as_str())
        };
        let (ont, report) = ontology::import_rdf_ontology(&raw, hint)?;
        let validation = ontology::validate_ontology(&ont);
        if let Some(out_path) = out {
            if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(out_path, serde_json::to_string_pretty(&ont)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": validation.ok,
                    "out": out_path,
                    "validation": validation,
                    "report": report,
                }))?
            );
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": validation.ok,
                    "validation": validation,
                    "report": report,
                    "ontology": ont,
                }))?
            );
        }
        if !validation.ok {
            bail!(
                "Imported ontology validation failed with {} error(s)",
                validation.errors.len()
            );
        }
        return Ok(());
    }
    if let Some(Cmd::Checkpoints { target }) = &cli.cmd {
        let src = OntologySource::parse(target)?;
        let base_url = match src {
            OntologySource::OneLakeBase { base_url } => base_url,
            other => bail!(
                "checkpoints target must be a OneLake base folder (e.g. onelake://<Workspace>/<Lakehouse>.Lakehouse/Files/ontology/v1), got '{}'",
                other.display_label()
            ),
        };
        let out = list_onelake_checkpoints(&http, &auth, &base_url).await?;
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    if let Some(Cmd::Publish {
        file,
        target,
        force_locked,
        checkpoint_name,
        checkpoint_note,
    }) = &cli.cmd
    {
        let receipt = publish_validated_ontology_file_with_checkpoint(
            &http,
            &auth,
            file,
            target,
            "open-fabric-ontology-ci",
            *force_locked,
            checkpoint_name.as_deref(),
            checkpoint_note.as_deref(),
            None,
        )
        .await?;
        println!("{}", serde_json::to_string_pretty(&receipt)?);
        return Ok(());
    }
    if let Some(Cmd::Plan {
        old,
        new,
        fail_on_breaking,
        max_risk,
    }) = &cli.cmd
    {
        let old_src = OntologySource::parse(old)?;
        let new_src = OntologySource::parse(new)?;
        let old_ont = load_ontology_from_source(&http, &auth, &old_src).await?;
        let new_ont = load_ontology_from_source(&http, &auth, &new_src).await?;
        let plan = ontology::plan_ontology_change(&old_ont, &new_ont);
        println!("{}", serde_json::to_string_pretty(&plan)?);
        let safe = plan["safe_to_apply"].as_bool().unwrap_or(false);
        if *fail_on_breaking && !safe {
            bail!(
                "Ontology plan blocked: {} breaking change(s), {} locked violation(s)",
                plan["summary"]["breaking_count"].as_u64().unwrap_or(0),
                plan["summary"]["locked_violation_count"].as_u64().unwrap_or(0)
            );
        }
        if let Some(cap) = max_risk {
            let score = plan["risk_score"].as_u64().unwrap_or(100) as usize;
            if score > *cap {
                bail!("Ontology plan risk_score {score} exceeds --max-risk {cap}");
            }
        }
        return Ok(());
    }
    if let Some(Cmd::Diff {
        old,
        new,
        fail_on_breaking,
    }) = &cli.cmd
    {
        let old_src = OntologySource::parse(old)?;
        let new_src = OntologySource::parse(new)?;
        let old_ont = load_ontology_from_source(&http, &auth, &old_src).await?;
        let new_ont = load_ontology_from_source(&http, &auth, &new_src).await?;
        let report = ontology::diff_ontologies(&old_ont, &new_ont);
        println!("{}", serde_json::to_string_pretty(&report)?);
        if *fail_on_breaking && report["has_breaking_changes"].as_bool().unwrap_or(false) {
            bail!("Ontology diff detected breaking changes to certified definitions");
        }
        return Ok(());
    }

    let fabric = FabricClient::new(http, auth);
    let cache = shared_cache(None)?;
    let ont_source = cli
        .ontology
        .as_deref()
        .map(OntologySource::parse)
        .transpose()?;
    let ai_udf_url = cli
        .fabric_ai_udf
        .clone()
        .or_else(|| std::env::var("FABRIC_LOCAL_AI_UDF_URL").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let ai_queue_dir = cli.fabric_ai_queue.clone().or_else(|| {
        std::env::var("FABRIC_LOCAL_AI_QUEUE")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    });
    let engine = RouterEngine::new(fabric, cache, cli.workspace.clone())
        .with_ontology_source(ont_source)
        .with_fabric_local_ai(FabricLocalAiConfig {
            udf_url: ai_udf_url,
            queue_dir: ai_queue_dir,
        });

    match cli.cmd {
        None => {
            if let Some(addr) = cli.ui.as_deref() {
                serve_ui(engine, addr).await
            } else if let Some(addr) = cli.http.as_deref() {
                serve_http(engine, addr).await
            } else {
                serve_stdio(engine).await
            }
        }
        Some(Cmd::Discover {
            query,
            refresh,
            draft_ontology,
            publish_ontology,
            checkpoint_name,
            checkpoint_note,
        }) => {
            if let Some(target) = publish_ontology {
                let receipt = engine
                    .publish_ontology_with_checkpoint(
                        &target,
                        refresh,
                        checkpoint_name.as_deref(),
                        checkpoint_note.as_deref(),
                        None,
                    )
                    .await?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
                return Ok(());
            }
            if let Some(out_dir) = draft_ontology {
                std::fs::create_dir_all(&out_dir)?;
                let drafted = engine.draft_ontology(refresh).await?;
                let ont_path = out_dir.join("ontology.v1.json");
                let gaps_path = out_dir.join("gaps.v1.json");
                std::fs::write(&ont_path, serde_json::to_string_pretty(&drafted["ontology"])?)?;
                std::fs::write(&gaps_path, serde_json::to_string_pretty(&drafted["gaps"])?)?;
                let summary = serde_json::json!({
                    "ontology_path": ont_path,
                    "gaps_path": gaps_path,
                    "models": drafted["ontology"]["models"].as_array().map(|a| a.len()).unwrap_or(0),
                    "concepts": drafted["ontology"]["concepts"].as_array().map(|a| a.len()).unwrap_or(0),
                    "metrics": drafted["ontology"]["metrics"].as_array().map(|a| a.len()).unwrap_or(0),
                    "links": drafted["ontology"]["links"].as_array().map(|a| a.len()).unwrap_or(0),
                    "gaps": drafted["gaps"]["gaps"].as_array().map(|a| a.len()).unwrap_or(0),
                    "elapsed_ms": drafted["elapsed_ms"],
                });
                println!("{}", serde_json::to_string_pretty(&summary)?);
                return Ok(());
            }
            let out = engine
                .discover(query.as_deref(), cli.workspace.as_deref(), refresh)
                .await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(())
        }
        Some(Cmd::Export { format, model, refresh }) => {
            if format.eq_ignore_ascii_case("spotlight") {
                let m = model.ok_or_else(|| anyhow::anyhow!("--model <NAME> is required for --format spotlight"))?;
                if refresh {
                    let _ = engine.ensure_catalog(true, cli.workspace.as_deref()).await?;
                }
                let out = engine.export_spotlight(&m).await?;
                println!("{}", serde_json::to_string(&out)?);
                return Ok(());
            }
            let fmt_l = format.trim().to_lowercase();
            match fmt_l.as_str() {
                "ossie" => {
                    let ont = engine.current_ontology(refresh).await?;
                    print!("{}", ontology::export_ossie_yaml(&ont));
                    Ok(())
                }
                "turtle" | "ttl" => {
                    let ont = engine.current_ontology(refresh).await?;
                    print!("{}", ontology::export_turtle(&ont));
                    Ok(())
                }
                "owl" | "rdf" => {
                    let ont = engine.current_ontology(refresh).await?;
                    print!("{}", ontology::export_owl_xml(&ont));
                    Ok(())
                }
                _ => bail!(
                    "Unsupported export format '{format}'. Supported formats: ossie, turtle (ttl), owl (rdf), spotlight"
                ),
            }
        }
        Some(Cmd::Peek {
            model,
            table,
            column,
            search,
            limit,
        }) => {
            let out = engine
                .peek(&model, &table, &column, search.as_deref(), limit)
                .await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(())
        }
        Some(Cmd::Query {
            model,
            dax,
            measures,
            group_by,
            top,
        }) => {
            let spec = SingleQuerySpec {
                model,
                dax,
                measures,
                group_by,
                top,
                ..Default::default()
            };
            let out = engine.query_batch(vec![spec]).await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(())
        }
        Some(Cmd::Explain {
            model,
            measure,
            decompose_by,
            top_k,
        }) => {
            let out = engine
                .explain(&model, &measure, vec![], vec![], decompose_by.as_deref(), top_k)
                .await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(())
        }
        Some(Cmd::Rollback { target, to_version }) => {
            let receipt = engine
                .rollback_ontology(&target, to_version.as_deref())
                .await?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
            Ok(())
        }
        Some(Cmd::Login { .. })
        | Some(Cmd::Validate { .. })
        | Some(Cmd::Diff { .. })
        | Some(Cmd::Plan { .. })
        | Some(Cmd::Publish { .. })
        | Some(Cmd::Import { .. })
        | Some(Cmd::Checkpoints { .. }) => unreachable!(),
    }
}
