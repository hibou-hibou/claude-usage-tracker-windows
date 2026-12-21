//! Reads claude.ai's (unofficial, undocumented) usage responses and keeps the
//! app's stored state: the latest reading per account and a capped usage log.
//!
//! Ported from the Chrome extension's `usage.js` (claude-usage-tracker 1.9.0).
//! Field names are read defensively: if the response shape drifts, a block
//! comes back as `None` instead of a nonsense number.
//!
//! Nothing here touches the network, the UI or Windows, so it can be unit
//! tested anywhere (`cargo test -p usage-core`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const HISTORY_MAX_ENTRIES: usize = 3000;
pub const HISTORY_MAX_AGE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// One limit: how much of it is used, and when it resets (ISO 8601 string,
/// passed through to the UI as-is).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub pct: f64,
    #[serde(rename = "resetAt")]
    pub reset_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Org {
    pub uuid: String,
    pub name: String,
}

/// One account's latest reading.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub five_hour: Option<Block>,
    pub seven_day: Option<Block>,
    /// Per-model limits keyed by window + model, e.g. "seven_day_fable".
    #[serde(default)]
    pub models: BTreeMap<String, Block>,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: i64,
    pub error: Option<String>,
}

/// One usage-log row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub ts: i64,
    #[serde(rename = "orgId")]
    pub org_id: String,
    #[serde(rename = "orgName")]
    pub org_name: String,
    #[serde(rename = "fiveHourPct")]
    pub five_hour_pct: Option<f64>,
    #[serde(rename = "sevenDayPct")]
    pub seven_day_pct: Option<f64>,
    #[serde(rename = "modelPcts", default)]
    pub model_pcts: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// Last time any account's usage was read successfully (ms since epoch).
    #[serde(rename = "lastSuccessAt")]
    pub last_success_at: Option<i64>,
    #[serde(rename = "lastError")]
    pub last_error: Option<String>,
    /// True when claude.ai said we're not logged in.
    #[serde(rename = "loggedOut", default)]
    pub logged_out: bool,
}

/// Everything the app keeps between runs (saved as JSON).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub orgs: Vec<Org>,
    #[serde(default)]
    pub usage: BTreeMap<String, Entry>,
    #[serde(default)]
    pub history: Vec<Sample>,
    #[serde(rename = "primaryOrgId", default)]
    pub primary_org_id: Option<String>,
    #[serde(default)]
    pub status: Status,
}

/// What a fresh usage response contains, before it's merged into the store.
#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub five_hour: Option<Block>,
    pub seven_day: Option<Block>,
    pub models: BTreeMap<String, Block>,
}

pub fn normalize_block(block: &Value) -> Option<Block> {
    let obj = block.as_object()?;
    let raw = ["utilization", "utilization_pct", "percent_used", "used_pct", "percent"]
        .iter()
        .find_map(|k| obj.get(*k).filter(|v| !v.is_null()))?;
    let pct = match raw {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if !pct.is_finite() {
        return None;
    }
    let reset_at = ["resets_at", "reset_at", "resetsAt"]
        .iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_str))
        .map(str::to_string);
    Some(Block { pct, reset_at })
}

/// claude.ai names personal-account orgs after your email ("you@example.com's
/// Organization") - shorten those to "Personal".
pub fn friendly_org_name(name: Option<&str>) -> String {
    match name {
        None | Some("") => "Claude account".to_string(),
        Some(n) => {
            let lower = n.to_lowercase();
            if lower.ends_with("'s organization") && n.contains('@') {
                "Personal".to_string()
            } else {
                n.to_string()
            }
        }
    }
}

/// The accounts in an `/api/organizations` response that can chat (API-only
/// Console orgs are skipped - they have no claude.ai usage limits).
pub fn parse_orgs(data: &Value) -> Vec<Org> {
    let Some(list) = data.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|o| {
            let uuid = o.get("uuid")?.as_str()?.to_string();
            let can_chat = match o.get("capabilities").and_then(Value::as_array) {
                Some(caps) => caps.iter().any(|c| c.as_str() == Some("chat")),
                None => true,
            };
            can_chat.then(|| Org { uuid, name: friendly_org_name(o.get("name").and_then(Value::as_str)) })
        })
        .collect()
}

/// The login's email from an `/api/account` response (field names read
/// defensively).
pub fn email_from_account(data: &Value) -> Option<String> {
    let candidates = [
        data.get("email_address"),
        data.get("email"),
        data.get("account").and_then(|a| a.get("email_address")),
        data.get("account").and_then(|a| a.get("email")),
    ];
    candidates
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|e| e.contains('@'))
        .map(str::to_string)
}

/// Fallback: claude.ai names the personal workspace "<email>'s Organization".
pub fn email_from_orgs(data: &Value) -> Option<String> {
    data.as_array()?.iter().find_map(|o| {
        let name = o.get("name")?.as_str()?;
        let email = name.strip_suffix("'s Organization")?;
        (email.contains('@') && !email.contains(' ')).then(|| email.to_string())
    })
}

/// Legacy top-level per-model fields (`seven_day_opus`, ...) are only read for
/// real model names - the response also has many internal codename fields
/// (`seven_day_omelette`, ...) that must not show up as models.
const LEGACY_MODEL_FIELDS: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

pub fn model_slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

/// Per-model limits. claude.ai reports these (e.g. Fable's weekly allowance)
/// as entries in a `limits` list with a `scope.model`; older responses also
/// have fixed fields like `seven_day_opus`. Both end up keyed as
/// "<window>_<model>", e.g. "seven_day_fable".
pub fn extract_models(data: &Value) -> BTreeMap<String, Block> {
    let mut models = BTreeMap::new();
    for model in LEGACY_MODEL_FIELDS {
        for window in ["five_hour", "seven_day"] {
            let key = format!("{window}_{model}");
            if let Some(block) = data.get(&key).and_then(normalize_block) {
                models.insert(key, block);
            }
        }
    }
    if let Some(limits) = data.get("limits").and_then(Value::as_array) {
        for limit in limits {
            let Some(model) = limit.get("scope").and_then(|s| s.get("model")) else { continue };
            let name = model
                .get("display_name")
                .and_then(Value::as_str)
                .or_else(|| model.get("id").and_then(Value::as_str));
            let Some(name) = name else { continue };
            let slug = model_slug(name);
            if slug.is_empty() {
                continue;
            }
            let group = limit.get("group").and_then(Value::as_str).unwrap_or("");
            let kind = limit.get("kind").and_then(Value::as_str).unwrap_or("");
            let window = if group == "session" || kind.contains("session") || kind.contains("five_hour") {
                "five_hour"
            } else {
                "seven_day"
            };
            if let Some(block) = normalize_block(limit) {
                // The limits list wins over a legacy field for the same model.
                models.insert(format!("{window}_{slug}"), block);
            }
        }
    }
    models
}

/// The overall 5-hour / weekly limit: the top-level field, or - if that's
/// ever missing - the unscoped entry of the same group in `limits`.
fn extract_overall(data: &Value, field: &str, group: &str) -> Option<Block> {
    if let Some(block) = data.get(field).and_then(normalize_block) {
        return Some(block);
    }
    data.get("limits")?
        .as_array()?
        .iter()
        .find(|l| l.get("scope").map_or(true, Value::is_null) && l.get("group").and_then(Value::as_str) == Some(group))
        .and_then(normalize_block)
}

pub fn parse_usage(data: &Value) -> Usage {
    Usage {
        five_hour: extract_overall(data, "five_hour", "session"),
        seven_day: extract_overall(data, "seven_day", "weekly"),
        models: extract_models(data),
    }
}

fn round1(block: Option<&Block>) -> Option<i64> {
    block.map(|b| (b.pct * 10.0).round() as i64)
}

/// True if usage moved (at one decimal place) since the stored reading, or if
/// there wasn't a good prior reading - decides whether a routine poll is
/// worth a usage-log row.
pub fn pct_changed(prev: Option<&Entry>, next: &Usage) -> bool {
    let Some(prev) = prev else { return true };
    if prev.error.is_some() {
        return true;
    }
    if round1(prev.five_hour.as_ref()) != round1(next.five_hour.as_ref())
        || round1(prev.seven_day.as_ref()) != round1(next.seven_day.as_ref())
    {
        return true;
    }
    let keys: std::collections::BTreeSet<&String> = prev.models.keys().chain(next.models.keys()).collect();
    keys.into_iter().any(|k| round1(prev.models.get(k)) != round1(next.models.get(k)))
}

impl Store {
    /// The org list was refreshed: keep it, drop readings for accounts no
    /// longer logged in, and make sure the primary account still exists.
    pub fn set_orgs(&mut self, orgs: Vec<Org>) {
        self.usage.retain(|uuid, _| orgs.iter().any(|o| &o.uuid == uuid));
        let primary_ok = self.primary_org_id.as_ref().map_or(false, |p| orgs.iter().any(|o| &o.uuid == p));
        if !primary_ok {
            self.primary_org_id = orgs.first().map(|o| o.uuid.clone());
        }
        self.orgs = orgs;
    }

    /// Store a fresh reading; logs a row if anything changed (or if
    /// `force_log`). Returns whether a row was logged.
    pub fn record_usage(&mut self, org: &Org, usage: Usage, now: i64, force_log: bool) -> bool {
        let should_log = force_log || pct_changed(self.usage.get(&org.uuid), &usage);
        if should_log {
            self.history.push(Sample {
                ts: now,
                org_id: org.uuid.clone(),
                org_name: org.name.clone(),
                five_hour_pct: usage.five_hour.as_ref().map(|b| b.pct),
                seven_day_pct: usage.seven_day.as_ref().map(|b| b.pct),
                model_pcts: usage.models.iter().map(|(k, b)| (k.clone(), b.pct)).collect(),
            });
        }
        self.usage.insert(
            org.uuid.clone(),
            Entry {
                name: org.name.clone(),
                five_hour: usage.five_hour,
                seven_day: usage.seven_day,
                models: usage.models,
                fetched_at: now,
                error: None,
            },
        );
        should_log
    }

    /// Reading this account failed: keep its last numbers, note the error.
    pub fn record_error(&mut self, org: &Org, error: &str, now: i64) {
        let entry = self.usage.entry(org.uuid.clone()).or_default();
        entry.name = org.name.clone();
        entry.error = Some(error.to_string());
        entry.fetched_at = now;
    }

    pub fn trim_history(&mut self, now: i64) {
        self.history.sort_by_key(|s| s.ts);
        self.history.retain(|s| now - s.ts <= HISTORY_MAX_AGE_MS);
        if self.history.len() > HISTORY_MAX_ENTRIES {
            let excess = self.history.len() - HISTORY_MAX_ENTRIES;
            self.history.drain(..excess);
        }
    }

    /// The account most likely in use right now: the one whose usage last
    /// went *up* (a usage-log row higher than that account's previous row),
    /// else the first account that has any numbers at all, else the first.
    pub fn most_recently_used_org(&self) -> Option<String> {
        let known = |id: &str| self.orgs.iter().any(|o| o.uuid == id);
        let mut prev: BTreeMap<&str, &Sample> = BTreeMap::new();
        let mut best: Option<(i64, &str)> = None;
        for s in &self.history {
            if let Some(p) = prev.get(s.org_id.as_str()) {
                let up = |a: Option<f64>, b: Option<f64>| matches!((a, b), (Some(a), Some(b)) if a > b);
                let rose = up(s.five_hour_pct, p.five_hour_pct)
                    || up(s.seven_day_pct, p.seven_day_pct)
                    || s.model_pcts.iter().any(|(k, v)| up(Some(*v), p.model_pcts.get(k).copied()));
                if rose && known(&s.org_id) && best.map_or(true, |(ts, _)| s.ts >= ts) {
                    best = Some((s.ts, s.org_id.as_str()));
                }
            }
            prev.insert(s.org_id.as_str(), s);
        }
        if let Some((_, id)) = best {
            return Some(id.to_string());
        }
        let has_numbers = |o: &&Org| {
            self.usage.get(&o.uuid).map_or(false, |e| e.five_hour.is_some() || e.seven_day.is_some() || !e.models.is_empty())
        };
        self.orgs.iter().find(has_numbers).or(self.orgs.first()).map(|o| o.uuid.clone())
    }

    pub fn primary_entry(&self) -> Option<&Entry> {
        self.primary_org_id.as_ref().and_then(|p| self.usage.get(p))
    }
}

/// Is a reset time (ISO 8601 / RFC 3339, as claude.ai sends it) at or before
/// `now_ms`? Used so a reading whose window has already rolled over counts
/// as 0% instead of its old value. Unparseable times count as "not reset".
pub fn has_reset(block: &Block, now_ms: i64) -> bool {
    block.reset_at.as_deref().and_then(parse_rfc3339_ms).map_or(false, |t| t <= now_ms)
}

pub fn effective_pct(block: &Block, now_ms: i64) -> f64 {
    if has_reset(block, now_ms) {
        0.0
    } else {
        block.pct
    }
}

/// Minimal RFC 3339 parser ("2026-11-29T16:20:00.455478+00:00", "...Z").
pub fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, min, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut rest = &s[19..];
    let mut millis = 0i64;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(char::is_ascii_digit).collect();
        let padded = format!("{:0<3}", &digits[..digits.len().min(3)]);
        millis = padded.parse().ok()?;
        rest = &frac[digits.len()..];
    }
    let offset_min = match rest {
        "" | "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let h: i64 = rest.get(1..3)?.parse().ok()?;
            let m: i64 = rest.get(4..6).or_else(|| rest.get(3..5))?.parse().ok()?;
            sign * (h * 60 + m)
        }
    };
    // Days from civil (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let secs = days * 86400 + hour * 3600 + min * 60 + sec - offset_min * 60;
    Some(secs * 1000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str) -> Value {
        let path = format!("{}/tests/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn reads_paid_account_including_fable() {
        let u = parse_usage(&load("paid_account.json"));
        assert_eq!(u.five_hour.as_ref().unwrap().pct, 96.0);
        assert_eq!(u.seven_day.as_ref().unwrap().pct, 56.0);
        assert_eq!(u.seven_day.as_ref().unwrap().reset_at.as_deref(), Some("2026-11-30T01:00:00.455496+00:00"));
        assert_eq!(u.models.keys().collect::<Vec<_>>(), vec!["seven_day_fable"]);
        assert_eq!(u.models["seven_day_fable"].pct, 26.0);
    }

    #[test]
    fn empty_account_gives_no_numbers_and_no_codenames() {
        let u = parse_usage(&load("free_or_idle_account.json"));
        assert!(u.five_hour.is_none() && u.seven_day.is_none() && u.models.is_empty());
        // A codename field with a real value must still not become a "model".
        let v: Value = serde_json::json!({"seven_day_omelette": {"utilization": 9}, "seven_day_opus": {"utilization": 4}});
        assert_eq!(extract_models(&v).keys().collect::<Vec<_>>(), vec!["seven_day_opus"]);
    }

    #[test]
    fn null_utilization_is_not_zero() {
        assert!(normalize_block(&serde_json::json!({"utilization": null})).is_none());
        assert!(normalize_block(&serde_json::json!({"utilization": null, "percent": null})).is_none());
        assert_eq!(normalize_block(&serde_json::json!({"percent": 0})).unwrap().pct, 0.0);
    }

    #[test]
    fn overall_falls_back_to_limits_list() {
        let v = serde_json::json!({"five_hour": null, "limits": [{"group":"session","percent":40,"scope":null}]});
        assert_eq!(parse_usage(&v).five_hour.unwrap().pct, 40.0);
    }

    #[test]
    fn orgs_filter_and_names() {
        let v = serde_json::json!([
            {"uuid":"a","name":"someone@example.com's Organization","capabilities":["chat"]},
            {"uuid":"b","name":"Kallisti","capabilities":["chat","raven"]},
            {"uuid":"c","name":"Kallisti","capabilities":["api"]}
        ]);
        assert_eq!(parse_orgs(&v), vec![
            Org { uuid: "a".into(), name: "Personal".into() },
            Org { uuid: "b".into(), name: "Kallisti".into() },
        ]);
    }

    #[test]
    fn logging_only_on_change_and_history_trim() {
        let org = Org { uuid: "a".into(), name: "Personal".into() };
        let mut store = Store::default();
        store.set_orgs(vec![org.clone()]);
        assert_eq!(store.primary_org_id.as_deref(), Some("a"));
        let u = parse_usage(&load("paid_account.json"));
        assert!(store.record_usage(&org, u.clone(), 1000, false));
        assert!(!store.record_usage(&org, u.clone(), 2000, false));
        assert!(store.record_usage(&org, u.clone(), 3000, true));
        let mut moved = u.clone();
        moved.models.get_mut("seven_day_fable").unwrap().pct = 27.0;
        assert!(store.record_usage(&org, moved, 4000, false));
        assert_eq!(store.history.len(), 3);
        assert_eq!(store.history[0].model_pcts["seven_day_fable"], 26.0);

        store.record_error(&org, "HTTP 500", 5000);
        assert_eq!(store.usage["a"].five_hour.as_ref().unwrap().pct, 96.0, "keeps last numbers on error");
        assert!(store.record_usage(&org, u, 6000, false), "first good reading after an error is logged");

        store.trim_history(4000 + HISTORY_MAX_AGE_MS + 1); // rows at 1000-4000 are now older than 30 days
        assert_eq!(store.history.len(), 1);

        store.set_orgs(vec![]);
        assert!(store.usage.is_empty() && store.primary_org_id.is_none());
    }

    #[test]
    fn most_recently_used_account() {
        let personal = Org { uuid: "p".into(), name: "Personal".into() };
        let team = Org { uuid: "t".into(), name: "Kallisti".into() };
        let empty = Usage { five_hour: None, seven_day: None, models: BTreeMap::new() };
        let at = |pct: f64| Usage { five_hour: Some(Block { pct, reset_at: None }), seven_day: None, models: BTreeMap::new() };
        let mut store = Store::default();
        store.set_orgs(vec![personal.clone(), team.clone()]);
        // Personal has no numbers at all, Kallisti does: pick Kallisti.
        store.record_usage(&personal, empty.clone(), 1, false);
        store.record_usage(&team, at(10.0), 2, false);
        assert_eq!(store.most_recently_used_org().as_deref(), Some("t"));
        // Personal's usage goes up later: now Personal.
        store.record_usage(&personal, at(5.0), 3, false);
        store.record_usage(&personal, at(7.0), 4, false);
        assert_eq!(store.most_recently_used_org().as_deref(), Some("p"));
        // Kallisti goes up after that: back to Kallisti. A drop (reset) doesn't count.
        store.record_usage(&team, at(12.0), 5, false);
        store.record_usage(&personal, at(0.0), 6, false);
        assert_eq!(store.most_recently_used_org().as_deref(), Some("t"));
    }

    #[test]
    fn login_email() {
        assert_eq!(email_from_account(&serde_json::json!({"email_address": "a@b.com"})).as_deref(), Some("a@b.com"));
        assert_eq!(email_from_account(&serde_json::json!({"account": {"email": "c@d.org"}})).as_deref(), Some("c@d.org"));
        assert_eq!(email_from_account(&serde_json::json!({"email_address": null, "name": "x"})), None);
        let orgs = serde_json::json!([
            {"name": "Kallisti"},
            {"name": "someone@example.com's Organization"}
        ]);
        assert_eq!(email_from_orgs(&orgs).as_deref(), Some("someone@example.com"));
        assert_eq!(email_from_orgs(&serde_json::json!([{"name": "Team's Organization"}])), None);
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339_ms("2026-11-29T16:20:00.455478+00:00"), Some(1795969200455));
        assert_eq!(parse_rfc3339_ms("2026-11-29T17:20:00+01:00"), Some(1795969200000));
        assert_eq!(parse_rfc3339_ms("garbage"), None);
        let b = Block { pct: 50.0, reset_at: Some("2026-11-29T16:20:00Z".into()) };
        assert_eq!(effective_pct(&b, 1795969200000 - 1), 50.0);
        assert_eq!(effective_pct(&b, 1795969200000), 0.0);
    }

    #[test]
    fn store_round_trips_as_json() {
        let org = Org { uuid: "a".into(), name: "Personal".into() };
        let mut store = Store::default();
        store.set_orgs(vec![org.clone()]);
        store.record_usage(&org, parse_usage(&load("paid_account.json")), 1, false);
        let json = serde_json::to_string(&store).unwrap();
        assert!(json.contains("\"seven_day_fable\"") && json.contains("\"resetAt\""));
        assert_eq!(serde_json::from_str::<Store>(&json).unwrap(), store);
        // An old/partial file still loads.
        assert_eq!(serde_json::from_str::<Store>("{}").unwrap(), Store::default());
    }
}
