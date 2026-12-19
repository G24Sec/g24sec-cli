//! Manifest parsing and validation. Everything here is pure (no network, no
//! prompts) so the rules can be unit tested and run by `g24 validate`.
//!
//! The rules mirror the server: `backend-next/lib/challenges.ts` for
//! challenges and `app/api/ctf-events/route.ts` for events. Where the server
//! silently clamps a value the CLI reports a warning instead of an error.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

pub const DIFFICULTIES: &[&str] = &["beginner", "easy", "medium", "hard", "insane", "expert"];
pub const DECAY_FUNCTIONS: &[&str] = &["exponential", "linear", "logarithmic"];
pub const SCORING_TYPES: &[&str] = &["standard", "dynamic", "manual"];
pub const CHALLENGE_FORMATS: &[&str] = &[
    "flag",
    "quiz",
    "attack",
    "defend",
    "control",
    "manual_review",
];
pub const EVENT_FORMATS: &[&str] = &[
    "jeopardy",
    "attack_defense",
    "king_of_hill",
    "quiz",
    "fire_hose",
    "mixed",
];
pub const VISIBILITIES: &[&str] = &["public", "unlisted", "private"];
pub const EVENT_STATES: &[&str] = &[
    "draft",
    "published",
    "registration_open",
    "live",
    "paused",
    "ended",
    "archived",
];
pub const ANTI_CHEAT_MODULES: &[&str] = &[
    "sharing",
    "collusion",
    "guessing",
    "automation",
    "headers",
    "hill",
    "canary",
];

pub const MAX_FILES: usize = 10;
pub const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;
pub const MAX_FLAG_LEN: usize = 500;
pub const MAX_TAGS: usize = 12;

/// One problem found in a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub error: bool,
    pub msg: String,
}

impl Issue {
    fn err(msg: impl Into<String>) -> Self {
        Issue {
            error: true,
            msg: msg.into(),
        }
    }
    fn warn(msg: impl Into<String>) -> Self {
        Issue {
            error: false,
            msg: msg.into(),
        }
    }
}

pub fn has_errors(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.error)
}

/// A flag: a plain string (static, case sensitive) or a table.
///
/// ```toml
/// flags = ["G24{plain}", { regex = 'G24\{[a-z]+\}', points = 100 }]
/// ```
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum FlagSpec {
    Plain(String),
    Detailed(FlagTable),
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FlagTable {
    /// Static flag value.
    pub flag: Option<String>,
    /// Regex pattern; makes the flag a regex flag.
    pub regex: Option<String>,
    /// Set false to compare ignoring case (static flags).
    pub case_sensitive: Option<bool>,
    /// Points for this flag in a multi-flag challenge (0 = challenge points).
    pub points: Option<u64>,
    /// Question shown for this step.
    pub question: Option<String>,
    /// Message shown when this flag is accepted.
    pub message: Option<String>,
}

impl FlagSpec {
    pub fn is_regex(&self) -> bool {
        matches!(self, FlagSpec::Detailed(t) if t.regex.is_some())
    }
}

/// A hint: a plain string (legacy free hint list) or a table with a cost.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum HintSpec {
    Plain(String),
    Detailed(HintTable),
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HintTable {
    pub content: String,
    pub title: Option<String>,
    /// Points the player pays to unlock it (0 = free).
    pub cost: Option<u64>,
    /// False keeps it hidden from players.
    pub visible: Option<bool>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Manifest {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub difficulty: String,
    #[serde(default)]
    pub points: u64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub flags: Vec<FlagSpec>,
    #[serde(default)]
    pub hints: Vec<HintSpec>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub external: Option<String>,
    #[serde(default)]
    pub event_id: Option<u64>,
    /// Event slug or numeric id (new; `--event` wins over this).
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub show_author: Option<bool>,
    #[serde(default)]
    pub connection_info: Option<String>,
    /// standard | dynamic | manual
    #[serde(default)]
    pub scoring: Option<String>,
    #[serde(default)]
    pub initial_points: Option<u64>,
    #[serde(default)]
    pub min_points: Option<u64>,
    #[serde(default)]
    pub decay_limit: Option<u64>,
    /// exponential | linear | logarithmic
    #[serde(default)]
    pub decay_function: Option<String>,
    #[serde(default)]
    pub max_attempts: Option<u64>,
    #[serde(default)]
    pub unlock_requirements: Vec<u64>,
    #[serde(default)]
    pub sort_order: Option<i64>,
    /// RFC 3339, e.g. 2027-01-10T09:00:00+03:00
    #[serde(default)]
    pub release_time: Option<String>,
    /// Visible to players now. Challenges are created hidden by default.
    #[serde(default)]
    pub visible: Option<bool>,
    #[serde(default)]
    pub allow_practice: Option<bool>,
    #[serde(default)]
    pub unique_flags: Option<bool>,
    #[serde(default)]
    pub challenge_type: Option<String>,
    #[serde(default)]
    pub challenge_format: Option<String>,
    #[serde(default)]
    pub next_challenge_id: Option<u64>,
    #[serde(default)]
    pub parent_challenge_id: Option<u64>,
}

const MANIFEST_KEYS: &[&str] = &[
    "title",
    "category",
    "difficulty",
    "points",
    "description",
    "flags",
    "hints",
    "files",
    "external",
    "event_id",
    "event",
    "tags",
    "author",
    "show_author",
    "connection_info",
    "scoring",
    "initial_points",
    "min_points",
    "decay_limit",
    "decay_function",
    "max_attempts",
    "unlock_requirements",
    "sort_order",
    "release_time",
    "visible",
    "allow_practice",
    "unique_flags",
    "challenge_type",
    "challenge_format",
    "next_challenge_id",
    "parent_challenge_id",
];

/// Parse manifest text. Returns the manifest plus warnings for unknown keys
/// (kept as warnings so old manifests with stray keys still load).
pub fn parse_manifest(text: &str) -> Result<(Manifest, Vec<Issue>)> {
    let table: toml::Table = toml::from_str(text).context("parse manifest TOML")?;
    let mut issues = unknown_keys(&table, MANIFEST_KEYS);
    let m: Manifest = table
        .try_into()
        .context("manifest has a field of the wrong type")?;
    issues.extend(validate_manifest(&m));
    Ok((m, issues))
}

fn unknown_keys(table: &toml::Table, known: &[&str]) -> Vec<Issue> {
    table
        .keys()
        .filter(|k| !known.contains(&k.as_str()))
        .map(|k| Issue::warn(format!("unknown key `{k}` is ignored")))
        .collect()
}

/// Load a manifest from disk; returns the manifest, its directory and issues.
pub fn load_manifest(path: &Path) -> Result<(Manifest, PathBuf, Vec<Issue>)> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let (m, mut issues) = parse_manifest(&text).with_context(|| path.display().to_string())?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    issues.extend(check_files(&m, &dir));
    Ok((m, dir, issues))
}

/// Fail with every error listed; return warnings otherwise.
pub fn require_valid(issues: Vec<Issue>) -> Result<Vec<Issue>> {
    if has_errors(&issues) {
        let list: Vec<String> = issues
            .iter()
            .filter(|i| i.error)
            .map(|i| format!("  - {}", i.msg))
            .collect();
        bail!("manifest is not valid:\n{}", list.join("\n"));
    }
    Ok(issues)
}

/// Same nested-quantifier guard as `checkRegexPattern` on the server.
pub fn regex_problem(pattern: &str) -> Option<String> {
    if pattern.is_empty() || pattern.chars().count() > 500 {
        return Some("regex must be 1-500 characters".into());
    }
    let nested = regex::Regex::new(r"\((?:[^()\\]|\\.)*[+*}](?:[^()\\]|\\.)*\)\s*[+*{]")
        .expect("static regex");
    if nested.is_match(pattern) {
        return Some(
            "regex has nested quantifiers like (a+)+, which can hang the server; simplify it"
                .into(),
        );
    }
    None
}

/// Parse an RFC 3339 timestamp (the only date format the CLI accepts).
pub fn rfc3339(s: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|d| {
            d.with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        })
}

pub fn validate_manifest(m: &Manifest) -> Vec<Issue> {
    let mut v = Vec::new();
    if m.title.trim().chars().count() < 3 {
        v.push(Issue::err("title must be at least 3 characters"));
    }
    if m.category.trim().chars().count() < 2 {
        v.push(Issue::err("category is required (see `g24 categories`)"));
    }
    if !DIFFICULTIES.contains(&m.difficulty.to_lowercase().as_str()) {
        v.push(Issue::err(format!(
            "difficulty must be one of: {}",
            DIFFICULTIES.join(", ")
        )));
    }
    if !(10..=1000).contains(&m.points) {
        v.push(Issue::err(
            "points must be a whole number between 10 and 1000",
        ));
    }
    // flags
    for (i, f) in m.flags.iter().enumerate() {
        let n = i + 1;
        match f {
            FlagSpec::Plain(s) => {
                if s.trim().is_empty() {
                    v.push(Issue::err(format!("flag {n} is empty")));
                } else if s.chars().count() > MAX_FLAG_LEN {
                    v.push(Issue::err(format!(
                        "flag {n} is longer than {MAX_FLAG_LEN} characters"
                    )));
                }
            }
            FlagSpec::Detailed(t) => match (&t.flag, &t.regex) {
                (Some(_), Some(_)) => v.push(Issue::err(format!(
                    "flag {n}: set either `flag` or `regex`, not both"
                ))),
                (None, None) => v.push(Issue::err(format!("flag {n}: needs `flag` or `regex`"))),
                (Some(s), None) => {
                    if s.trim().is_empty() {
                        v.push(Issue::err(format!("flag {n} is empty")));
                    } else if s.chars().count() > MAX_FLAG_LEN {
                        v.push(Issue::err(format!(
                            "flag {n} is longer than {MAX_FLAG_LEN} characters"
                        )));
                    }
                }
                (None, Some(p)) => {
                    if let Some(p) = regex_problem(p) {
                        v.push(Issue::err(format!("flag {n}: {p}")));
                    }
                }
            },
        }
    }
    let manual = m.scoring.as_deref() == Some("manual")
        || m.challenge_format.as_deref() == Some("manual_review");
    if m.flags.is_empty() && !manual {
        v.push(Issue::warn(
            "no flags: players will not be able to solve this challenge",
        ));
    }
    // hints
    let plain = m
        .hints
        .iter()
        .filter(|h| matches!(h, HintSpec::Plain(_)))
        .count();
    if plain > 0 && plain != m.hints.len() {
        v.push(Issue::err(
            "hints: use either plain strings or tables with content/cost, not a mix",
        ));
    }
    for (i, h) in m.hints.iter().enumerate() {
        let (content, cost) = match h {
            HintSpec::Plain(s) => (s.as_str(), 0),
            HintSpec::Detailed(t) => (t.content.as_str(), t.cost.unwrap_or(0)),
        };
        if content.trim().is_empty() {
            v.push(Issue::err(format!("hint {} has no content", i + 1)));
        }
        if content.chars().count() > 10000 {
            v.push(Issue::err(format!(
                "hint {} is longer than 10000 characters",
                i + 1
            )));
        }
        if cost > 100_000 {
            v.push(Issue::err(format!("hint {} cost is above 100000", i + 1)));
        }
    }
    // scoring
    if let Some(s) = &m.scoring
        && !SCORING_TYPES.contains(&s.as_str())
    {
        v.push(Issue::err(format!(
            "scoring must be one of: {}",
            SCORING_TYPES.join(", ")
        )));
    }
    if let Some(f) = &m.decay_function
        && !DECAY_FUNCTIONS.contains(&f.as_str())
    {
        v.push(Issue::err(format!(
            "decay_function must be one of: {}",
            DECAY_FUNCTIONS.join(", ")
        )));
    }
    if let (Some(init), Some(min)) = (m.initial_points, m.min_points)
        && min > init
    {
        v.push(Issue::warn(
            "min_points is above initial_points; the server lowers it to initial_points",
        ));
    }
    if m.initial_points == Some(0) || m.min_points == Some(0) || m.decay_limit == Some(0) {
        v.push(Issue::warn("0 in initial_points/min_points/decay_limit falls back to the server default (points / 10 / 50)"));
    }
    let dynamic_keys = m.initial_points.is_some()
        || m.min_points.is_some()
        || m.decay_limit.is_some()
        || m.decay_function.is_some();
    if dynamic_keys && m.scoring.as_deref() != Some("dynamic") {
        v.push(Issue::warn("decay settings only apply with scoring = \"dynamic\" in an event that has dynamic scoring enabled (event `dynamic_scoring = true`)"));
    }
    if let Some(f) = &m.challenge_format
        && !CHALLENGE_FORMATS.contains(&f.as_str())
    {
        v.push(Issue::err(format!(
            "challenge_format must be one of: {}",
            CHALLENGE_FORMATS.join(", ")
        )));
    }
    if let Some(t) = &m.release_time
        && rfc3339(t).is_none()
    {
        v.push(Issue::err(
            "release_time must be RFC 3339, e.g. 2027-01-10T09:00:00+03:00",
        ));
    }
    if m.tags.len() > MAX_TAGS {
        v.push(Issue::warn(format!(
            "only the first {MAX_TAGS} tags are kept"
        )));
    }
    if m.unlock_requirements.len() > 20 {
        v.push(Issue::warn(
            "only the first 20 unlock_requirements are kept",
        ));
    }
    if m.files.len() > MAX_FILES {
        v.push(Issue::err(format!(
            "at most {MAX_FILES} files per challenge (got {})",
            m.files.len()
        )));
    }
    if let Some(u) = &m.external
        && !(u.starts_with("http://") || u.starts_with("https://"))
    {
        v.push(Issue::err("external must be an http(s) URL"));
    }
    if m.event.is_some() && m.event_id.is_some() {
        v.push(Issue::warn(
            "both `event` and `event_id` are set; `event` is used",
        ));
    }
    if m.visible == Some(true) && m.release_time.is_some() {
        v.push(Issue::warn(
            "visible = true with release_time: players see it only after the release time",
        ));
    }
    v
}

/// Check attachments on disk: present, size, HTML documents.
pub fn check_files(m: &Manifest, dir: &Path) -> Vec<Issue> {
    let mut v = Vec::new();
    for f in &m.files {
        let p = dir.join(f);
        match fs::metadata(&p) {
            Err(_) => v.push(Issue::err(format!("file not found: {}", p.display()))),
            Ok(md) if !md.is_file() => v.push(Issue::err(format!("not a file: {}", p.display()))),
            Ok(md) => {
                if md.len() == 0 {
                    v.push(Issue::err(format!(
                        "{} is empty (empty files are dropped by the server)",
                        p.display()
                    )));
                }
                if md.len() > MAX_FILE_BYTES {
                    v.push(Issue::err(format!(
                        "{} is over {} MB: host it elsewhere and put the link in `external` or the description",
                        p.display(),
                        MAX_FILE_BYTES / (1024 * 1024)
                    )));
                }
                let lower = f.to_lowercase();
                if lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".xhtml")
                {
                    v.push(Issue::err(format!(
                        "{f}: HTML files are rejected by the server; zip it instead"
                    )));
                } else if let Ok(bytes) = fs::read(&p) {
                    let head: Vec<u8> = bytes.iter().take(512).copied().collect();
                    let head = String::from_utf8_lossy(&head).trim_start().to_lowercase();
                    if head.starts_with("<!doctype html") || head.starts_with("<html") {
                        v.push(Issue::err(format!("{f} looks like an HTML document; the server rejects those, zip it instead")));
                    }
                }
            }
        }
    }
    v
}

// ───────────────────────── events ─────────────────────────

#[derive(Debug, Deserialize, Default, Clone)]
pub struct EventManifest {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub short_description: Option<String>,
    /// public | unlisted | private
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub event_start: Option<String>,
    #[serde(default)]
    pub event_end: Option<String>,
    #[serde(default)]
    pub registration_start: Option<String>,
    #[serde(default)]
    pub registration_end: Option<String>,
    #[serde(default)]
    pub freeze_at: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    /// jeopardy | attack_defense | king_of_hill | quiz | fire_hose | mixed
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub max_team_size: Option<u64>,
    #[serde(default)]
    pub allow_solo: Option<bool>,
    #[serde(default)]
    pub require_approval: Option<bool>,
    #[serde(default)]
    pub max_participants: Option<u64>,
    #[serde(default)]
    pub rules: Option<String>,
    #[serde(default)]
    pub flag_format: Option<String>,
    #[serde(default)]
    pub primary_color: Option<String>,
    #[serde(default)]
    pub dynamic_scoring: Option<bool>,
    #[serde(default)]
    pub allow_practice_arena: Option<bool>,
    #[serde(default)]
    pub anti_cheat: Option<bool>,
    /// Anti-cheat modules to switch OFF (the rest stay on).
    #[serde(default)]
    pub anti_cheat_off: Vec<String>,
    #[serde(default)]
    pub host_organization_id: Option<u64>,
    /// Challenge manifests, relative to this file. Globs are not expanded;
    /// a directory entry loads `<dir>/g24.toml`.
    #[serde(default)]
    pub challenges: Vec<String>,
}

const EVENT_KEYS: &[&str] = &[
    "title",
    "slug",
    "description",
    "short_description",
    "visibility",
    "event_start",
    "event_end",
    "registration_start",
    "registration_end",
    "freeze_at",
    "timezone",
    "format",
    "max_team_size",
    "allow_solo",
    "require_approval",
    "max_participants",
    "rules",
    "flag_format",
    "primary_color",
    "dynamic_scoring",
    "allow_practice_arena",
    "anti_cheat",
    "anti_cheat_off",
    "host_organization_id",
    "challenges",
];

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

impl EventManifest {
    pub fn effective_slug(&self) -> String {
        slugify(
            self.slug
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.title),
        )
    }
}

pub fn parse_event(text: &str) -> Result<(EventManifest, Vec<Issue>)> {
    let table: toml::Table = toml::from_str(text).context("parse event TOML")?;
    let mut issues = unknown_keys(&table, EVENT_KEYS);
    let e: EventManifest = table
        .try_into()
        .context("event manifest has a field of the wrong type")?;
    issues.extend(validate_event(&e));
    Ok((e, issues))
}

pub fn load_event(path: &Path) -> Result<(EventManifest, PathBuf, Vec<Issue>)> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let (e, issues) = parse_event(&text).with_context(|| path.display().to_string())?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((e, dir, issues))
}

/// Resolve a `challenges = [...]` entry to a manifest path.
pub fn challenge_path(dir: &Path, entry: &str) -> PathBuf {
    let p = dir.join(entry);
    if p.is_dir() { p.join("g24.toml") } else { p }
}

pub fn validate_event(e: &EventManifest) -> Vec<Issue> {
    let mut v = Vec::new();
    if e.title.trim().chars().count() < 3 {
        v.push(Issue::err("title must be at least 3 characters"));
    }
    if e.description.trim().chars().count() < 5 {
        v.push(Issue::err("description must be at least 5 characters"));
    }
    let slug = e.effective_slug();
    if slug.is_empty() {
        v.push(Issue::err("slug could not be derived from the title"));
    }
    if slug.len() > 63 {
        v.push(Issue::err("slug must be 63 characters or fewer"));
    }
    if let Some(x) = &e.visibility
        && !VISIBILITIES.contains(&x.as_str())
    {
        v.push(Issue::err(format!(
            "visibility must be one of: {}",
            VISIBILITIES.join(", ")
        )));
    }
    if let Some(x) = &e.format
        && !EVENT_FORMATS.contains(&x.as_str())
    {
        v.push(Issue::err(format!(
            "format must be one of: {}",
            EVENT_FORMATS.join(", ")
        )));
    }
    let mut times = Vec::new();
    for (name, val) in [
        ("event_start", &e.event_start),
        ("event_end", &e.event_end),
        ("registration_start", &e.registration_start),
        ("registration_end", &e.registration_end),
        ("freeze_at", &e.freeze_at),
    ] {
        match val {
            None => times.push((name, None)),
            Some(s) => match chrono::DateTime::parse_from_rfc3339(s.trim()) {
                Ok(d) => times.push((name, Some(d.timestamp_millis()))),
                Err(_) => {
                    v.push(Issue::err(format!(
                        "{name} must be RFC 3339, e.g. 2027-01-10T09:00:00+03:00"
                    )));
                    times.push((name, None));
                }
            },
        }
    }
    let t = |n: &str| times.iter().find(|(k, _)| *k == n).and_then(|(_, v)| *v);
    if let (Some(s), Some(en)) = (t("event_start"), t("event_end"))
        && en <= s
    {
        v.push(Issue::err("event_end must be after event_start"));
    }
    if let (Some(s), Some(en)) = (t("registration_start"), t("registration_end"))
        && en <= s
    {
        v.push(Issue::err(
            "registration_end must be after registration_start",
        ));
    }
    if let (Some(f), Some(s), Some(en)) = (t("freeze_at"), t("event_start"), t("event_end"))
        && (f < s || f > en)
    {
        v.push(Issue::warn("freeze_at is outside the event window"));
    }
    if let Some(c) = &e.primary_color
        && !(c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()))
    {
        v.push(Issue::warn(
            "primary_color must look like #00ffa3; the server falls back to the default",
        ));
    }
    for m in &e.anti_cheat_off {
        if !ANTI_CHEAT_MODULES.contains(&m.as_str()) {
            v.push(Issue::warn(format!(
                "anti_cheat_off: unknown module `{m}` is dropped (known: {})",
                ANTI_CHEAT_MODULES.join(", ")
            )));
        }
    }
    if e.max_team_size == Some(0) {
        v.push(Issue::err(
            "max_team_size must be at least 1 (1 = solo only)",
        ));
    }
    if e.challenges.is_empty() {
        v.push(Issue::warn(
            "no `challenges = [...]` listed; `g24 push` will only create/update the event",
        ));
    }
    if e.dynamic_scoring != Some(true) {
        v.push(Issue::warn(
            "dynamic_scoring is off: challenges with scoring = \"dynamic\" will pay fixed points",
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
title = "Cold Kitchen"
category = "Boot to Root"
difficulty = "hard"
points = 500
description = "x"
flags = ["G24{a}", { regex = 'G24\{[a-z]+\}', points = 100 }]
"#;

    #[test]
    fn legacy_manifest_still_parses() {
        let (m, issues) = parse_manifest(
            "title='Cold Kitchen'\ncategory='Boot to Root'\ndifficulty='hard'\npoints=500\nflags=['G24{x}']\nhints=['read it']\nfiles=['a.zip']\nexternal='https://k.example.com'\nevent_id=28\n",
        )
        .unwrap();
        assert_eq!(m.event_id, Some(28));
        assert_eq!(m.hints.len(), 1);
        assert!(!has_errors(&issues), "{issues:?}");
    }

    #[test]
    fn flags_accept_strings_and_tables() {
        let (m, issues) = parse_manifest(GOOD).unwrap();
        assert_eq!(m.flags.len(), 2);
        assert!(m.flags[1].is_regex());
        assert!(!has_errors(&issues), "{issues:?}");
    }

    #[test]
    fn errors_mirror_server_guards() {
        let (_, issues) =
            parse_manifest("title='ab'\ncategory='x'\ndifficulty='nope'\npoints=5\n").unwrap();
        let errs: Vec<_> = issues
            .iter()
            .filter(|i| i.error)
            .map(|i| i.msg.as_str())
            .collect();
        assert_eq!(errs.len(), 4, "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("title")));
        assert!(errs.iter().any(|e| e.contains("difficulty")));
        assert!(errs.iter().any(|e| e.contains("points")));
    }

    #[test]
    fn expert_difficulty_and_points_bounds() {
        let ok = |d: &str, p: u64| {
            let m = Manifest {
                title: "abc".into(),
                category: "Pwn".into(),
                difficulty: d.into(),
                points: p,
                flags: vec![FlagSpec::Plain("x".into())],
                ..Default::default()
            };
            !has_errors(&validate_manifest(&m))
        };
        assert!(ok("expert", 10));
        assert!(ok("EASY", 1000));
        assert!(!ok("easy", 1001));
        assert!(!ok("easy", 9));
    }

    #[test]
    fn regex_flags_are_checked() {
        assert!(regex_problem("G24\\{[a-z]+\\}").is_none());
        assert!(regex_problem("(a+)+").unwrap().contains("nested"));
        assert!(regex_problem("").is_some());
        assert!(regex_problem(&"a".repeat(501)).is_some());
    }

    #[test]
    fn flag_table_needs_exactly_one_kind() {
        let both = "title='abc'\ncategory='Pwn'\ndifficulty='easy'\npoints=10\nflags=[{flag='a', regex='b'}]\n";
        let (_, i) = parse_manifest(both).unwrap();
        assert!(i.iter().any(|x| x.error && x.msg.contains("not both")));
        let none =
            "title='abc'\ncategory='Pwn'\ndifficulty='easy'\npoints=10\nflags=[{points=5}]\n";
        let (_, i) = parse_manifest(none).unwrap();
        assert!(i.iter().any(|x| x.error && x.msg.contains("needs")));
    }

    #[test]
    fn mixed_hint_styles_rejected() {
        let t = "title='abc'\ncategory='Pwn'\ndifficulty='easy'\npoints=10\nflags=['a']\nhints=['free', {content='paid', cost=20}]\n";
        let (_, i) = parse_manifest(t).unwrap();
        assert!(i.iter().any(|x| x.error && x.msg.contains("mix")));
    }

    #[test]
    fn unknown_keys_warn_not_fail() {
        let t = "title='abc'\ncategory='Pwn'\ndifficulty='easy'\npoints=10\nflags=['a']\ncolour='red'\n";
        let (_, i) = parse_manifest(t).unwrap();
        assert!(!has_errors(&i));
        assert!(i.iter().any(|x| x.msg.contains("colour")));
    }

    #[test]
    fn release_time_and_decay_validation() {
        let t = "title='abc'\ncategory='Pwn'\ndifficulty='easy'\npoints=10\nflags=['a']\nrelease_time='tomorrow'\ndecay_function='wobbly'\n";
        let (_, i) = parse_manifest(t).unwrap();
        assert!(i.iter().any(|x| x.error && x.msg.contains("release_time")));
        assert!(
            i.iter()
                .any(|x| x.error && x.msg.contains("decay_function"))
        );
        assert_eq!(
            rfc3339("2027-01-10T09:00:00+03:00").unwrap(),
            "2027-01-10T06:00:00.000Z"
        );
    }

    #[test]
    fn missing_flags_warn_unless_manual() {
        let t = "title='abc'\ncategory='Pwn'\ndifficulty='easy'\npoints=10\n";
        let (_, i) = parse_manifest(t).unwrap();
        assert!(i.iter().any(|x| !x.error && x.msg.contains("no flags")));
        let t2 = format!("{t}scoring='manual'\n");
        let (_, i) = parse_manifest(&t2).unwrap();
        assert!(!i.iter().any(|x| x.msg.contains("no flags")));
    }

    #[test]
    fn missing_files_are_errors() {
        let m = Manifest {
            files: vec!["nope.zip".into()],
            ..Default::default()
        };
        let i = check_files(&m, Path::new("/definitely/not/here"));
        assert!(i[0].error && i[0].msg.contains("not found"));
    }

    #[test]
    fn event_rules() {
        let (e, i) = parse_event("title='Spring CTF'\ndescription='Two days of hacking'\nevent_start='2027-03-01T09:00:00+03:00'\nevent_end='2027-03-02T09:00:00+03:00'\n").unwrap();
        assert!(!has_errors(&i), "{i:?}");
        assert_eq!(e.effective_slug(), "spring-ctf");
        let (_, i) = parse_event("title='ab'\ndescription='no'\nevent_start='2027-03-02T09:00:00Z'\nevent_end='2027-03-01T09:00:00Z'\nvisibility='secret'\nformat='bingo'\n").unwrap();
        let errs = i.iter().filter(|x| x.error).count();
        assert_eq!(errs, 5, "{i:?}");
    }

    #[test]
    fn slugify_matches_server() {
        assert_eq!(slugify("Specter Trials 2026!"), "specter-trials-2026");
        assert_eq!(slugify("  --A  B--"), "a-b");
    }

    #[test]
    fn challenge_path_resolves_directories() {
        let dir = std::env::temp_dir();
        assert_eq!(challenge_path(&dir, "x/g24.toml"), dir.join("x/g24.toml"));
    }
}
