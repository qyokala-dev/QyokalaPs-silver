use anyhow::{Context, Result, bail, ensure};
use qyokala_server::{
    accounts::Accounts,
    http::{App, serve},
    protocol::Catalog,
};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ServerFileConfig {
    #[serde(alias = "data")]
    data_directory: Option<PathBuf>,
    #[serde(alias = "state")]
    state_directory: Option<PathBuf>,
    http_port: Option<u16>,
    gate_port: Option<u16>,
    http_only: bool,
    icons_directory: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct CliOptions {
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    state: Option<PathBuf>,
    port: Option<u16>,
    gate_port: Option<u16>,
    http_only: bool,
    icons: Option<PathBuf>,
    inspect: Option<String>,
    audit: bool,
    help: bool,
}

struct ResolvedOptions {
    data: PathBuf,
    state: PathBuf,
    port: u16,
    gate_port: Option<u16>,
    icons: Option<PathBuf>,
    inspect: Option<String>,
    audit: bool,
    help: bool,
}

fn parse_cli() -> Result<CliOptions> {
    let mut cli = CliOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--audit-content" => cli.audit = true,
            "--config" => {
                cli.config = Some(PathBuf::from(
                    args.next().context("Missing --config value")?,
                ))
            }
            "--data" => {
                cli.data = Some(PathBuf::from(args.next().context("Missing --data value")?))
            }
            "--state" => {
                cli.state = Some(PathBuf::from(args.next().context("Missing --state value")?))
            }
            "--http-port" => cli.port = Some(args.next().context("Missing port")?.parse()?),
            "--http-only" => cli.http_only = true,
            "--icons-dir" => {
                cli.icons = Some(PathBuf::from(
                    args.next().context("Missing --icons-dir value")?,
                ))
            }
            "--inspect-message" => cli.inspect = Some(args.next().context("Missing message name")?),
            "--experimental-gate-port" => {
                cli.gate_port = Some(
                    args.next()
                        .context("Missing gateway port")?
                        .parse::<u16>()?,
                );
                cli.http_only = false;
            }
            "--help" | "-h" => cli.help = true,
            _ => bail!("Unknown argument: {arg}"),
        }
    }
    Ok(cli)
}

fn from_config_dir(base: &Path, path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn resolve_options(cli: CliOptions, exe_dir: Option<&Path>) -> Result<ResolvedOptions> {
    let config_path = match cli.config {
        Some(path) => Some(path),
        None => exe_dir
            .map(|dir| dir.join("server.json"))
            .filter(|candidate| candidate.is_file()),
    };
    let mut file_cfg = None;
    let mut config_base = PathBuf::from(".");
    if let Some(path) = &config_path {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            std::path::absolute(path)?
        };
        config_base = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let bytes = fs::read(&path)
            .with_context(|| format!("Cannot read server config {}", path.display()))?;
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        let parsed: ServerFileConfig = serde_json::from_slice(bytes).with_context(|| {
            format!(
                "Invalid server config JSON (save as UTF-8): {}",
                path.display()
            )
        })?;
        file_cfg = Some(parsed);
    }

    let default_data = match exe_dir {
        Some(dir) if dir.join("server/schema.sql").is_file() => dir.join("server"),
        _ => PathBuf::from("server"),
    };
    let data = match cli.data {
        Some(path) => path,
        None => match &file_cfg {
            Some(cfg) => cfg
                .data_directory
                .clone()
                .map(|p| from_config_dir(&config_base, p))
                .unwrap_or_else(|| default_data.clone()),
            None => default_data,
        },
    };
    let state = match cli.state {
        Some(path) => path,
        None => match &file_cfg {
            Some(cfg) => cfg
                .state_directory
                .clone()
                .map(|p| from_config_dir(&config_base, p))
                .unwrap_or_else(|| data.join("state/rust")),
            None => data.join("state/rust"),
        },
    };
    let port = cli
        .port
        .or_else(|| file_cfg.as_ref().and_then(|c| c.http_port))
        .unwrap_or(31280);
    let gate_port = if cli.http_only {
        None
    } else if let Some(port) = cli.gate_port {
        Some(port)
    } else if let Some(cfg) = &file_cfg {
        if cfg.http_only || cfg.gate_port == Some(0) {
            None
        } else {
            Some(cfg.gate_port.unwrap_or(31214))
        }
    } else {
        None
    };
    let icons = match cli.icons {
        Some(path) => Some(path),
        None => file_cfg
            .as_ref()
            .and_then(|cfg| cfg.icons_directory.clone())
            .map(|p| from_config_dir(&config_base, p))
            .or_else(auto_discover_icons_root),
    };
    Ok(ResolvedOptions {
        data,
        state,
        port,
        gate_port,
        icons,
        inspect: cli.inspect,
        audit: cli.audit,
        help: cli.help,
    })
}

/// The GM console serves game icons from a local Silver Palace wiki checkout
/// or a portable-package `gm_icons` folder. Probe, in order: the package's
/// bundled icons beside the executable, then wiki checkouts near the working
/// directory and its ancestors.
fn auto_discover_icons_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("gm_icons"));
    }
    let mut cursor = std::env::current_dir().ok();
    for _ in 0..6 {
        let Some(dir) = cursor else { break };
        candidates.push(dir.join("SilverPalaceWiki/wiki/public/icons"));
        cursor = dir.parent().map(Path::to_path_buf);
    }
    candidates.into_iter().find(|path| path.is_dir())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let options = resolve_options(parse_cli()?, exe_dir.as_deref())?;
    if options.help {
        println!(
            "Qyokala Rust migration runtime (Hyper HTTP/1.1)\n\
             --data server --state server/state/rust --http-port 31280\n\
             --experimental-gate-port 31214 (enables game gateway; omit for HTTP-only)\n\
             --http-only (serve only HTTP routes)\n\
             --config server.json (JSON keys: data_directory, state_directory, http_port, gate_port; gate_port 0 disables gateway)\n\
             Without --config, a server.json beside the executable is loaded automatically; CLI flags override it.\n\
             --inspect-message msg.TypeName\n\
             --audit-content (read-only content and quest support report)"
        );
        return Ok(());
    }
    let ResolvedOptions {
        data,
        state,
        port,
        gate_port,
        icons,
        inspect,
        audit,
        ..
    } = options;
    ensure!(
        gate_port.is_none_or(|g| g != 0 && g != port),
        "Gateway port must be nonzero and differ from HTTP"
    );
    if let Some(name) = inspect {
        let catalog = Catalog::load(&data.join("protocol"))?;
        println!(
            "{:#?}",
            catalog.messages.get(&name).context("Message not found")?
        );
        return Ok(());
    }
    if audit {
        let seeds = Arc::new(qyokala_server::profiles::ProfileSeeds::load(&data)?);
        let content = qyokala_server::game::content::Content::load(&data, seeds)?;
        println!("{}", serde_json::to_string_pretty(&content.audit())?);
        return Ok(());
    }
    let accounts = Arc::new(Accounts::open(state, data.join("schema.sql"))?);
    let command_count = accounts.seeds.catalog.commands.len();
    // Content powers the web GM console even when no game gateway is served.
    let content = Arc::new(qyokala_server::game::content::Content::load(
        &data,
        accounts.seeds.clone(),
    )?);
    let auth_capacity = Arc::new(tokio::sync::Semaphore::new(4));
    let mut services = tokio::task::JoinSet::new();
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let gate = if let Some(gate_port) = gate_port {
        use qyokala_server::{
            game::Game,
            transport::{Gate, Sessions},
        };
        let map_ready = Some((
            accounts.seeds.catalog.ids["SC_ENTER_MAP"],
            accounts.seeds.catalog.ids["SC_MAP_READY_NTF"],
        ));
        let a = accounts.clone();
        let c = content.clone();
        let capacity = auth_capacity.clone();
        Some(
            Gate::bind(
                gate_port,
                Arc::new(Sessions::default()),
                Arc::new(tokio::sync::Semaphore::new(16)),
                Arc::new(move || Game::new(a.clone(), c.clone(), capacity.clone())),
                map_ready,
            )
            .await?,
        )
    } else {
        None
    };
    let app = App {
        accounts,
        content: Some(content),
        icons_root: icons,
        http_port: port,
        hash_capacity: auth_capacity,
        experimental_gate: gate_port,
    };
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    tracing::info!(event="RUST_HTTP_READY",address=%listener.local_addr()?,commands=command_count,gameplay_ready=false);
    services.spawn(serve(listener, app, stopping.clone()));
    if let Some(gate) = gate {
        services.spawn(gate.run(stopping));
    }
    let result = tokio::select! {result=services.join_next()=>{result.context("Server tasks disappeared")?.context("Server task panicked")?},_=tokio::signal::ctrl_c()=>Ok(())};
    let _ = stop.send(true);
    while let Some(result) = services.join_next().await {
        result??;
    }
    result?;
    tracing::info!(event = "RUST_STOPPED");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_config_defaults_match_http_only_repo_behavior() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let exe_dir = temp.path().join("bin");
        fs::create_dir_all(exe_dir.join("server"))?;
        fs::write(exe_dir.join("server/schema.sql"), "")?;
        let resolved = resolve_options(CliOptions::default(), Some(&exe_dir))?;
        assert_eq!(resolved.data, exe_dir.join("server"));
        assert_eq!(resolved.state, exe_dir.join("server/state/rust"));
        assert_eq!(resolved.port, 31280);
        assert_eq!(resolved.gate_port, None);
        Ok(())
    }

    #[test]
    fn auto_discovered_server_json_enables_gateway_and_cli_overrides() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let exe_dir = temp.path().join("portable");
        fs::create_dir_all(&exe_dir)?;
        fs::write(
            exe_dir.join("server.json"),
            serde_json::to_vec(&serde_json::json!({
                "data_directory": "server",
                "http_port": 32280,
                "gate_port": 32214
            }))?,
        )?;
        let resolved = resolve_options(CliOptions::default(), Some(&exe_dir))?;
        assert_eq!(resolved.data, exe_dir.join("server"));
        assert_eq!(resolved.state, exe_dir.join("server/state/rust"));
        assert_eq!(resolved.port, 32280);
        assert_eq!(resolved.gate_port, Some(32214));

        let cli = CliOptions {
            config: Some(exe_dir.join("server.json")),
            port: Some(33380),
            http_only: true,
            ..CliOptions::default()
        };
        let resolved = resolve_options(cli, Some(&exe_dir))?;
        assert_eq!(resolved.port, 33380);
        assert_eq!(resolved.gate_port, None);
        Ok(())
    }

    #[test]
    fn gate_port_zero_disables_gateway_and_explicit_cli_gate_reenables() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let cfg = temp.path().join("cfg.json");
        fs::write(&cfg, "{\"gate_port\": 0}")?;
        let resolved = resolve_options(
            CliOptions {
                config: Some(cfg.clone()),
                ..CliOptions::default()
            },
            None,
        )?;
        assert_eq!(resolved.gate_port, None);
        let resolved = resolve_options(
            CliOptions {
                config: Some(cfg),
                gate_port: Some(31215),
                ..CliOptions::default()
            },
            None,
        )?;
        assert_eq!(resolved.gate_port, Some(31215));
        Ok(())
    }
}
