use clap::{Parser, Subcommand};
use std::path::PathBuf;
use uptrail::cache::{Cache, CacheMode};
use uptrail::github::Http;
use uptrail::lock::FlakeLock;
use uptrail::nixeval::NixEval;
use uptrail::output::{self, Row};
use uptrail::resolve::{resolve, Status};
use uptrail::scan::scan;
use uptrail::status;
use uptrail::tag::Wait;

/// Tells you when the upstream fix your workaround waits on has arrived.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check every tag against GitHub and print its status.
    Check {
        /// Folder to scan (default: the current one).
        path: Option<PathBuf>,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
        /// Use cached answers only.
        #[arg(long, conflicts_with = "refresh")]
        offline: bool,
        /// Ignore cached answers.
        #[arg(long)]
        refresh: bool,
        /// Also write uptrail.status.json, which the uptrail NixOS and Home
        /// Manager modules read to warn at rebuild time.
        #[arg(long)]
        write: bool,
    },
    /// Print the tags found, without asking GitHub.
    List {
        /// Folder to scan (default: the current one).
        path: Option<PathBuf>,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
}

fn main() {
    let cli = Cli::parse();
    match run(cli.cmd) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("uptrail: {e:#}");
            std::process::exit(2);
        }
    }
}

fn run(cmd: Cmd) -> anyhow::Result<i32> {
    let (rows, json) = match cmd {
        Cmd::List { path, json } => {
            let root = path.unwrap_or_else(|| ".".into());
            let rows = scan(&root)?
                .into_iter()
                .map(|w| match &w.spec {
                    Ok(spec) => {
                        let until = spec.until.to_string();
                        base_row(&w, until.clone(), None, format!("until={until}"), false)
                    }
                    Err(e) => invalid_row(&w, e),
                })
                .collect::<Vec<_>>();
            (rows, json)
        }
        Cmd::Check {
            path,
            json,
            offline,
            refresh,
            write,
        } => {
            let root = path.unwrap_or_else(|| ".".into());
            let waits = scan(&root)?;
            let mode = if offline {
                CacheMode::Offline
            } else if refresh {
                CacheMode::Refresh
            } else {
                CacheMode::Normal
            };
            let lock = FlakeLock::load(&root)?;
            let nix = NixEval { root: root.clone() };
            // Only set up GitHub access (and its token warning) when needed.
            let gh = waits
                .iter()
                .any(|w| w.spec.is_ok())
                .then(|| Http::new(Cache::new(mode)));
            let mut checked = Vec::new();
            let rows = waits
                .iter()
                .map(|w| match (&w.spec, &gh) {
                    (Ok(spec), Some(gh)) => {
                        let o = resolve(spec, gh, lock.as_ref(), &nix);
                        checked.push(status::Checked {
                            location: w.location.to_string(),
                            reference: spec.reference.to_string(),
                            note: spec.note.clone(),
                            fixed: o.fixed,
                            error: o.error,
                        });
                        base_row(w, spec.until.to_string(), Some(o.status), o.detail, o.error)
                    }
                    (Err(e), _) => invalid_row(w, e),
                    (Ok(_), None) => unreachable!("gh exists when a spec is valid"),
                })
                .collect::<Vec<_>>();
            if write {
                let previous = status::load(&root)?;
                let file = status::build(&checked, previous.as_ref());
                if status::write(&root, &file)? {
                    eprintln!(
                        "uptrail: wrote {}",
                        root.join(status::STATUS_FILE).display()
                    );
                }
            }
            (rows, json)
        }
    };
    if json {
        println!("{}", output::json(&rows));
    } else if rows.is_empty() {
        eprintln!("uptrail: no uptrail tags found");
    } else {
        print!("{}", output::text(&rows));
    }
    Ok(output::exit_code(&rows))
}

fn base_row(w: &Wait, until: String, status: Option<Status>, detail: String, error: bool) -> Row {
    let spec = w.spec.as_ref().ok();
    Row {
        location: w.location.to_string(),
        reference: spec.map(|s| s.reference.to_string()).unwrap_or_default(),
        until,
        status,
        detail,
        error,
        note: spec.and_then(|s| s.note.clone()),
    }
}

fn invalid_row(w: &Wait, err: &str) -> Row {
    // Show what was written, so the bad tag can be found.
    let written = w
        .raw
        .split_once("uptrail:")
        .map(|(_, rest)| rest)
        .unwrap_or(&w.raw)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    Row {
        location: w.location.to_string(),
        reference: written,
        until: String::new(),
        status: Some(Status::Invalid),
        detail: err.to_string(),
        error: true,
        note: None,
    }
}
