//! `savesync`: pair a device, sync once, or run in the background.

mod local_api;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use savesync_core::config::AppPaths;
use savesync_core::model::SyncMode;
use savesync_core::sync::{Engine, SyncFilter};
use savesync_core::{runner, AGENT_API_PORT};

#[derive(Parser)]
#[command(name = "savesync", version, about = "Sync and version your game saves with a SaveSync server")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Connect this device to a server, using a pairing code from the web console or the admin password.
    Pair {
        /// e.g. `nas`, `192.168.1.10` or `https://saves.example.com`
        server: String,
        /// 6-character pairing code or admin password
        secret: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// Forget the server connection.
    Unpair,
    /// Show the connection and the result of the last sync.
    Status,
    /// List the saves found on this machine (no network).
    Scan,
    /// Sync now.
    Sync {
        /// Only this game (server game id)
        #[arg(long)]
        game: Option<String>,
    },
    /// Run in the background: sync periodically and shortly after a game saved.
    Daemon {
        /// Port of the local control API (used by the Steam Deck plugin); 0 disables it.
        #[arg(long, default_value_t = AGENT_API_PORT)]
        api_port: u16,
    },
    /// List the games on the server.
    Games,
    /// Make an older checkpoint current again and download it.
    Restore { game: String, checkpoint: String },
    /// Set how a source syncs: sync, backup, off or default.
    Mode { source: String, mode: String },
    /// Add a folder by hand.
    Add {
        title: String,
        path: std::path::PathBuf,
        #[arg(long, default_value = "pc")]
        system: String,
    },
    /// Install a background service that starts with your session (Linux, systemd).
    InstallService,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("SAVESYNC_LOG").unwrap_or_else(|_| "info".into()))
        .with_target(false)
        .init();
    let cli = Cli::parse();
    let engine = Engine::load(AppPaths::detect())?;

    match cli.cmd {
        Cmd::Pair { server, secret, name } => {
            let resp = engine.pair(&server, &secret, name).await?;
            println!("✔ Paired with \"{}\" as device {}", resp.server_name, engine.config().device_name);
            println!("  Run `savesync sync` once, or `savesync daemon` to keep syncing in the background.");
        }
        Cmd::Unpair => {
            engine.unpair()?;
            println!("✔ This device is no longer connected.");
        }
        Cmd::Status => {
            let cfg = engine.config();
            match (&cfg.server_url, cfg.is_paired()) {
                (Some(url), true) => println!("Server:  {url}\nDevice:  {}", cfg.device_name),
                _ => println!("Not paired. Run: savesync pair <server> <code>"),
            }
            println!("Config:  {}", engine.paths().config_file.display());
            if cfg.paused {
                println!("Syncing is paused.");
            }
        }
        Cmd::Scan => {
            let sources = engine.scan().await;
            if sources.is_empty() {
                println!("No saves found. Add folders with `savesync add <title> <path>`.");
            }
            let cfg = engine.config();
            for s in &sources {
                let mode = cfg.source_modes.get(&s.id).copied().unwrap_or(s.default_mode);
                println!(
                    "{:<40} {:<22} {:<7} {}  [{}]",
                    truncate(&s.identity.title, 40),
                    truncate(&s.label, 22),
                    mode_name(mode),
                    s.display_root,
                    s.id
                );
            }
            println!("\n{} save location(s) found.", sources.len());
        }
        Cmd::Sync { game } => {
            let filter = game.map(SyncFilter::Game).unwrap_or(SyncFilter::All);
            let report = engine.sync(filter).await?;
            for s in engine.status().sources.iter().filter(|s| s.state != savesync_core::sync::SourceState::Synced) {
                println!("{:<40} {:<22} {:?}{}", truncate(&s.title, 40), truncate(&s.label, 22), s.state,
                    s.message.as_ref().map(|m| format!(": {m}")).unwrap_or_default());
            }
            println!(
                "✔ {} uploaded, {} downloaded, {} conflicts resolved, {} unchanged, {} errors",
                report.uploaded, report.downloaded, report.conflicts, report.unchanged, report.errors
            );
        }
        Cmd::Daemon { api_port } => {
            let handle = runner::spawn(engine.clone());
            if api_port != 0 {
                let e = engine.clone();
                let h = handle.clone();
                tokio::spawn(async move {
                    if let Err(err) = local_api::serve(e, h, api_port).await {
                        tracing::error!("local API: {err:#}");
                    }
                });
            }
            tracing::info!("SaveSync agent running (config: {})", engine.paths().config_file.display());
            tokio::signal::ctrl_c().await?;
        }
        Cmd::Games => {
            let client = engine.client().ok_or_else(|| anyhow!("not paired"))?;
            for g in client.games().await? {
                println!(
                    "{:<26} {:<40} {:<8} {:>3} checkpoints  {}",
                    g.id,
                    truncate(&g.title, 40),
                    g.system,
                    g.snapshot_count,
                    g.sources.iter().map(|s| format!("{}/{}", s.device_name, s.label)).collect::<Vec<_>>().join(", ")
                );
            }
        }
        Cmd::Restore { game, checkpoint } => {
            let client = engine.client().ok_or_else(|| anyhow!("not paired"))?;
            client.restore(&game, &checkpoint).await?;
            engine.sync(SyncFilter::Game(game)).await?;
            println!("✔ Restored. Other devices pick it up on their next sync.");
        }
        Cmd::Mode { source, mode } => {
            let m = match mode.as_str() {
                "sync" => Some(SyncMode::Sync),
                "backup" => Some(SyncMode::Backup),
                "off" => Some(SyncMode::Off),
                "default" => None,
                _ => return Err(anyhow!("mode must be sync, backup, off or default")),
            };
            engine.set_source_mode(&source, m)?;
            println!("✔ Saved.");
        }
        Cmd::Add { title, path, system } => {
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            engine.update_config(|c| {
                let id = savesync_core::adapters::source_id(&["custom", &title, &path.to_string_lossy()]);
                c.custom.push(savesync_core::config::CustomSource { id, title: title.clone(), path: path.clone(), system, pattern: None });
            })?;
            println!("✔ Added {}. It syncs on the next run.", path.display());
        }
        Cmd::InstallService => install_service()?,
    }
    Ok(())
}

fn mode_name(m: SyncMode) -> &'static str {
    match m {
        SyncMode::Sync => "sync",
        SyncMode::Backup => "backup",
        SyncMode::Off => "off",
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

#[cfg(target_os = "linux")]
fn install_service() -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"))
        .join("systemd/user");
    std::fs::create_dir_all(&dir)?;
    let unit = format!(
        "[Unit]\nDescription=SaveSync game save sync\nAfter=network-online.target\n\n[Service]\nExecStart={} daemon\nRestart=on-failure\nRestartSec=10\n\n[Install]\nWantedBy=default.target\n",
        exe.display()
    );
    std::fs::write(dir.join("savesync.service"), unit)?;
    let status = std::process::Command::new("systemctl").args(["--user", "enable", "--now", "savesync.service"]).status()?;
    if !status.success() {
        return Err(anyhow!("systemctl failed; the unit file is at {}", dir.join("savesync.service").display()));
    }
    println!("✔ SaveSync now runs in the background (systemctl --user status savesync).");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn install_service() -> Result<()> {
    Err(anyhow!("use the SaveSync desktop app on this system; it starts with your session and lives in the tray"))
}
