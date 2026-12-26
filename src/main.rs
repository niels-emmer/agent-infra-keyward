use agent_infra_kit::sqlite::Db;
use anyhow::Result;
use clap::{Parser, Subcommand};
use keyward::app::{build_router, build_state};
use keyward::config::Config;
use keyward::store::Store;
use std::sync::Arc;

#[derive(Parser)]
#[command(
    name = "keyward",
    version,
    about = "Capability gateway for the agent-infra MCP servers"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP + MCP server (default).
    Serve,
    /// Probe the local health endpoint (container healthcheck).
    Healthcheck,
    /// Print the version.
    Version,
    /// Manage principals.
    Principal {
        #[command(subcommand)]
        action: PrincipalAction,
    },
    /// Inspect the audit log.
    Audit {
        #[command(subcommand)]
        action: AuditAction,
    },
    /// Inspect configured backends.
    Backends {
        #[command(subcommand)]
        action: BackendsAction,
    },
}

#[derive(Subcommand)]
enum PrincipalAction {
    /// Create a principal and print its token once.
    Add {
        name: String,
        #[arg(long = "cap", value_name = "CAP")]
        caps: Vec<String>,
    },
    /// List principals (no tokens).
    List,
    /// Revoke a principal.
    Revoke { name: String },
}

#[derive(Subcommand)]
enum AuditAction {
    /// Show the audit log (newest first).
    List {
        #[arg(long)]
        principal: Option<String>,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        limit: Option<u64>,
    },
}

#[derive(Subcommand)]
enum BackendsAction {
    /// Show configured backends and whether their token files are available.
    List,
}

#[tokio::main]
async fn main() -> Result<()> {
    agent_infra_kit::cli::init_logging("keyward=info,tower_http=warn");
    let cli = Cli::parse();
    match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => serve(Config::from_env()?).await,
        Command::Healthcheck => {
            let port = agent_infra_kit::cli::port(8791);
            agent_infra_kit::cli::healthcheck(port)
        }
        Command::Version => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::Principal { action } => {
            let cfg = Config::from_env()?;
            let store = open_store(&cfg)?;
            match action {
                PrincipalAction::Add { name, caps } => {
                    let token = store.add_principal(&name, &caps)?;
                    println!("principal '{name}' created.");
                    println!("token (shown once — give it to the agent, never commit it):");
                    println!("{token}");
                    Ok(())
                }
                PrincipalAction::List => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&store.list_principals()?)?
                    );
                    Ok(())
                }
                PrincipalAction::Revoke { name } => {
                    if store.revoke_principal(&name)? {
                        println!("revoked principal '{name}'");
                    } else {
                        println!("no active principal named '{name}'");
                    }
                    Ok(())
                }
            }
        }
        Command::Audit { action } => {
            let cfg = Config::from_env()?;
            let store = open_store(&cfg)?;
            match action {
                AuditAction::List {
                    principal,
                    since,
                    limit,
                } => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&store.list_audit(
                            principal.as_deref(),
                            since,
                            limit
                        )?)?
                    );
                    Ok(())
                }
            }
        }
        Command::Backends { action } => {
            let cfg = Config::from_env()?;
            match action {
                BackendsAction::List => {
                    for backend in &cfg.backends {
                        println!(
                            "{:<12} {} token_available={}",
                            backend.name,
                            backend.url,
                            keyward::server::token_available(&backend.token_file)
                        );
                    }
                    Ok(())
                }
            }
        }
    }
}

fn open_store(cfg: &Config) -> Result<Store> {
    let db = Db::open(&cfg.db_path)?;
    Store::new(db)
}

async fn serve(cfg: Config) -> Result<()> {
    let store = Arc::new(open_store(&cfg)?);
    let backends = Arc::new(cfg.backends.clone());
    let state = build_state(store, cfg.token.clone(), backends, &cfg.public_base_url);
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(&cfg.bind).await?;
    tracing::info!(bind = %cfg.bind, db = %cfg.db_path, backends = cfg.backends.len(), "keyward listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(agent_infra_kit::http::shutdown_signal())
        .await?;
    Ok(())
}
