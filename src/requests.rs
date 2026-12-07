//! Request bodies. Pure functions from manifests to the JSON the server
//! expects, so the wire format is unit tested without a network.

use crate::manifest::{EventManifest, FlagSpec, HintSpec, Manifest, rfc3339};
use serde_json::{Map, Value, json};

pub type Body = Map<String, Value>;

/// Largest file (and largest total) sent inline in the create/update request.
/// Bigger artifacts go through the chunked staging endpoints, because the host
/// in front of the API refuses request bodies above ~4.5 MB.
pub const INLINE_LIMIT: u64 = 3 * 1024 * 1024;

/// Which event a challenge goes to: `--event` beats the manifest.
pub fn event_ref(m: &Manifest, cli: Option<&str>) -> Option<String> {
    cli.map(str::to_string)
        .or_else(|| m.event.clone())
        .or_else(|| m.event_id.map(|i| i.to_string()))
}

fn flag_json(f: &FlagSpec) -> Value {
    match f {
        FlagSpec::Plain(s) => json!({ "flag": s }),
        FlagSpec::Detailed(t) => {
            let mut o = Map::new();
            if let Some(p) = &t.regex {
                o.insert("type".into(), json!("regex"));
                o.insert("pattern".into(), json!(p));
            } else if let Some(s) = &t.flag {
                o.insert("flag".into(), json!(s));
            }
            if let Some(c) = t.case_sensitive {
                o.insert("isCaseSensitive".into(), json!(c));
            }
            if let Some(p) = t.points {
                o.insert("points".into(), json!(p));
            }
            if let Some(q) = &t.question {
                o.insert("question".into(), json!(q));
            }
            if let Some(msg) = &t.message {
                o.insert("successMessage".into(), json!(msg));
            }
            Value::Object(o)
        }
    }
}

/// JSON body for create (POST) and full update (PUT) of a challenge.
/// `upload_ids` are staged artifacts to attach.
pub fn challenge_body(m: &Manifest, event: Option<&str>, upload_ids: &[String]) -> Body {
    let mut b = Body::new();
    b.insert("title".into(), json!(m.title.trim()));
    b.insert("category".into(), json!(m.category.trim()));
    b.insert("difficulty".into(), json!(m.difficulty.to_lowercase()));
    b.insert("points".into(), json!(m.points));
    b.insert("description".into(), json!(m.description));
    if !m.flags.is_empty() {
        b.insert(
            "flags".into(),
            Value::Array(m.flags.iter().map(flag_json).collect()),
        );
    }
    // Plain-string hints keep their original home (the challenge's own hint
    // list). Hints with a cost are separate records created after the challenge.
    let plain: Vec<&String> = m
        .hints
        .iter()
        .filter_map(|h| {
            if let HintSpec::Plain(s) = h {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    if !plain.is_empty() {
        b.insert("hints".into(), json!(plain));
    }
    if !m.tags.is_empty() {
        b.insert(
            "tags".into(),
            json!(m.tags.iter().take(12).collect::<Vec<_>>()),
        );
    }
    let opt_s = |b: &mut Body, k: &str, v: &Option<String>| {
        if let Some(v) = v {
            b.insert(k.into(), json!(v));
        }
    };
    opt_s(&mut b, "author", &m.author);
    opt_s(&mut b, "connectionInfo", &m.connection_info);
    opt_s(&mut b, "externalUrl", &m.external);
    opt_s(&mut b, "type", &m.scoring);
    opt_s(&mut b, "decayFunction", &m.decay_function);
    opt_s(&mut b, "challengeType", &m.challenge_type);
    opt_s(&mut b, "challengeFormat", &m.challenge_format);
    let opt_n = |b: &mut Body, k: &str, v: Option<u64>| {
        if let Some(v) = v {
            b.insert(k.into(), json!(v));
        }
    };
    opt_n(&mut b, "initialPoints", m.initial_points);
    opt_n(&mut b, "minPoints", m.min_points);
    opt_n(&mut b, "decayLimit", m.decay_limit);
    opt_n(&mut b, "maxAttempts", m.max_attempts);
    opt_n(&mut b, "nextChallengeId", m.next_challenge_id);
    opt_n(&mut b, "parentChallengeId", m.parent_challenge_id);
    if let Some(v) = m.sort_order {
        b.insert("sortOrder".into(), json!(v));
    }
    if !m.unlock_requirements.is_empty() {
        b.insert("unlockRequirements".into(), json!(m.unlock_requirements));
    }
    if let Some(t) = m.release_time.as_deref().and_then(rfc3339) {
        b.insert("releaseTime".into(), json!(t));
    }
    let opt_b = |b: &mut Body, k: &str, v: Option<bool>| {
        if let Some(v) = v {
            b.insert(k.into(), json!(v));
        }
    };
    opt_b(&mut b, "isVisible", m.visible);
    opt_b(&mut b, "showAuthor", m.show_author);
    opt_b(&mut b, "allowPractice", m.allow_practice);
    opt_b(&mut b, "uniqueFlags", m.unique_flags);
    if let Some(e) = event {
        b.insert("eventId".into(), json!(e));
    }
    if !upload_ids.is_empty() {
        b.insert("uploadIds".into(), json!(upload_ids));
    }
    b
}

/// Costed hints to create after the challenge exists.
pub fn hint_bodies(m: &Manifest) -> Vec<Body> {
    m.hints
        .iter()
        .enumerate()
        .filter_map(|(i, h)| match h {
            HintSpec::Plain(_) => None,
            HintSpec::Detailed(t) => {
                let mut b = Body::new();
                b.insert("content".into(), json!(t.content));
                b.insert("cost".into(), json!(t.cost.unwrap_or(0)));
                b.insert("sortOrder".into(), json!(i));
                if let Some(title) = &t.title {
                    b.insert("title".into(), json!(title));
                }
                if let Some(v) = t.visible {
                    b.insert("isVisible".into(), json!(v));
                }
                Some(b)
            }
        })
        .collect()
}

fn put_s(b: &mut Body, k: &str, v: &Option<String>) {
    if let Some(v) = v {
        b.insert(k.into(), json!(v));
    }
}
fn put_t(b: &mut Body, k: &str, v: &Option<String>) {
    if let Some(t) = v.as_deref().and_then(rfc3339) {
        b.insert(k.into(), json!(t));
    }
}
fn put_b(b: &mut Body, k: &str, v: Option<bool>) {
    if let Some(v) = v {
        b.insert(k.into(), json!(v));
    }
}
fn put_n(b: &mut Body, k: &str, v: Option<u64>) {
    if let Some(v) = v {
        b.insert(k.into(), json!(v));
    }
}

/// Fields shared by event create and update.
fn event_common(e: &EventManifest) -> Body {
    let mut b = Body::new();
    b.insert("title".into(), json!(e.title.trim()));
    b.insert("description".into(), json!(e.description));
    put_s(&mut b, "shortDescription", &e.short_description);
    put_s(&mut b, "visibility", &e.visibility);
    put_t(&mut b, "eventStart", &e.event_start);
    put_t(&mut b, "eventEnd", &e.event_end);
    put_t(&mut b, "registrationStart", &e.registration_start);
    put_t(&mut b, "registrationEnd", &e.registration_end);
    put_t(&mut b, "freezeAt", &e.freeze_at);
    put_s(&mut b, "timezone", &e.timezone);
    put_s(&mut b, "format", &e.format);
    put_n(&mut b, "maxTeamSize", e.max_team_size);
    put_b(&mut b, "allowSolo", e.allow_solo);
    put_b(&mut b, "requireApproval", e.require_approval);
    put_n(&mut b, "maxParticipants", e.max_participants);
    put_s(&mut b, "rules", &e.rules);
    put_s(&mut b, "flagFormat", &e.flag_format);
    put_s(&mut b, "primaryColor", &e.primary_color);
    put_b(&mut b, "isDynamicScoringEnabled", e.dynamic_scoring);
    put_b(&mut b, "allowPracticeArena", e.allow_practice_arena);
    b
}

/// POST /api/ctf-events body. New events are always created as `draft`.
pub fn event_create_body(e: &EventManifest) -> Body {
    let mut b = event_common(e);
    b.insert("slug".into(), json!(e.effective_slug()));
    put_n(&mut b, "hostOrganizationId", e.host_organization_id);
    b
}

/// PUT /api/ctf-events/:slug body (settings only; slug is never renamed here).
pub fn event_update_body(e: &EventManifest) -> Body {
    let mut b = event_common(e);
    b.extend(event_anticheat_body(e));
    b
}

/// Anti-cheat settings are not accepted by create, only by update.
pub fn event_anticheat_body(e: &EventManifest) -> Body {
    let mut b = Body::new();
    put_b(&mut b, "antiCheatEnabled", e.anti_cheat);
    if !e.anti_cheat_off.is_empty() {
        let mods: Map<String, Value> = e
            .anti_cheat_off
            .iter()
            .map(|m| (m.clone(), json!(false)))
            .collect();
        b.insert("antiCheatModules".into(), Value::Object(mods));
    }
    b
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Challenge,
    Event,
}

/// Turn `--set key=value` text into the JSON type the server expects.
pub fn coerce_set(kind: Kind, key: &str, v: &str) -> Value {
    let (ints, bools, jsons): (&[&str], &[&str], &[&str]) = match kind {
        Kind::Challenge => (
            &[
                "points",
                "initialPoints",
                "minPoints",
                "decayLimit",
                "sortOrder",
                "maxAttempts",
                "nextChallengeId",
                "parentChallengeId",
            ],
            &[
                "isVisible",
                "isLocked",
                "showAuthor",
                "uniqueFlags",
                "allowPractice",
            ],
            &["unlockRequirements", "flags", "hints", "removeFileIds"],
        ),
        Kind::Event => (
            &["maxTeamSize", "maxParticipants", "price"],
            &[
                "allowSolo",
                "allowLiveRegistration",
                "requireApproval",
                "allowPracticeArena",
                "showChallengeAuthors",
                "isPaid",
                "isDynamicScoringEnabled",
                "antiCheatEnabled",
                "ticketsEnabled",
                "eventNoticeEnabled",
            ],
            &[
                "designConfig",
                "gameConfig",
                "registrationConfig",
                "leaderboardConfig",
                "antiCheatModules",
            ],
        ),
    };
    let text = Value::String(v.to_string());
    if ints.contains(&key) {
        return v.parse::<i64>().map(Value::from).unwrap_or(text);
    }
    if bools.contains(&key) {
        return match v {
            "true" | "1" | "on" | "yes" => Value::Bool(true),
            "false" | "0" | "off" | "no" => Value::Bool(false),
            _ => text,
        };
    }
    if jsons.contains(&key) {
        return serde_json::from_str(v).unwrap_or(text);
    }
    text
}

/// Dates in `--set` are normalised so a typo fails locally.
pub fn normalise_set_value(key: &str, v: Value) -> Result<Value, String> {
    const DATES: &[&str] = &[
        "releaseTime",
        "eventStart",
        "eventEnd",
        "registrationStart",
        "registrationEnd",
        "freezeAt",
    ];
    if DATES.contains(&key)
        && let Value::String(s) = &v
        && !s.is_empty()
        && s != "null"
    {
        return rfc3339(s)
            .map(Value::String)
            .ok_or_else(|| format!("{key} must be RFC 3339, e.g. 2027-01-10T09:00:00+03:00"));
    }
    Ok(v)
}

/// Flatten a body into multipart text fields (arrays/objects as JSON text,
/// which the server parses for its known JSON fields).
pub fn multipart_fields(b: &Body) -> Vec<(String, String)> {
    b.iter()
        .map(|(k, v)| {
            let s = match v {
                Value::String(s) => s.clone(),
                Value::Bool(_) | Value::Number(_) => v.to_string(),
                Value::Null => String::new(),
                _ => v.to_string(),
            };
            (k.clone(), s)
        })
        .collect()
}

/// For each file (name, size): true if it must be staged in chunks.
pub fn plan_uploads(sizes: &[u64]) -> Vec<bool> {
    let mut used = 0u64;
    sizes
        .iter()
        .map(|&s| {
            if s <= INLINE_LIMIT && used + s <= INLINE_LIMIT {
                used += s;
                false
            } else {
                true
            }
        })
        .collect()
}

/// Chunk ranges `[start, end)` for a staged upload.
pub fn chunk_ranges(len: usize, chunk: usize) -> Vec<(usize, usize)> {
    let chunk = chunk.max(1);
    (0..len.div_ceil(chunk).max(1))
        .map(|i| (i * chunk, ((i + 1) * chunk).min(len)))
        .collect()
}

/// A dry-run view of a body that never prints flag values.
pub fn redact_for_display(b: &Body) -> Value {
    let mut out = b.clone();
    if let Some(Value::Array(flags)) = b.get("flags") {
        let regex = flags
            .iter()
            .filter(|f| f.get("type") == Some(&json!("regex")))
            .count();
        out.insert(
            "flags".into(),
            json!(format!(
                "{} flag(s), {} regex (values hidden)",
                flags.len(),
                regex
            )),
        );
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::parse_manifest;

    fn m(extra: &str) -> Manifest {
        parse_manifest(&format!("title='Cold Kitchen'\ncategory='Boot to Root'\ndifficulty='HARD'\npoints=500\ndescription='d'\n{extra}")).unwrap().0
    }

    #[test]
    fn legacy_body_shape() {
        let b = challenge_body(
            &m("flags=['G24{x}']\nhints=['h1','h2']\nexternal='https://k.example'"),
            Some("my-event"),
            &[],
        );
        assert_eq!(b["difficulty"], "hard");
        assert_eq!(b["flags"], json!([{ "flag": "G24{x}" }]));
        assert_eq!(b["hints"], json!(["h1", "h2"]));
        assert_eq!(b["externalUrl"], "https://k.example");
        assert_eq!(b["eventId"], "my-event");
        assert!(!b.contains_key("isVisible"), "created hidden unless asked");
    }

    #[test]
    fn regex_and_detailed_flags() {
        let b = challenge_body(
            &m(
                "flags=[{regex='G24\\{[a-z]+\\}', points=50}, {flag='abc', case_sensitive=false, question='q', message='yay'}]",
            ),
            None,
            &[],
        );
        let f = b["flags"].as_array().unwrap();
        assert_eq!(f[0]["type"], "regex");
        assert_eq!(f[0]["pattern"], "G24\\{[a-z]+\\}");
        assert_eq!(f[0]["points"], 50);
        assert_eq!(f[1]["isCaseSensitive"], false);
        assert_eq!(f[1]["successMessage"], "yay");
        let shown = redact_for_display(&b);
        assert!(shown["flags"].as_str().unwrap().contains("values hidden"));
    }

    #[test]
    fn scoring_visibility_and_release() {
        let b = challenge_body(
            &m(
                "scoring='dynamic'\ninitial_points=500\nmin_points=100\ndecay_limit=30\ndecay_function='linear'\nvisible=true\nrelease_time='2027-01-10T09:00:00+03:00'\nmax_attempts=5\nunlock_requirements=[3,4]\ntags=['a','b']",
            ),
            None,
            &["u1".into()],
        );
        assert_eq!(b["type"], "dynamic");
        assert_eq!(b["initialPoints"], 500);
        assert_eq!(b["decayFunction"], "linear");
        assert_eq!(b["isVisible"], true);
        assert_eq!(b["releaseTime"], "2027-01-10T06:00:00.000Z");
        assert_eq!(b["unlockRequirements"], json!([3, 4]));
        assert_eq!(b["uploadIds"], json!(["u1"]));
    }

    #[test]
    fn costed_hints_become_separate_records() {
        let man = m("hints=[{content='look', cost=25, title='First'}, {content='more'}]");
        let b = challenge_body(&man, None, &[]);
        assert!(!b.contains_key("hints"));
        let h = hint_bodies(&man);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0]["cost"], 25);
        assert_eq!(h[0]["title"], "First");
        assert_eq!(h[1]["cost"], 0);
        assert_eq!(h[1]["sortOrder"], 1);
    }

    #[test]
    fn event_precedence() {
        let man = m("event='from-manifest'\nevent_id=9");
        assert_eq!(event_ref(&man, Some("cli")).as_deref(), Some("cli"));
        assert_eq!(event_ref(&man, None).as_deref(), Some("from-manifest"));
        assert_eq!(event_ref(&m("event_id=9"), None).as_deref(), Some("9"));
        assert_eq!(event_ref(&m(""), None), None);
    }

    #[test]
    fn event_bodies() {
        let (e, _) = crate::manifest::parse_event(
            "title='Spring CTF'\ndescription='Two days'\nevent_start='2027-03-01T09:00:00+03:00'\ndynamic_scoring=true\nanti_cheat=true\nanti_cheat_off=['automation']\nmax_team_size=4\nhost_organization_id=7\n",
        )
        .unwrap();
        let c = event_create_body(&e);
        assert_eq!(c["slug"], "spring-ctf");
        assert_eq!(c["hostOrganizationId"], 7);
        assert_eq!(c["isDynamicScoringEnabled"], true);
        assert_eq!(c["eventStart"], "2027-03-01T06:00:00.000Z");
        assert!(
            !c.contains_key("antiCheatEnabled"),
            "create ignores anti-cheat"
        );
        let u = event_update_body(&e);
        assert_eq!(u["antiCheatEnabled"], true);
        assert_eq!(u["antiCheatModules"], json!({ "automation": false }));
        assert!(!u.contains_key("slug"));
    }

    #[test]
    fn set_coercion() {
        assert_eq!(coerce_set(Kind::Challenge, "points", "300"), json!(300));
        assert_eq!(
            coerce_set(Kind::Challenge, "isVisible", "true"),
            json!(true)
        );
        assert_eq!(
            coerce_set(Kind::Challenge, "unlockRequirements", "[1,2]"),
            json!([1, 2])
        );
        assert_eq!(coerce_set(Kind::Challenge, "title", "7"), json!("7"));
        assert_eq!(coerce_set(Kind::Event, "maxTeamSize", "3"), json!(3));
        assert_eq!(
            coerce_set(Kind::Event, "antiCheatModules", "{\"hill\":false}"),
            json!({ "hill": false })
        );
        assert!(normalise_set_value("releaseTime", json!("soon")).is_err());
        assert_eq!(
            normalise_set_value("releaseTime", json!("")).unwrap(),
            json!("")
        );
        assert_eq!(
            normalise_set_value("eventEnd", json!("2027-03-01T09:00:00Z")).unwrap(),
            json!("2027-03-01T09:00:00.000Z")
        );
    }

    #[test]
    fn multipart_flattening() {
        let mut b = Body::new();
        b.insert("title".into(), json!("x"));
        b.insert("points".into(), json!(10));
        b.insert("isVisible".into(), json!(true));
        b.insert("flags".into(), json!([{ "flag": "a" }]));
        let f: std::collections::HashMap<_, _> = multipart_fields(&b).into_iter().collect();
        assert_eq!(f["title"], "x");
        assert_eq!(f["points"], "10");
        assert_eq!(f["isVisible"], "true");
        assert_eq!(f["flags"], "[{\"flag\":\"a\"}]");
    }

    #[test]
    fn upload_planning_and_chunks() {
        let mb = 1024 * 1024;
        assert_eq!(
            plan_uploads(&[mb, mb, mb, mb]),
            vec![false, false, false, true]
        );
        assert_eq!(plan_uploads(&[10 * mb, 100]), vec![true, false]);
        assert_eq!(chunk_ranges(7, 3), vec![(0, 3), (3, 6), (6, 7)]);
        assert_eq!(chunk_ranges(3, 3), vec![(0, 3)]);
    }
}
