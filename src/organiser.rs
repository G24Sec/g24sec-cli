//! Organiser commands: events, challenges, flags, hints, publishing, exports.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::api::Api;
use crate::manifest::{
    self, Issue, Manifest, challenge_path, has_errors, load_event, load_manifest, require_valid,
};
use crate::out;
use crate::requests::{
    self, Body, Kind, challenge_body, event_create_body, event_ref, event_update_body, hint_bodies,
};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn print_issues(label: &str, issues: &[Issue]) {
    for i in issues {
        if i.error {
            out::err(&format!("{label}: {}", i.msg));
        } else {
            out::warn(&format!("{label}: {}", i.msg));
        }
    }
}

fn show_request(method: &str, path: &str, body: &Body, files: &[(String, usize)]) {
    out::info(&format!("dry run: {method} {path}"));
    println!(
        "{}",
        serde_json::to_string_pretty(&requests::redact_for_display(body)).unwrap_or_default()
    );
    for (n, len) in files {
        println!("  + file {n} ({len} bytes)");
    }
}

// ───────────────────────── challenge lookup ─────────────────────────

/// A challenge id, a title (substring, exact wins), or a picker when omitted.
///
/// The player resolver only sees the practice arena; this one lists every
/// challenge the account can manage, event ones included, so an organiser
/// never has to remember a numeric id.
pub async fn resolve_challenge(api: &Api, raw: Option<String>) -> Result<u64> {
    let raw = raw.unwrap_or_default();
    let raw = raw.trim();
    if let Ok(n) = raw.parse::<u64>() {
        return Ok(n);
    }
    api.need_login()?;
    let v = api
        .call(api.get("/api/ctf-challenges/my-challenges"))
        .await?;
    let items = v["challenges"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        bail!("you have no challenges to manage");
    }
    let label = |c: &Value| format!("{:>5}  {}", c["id"], s(c, "title"));
    let pick = |list: &[&Value], prompt: &str| -> Result<u64> {
        if !std::io::stdin().is_terminal() {
            bail!("pass a challenge id or title");
        }
        let labels: Vec<String> = list.iter().map(|c| label(c)).collect();
        let sel = dialoguer::Select::new()
            .with_prompt(prompt)
            .items(&labels)
            .default(0)
            .interact()?;
        Ok(list[sel]["id"].as_u64().unwrap_or(0))
    };
    if raw.is_empty() {
        let all: Vec<&Value> = items.iter().collect();
        return pick(&all, "challenge");
    }
    let needle = raw.to_lowercase();
    let hits: Vec<&Value> = items
        .iter()
        .filter(|c| s(c, "title").to_lowercase().contains(&needle))
        .collect();
    if let Some(exact) = hits
        .iter()
        .find(|c| s(c, "title").to_lowercase() == needle)
    {
        return Ok(exact["id"].as_u64().unwrap_or(0));
    }
    match hits.len() {
        0 => bail!("no challenge matching '{raw}' among yours"),
        1 => Ok(hits[0]["id"].as_u64().unwrap_or(0)),
        _ => pick(&hits, "multiple matches"),
    }
}

// ───────────────────────── listing ─────────────────────────

pub async fn orgs(api: &Api) -> Result<()> {
    api.need_login()?;
    let v = api.call(api.get("/api/organizations/manageable")).await?;
    let list = v["organizations"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        println!("no organisations (create one on the website, then host events under it)");
    }
    for o in list {
        println!(
            "{:>5}  {:<28} {:<8} {}",
            o["id"],
            s(&o, "name"),
            s(&o, "myRole"),
            if o["canManage"].as_bool() == Some(true) {
                "can host events"
            } else {
                ""
            }
        );
    }
    Ok(())
}

pub async fn my_events(api: &Api) -> Result<()> {
    api.need_login()?;
    let v = api
        .call(
            api.get("/api/ctf-events/my-events")
                .query(&[("limit", "50")]),
        )
        .await?;
    let list = v["events"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        println!("no events yet (g24 event-new --manifest event.toml)");
    }
    for e in list {
        println!(
            "{:<32} {:<18} {}",
            s(&e, "slug"),
            s(&e, "state"),
            s(&e, "title")
        );
    }
    Ok(())
}

pub async fn mine(api: &Api, event: Option<String>) -> Result<()> {
    api.need_login()?;
    let v = match &event {
        Some(slug) => {
            api.call(api.get(&format!("/api/ctf-challenges/{slug}")))
                .await?
        }
        None => {
            api.call(api.get("/api/ctf-challenges/my-challenges"))
                .await?
        }
    };
    let list = v["challenges"].as_array().cloned().unwrap_or_default();
    println!("    id  state   title                      category              pts  release");
    for c in &list {
        let state = if c["isVisible"].as_bool() == Some(true) {
            "live"
        } else {
            "hidden"
        };
        println!(
            "{:>6}  {:<7} {:<26} {:<20} {:>5}  {}",
            c["id"],
            state,
            s(c, "title").chars().take(26).collect::<String>(),
            s(c, "category").chars().take(20).collect::<String>(),
            c["points"].as_u64().unwrap_or(0),
            s(c, "releaseTime"),
        );
    }
    println!("{} challenge(s)", list.len());
    Ok(())
}

// ───────────────────────── validate ─────────────────────────

fn is_event_table(t: &toml::Table, path: &Path) -> bool {
    if path.file_name().and_then(|n| n.to_str()) == Some("event.toml") {
        return true;
    }
    !t.contains_key("category")
        && [
            "challenges",
            "slug",
            "event_start",
            "event_end",
            "registration_start",
            "visibility",
            "short_description",
            "max_team_size",
        ]
        .iter()
        .any(|k| t.contains_key(*k))
}

fn resolve_manifest_path(path: Option<PathBuf>) -> PathBuf {
    match path {
        Some(p) if p.is_dir() => {
            let ev = p.join("event.toml");
            if ev.exists() { ev } else { p.join("g24.toml") }
        }
        Some(p) => p,
        None => {
            if Path::new("event.toml").exists() && !Path::new("g24.toml").exists() {
                PathBuf::from("event.toml")
            } else {
                PathBuf::from("g24.toml")
            }
        }
    }
}

/// Offline check of a challenge or event manifest. Returns true when valid.
pub fn validate(path: Option<PathBuf>) -> Result<bool> {
    let path = resolve_manifest_path(path);
    let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let table: toml::Table =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let mut ok = true;
    if is_event_table(&table, &path) {
        let (e, dir, issues) = load_event(&path)?;
        print_issues(&path.display().to_string(), &issues);
        ok &= !has_errors(&issues);
        out::ok(&format!(
            "event `{}` ({} challenge manifest(s) listed)",
            e.effective_slug(),
            e.challenges.len()
        ));
        for entry in &e.challenges {
            let p = challenge_path(&dir, entry);
            match load_manifest(&p) {
                Ok((m, _, issues)) => {
                    print_issues(&p.display().to_string(), &issues);
                    ok &= !has_errors(&issues);
                    out::ok(&format!("{}  {} ({} pts)", p.display(), m.title, m.points));
                }
                Err(e) => {
                    out::err(&format!("{}: {e:#}", p.display()));
                    ok = false;
                }
            }
        }
    } else {
        let (m, _, issues) = load_manifest(&path)?;
        print_issues(&path.display().to_string(), &issues);
        ok &= !has_errors(&issues);
        let regex = m.flags.iter().filter(|f| f.is_regex()).count();
        out::ok(&format!(
            "challenge `{}` ({} pts, {} flag(s) of which {} regex, {} hint(s), {} file(s))",
            m.title,
            m.points,
            m.flags.len(),
            regex,
            m.hints.len(),
            m.files.len()
        ));
    }
    Ok(ok)
}

// ───────────────────────── challenges ─────────────────────────

fn read_files(m: &Manifest, dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    m.files
        .iter()
        .map(|f| {
            let p = dir.join(f);
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            fs::read(&p)
                .map(|b| (name, b))
                .with_context(|| format!("read {}", p.display()))
        })
        .collect()
}

/// Send a challenge create/update. Small files ride along as multipart; big
/// ones are staged first and named by upload id.
async fn send_challenge(
    api: &Api,
    method: &str,
    path: &str,
    mut body: Body,
    files: Vec<(String, Vec<u8>)>,
) -> Result<Value> {
    let plan = requests::plan_uploads(
        &files
            .iter()
            .map(|(_, b)| b.len() as u64)
            .collect::<Vec<_>>(),
    );
    let mut inline = Vec::new();
    let mut staged = Vec::new();
    for ((name, bytes), stage) in files.into_iter().zip(plan) {
        if stage {
            out::info(&format!(
                "uploading {name} ({} bytes) in chunks",
                bytes.len()
            ));
            staged.push(api.stage_upload(&name, &bytes).await?);
        } else {
            inline.push((name, bytes));
        }
    }
    if !staged.is_empty() {
        body.insert("uploadIds".into(), json!(staged));
    }
    let rb = if method == "POST" {
        api.post(path)
    } else {
        api.put(path)
    };
    let rb = if inline.is_empty() {
        rb.json(&body)
    } else {
        let mut form = reqwest::multipart::Form::new();
        for (k, v) in requests::multipart_fields(&body) {
            form = form.text(k, v);
        }
        for (name, bytes) in inline {
            form = form.part(
                "file",
                reqwest::multipart::Part::bytes(bytes).file_name(name),
            );
        }
        rb.multipart(form)
    };
    api.call(rb).await
}

async fn add_hints(api: &Api, id: u64, m: &Manifest) -> Result<()> {
    for h in hint_bodies(m) {
        api.call(
            api.post(&format!("/api/ctf-challenges/{id}/hints"))
                .json(&h),
        )
        .await
        .with_context(|| format!("add hint to #{id}"))?;
    }
    Ok(())
}

fn print_created(v: &Value) {
    let ch = &v["challenge"];
    let vis = if ch["is_visible"].as_bool() == Some(true) {
        "visible"
    } else {
        "hidden"
    };
    println!(
        "created #{} {} ({vis})",
        ch["id"].as_u64().unwrap_or(0),
        s(ch, "title")
    );
    for f in v["files"].as_array().cloned().unwrap_or_default() {
        println!(
            "  file #{} {} ({} bytes)",
            f["id"],
            s(&f, "name"),
            f["size_bytes"]
                .as_u64()
                .or(f["sizeBytes"].as_u64())
                .unwrap_or(0)
        );
    }
}

/// Create one challenge. Returns its id (0 on dry run).
pub async fn create_one(api: &Api, path: &Path, event: Option<&str>, dry: bool) -> Result<u64> {
    let (m, dir, issues) = load_manifest(path)?;
    print_issues(&path.display().to_string(), &issues);
    require_valid(issues)?;
    let ev = event_ref(&m, event);
    let body = challenge_body(&m, ev.as_deref(), &[]);
    let files = read_files(&m, &dir)?;
    if dry {
        show_request(
            "POST",
            "/api/ctf-challenges",
            &body,
            &files
                .iter()
                .map(|(n, b)| (n.clone(), b.len()))
                .collect::<Vec<_>>(),
        );
        for h in hint_bodies(&m) {
            println!(
                "  + hint (cost {}): {}",
                h["cost"],
                h["content"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(60)
                    .collect::<String>()
            );
        }
        return Ok(0);
    }
    api.need_login()?;
    let v = send_challenge(api, "POST", "/api/ctf-challenges", body, files).await?;
    print_created(&v);
    let id = v["challenge"]["id"]
        .as_u64()
        .context("server returned no challenge id")?;
    add_hints(api, id, &m).await?;
    Ok(id)
}

pub async fn new(api: &Api, manifest: PathBuf, event: Option<String>, dry: bool) -> Result<()> {
    let id = create_one(api, &manifest, event.as_deref(), dry).await?;
    if !dry {
        println!("hidden from players until you run: g24 publish {id}");
    }
    Ok(())
}

/// Replace a challenge's fields from a manifest. Files are only touched with
/// `with_files`; costed hints only with `replace_hints`.
pub async fn update(
    api: &Api,
    id: Option<String>,
    manifest: PathBuf,
    event: Option<String>,
    with_files: bool,
    replace_hints: bool,
    dry: bool,
) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    let (m, dir, issues) = load_manifest(&manifest)?;
    print_issues(&manifest.display().to_string(), &issues);
    require_valid(issues)?;
    let body = challenge_body(&m, event.as_deref(), &[]);
    let files = if with_files {
        read_files(&m, &dir)?
    } else {
        vec![]
    };
    let path = format!("/api/ctf-challenges/{id}");
    if dry {
        show_request(
            "PUT",
            &path,
            &body,
            &files
                .iter()
                .map(|(n, b)| (n.clone(), b.len()))
                .collect::<Vec<_>>(),
        );
        return Ok(());
    }
    api.need_login()?;
    send_challenge(api, "PUT", &path, body, files).await?;
    println!("updated #{id}");
    let costed = hint_bodies(&m);
    if replace_hints && !costed.is_empty() {
        let existing = api
            .call(api.get(&format!("/api/ctf-challenges/{id}/hints")))
            .await?;
        for h in existing["hints"].as_array().cloned().unwrap_or_default() {
            api.call(api.delete(&format!("/api/ctf-challenges/{id}/hints/{}", h["id"])))
                .await?;
        }
        add_hints(api, id, &m).await?;
        println!("replaced hints ({} created)", costed.len());
    } else if !costed.is_empty() {
        out::warn(
            "manifest has costed hints; they were not changed (use --replace-hints; players lose hint unlocks)",
        );
    }
    if !with_files && !m.files.is_empty() {
        out::warn(
            "manifest lists files; attachments were not changed (use --files to upload them again)",
        );
    }
    Ok(())
}

pub async fn set(api: &Api, id: Option<String>, values: Vec<(String, String)>) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    let mut obj = Body::new();
    for (k, v) in values {
        let val = requests::normalise_set_value(&k, requests::coerce_set(Kind::Challenge, &k, &v))
            .map_err(anyhow::Error::msg)?;
        obj.insert(k, val);
    }
    if obj.is_empty() {
        bail!("nothing to set (use --set key=value)");
    }
    api.call(api.put(&format!("/api/ctf-challenges/{id}")).json(&obj))
        .await?;
    println!("updated #{id}");
    Ok(())
}

pub async fn set_visible(api: &Api, id: Option<String>, visible: bool) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    let v = api
        .call(
            api.patch(&format!("/api/ctf-challenges/{id}/visibility"))
                .json(&json!({ "isVisible": visible })),
        )
        .await?;
    let rel = s(&v["challenge"], "release_time");
    if visible && !rel.is_empty() {
        println!("#{id} is published; players see it from {rel} (its release time)");
    } else if visible {
        println!("#{id} is published (players can see it now)");
    } else {
        println!("#{id} is hidden from players");
    }
    Ok(())
}

pub async fn delete(api: &Api, id: Option<String>, confirm: bool) -> Result<()> {
    if !confirm {
        bail!("refusing without --confirm");
    }
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    api.call(api.delete(&format!("/api/ctf-challenges/{id}")))
        .await?;
    println!("deleted #{id}");
    Ok(())
}

pub async fn files_add(api: &Api, id: Option<String>, paths: Vec<PathBuf>) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    if paths.is_empty() {
        bail!("no files given");
    }
    if paths.len() > manifest::MAX_FILES {
        bail!("at most {} files per command", manifest::MAX_FILES);
    }
    let mut files = Vec::new();
    for p in &paths {
        let bytes = fs::read(p).with_context(|| format!("read {}", p.display()))?;
        if bytes.len() as u64 > manifest::MAX_FILE_BYTES {
            bail!(
                "{} is over {} MB: host it elsewhere and link it",
                p.display(),
                manifest::MAX_FILE_BYTES / (1024 * 1024)
            );
        }
        files.push((
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string(),
            bytes,
        ));
    }
    send_challenge(
        api,
        "PUT",
        &format!("/api/ctf-challenges/{id}"),
        Body::new(),
        files,
    )
    .await?;
    println!(
        "uploaded {} file(s) to #{id}; run `g24 verify {id}` to check them",
        paths.len()
    );
    Ok(())
}

pub async fn files_remove(api: &Api, id: Option<String>, file_id: u64) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    api.call(api.delete(&format!("/api/ctf-challenges/files/{file_id}")))
        .await?;
    println!("removed file #{file_id} from challenge #{id}");
    Ok(())
}

pub async fn verify_artifacts(api: &Api, id: u64, local: &[(String, Vec<u8>)]) -> Result<bool> {
    let health = api
        .call(api.get(&format!("/api/ctf-challenges/{id}/files/health")))
        .await?;
    let mut ok = true;
    for f in health["files"].as_array().cloned().unwrap_or_default() {
        let name = s(&f, "name");
        if f["reachable"].as_bool() != Some(true) {
            println!("  UNREACHABLE {name}");
            ok = false;
            continue;
        }
        if let Some((_, bytes)) = local.iter().find(|(n, _)| n == name) {
            let want = hex::encode(Sha256::digest(bytes));
            let got = s(&f, "sha256");
            if want == got {
                println!("  ok {name} sha256:{want}");
            } else {
                println!("  MISMATCH {name} local:{want} remote:{got}");
                ok = false;
            }
        } else {
            println!("  ok {name} (reachable)");
        }
    }
    Ok(ok)
}

pub async fn verify(api: &Api, id: u64, manifest: Option<PathBuf>) -> Result<()> {
    api.need_login()?;
    let local = match manifest {
        Some(p) => {
            let (m, dir, _) = load_manifest(&p)?;
            read_files(&m, &dir)?
        }
        None => vec![],
    };
    if !verify_artifacts(api, id, &local).await? {
        bail!("artifacts do not verify");
    }
    Ok(())
}

/// Create, verify every artifact byte for byte, and optionally make it visible.
pub async fn publish_manifest(
    api: &Api,
    manifest: PathBuf,
    event: Option<String>,
    live: bool,
    dry: bool,
) -> Result<()> {
    let (m, dir, _) = load_manifest(&manifest)?;
    let local = read_files(&m, &dir)?;
    let id = create_one(api, &manifest, event.as_deref(), dry).await?;
    if dry {
        return Ok(());
    }
    println!("verifying artifacts...");
    let mut ok = false;
    for _ in 0..3 {
        ok = verify_artifacts(api, id, &local).await?;
        if ok {
            break;
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    if !ok {
        bail!(
            "#{id} was created but its artifacts do not verify; it stays hidden. Fix with files-remove/files-add, then g24 publish {id}"
        );
    }
    println!("all artifacts verified");
    if live {
        set_visible(api, Some(id.to_string()), true).await?;
    } else {
        println!("hidden from players until you run: g24 publish {id}");
    }
    Ok(())
}

// ───────────────────────── flags and hints ─────────────────────────

pub async fn flags(api: &Api, id: Option<String>) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    let v = api
        .call(api.get(&format!("/api/ctf-challenges/{id}/flags")))
        .await?;
    for f in v["flags"].as_array().cloned().unwrap_or_default() {
        let kind = s(&f, "type");
        let shown = if kind == "regex" {
            s(&f, "pattern").to_string()
        } else {
            "(hashed, not readable)".to_string()
        };
        println!(
            "#{:<6} {:<7} {:<10} pts:{:<5} {}",
            f["id"],
            kind,
            if f["isCaseSensitive"].as_bool() == Some(false) {
                "any case"
            } else {
                "exact"
            },
            f["points"]
                .as_u64()
                .map(|p| p.to_string())
                .unwrap_or("-".into()),
            shown
        );
    }
    Ok(())
}

pub async fn flag_add(
    api: &Api,
    id: Option<String>,
    flag: Option<String>,
    regex: Option<String>,
    ignore_case: bool,
    points: Option<u64>,
) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    let mut b = Body::new();
    match (&flag, &regex) {
        (Some(f), None) => {
            if f.trim().is_empty() || f.chars().count() > manifest::MAX_FLAG_LEN {
                bail!("flag must be 1-{} characters", manifest::MAX_FLAG_LEN);
            }
            b.insert("type".into(), json!("static"));
            b.insert("flag".into(), json!(f));
        }
        (None, Some(p)) => {
            if let Some(e) = manifest::regex_problem(p) {
                bail!("{e}");
            }
            b.insert("type".into(), json!("regex"));
            b.insert("pattern".into(), json!(p));
        }
        _ => bail!("give exactly one of --flag or --regex"),
    }
    if ignore_case {
        b.insert("isCaseSensitive".into(), json!(false));
    }
    if let Some(p) = points {
        b.insert("points".into(), json!(p));
    }
    let v = api
        .call(
            api.post(&format!("/api/ctf-challenges/{id}/flags"))
                .json(&b),
        )
        .await?;
    println!("added flag #{} to #{id}", v["flag"]["id"]);
    Ok(())
}

pub async fn flag_remove(api: &Api, id: Option<String>, flag_id: u64) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    api.call(api.delete(&format!("/api/ctf-challenges/{id}/flags/{flag_id}")))
        .await?;
    println!("removed flag #{flag_id} from #{id}");
    Ok(())
}

pub async fn hint_add(
    api: &Api,
    id: Option<String>,
    content: String,
    cost: u64,
    title: Option<String>,
) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    let mut b = json!({ "content": content, "cost": cost });
    if let Some(t) = title {
        b["title"] = json!(t);
    }
    let v = api
        .call(
            api.post(&format!("/api/ctf-challenges/{id}/hints"))
                .json(&b),
        )
        .await?;
    println!("added hint #{} (cost {cost}) to #{id}", v["hint"]["id"]);
    Ok(())
}

// ───────────────────────── events ─────────────────────────

async fn event_exists(api: &Api, slug: &str) -> Result<Option<Value>> {
    let (status, v) = api
        .send(api.get(&format!("/api/ctf-events/{slug}")))
        .await?;
    match status {
        200 if v["success"].as_bool() != Some(false) => Ok(Some(v["event"].clone())),
        404 => Ok(None),
        _ => bail!("{}", crate::api::error_message(status, &v)),
    }
}

pub async fn event_new(api: &Api, manifest: PathBuf, dry: bool) -> Result<()> {
    let (e, _, issues) = load_event(&manifest)?;
    print_issues(&manifest.display().to_string(), &issues);
    require_valid(issues)?;
    let body = event_create_body(&e);
    let followup = requests::event_anticheat_body(&e);
    if dry {
        show_request("POST", "/api/ctf-events", &body, &[]);
        if !followup.is_empty() {
            show_request(
                "PUT",
                &format!("/api/ctf-events/{}", e.effective_slug()),
                &followup,
                &[],
            );
        }
        return Ok(());
    }
    api.need_login()?;
    let v = api.call(api.post("/api/ctf-events").json(&body)).await?;
    let slug = s(&v["event"], "slug").to_string();
    println!(
        "created event `{slug}` ({}), state: draft",
        s(&v["event"], "title")
    );
    if !followup.is_empty() {
        api.call(api.put(&format!("/api/ctf-events/{slug}")).json(&followup))
            .await
            .context("apply anti-cheat settings")?;
        println!("anti-cheat settings applied");
    }
    println!(
        "next: g24 push {} to add challenges, then g24 event-state {slug} published",
        manifest.display()
    );
    Ok(())
}

pub async fn event_update(api: &Api, slug: &str, manifest: PathBuf, dry: bool) -> Result<()> {
    let (e, _, issues) = load_event(&manifest)?;
    print_issues(&manifest.display().to_string(), &issues);
    require_valid(issues)?;
    let body = event_update_body(&e);
    let path = format!("/api/ctf-events/{slug}");
    if dry {
        show_request("PUT", &path, &body, &[]);
        return Ok(());
    }
    api.need_login()?;
    api.call(api.put(&path).json(&body)).await?;
    println!("updated event `{slug}`");
    Ok(())
}

pub async fn event_set(api: &Api, slug: &str, values: Vec<(String, String)>) -> Result<()> {
    api.need_login()?;
    let mut obj = Body::new();
    for (k, v) in values {
        let val = requests::normalise_set_value(&k, requests::coerce_set(Kind::Event, &k, &v))
            .map_err(anyhow::Error::msg)?;
        obj.insert(k, val);
    }
    if obj.is_empty() {
        bail!("nothing to set (use --set key=value)");
    }
    api.call(api.put(&format!("/api/ctf-events/{slug}")).json(&obj))
        .await?;
    println!("updated event `{slug}`");
    Ok(())
}

pub async fn event_state(
    api: &Api,
    slug: &str,
    state: Option<String>,
    add_seconds: Option<u64>,
) -> Result<()> {
    api.need_login()?;
    if state.is_none() && add_seconds.is_none() {
        bail!(
            "give a state ({}) and/or --add-seconds",
            manifest::EVENT_STATES.join(", ")
        );
    }
    if let Some(s) = &state
        && !manifest::EVENT_STATES.contains(&s.as_str())
    {
        bail!(
            "state must be one of: {}",
            manifest::EVENT_STATES.join(", ")
        );
    }
    let mut b = Body::new();
    if let Some(s) = state {
        b.insert("state".into(), json!(s));
    }
    if let Some(n) = add_seconds {
        if n > 7 * 24 * 3600 {
            bail!("--add-seconds is at most 604800 (7 days)");
        }
        b.insert("addSeconds".into(), json!(n));
    }
    let v = api
        .call(api.put(&format!("/api/ctf-events/{slug}/state")).json(&b))
        .await?;
    println!("{}", s(&v, "message"));
    Ok(())
}

/// Create or update the event and every challenge listed in an event manifest.
/// Challenges are matched to existing ones by title inside the event.
pub async fn push(api: &Api, manifest: PathBuf, live: bool, dry: bool) -> Result<()> {
    let manifest = resolve_manifest_path(Some(manifest));
    let (e, dir, issues) = load_event(&manifest)?;
    print_issues(&manifest.display().to_string(), &issues);
    let mut all = issues;
    let mut loaded = Vec::new();
    for entry in &e.challenges {
        let p = challenge_path(&dir, entry);
        let (m, _, ci) = load_manifest(&p)?;
        print_issues(&p.display().to_string(), &ci);
        all.extend(ci);
        loaded.push((p, m));
    }
    require_valid(all)?;
    let slug = e.effective_slug();
    if dry {
        event_new(api, manifest.clone(), true).await?;
        for (p, _) in &loaded {
            create_one(api, p, Some(&slug), true).await?;
        }
        return Ok(());
    }
    api.need_login()?;
    match event_exists(api, &slug).await? {
        Some(_) => {
            event_update(api, &slug, manifest.clone(), false).await?;
        }
        None => event_new(api, manifest.clone(), false).await?,
    }
    let existing = api
        .call(api.get(&format!("/api/ctf-challenges/{slug}")))
        .await?;
    let existing = existing["challenges"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for (p, m) in &loaded {
        let found = existing
            .iter()
            .find(|c| s(c, "title").trim().eq_ignore_ascii_case(m.title.trim()));
        let id = match found.and_then(|c| c["id"].as_u64()) {
            Some(id) => {
                println!("== {} exists as #{id}: updating", m.title);
                update(api, Some(id.to_string()), p.clone(), None, false, false, false).await?;
                id
            }
            None => create_one(api, p, Some(&slug), false).await?,
        };
        if live {
            set_visible(api, Some(id.to_string()), true).await?;
        }
    }
    println!("pushed event `{slug}` and {} challenge(s)", loaded.len());
    if !live {
        println!(
            "challenges stay hidden until `g24 publish <id>`; the event stays draft until `g24 event-state {slug} published`"
        );
    }
    Ok(())
}

// ───────────────────────── results ─────────────────────────

pub struct SubmissionFilter {
    pub kind: String,
    pub challenge: Option<u64>,
    pub user: Option<String>,
    pub q: Option<String>,
    pub limit: usize,
    pub page: usize,
}

pub async fn submissions(api: &Api, event: &str, f: SubmissionFilter) -> Result<()> {
    let SubmissionFilter {
        kind,
        challenge,
        user,
        q,
        limit,
        page,
    } = f;
    api.need_login()?;
    if !["all", "correct", "incorrect"].contains(&kind.as_str()) {
        bail!("--type must be all, correct or incorrect");
    }
    let mut query: Vec<(&str, String)> = vec![
        ("type", kind),
        ("limit", limit.min(200).to_string()),
        ("page", page.max(1).to_string()),
    ];
    if let Some(c) = challenge {
        query.push(("challengeId", c.to_string()));
    }
    if let Some(u) = user {
        query.push(("userId", u));
    }
    if let Some(q) = q {
        query.push(("q", q));
    }
    let v = api
        .call(
            api.get(&format!("/api/ctf-events/{event}/submissions"))
                .query(&query),
        )
        .await?;
    for r in v["submissions"].as_array().cloned().unwrap_or_default() {
        println!(
            "{}  {:<14} {:<26} {:<8} {:>4} pts  {}",
            s(&r, "submittedAt").chars().take(19).collect::<String>(),
            s(&r, "username").chars().take(14).collect::<String>(),
            s(&r, "challengeTitle").chars().take(26).collect::<String>(),
            if r["isCorrect"].as_bool() == Some(true) {
                "correct"
            } else {
                "wrong"
            },
            r["points"].as_i64().unwrap_or(0),
            s(&r, "teamName"),
        );
    }
    let p = &v["pagination"];
    println!(
        "page {} of {} ({} total)",
        p["page"], p["pages"], p["total"]
    );
    Ok(())
}

pub async fn solves(api: &Api, id: Option<String>) -> Result<()> {
    let id = resolve_challenge(api, id).await?;
    api.need_login()?;
    let v = api
        .call(api.get(&format!("/api/ctf-challenges/{id}/solves")))
        .await?;
    let list = v["solves"].as_array().cloned().unwrap_or_default();
    for (i, r) in list.iter().enumerate() {
        println!(
            "{:>3}  {}  {:<18} {:>4} pts  {}",
            i + 1,
            s(r, "submittedAt").chars().take(19).collect::<String>(),
            s(&r["user"], "username"),
            r["points"].as_i64().unwrap_or(0),
            s(&r["team"], "name")
        );
    }
    println!("{} solve(s)", list.len());
    Ok(())
}

pub async fn anticheat(api: &Api, event: &str, limit: usize) -> Result<()> {
    api.need_login()?;
    let v = api
        .call(
            api.get(&format!("/api/ctf-events/{event}/anticheat"))
                .query(&[("limit", limit.min(100).to_string())]),
        )
        .await?;
    let list = v["alerts"].as_array().cloned().unwrap_or_default();
    for a in &list {
        println!("{}", serde_json::to_string(a).unwrap_or_default());
    }
    println!(
        "{} alert(s) shown, {} total",
        list.len(),
        v["pagination"]["total"]
    );
    Ok(())
}

pub const EXPORT_TABLES: &[&str] = &[
    "scoreboard",
    "submissions",
    "users",
    "teams",
    "challenges",
    "awards",
];

pub async fn export(api: &Api, event: &str, table: &str, out_path: Option<PathBuf>) -> Result<()> {
    api.need_login()?;
    if !EXPORT_TABLES.contains(&table) {
        bail!("--table must be one of: {}", EXPORT_TABLES.join(", "));
    }
    let csv = api
        .text(
            api.get(&format!("/api/ctf-events/{event}/export"))
                .query(&[("table", table)]),
        )
        .await?;
    match out_path {
        Some(p) => {
            fs::write(&p, &csv).with_context(|| format!("write {}", p.display()))?;
            println!("wrote {} ({} bytes)", p.display(), csv.len());
        }
        None => print!("{csv}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::mock;
    use std::sync::atomic::{AtomicU32, Ordering};

    static N: AtomicU32 = AtomicU32::new(0);

    /// A scratch directory with a manifest; removed by the OS temp cleaner.
    fn scratch(manifest: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "g24-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("g24.toml"), manifest).unwrap();
        for (n, b) in files {
            fs::write(dir.join(n), b).unwrap();
        }
        dir
    }

    const MANIFEST: &str = "title='Cold Kitchen'\ncategory='Boot to Root'\ndifficulty='hard'\npoints=500\ndescription='d'\nflags=['G24{x}']\nhints=[{content='look closer', cost=25}]\nfiles=['a.bin']\n";

    #[tokio::test]
    async fn create_sends_challenge_then_costed_hints() {
        let dir = scratch(MANIFEST, &[("a.bin", b"hello")]);
        let (base, log) = mock::serve(|m, p| match (m, p) {
            ("POST", "/api/ctf-challenges") => (201, json!({"success": true, "challenge": {"id": 77, "title": "Cold Kitchen"}, "files": [{"id": 1, "name": "a.bin", "size_bytes": 5}]})),
            _ => (201, json!({"success": true, "hint": {"id": 9}})),
        })
        .await;
        let api = Api::new(&base, Some("tok".into()));
        let id = create_one(&api, &dir.join("g24.toml"), Some("my-event"), false)
            .await
            .unwrap();
        assert_eq!(id, 77);
        let l = log.lock().unwrap();
        assert_eq!(l[0].0, "POST /api/ctf-challenges");
        let body = String::from_utf8_lossy(&l[0].1).to_string();
        assert!(
            body.contains("name=\"eventId\"") && body.contains("my-event"),
            "multipart carries eventId"
        );
        assert!(
            body.contains("filename=\"a.bin\""),
            "small file rides inline"
        );
        assert!(!body.contains("isVisible"), "created hidden");
        assert_eq!(l[1].0, "POST /api/ctf-challenges/77/hints");
        assert!(String::from_utf8_lossy(&l[1].1).contains("\"cost\":25"));
        assert_eq!(l.len(), 2);
    }

    #[tokio::test]
    async fn dry_run_sends_nothing_and_needs_no_login() {
        let dir = scratch(MANIFEST, &[("a.bin", b"hello")]);
        let (base, log) = mock::serve(|_, _| (500, json!({}))).await;
        let api = Api::new(&base, None);
        assert_eq!(
            create_one(&api, &dir.join("g24.toml"), None, true)
                .await
                .unwrap(),
            0
        );
        assert!(log.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_manifest_never_reaches_the_server() {
        let dir = scratch(
            "title='ab'\ncategory='x'\ndifficulty='nope'\npoints=1\n",
            &[],
        );
        let (base, log) = mock::serve(|_, _| (201, json!({"success": true}))).await;
        let api = Api::new(&base, Some("t".into()));
        let e = create_one(&api, &dir.join("g24.toml"), None, false)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("not valid") && e.contains("title"), "{e}");
        assert!(log.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn publish_and_unpublish_patch_visibility() {
        let (base, log) = mock::serve(|_, _| {
            (
                200,
                json!({"success": true, "challenge": {"id": 5, "release_time": null}}),
            )
        })
        .await;
        let api = Api::new(&base, Some("t".into()));
        set_visible(&api, Some("5".into()), true).await.unwrap();
        set_visible(&api, Some("5".into()), false).await.unwrap();
        let l = log.lock().unwrap();
        assert_eq!(l[0].0, "PATCH /api/ctf-challenges/5/visibility");
        assert_eq!(String::from_utf8_lossy(&l[0].1), "{\"isVisible\":true}");
        assert_eq!(String::from_utf8_lossy(&l[1].1), "{\"isVisible\":false}");
    }

    #[tokio::test]
    async fn push_creates_event_then_challenge_and_updates_existing_by_title() {
        let dir = scratch(MANIFEST.replace("files=['a.bin']\n", "").as_str(), &[]);
        fs::write(
            dir.join("event.toml"),
            "title='Spring CTF'\ndescription='Two days of hacking'\nchallenges=['g24.toml']\n",
        )
        .unwrap();
        // first run: event missing
        let (base, log) = mock::serve(|m, p| match (m, p) {
            ("GET", "/api/ctf-events/spring-ctf") => (404, json!({"success": false, "message": "Event not found"})),
            ("POST", "/api/ctf-events") => (201, json!({"success": true, "event": {"slug": "spring-ctf", "title": "Spring CTF"}})),
            ("GET", "/api/ctf-challenges/spring-ctf") => (200, json!({"success": true, "challenges": []})),
            ("POST", "/api/ctf-challenges") => (201, json!({"success": true, "challenge": {"id": 3, "title": "Cold Kitchen"}, "files": []})),
            _ => (200, json!({"success": true})),
        })
        .await;
        let api = Api::new(&base, Some("t".into()));
        push(&api, dir.join("event.toml"), false, false)
            .await
            .unwrap();
        let first: Vec<String> = log.lock().unwrap().iter().map(|(a, _)| a.clone()).collect();
        assert_eq!(
            first[..4],
            [
                "GET /api/ctf-events/spring-ctf",
                "POST /api/ctf-events",
                "GET /api/ctf-challenges/spring-ctf",
                "POST /api/ctf-challenges"
            ]
        );
        assert!(first.contains(&"POST /api/ctf-challenges/3/hints".to_string()));
        // second run: both exist -> updates, no creates
        let (base, log) = mock::serve(|m, p| match (m, p) {
            ("GET", "/api/ctf-events/spring-ctf") => (
                200,
                json!({"success": true, "event": {"slug": "spring-ctf"}}),
            ),
            ("GET", "/api/ctf-challenges/spring-ctf") => (
                200,
                json!({"success": true, "challenges": [{"id": 3, "title": "cold kitchen"}]}),
            ),
            _ => (200, json!({"success": true})),
        })
        .await;
        let api = Api::new(&base, Some("t".into()));
        push(&api, dir.join("event.toml"), true, false)
            .await
            .unwrap();
        let second: Vec<String> = log.lock().unwrap().iter().map(|(a, _)| a.clone()).collect();
        assert!(second.contains(&"PUT /api/ctf-events/spring-ctf".to_string()));
        assert!(second.contains(&"PUT /api/ctf-challenges/3".to_string()));
        assert!(second.contains(&"PATCH /api/ctf-challenges/3/visibility".to_string()));
        assert!(!second.iter().any(|l| l.starts_with("POST")), "{second:?}");
    }

    #[tokio::test]
    async fn event_state_validates_locally() {
        let (base, log) = mock::serve(|_, _| {
            (
                200,
                json!({"success": true, "message": "Event is now live"}),
            )
        })
        .await;
        let api = Api::new(&base, Some("t".into()));
        assert!(
            event_state(&api, "e", Some("started".into()), None)
                .await
                .is_err()
        );
        assert!(event_state(&api, "e", None, Some(999_999)).await.is_err());
        assert!(log.lock().unwrap().is_empty());
        event_state(&api, "e", Some("live".into()), Some(60))
            .await
            .unwrap();
        let l = log.lock().unwrap();
        assert_eq!(l[0].0, "PUT /api/ctf-events/e/state");
        assert!(String::from_utf8_lossy(&l[0].1).contains("\"addSeconds\":60"));
    }

    #[test]
    fn validate_detects_event_vs_challenge() {
        let dir = scratch(MANIFEST.replace("files=['a.bin']\n", "").as_str(), &[]);
        assert!(validate(Some(dir.join("g24.toml"))).unwrap());
        fs::write(
            dir.join("event.toml"),
            "title='Spring CTF'\ndescription='Two days of hacking'\nchallenges=['g24.toml']\n",
        )
        .unwrap();
        assert!(validate(Some(dir.clone())).unwrap());
        fs::write(
            dir.join("event.toml"),
            "title='Spring CTF'\ndescription='x'\nchallenges=['missing.toml']\n",
        )
        .unwrap();
        assert!(!validate(Some(dir.join("event.toml"))).unwrap());
    }
}

#[cfg(test)]
mod example_tests {
    use super::*;

    /// The shipped example project must stay valid; the README points at it.
    #[test]
    fn shipped_example_project_validates() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/spring-ctf");
        assert!(validate(Some(dir)).unwrap());
    }
}
