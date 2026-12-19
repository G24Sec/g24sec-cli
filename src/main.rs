//! g24 — the G24SEC terminal client.
//!
//! Players: browse, download, submit, hints, leaderboard. Organisers: run
//! events and challenges from manifests (validate, create, update, publish,
//! export). Auth is a browser device flow; the CLI never sees a password.

mod api;
mod manifest;
mod organiser;
mod out;
mod play;
mod requests;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use api::Api;

#[derive(Parser)]
#[command(name = "g24", version, about = "G24SEC from your terminal")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    /// API base URL (default https://api-3.g24sec.com, or $G24_API)
    #[arg(long, global = true)]
    api: Option<String>,
}

#[derive(Subcommand)]
enum UploadsCmd {
    /// Show uploads that a later attempt would resume
    List,
    /// Cancel one upload by file name, or every one with --all
    Cancel {
        name: Option<String>,
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand)]
enum Cmd {
    // ── everyone ──
    /// Sign in via browser approval
    Login,
    /// Sign out (forget the cached token)
    Logout,
    /// Who am I (rating, role)
    Me,
    /// Challenge taxonomy with live counts
    Categories,
    /// List challenges, optionally by category
    List {
        #[arg(long)]
        category: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Only challenges from this event slug
        #[arg(long)]
        event: Option<String>,
    },
    /// Show one challenge (description, points, hints, artifacts)
    Show { id: Option<String> },
    /// Download artifacts with printed sha256
    Get {
        id: Option<String>,
        #[arg(long, default_value = ".")]
        dest: PathBuf,
    },
    /// Submit a flag
    Submit { id: String, flag: String },
    /// Hints: unlocks the next locked hint (may cost points); `--list` only lists, `--unlock N` picks one
    Hint {
        id: Option<String>,
        /// Hint id to unlock
        #[arg(long)]
        unlock: Option<u64>,
        /// Only list the hints, unlock nothing
        #[arg(long)]
        list: bool,
    },
    /// Leaderboard (global, or --event slug)
    Leaderboard {
        #[arg(long)]
        event: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Live refresh every N seconds
        #[arg(long)]
        watch: bool,
        #[arg(long, default_value_t = 15)]
        interval: u64,
    },
    /// Show an event (state, dates, your role or registration)
    Event { slug: String },
    /// Register for an event
    Join {
        slug: String,
        #[arg(long)]
        team: Option<String>,
        /// Access code for a private or unlisted event
        #[arg(long)]
        code: Option<String>,
    },

    // ── organisers: discover ──
    /// Organisations you can host events under
    Orgs,
    /// Events you organise or help run
    Events,
    /// Challenges you can manage (all, or one event's with --event)
    Mine {
        #[arg(long)]
        event: Option<String>,
    },

    // ── organisers: check and create ──
    /// Check a challenge or event manifest offline (no login, no network)
    Validate {
        /// Manifest file or directory (default g24.toml / event.toml)
        path: Option<PathBuf>,
    },
    /// Create an event (as a draft) from event.toml
    EventNew {
        #[arg(long, default_value = "event.toml")]
        manifest: PathBuf,
        /// Print the request, send nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Apply event.toml settings to an existing event
    EventUpdate {
        slug: String,
        #[arg(long, default_value = "event.toml")]
        manifest: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    /// Patch event fields key=value
    EventSet {
        slug: String,
        #[arg(long = "set", value_parser = parse_kv)]
        values: Vec<(String, String)>,
    },
    /// Move an event between states (draft, published, registration_open, live, paused, ended, archived) or add time
    EventState {
        slug: String,
        state: Option<String>,
        /// Extend the clock by N seconds (max 604800)
        #[arg(long)]
        add_seconds: Option<u64>,
    },
    /// Create or update an event and all challenges listed in event.toml
    Push {
        #[arg(default_value = "event.toml")]
        manifest: PathBuf,
        /// Also make every pushed challenge visible
        #[arg(long)]
        publish: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Create a challenge from a manifest (hidden until published)
    New {
        #[arg(long, default_value = "g24.toml")]
        manifest: PathBuf,
        #[arg(long)]
        event: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Overwrite a challenge from a manifest
    Update {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
        #[arg(long, default_value = "g24.toml")]
        manifest: PathBuf,
        /// Move it to this event
        #[arg(long)]
        event: Option<String>,
        /// Upload the manifest's files again
        #[arg(long)]
        files: bool,
        /// Delete and re-create costed hints (players lose hint unlocks)
        #[arg(long)]
        replace_hints: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Patch challenge fields key=value
    Set {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
        #[arg(long = "set", value_parser = parse_kv)]
        values: Vec<(String, String)>,
    },
    /// Make a challenge visible; with no id, create from a manifest and verify artifacts
    Publish {
        /// Challenge id or title to make visible
        id: Option<String>,
        #[arg(long, default_value = "g24.toml")]
        manifest: PathBuf,
        #[arg(long)]
        event: Option<String>,
        /// (manifest mode) also make it visible after verification
        #[arg(long)]
        live: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Hide a challenge from players
    Unpublish {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
    },
    /// Delete a challenge (needs --confirm)
    Delete {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
        #[arg(long)]
        confirm: bool,
    },
    /// Upload attachments
    FilesAdd {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
        paths: Vec<PathBuf>,
    },
    /// Remove an attachment by file id
    FilesRemove {
        /// Challenge id or title
        id: String,
        file_id: u64,
    },
    /// Interrupted uploads: list them, or cancel so the next attempt starts fresh
    Uploads {
        #[command(subcommand)]
        action: UploadsCmd,
    },
    /// Verify artifacts: health + sha256 vs local files
    Verify {
        id: String,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// List a challenge's flags (static ones are hashed, regex ones show the pattern)
    Flags {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
    },
    /// Add a flag: --flag VALUE or --regex PATTERN
    FlagAdd {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
        #[arg(long)]
        flag: Option<String>,
        #[arg(long)]
        regex: Option<String>,
        #[arg(long)]
        ignore_case: bool,
        #[arg(long)]
        points: Option<u64>,
    },
    /// Remove a flag by id
    FlagRemove {
        /// Challenge id or title
        id: String,
        flag_id: u64,
    },
    /// Add a hint to a challenge
    HintAdd {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
        #[arg(long)]
        content: String,
        /// Points a player pays to unlock it
        #[arg(long, default_value_t = 0)]
        cost: u64,
        #[arg(long)]
        title: Option<String>,
    },

    // ── organisers: results ──
    /// Submissions for an event (staff)
    Submissions {
        event: String,
        /// all, correct or incorrect
        #[arg(long = "type", default_value = "all")]
        kind: String,
        #[arg(long)]
        challenge: Option<u64>,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        q: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long, default_value_t = 1)]
        page: usize,
    },
    /// Who solved a challenge
    Solves {
        /// Challenge id or title (omit to pick from yours)
        id: Option<String>,
    },
    /// Anti-cheat alerts for an event (staff)
    Anticheat {
        event: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Export an event table as CSV: scoreboard, submissions, users, teams, challenges, awards
    Export {
        event: String,
        #[arg(long, default_value = "scoreboard")]
        table: String,
        /// Write to this file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn parse_kv(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((k, v)) if !k.is_empty() => Ok((k.to_string(), v.to_string())),
        _ => Err("expected key=value".into()),
    }
}

fn split_args(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in line.chars() {
        match (quote, ch) {
            (None, '"') | (None, '\'') => quote = Some(ch),
            (Some(q), c) if c == q => quote = None,
            (None, ' ') | (None, '\t') => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            (_, c) => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

async fn dispatch(cmd: Cmd, api: &Api) -> Result<()> {
    use organiser as o;
    match cmd {
        Cmd::Login => play::login(api).await?,
        Cmd::Logout => play::logout()?,
        Cmd::Me => play::me(api).await?,
        Cmd::Categories => play::categories(api).await?,
        Cmd::List {
            category,
            limit,
            event,
        } => play::list(api, category, limit, event).await?,
        Cmd::Event { slug } => play::event(api, slug).await?,
        Cmd::Join { slug, team, code } => play::join(api, slug, team, code).await?,
        Cmd::Show { id } => {
            let id = play::resolve_name(api, id, "challenge").await?;
            play::show(api, id).await?
        }
        Cmd::Get { id, dest } => {
            let id = play::resolve_name(api, id, "challenge").await?;
            play::get(api, id, dest).await?
        }
        Cmd::Submit { id, flag } => {
            let id = play::resolve_name(api, Some(id), "challenge to submit to").await?;
            play::submit(api, id, flag).await?
        }
        Cmd::Hint { id, unlock, list } => {
            let id = play::resolve_name(api, id, "challenge").await?;
            play::hint(api, id, unlock, list).await?
        }
        Cmd::Leaderboard {
            event,
            limit,
            watch,
            interval,
        } => play::leaderboard(api, &event, limit, watch, interval).await?,

        Cmd::Orgs => o::orgs(api).await?,
        Cmd::Events => o::my_events(api).await?,
        Cmd::Mine { event } => o::mine(api, event).await?,
        Cmd::Validate { path } => {
            if !o::validate(path)? {
                anyhow::bail!("validation failed");
            }
        }
        Cmd::EventNew { manifest, dry_run } => o::event_new(api, manifest, dry_run).await?,
        Cmd::EventUpdate {
            slug,
            manifest,
            dry_run,
        } => o::event_update(api, &slug, manifest, dry_run).await?,
        Cmd::EventSet { slug, values } => o::event_set(api, &slug, values).await?,
        Cmd::EventState {
            slug,
            state,
            add_seconds,
        } => o::event_state(api, &slug, state, add_seconds).await?,
        Cmd::Push {
            manifest,
            publish,
            dry_run,
        } => o::push(api, manifest, publish, dry_run).await?,
        Cmd::New {
            manifest,
            event,
            dry_run,
        } => o::new(api, manifest, event, dry_run).await?,
        Cmd::Update {
            id,
            manifest,
            event,
            files,
            replace_hints,
            dry_run,
        } => o::update(api, id, manifest, event, files, replace_hints, dry_run).await?,
        Cmd::Set { id, values } => o::set(api, id, values).await?,
        Cmd::Publish { id: Some(id), .. } => o::set_visible(api, Some(id), true).await?,
        Cmd::Publish {
            id: None,
            manifest,
            event,
            live,
            dry_run,
        } => {
            // No id and no manifest file: pick one of the challenges this
            // account manages instead of failing on a missing default file.
            if manifest.exists() {
                o::publish_manifest(api, manifest, event, live, dry_run).await?
            } else {
                let id = o::resolve_challenge(api, None).await?;
                o::set_visible(api, Some(id.to_string()), true).await?
            }
        }
        Cmd::Unpublish { id } => o::set_visible(api, id, false).await?,
        Cmd::Delete { id, confirm } => o::delete(api, id, confirm).await?,
        Cmd::FilesAdd { id, paths } => o::files_add(api, id, paths).await?,
        Cmd::FilesRemove { id, file_id } => o::files_remove(api, Some(id), file_id).await?,
        Cmd::Uploads { action } => match action {
            UploadsCmd::List => Api::uploads_list()?,
            UploadsCmd::Cancel { name, all } => api.uploads_cancel(name, all).await?,
        },
        Cmd::Verify { id, manifest } => {
            let rid = o::resolve_challenge(api, Some(id)).await?;
            o::verify(api, rid, manifest).await?
        }
        Cmd::Flags { id } => o::flags(api, id).await?,
        Cmd::FlagAdd {
            id,
            flag,
            regex,
            ignore_case,
            points,
        } => o::flag_add(api, id, flag, regex, ignore_case, points).await?,
        Cmd::FlagRemove { id, flag_id } => o::flag_remove(api, Some(id), flag_id).await?,
        Cmd::HintAdd {
            id,
            content,
            cost,
            title,
        } => o::hint_add(api, id, content, cost, title).await?,
        Cmd::Submissions {
            event,
            kind,
            challenge,
            user,
            q,
            limit,
            page,
        } => {
            o::submissions(
                api,
                &event,
                o::SubmissionFilter {
                    kind,
                    challenge,
                    user,
                    q,
                    limit,
                    page,
                },
            )
            .await?
        }
        Cmd::Solves { id } => o::solves(api, id).await?,
        Cmd::Anticheat { event, limit } => o::anticheat(api, &event, limit).await?,
        Cmd::Export { event, table, out } => o::export(api, &event, &table, out).await?,
    }
    Ok(())
}

const SHELL_HELP: &str = "\
players:    login logout me categories list show get submit hint leaderboard event join
organisers: orgs events mine validate event-new event-update event-set event-state push
            new update set publish unpublish delete files-add files-remove verify
            flags flag-add flag-remove hint-add submissions solves anticheat export
examples:   list --limit 10 | submit 38 'G24{...}' | validate event.toml | push --dry-run";

async fn shell(api: &Api) -> Result<()> {
    println!("g24 shell — type `help` for commands, `exit` to quit.");
    let mut rl = rustyline::DefaultEditor::new()?;
    let hist = api::config_dir()
        .map(|d| d.join("history"))
        .unwrap_or_else(|_| PathBuf::from(".g24-history"));
    let _ = rl.load_history(&hist);
    while let Ok(input) = rl.readline("g24> ") {
        let line = input.trim();
        if line.is_empty() {
            continue;
        }
        if line == "exit" || line == "quit" {
            break;
        }
        if line == "help" {
            println!("{SHELL_HELP}");
            continue;
        }
        let argv = std::iter::once("g24".to_string()).chain(split_args(line));
        let cmd = match Cli::try_parse_from(argv) {
            Ok(c) => c.cmd,
            Err(e) => {
                e.print()?;
                continue;
            }
        };
        let Some(cmd) = cmd else { continue };
        if let Err(e) = dispatch(cmd, api).await {
            println!("error: {:#}", e);
        }
    }
    let _ = rl.save_history(&hist);
    Ok(())
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let api = Api::from_cli(&cli.api);
    let result = match cli.cmd {
        Some(cmd) => dispatch(cmd, &api).await,
        None => shell(&api).await,
    };
    if let Err(e) = result {
        out::err(&format!("{e:#}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn split_args_respects_quotes() {
        assert_eq!(
            split_args("submit 38 'G24{a b}'"),
            vec!["submit", "38", "G24{a b}"]
        );
        assert_eq!(
            split_args("join x --team \"Maseno Knights\""),
            vec!["join", "x", "--team", "Maseno Knights"]
        );
    }

    #[test]
    fn parse_kv_accepts_and_rejects() {
        assert_eq!(
            parse_kv("points=300").unwrap(),
            ("points".into(), "300".into())
        );
        assert_eq!(parse_kv("a=b=c").unwrap().1, "b=c");
        assert!(parse_kv("novalue").is_err());
        assert!(parse_kv("=x").is_err());
    }

    #[test]
    fn live_points_prefers_decayed_value() {
        assert_eq!(
            play::live_points(&json!({"points": 500, "value": 320})),
            320
        );
        assert_eq!(play::live_points(&json!({"points": 500})), 500);
    }

    #[test]
    fn u64_either_reads_both_casings() {
        assert_eq!(
            play::u64_either(
                &json!({"initialPoints": 5}),
                "initialPoints",
                "initial_points"
            ),
            Some(5)
        );
        assert_eq!(
            play::u64_either(
                &json!({"initial_points": 7}),
                "initialPoints",
                "initial_points"
            ),
            Some(7)
        );
    }

    #[test]
    fn cli_definition_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn every_command_parses() {
        for line in [
            "validate event.toml",
            "event-new --dry-run",
            "event-state my-event published",
            "event-state my-event --add-seconds 600",
            "push event.toml --publish --dry-run",
            "new --manifest g24.toml --event my-event --dry-run",
            "update 38 --files --replace-hints",
            "publish 38",
            "publish --manifest g24.toml --live",
            "unpublish 38",
            "flag-add 38 --regex G24\\{.*\\}",
            "hint-add 38 --content hi --cost 20",
            "submissions my-event --type correct --limit 10",
            "export my-event --table users --out users.csv",
            "hint 38 --unlock 4",
            "join my-event --code ABC123",
        ] {
            let argv = std::iter::once("g24".to_string()).chain(split_args(line));
            Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("{line}: {e}"));
        }
    }
}
