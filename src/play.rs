//! Player commands: sign in, browse, download, submit, hints, boards, join.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::api::{self, Api};
use crate::out;

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

pub async fn login(api: &Api) -> Result<()> {
    let start = api
        .call(api.post("/api/auth/device/request"))
        .await
        .context("start login")?;
    let device = s(&start, "deviceCode").to_string();
    if device.is_empty() {
        bail!("login start failed: no device code returned");
    }
    println!(
        "Open this URL while signed in and approve the code:\n\n  {}\n\nCode: {}\n",
        s(&start, "verificationUrl"),
        s(&start, "userCode")
    );
    let deadline =
        std::time::Instant::now() + Duration::from_secs(start["expiresIn"].as_u64().unwrap_or(600));
    loop {
        if std::time::Instant::now() > deadline {
            bail!("code expired, run `g24 login` again");
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (status, poll) = api
            .send(
                api.get("/api/auth/device/poll")
                    .query(&[("device_code", device.as_str())]),
            )
            .await?;
        if status == 410 || s(&poll, "status") == "expired" {
            bail!("{}", s(&poll, "message"));
        }
        if status == 429 {
            continue;
        }
        if s(&poll, "status") == "approved" {
            let token = poll["token"].as_str().context("approved without token")?;
            api::save_token(token)?;
            let who = s(&poll["user"], "username");
            println!(
                "\nSigned in{}. Token cached (0600).",
                if who.is_empty() {
                    String::new()
                } else {
                    format!(" as @{who}")
                }
            );
            return Ok(());
        }
        print!(".");
        use std::io::Write;
        std::io::stdout().flush().ok();
    }
}

pub fn logout() -> Result<()> {
    if api::forget_token()? {
        println!("signed out");
    } else {
        println!("no cached token (a G24_TOKEN variable, if set, is not touched)");
    }
    Ok(())
}

pub async fn me(api: &Api) -> Result<()> {
    api.need_login()?;
    let v = api.call(api.get("/api/auth/me")).await?;
    let u = &v["user"];
    let rating = u["userRating"]
        .as_i64()
        .or_else(|| u["user_rating"].as_i64())
        .or_else(|| u["rating"].as_i64())
        .unwrap_or(0);
    println!(
        "@{}  rating {}  role {}  id {}",
        s(u, "username"),
        rating,
        s(u, "role"),
        s(u, "id")
    );
    Ok(())
}

pub async fn categories(api: &Api) -> Result<()> {
    let v = api.call(api.get("/api/categories")).await?;
    for cat in v["categories"].as_array().cloned().unwrap_or_default() {
        println!(
            "{:28} {:>4} challenges",
            s(&cat, "name"),
            cat["challenges"].as_u64().unwrap_or(0)
        );
    }
    Ok(())
}

/// Live award if the server computed decay, else the base points.
pub fn live_points(ch: &Value) -> u64 {
    ch.get("value")
        .and_then(Value::as_u64)
        .or_else(|| ch["points"].as_u64())
        .unwrap_or(0)
}

pub fn u64_either(ch: &Value, camel: &str, snake: &str) -> Option<u64> {
    ch.get(camel)
        .and_then(Value::as_u64)
        .or_else(|| ch.get(snake).and_then(Value::as_u64))
}

pub async fn list(
    api: &Api,
    category: Option<String>,
    limit: usize,
    event: Option<String>,
) -> Result<()> {
    let mut q = vec![("limit", limit.to_string())];
    if let Some(slug) = &event {
        let ev = api
            .call(api.get(&format!("/api/ctf-events/{slug}")))
            .await?;
        let eid = ev["event"]["id"]
            .as_u64()
            .or_else(|| ev["event"]["event_id"].as_u64())
            .with_context(|| format!("event '{slug}' not found"))?;
        q.push(("eventId", eid.to_string()));
    } else {
        q.push(("standalone", "true".to_string()));
    }
    if let Some(cat) = category {
        q.push(("category", cat));
    }
    let v = api.call(api.get("/api/ctf-challenges").query(&q)).await?;
    println!("total: {}", v["total"].as_u64().unwrap_or(0));
    for ch in v["challenges"].as_array().cloned().unwrap_or_default() {
        let solved = ch.get("isSolved").and_then(Value::as_bool).unwrap_or(false);
        println!(
            "{}{:>6}  {:>4}pts  {:<9} {}",
            if solved { "*" } else { " " },
            ch["id"].as_u64().unwrap_or(0),
            live_points(&ch),
            s(&ch, "difficulty"),
            s(&ch, "title")
        );
        let fmt = ch["challengeFormat"].as_str().unwrap_or("flag");
        let ctype = s(&ch, "challengeType");
        if fmt != "flag" || !ctype.is_empty() {
            println!("      type:{ctype} format:{fmt}");
        }
    }
    if v["hasMore"].as_bool().unwrap_or(false) {
        println!("…more available, raise --limit");
    }
    Ok(())
}

async fn pick_challenge(api: &Api, prompt: &str) -> Result<u64> {
    let v = api
        .call(
            api.get("/api/ctf-challenges")
                .query(&[("standalone", "true"), ("limit", "50")]),
        )
        .await?;
    let items = v["challenges"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        bail!("no challenges found");
    }
    let labels: Vec<String> = items
        .iter()
        .map(|ch| {
            format!(
                "{} — {} ({}pts{})",
                ch["id"].as_u64().unwrap_or(0),
                s(ch, "title"),
                ch["points"].as_u64().unwrap_or(0),
                if ch.get("isSolved").and_then(Value::as_bool).unwrap_or(false) {
                    ", solved"
                } else {
                    ""
                }
            )
        })
        .collect();
    let sel = dialoguer::Select::new()
        .with_prompt(prompt)
        .items(&labels)
        .default(0)
        .interact()?;
    Ok(items[sel]["id"].as_u64().unwrap_or(0))
}

/// A challenge id, a title (substring, exact wins), or a picker when omitted.
pub async fn resolve_name(api: &Api, id: Option<String>, prompt: &str) -> Result<u64> {
    let raw = match id {
        Some(v) => v,
        None => return pick_challenge(api, prompt).await,
    };
    if let Ok(n) = raw.trim().parse::<u64>() {
        return Ok(n);
    }
    let needle = raw.to_lowercase();
    let mut items: Vec<Value> = Vec::new();
    let mut page = 1u32;
    loop {
        let v = api
            .call(api.get("/api/ctf-challenges").query(&[
                ("standalone", "true"),
                ("limit", "200"),
                ("page", &page.to_string()),
            ]))
            .await?;
        let batch = v["challenges"].as_array().cloned().unwrap_or_default();
        let total = v["total"].as_u64().unwrap_or(0) as usize;
        items.extend(batch);
        if items.len() >= total || v["hasMore"].as_bool() != Some(true) || page >= 25 {
            break;
        }
        page += 1;
    }
    let hits: Vec<&Value> = items
        .iter()
        .filter(|ch| s(ch, "title").to_lowercase().contains(&needle))
        .collect();
    if let Some(exact) = hits
        .iter()
        .find(|ch| s(ch, "title").to_lowercase() == needle)
    {
        return Ok(exact["id"].as_u64().unwrap_or(0));
    }
    match hits.len() {
        0 => bail!("no challenge matching '{raw}'"),
        1 => Ok(hits[0]["id"].as_u64().unwrap_or(0)),
        _ => {
            let labels: Vec<String> = hits
                .iter()
                .map(|ch| format!("{} — {}", ch["id"].as_u64().unwrap_or(0), s(ch, "title")))
                .collect();
            let sel = dialoguer::Select::new()
                .with_prompt("multiple matches")
                .items(&labels)
                .default(0)
                .interact()?;
            Ok(hits[sel]["id"].as_u64().unwrap_or(0))
        }
    }
}

async fn fetch_challenge(api: &Api, id: u64) -> Result<Value> {
    let v = api
        .call(api.get(&format!("/api/ctf-challenges/{id}")))
        .await?;
    Ok(v["challenge"].clone())
}

pub async fn show(api: &Api, id: u64) -> Result<()> {
    let ch = fetch_challenge(api, id).await?;
    println!("{}  [{}]", s(&ch, "title"), ch["id"].as_u64().unwrap_or(id));
    println!(
        "{} · {} · {}pts",
        s(&ch, "category"),
        s(&ch, "difficulty"),
        live_points(&ch)
    );
    if let Some(url) = ch.get("targetUrl").and_then(Value::as_str) {
        println!("target: {url}");
    }
    if let Some(info) = ch.get("connectionInfo").and_then(Value::as_str) {
        println!("connect: {info}");
    }
    if let Some(dp) = u64_either(&ch, "initialPoints", "initial_points") {
        println!(
            "scoring: dynamic {} -> {} (decay limit {}, {})",
            dp,
            u64_either(&ch, "minPoints", "min_points").unwrap_or(10),
            u64_either(&ch, "decayLimit", "decay_limit").unwrap_or(50),
            ch["decayFunction"].as_str().unwrap_or("exponential")
        );
    }
    if let Some(n) = ch["maxAttempts"].as_u64().filter(|n| *n > 0) {
        println!(
            "attempts: {} of {} used",
            ch["attempts"].as_u64().unwrap_or(0),
            n
        );
    }
    if let Some(reqs) = ch.get("unlockRequirements").and_then(Value::as_array)
        && !reqs.is_empty()
    {
        println!(
            "unlocks after: {}",
            reqs.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if ch["isVisible"].as_bool() == Some(false) {
        out::warn("hidden from players");
    }
    if let Some(rel) = ch["releaseTime"].as_str() {
        println!("release: {rel}");
    }
    println!("hints: {}", ch["hintCount"].as_u64().unwrap_or(0));
    println!();
    println!("{}", s(&ch, "description"));
    if let Some(files) = ch["files"].as_array() {
        println!("\nartifacts:");
        for f in files {
            let size = f["sizeBytes"]
                .as_u64()
                .or_else(|| f["size_bytes"].as_u64())
                .unwrap_or(0);
            println!(
                "  #{}  {} ({} bytes)",
                f["id"].as_u64().unwrap_or(0),
                s(f, "name"),
                size
            );
        }
    }
    Ok(())
}

pub async fn get(api: &Api, id: u64, dest: PathBuf) -> Result<()> {
    let ch = fetch_challenge(api, id).await?;
    let files = ch["files"].as_array().cloned().unwrap_or_default();
    if files.is_empty() {
        println!("no artifacts on this challenge");
        return Ok(());
    }
    fs::create_dir_all(&dest)?;
    for f in files {
        let fid = f["id"].as_u64().unwrap_or(0);
        let name = f["name"]
            .as_str()
            .unwrap_or("artifact")
            .replace(['/', '\\'], "_");
        let bytes = api
            .bytes(api.get(&format!("/api/ctf-challenges/files/{fid}/download")))
            .await?;
        let digest = hex::encode(Sha256::digest(&bytes));
        let path = dest.join(&name);
        fs::write(&path, &bytes)?;
        println!(
            "{}  sha256:{}  {} bytes",
            path.display(),
            digest,
            bytes.len()
        );
    }
    Ok(())
}

pub async fn submit(api: &Api, id: u64, flag: String) -> Result<()> {
    api.need_login()?;
    let (status, v) = api
        .send(
            api.post(&format!("/api/ctf-challenges/{id}/submit"))
                .json(&serde_json::json!({ "flag": flag })),
        )
        .await?;
    if status == 401 || status == 429 || status >= 500 {
        bail!("{}", api::error_message(status, &v));
    }
    if v["success"].as_bool().unwrap_or(false) {
        out::ok(&format!(
            "{} +{} points",
            s(&v, "message"),
            v["points"].as_u64().unwrap_or(0)
        ));
        if let Some(hp) = v["hintPenalty"].as_u64().filter(|h| *h > 0) {
            out::warn(&format!(
                "hint penalty -{}, base {}",
                hp,
                v["basePoints"].as_u64().unwrap_or(0)
            ));
        }
        if let Some(r) = v["rating"]["change"].as_i64() {
            println!("rating {:+} (now {})", r, v["rating"]["newRating"]);
        }
        if let Some(u) = v["unlockedChallenges"].as_array().filter(|u| !u.is_empty()) {
            println!(
                "unlocked: {}",
                u.iter()
                    .map(|x| x["id"].to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    } else {
        out::err(&format!("not accepted: {}", s(&v, "message")));
        if let Some(left) = v["attemptsLeft"].as_u64() {
            println!("attempts left: {left}");
        }
        if let Some(r) = v.get("rating").filter(|r| r.is_object()) {
            println!("rating {} → {}", r["oldRating"], r["newRating"]);
        }
        std::process::exit(1);
    }
    Ok(())
}

/// Costed hints (`--unlock`/list) when the challenge has them, else the
/// legacy next-hint call.
pub async fn hint(api: &Api, id: u64, unlock: Option<u64>, list_only: bool) -> Result<()> {
    api.need_login()?;
    if let Some(hid) = unlock {
        return unlock_hint(api, id, hid).await;
    }
    let list = api
        .call(api.get(&format!("/api/ctf-challenges/{id}/hints")))
        .await?;
    let hints = list["hints"].as_array().cloned().unwrap_or_default();
    if hints.is_empty() {
        println!("no hints for this challenge");
        return Ok(());
    }
    // Default: unlock the next locked hint (the server charges its cost). `--list` never spends points.
    if let Some(next) = hints
        .iter()
        .find(|h| !list_only && h["unlocked"].as_bool() != Some(true))
    {
        let hid = next["id"].as_u64().context("hint id missing")?;
        let cost = next["cost"].as_u64().unwrap_or(0);
        if cost > 0 {
            println!("unlocking hint (costs {cost} points)...");
        } else {
            println!("unlocking hint...");
        }
        return unlock_hint(api, id, hid).await;
    }
    for h in hints {
        let open = h["unlocked"].as_bool() == Some(true);
        println!(
            "#{:<6} {:<24} cost {:<5} {}",
            h["id"],
            s(&h, "title"),
            h["cost"].as_u64().unwrap_or(0),
            if open {
                ""
            } else {
                "locked (g24 hint <id> --unlock <hint id>)"
            }
        );
        if open {
            println!("       {}", s(&h, "content"));
        }
    }
    Ok(())
}

async fn unlock_hint(api: &Api, id: u64, hid: u64) -> Result<()> {
    let v = api
        .call(api.post(&format!("/api/ctf-challenges/{id}/hints/{hid}/unlock")))
        .await?;
    let h = &v["hint"];
    let title = s(h, "title");
    println!("--- {} ---", if title.is_empty() { "Hint" } else { title });
    println!("{}", s(h, "content"));
    Ok(())
}

pub async fn leaderboard(
    api: &Api,
    event: &Option<String>,
    limit: usize,
    watch: bool,
    interval: u64,
) -> Result<()> {
    if !watch {
        return render_board(api, event, limit).await;
    }
    loop {
        print!("\x1b[2J\x1b[H");
        use std::io::Write;
        std::io::stdout().flush().ok();
        println!(
            "== leaderboard (refresh {}s, Ctrl-C to quit) ==\n",
            interval
        );
        if let Err(e) = render_board(api, event, limit).await {
            println!("error: {:#}", e);
        }
        tokio::time::sleep(Duration::from_secs(interval.max(5))).await;
    }
}

async fn render_board(api: &Api, event: &Option<String>, limit: usize) -> Result<()> {
    let path = match event {
        Some(slug) => format!("/api/ctf-leaderboard/{slug}"),
        None => "/api/ctf-leaderboard/global".to_string(),
    };
    let v = api
        .call(api.get(&path).query(&[("limit", limit.to_string())]))
        .await?;
    use owo_colors::OwoColorize;
    let board: Vec<Value> = v["leaderboard"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(limit.max(1))
        .collect();
    for (i, e) in board.iter().enumerate() {
        let rank = e["rank"].as_u64().unwrap_or(i as u64 + 1);
        let name = e["username"]
            .as_str()
            .or_else(|| e["name"].as_str())
            .unwrap_or("?");
        let pts = e["points"]
            .as_u64()
            .or_else(|| e["score"].as_u64())
            .unwrap_or(0);
        let rating = e["rating"]
            .as_i64()
            .or_else(|| e["elo"].as_i64())
            .map(|r| format!("  rating {r}"))
            .unwrap_or_default();
        let kind = e["type"]
            .as_str()
            .filter(|t| *t == "team")
            .map(|_| " [team]")
            .unwrap_or("");
        let line = format!("{:>3}  {:<24} {:>6} pts{}{}", rank, name, pts, rating, kind);
        match rank {
            1 => println!("{}", line.yellow().bold()),
            2 => println!("{}", line.white().bold()),
            3 => println!("{}", line.bright_yellow()),
            _ => println!("{line}"),
        }
    }
    Ok(())
}

pub async fn event(api: &Api, slug: String) -> Result<()> {
    let v = api
        .call(api.get(&format!("/api/ctf-events/{slug}")))
        .await?;
    let e = &v["event"];
    if e.is_null() {
        bail!("event not found");
    }
    println!(
        "{}  [{}]  {}",
        s(e, "title"),
        s(e, "state"),
        s(e, "visibility")
    );
    println!(
        "{} — {}",
        e["eventStart"]
            .as_str()
            .or(e["event_start"].as_str())
            .unwrap_or("?"),
        e["eventEnd"]
            .as_str()
            .or(e["event_end"].as_str())
            .unwrap_or("?")
    );
    if e["isOrganizer"].as_bool() == Some(true) {
        println!("you manage this event (organiser)");
    } else if let Some(p) = e.get("permissions").filter(|p| p.is_object()) {
        println!("you are staff on this event: {p}");
    }
    if let Some(reg) = e.get("registration").filter(|r| !r.is_null()) {
        println!(
            "registered: {} ({})",
            s(reg, "status"),
            reg["team"].as_str().unwrap_or("solo")
        );
    }
    Ok(())
}

pub async fn join(
    api: &Api,
    slug: String,
    team: Option<String>,
    code: Option<String>,
) -> Result<()> {
    api.need_login()?;
    let body = match &code {
        Some(c) => serde_json::json!({ "accessCode": c }),
        None => serde_json::json!({}),
    };
    let v = api
        .call(
            api.post(&format!("/api/ctf-registrations/{slug}"))
                .json(&body),
        )
        .await?;
    println!("{}", v["message"].as_str().unwrap_or("registered"));
    if let Some(name) = team {
        let t = api
            .call(
                api.post(&format!("/api/ctf-teams/{slug}"))
                    .json(&serde_json::json!({ "name": name })),
            )
            .await
            .context("registered, but team creation failed")?;
        println!(
            "team '{}' created",
            t["team"]["name"].as_str().unwrap_or(&name)
        );
        if let Some(code) = t["team"]["invite_code"]
            .as_str()
            .or_else(|| t["team"]["inviteCode"].as_str())
        {
            println!("invite code: {code} (expires in 24h)");
        }
    }
    Ok(())
}
