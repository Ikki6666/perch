//! Minimal, read-only rollout reconciliation for Codex.
//!
//! Hooks are authoritative. Rollouts are only consulted for:
//! - `automation` sessions (which may never emit a root `Stop` hook), and
//! - non-automation `running` sessions quiet for at least 10 minutes (possible
//!   lost `Stop` hook).
//! `wait` and terminal sessions are never scanned. Only bounded tail turn
//! boundaries (`task_started`, `task_complete`, `turn_aborted`) are read; a
//! one-time bounded head read fills a missing automation title.
use crate::{adapters::Collector, hub::terminal, text, timestamp};
use chrono::{Datelike, Local, TimeZone};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const TITLE_HEAD_BYTES: u64 = 256 * 1024;
const TAIL_BYTES: u64 = 256 * 1024;
const AUTOMATION_SCAN_INTERVAL_MS: i64 = 5_000;
const LOST_STOP_SCAN_INTERVAL_MS: i64 = 60_000;
const LOST_STOP_QUIET_MS: i64 = 10 * 60 * 1000;

#[derive(Default, Debug)]
pub struct Scan {
    pub latest_start: Option<(String, i64)>,
    pub ends: HashMap<String, (i64, String)>,
    pub title: Option<String>,
}

fn clean_title(value: &str, limit: usize) -> Option<String> {
    let line = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.trim();
    (!line.is_empty()).then(|| line.chars().take(limit).collect())
}

fn is_synthetic_round(round: &str) -> bool {
    if round.starts_with("observed:") {
        return true;
    }
    let digits = round.strip_prefix("turn:").unwrap_or("");
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn automation_title(output: &str) -> Option<String> {
    let first = output.trim_start().lines().next()?;
    clean_title(first.trim_start().strip_prefix("Automation:")?.trim(), 120)
}

fn user_prompt_title(record: &Value) -> Option<String> {
    let parts = record["payload"]["content"].as_array()?;
    for part in parts {
        let Some(text) = part["text"].as_str().map(str::trim) else {
            continue;
        };
        if text.is_empty() || text.starts_with('<') || text.starts_with("# AGENTS.md") {
            continue;
        }
        if let Some(title) = clean_title(text, 120) {
            return Some(title);
        }
    }
    None
}

fn started_ms_of(payload: &Value, fallback_ms: i64) -> i64 {
    let raw = payload["started_at"].as_i64().unwrap_or(0);
    if raw <= 0 {
        return fallback_ms;
    }
    if raw < 10_000_000_000 {
        raw * 1000
    } else {
        raw
    }
}

fn parse_into(bytes: &[u8], scan: &mut Scan, turns: bool, need_title: bool) {
    let mut prompt_title: Option<String> = None;
    for line in bytes.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let ty = record["type"].as_str().unwrap_or("");
        let payload = &record["payload"];
        let kind = payload["type"].as_str().unwrap_or("");
        match (ty, kind) {
            ("event_msg", "task_started") if turns => {
                if let Some(id) = payload["turn_id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 200)
                {
                    let ts = timestamp(&record["timestamp"], 0);
                    scan.latest_start = Some((id.to_owned(), started_ms_of(payload, ts)));
                }
            }
            ("event_msg", "task_complete" | "turn_aborted") if turns => {
                if let Some(id) = payload["turn_id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 200)
                {
                    let end_ms = timestamp(&record["timestamp"], 0);
                    let status = if kind == "task_complete" {
                        "done"
                    } else {
                        "aborted"
                    };
                    let entry = scan.ends.entry(id.to_owned()).or_default();
                    if end_ms > 0 && end_ms >= entry.0 {
                        *entry = (end_ms, status.to_owned());
                    }
                }
            }
            ("response_item", "function_call_output")
                if need_title && payload["name"] == "automation_run" =>
            {
                if scan.title.is_none() {
                    if let Some(title) = payload["output"].as_str().and_then(automation_title) {
                        scan.title = Some(title);
                    }
                }
            }
            ("event_msg", "item_completed")
                if need_title && payload["item"]["name"] == "automation_run" =>
            {
                if scan.title.is_none() {
                    if let Some(title) = payload["item"]["output"]
                        .as_str()
                        .and_then(automation_title)
                    {
                        scan.title = Some(title);
                    }
                }
            }
            ("response_item", "message") if need_title && payload["role"] == "user" => {
                if prompt_title.is_none() {
                    prompt_title = user_prompt_title(&record);
                }
            }
            _ => {}
        }
    }
    if need_title && scan.title.is_none() {
        scan.title = prompt_title;
    }
}

pub fn scan_file(path: &Path, need_title: bool) -> Option<Scan> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let tail_start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(tail_start)).ok()?;
    let mut tail = vec![0u8; (len - tail_start) as usize];
    file.read_exact(&mut tail).ok()?;

    let mut scan = Scan::default();
    parse_into(&tail, &mut scan, true, need_title);
    if need_title && scan.title.is_none() && tail_start > 0 {
        file.seek(SeekFrom::Start(0)).ok()?;
        let head_len = len.min(TITLE_HEAD_BYTES);
        let mut head = vec![0u8; head_len as usize];
        file.read_exact(&mut head).ok()?;
        parse_into(&head, &mut scan, false, true);
    }
    Some(scan)
}

pub fn find_rollout(homes: &[PathBuf], session_id: &str, started_ms: i64) -> Option<PathBuf> {
    if session_id.is_empty()
        || session_id.len() > 200
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains("..")
    {
        return None;
    }
    let mut dates = Vec::new();
    let base = Local
        .timestamp_millis_opt(started_ms)
        .single()
        .unwrap_or_else(Local::now);
    for offset in [-1, 0, 1] {
        let d = base + chrono::Duration::days(offset);
        dates.push(format!("{:04}/{:02}/{:02}", d.year(), d.month(), d.day()));
    }
    dates.push(Local::now().format("%Y/%m/%d").to_string());
    dates.dedup();
    let needle = format!("-{session_id}");
    let mut matches = Vec::new();
    for home in homes {
        for date in &dates {
            let dir = home.join("sessions").join(date);
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with("rollout-")
                    && name.contains(&needle)
                    && name.ends_with(".jsonl")
                    && path.is_file()
                {
                    let modified = entry
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    matches.push((modified, path));
                }
            }
        }
    }
    matches.sort_by_key(|(modified, _)| *modified);
    matches.pop().map(|(_, path)| path)
}

impl Collector {
    pub fn reconcile_codex_rollouts(&mut self, time: i64) {
        if self.settings["sources"]["codex"]["enabled"] != true {
            self.codex_rollout_scans.clear();
            return;
        }
        let running_ids: HashSet<String> = self
            .hub
            .sessions
            .iter()
            .filter(|(_, s)| s["source"] == "codex" && s["status"] == "running")
            .filter_map(|(id, _)| id.strip_prefix("codex:").map(str::to_owned))
            .collect();
        self.codex_rollout_scans
            .retain(|sid, _| running_ids.contains(sid));
        let sids: Vec<String> = self.live.keys().cloned().collect();
        let homes = self.paths("codex");
        for sid in sids {
            let id = format!("codex:{sid}");
            let Some(session) = self.hub.sessions.get(&id) else {
                continue;
            };
            if session["source"] != "codex" || session["status"] != "running" {
                continue;
            }
            let Some(existing_live) = self.live.get(&sid) else {
                continue;
            };
            let is_automation = existing_live["automation"] == true;
            let hub_round = text(&session["roundId"]);
            let hub_started = session["startedAt"].as_i64().unwrap_or(0);
            let hub_updated = session["updatedAt"].as_i64().unwrap_or(0);
            let interval = if is_automation {
                AUTOMATION_SCAN_INTERVAL_MS
            } else {
                if time.saturating_sub(hub_updated.max(hub_started)) < LOST_STOP_QUIET_MS {
                    continue;
                }
                LOST_STOP_SCAN_INTERVAL_MS
            };
            let last_scan = self.codex_rollout_scans.get(&sid).copied().unwrap_or(0);
            if last_scan != 0 && time.saturating_sub(last_scan) < interval {
                continue;
            }

            self.codex_rollout_scans.insert(sid.clone(), time);
            let title_missing = is_automation && text(&session["title"]).trim().is_empty();
            let mut state = existing_live.clone();
            let mut dirty = false;

            let mut path = state["transcript"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 1024)
                .map(PathBuf::from)
                .filter(|p| p.is_file());
            if path.is_none() {
                path = find_rollout(&homes, &sid, hub_started);
            }
            let Some(path) = path else {
                continue;
            };
            let Some(scan) = scan_file(&path, title_missing) else {
                continue;
            };

            let path_string = path.to_string_lossy().to_string();
            if state["transcript"].as_str() != Some(path_string.as_str()) {
                state["transcript"] = json!(path_string);
                dirty = true;
            }

            // Exact turn matching only; never borrow another turn's completion.
            let target_turn = if is_automation {
                let resolved = state["turnId"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 200)
                    .map(str::to_owned)
                    .or_else(|| scan.latest_start.as_ref().map(|(id, _)| id.clone()));
                if let Some(id) = &resolved {
                    if state["turnId"].as_str() != Some(id.as_str()) {
                        state["turnId"] = json!(id);
                        dirty = true;
                    }
                }
                resolved
            } else {
                state["turnId"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 200)
                    .map(str::to_owned)
                    .or_else(|| {
                        let round = hub_round.as_str();
                        (!round.is_empty() && !is_synthetic_round(round) && round.len() <= 200)
                            .then(|| round.to_owned())
                    })
            };

            if title_missing {
                if let Some(title) = &scan.title {
                    self.hub.ingest(json!({
                        "source":"codex","sessionId":sid,"roundId":hub_round,
                        "type":"meta","title":title,"ts":time
                    }));
                    dirty = true;
                }
            }

            let mut closed = false;
            if let Some((end_ms, status)) = target_turn
                .as_deref()
                .and_then(|turn| scan.ends.get(turn))
                .filter(|(end_ms, status)| {
                    *end_ms > 0
                        && *end_ms <= time + 5_000
                        && (hub_started <= 0 || *end_ms >= hub_started - 10_000)
                        && matches!(status.as_str(), "done" | "aborted")
                })
            {
                let ts = (*end_ms).max(hub_updated);
                self.hub.ingest(json!({
                    "source":"codex","sessionId":sid,"roundId":hub_round,
                    "type":"end","status":status,"ts":ts
                }));
                if self
                    .hub
                    .sessions
                    .get(&id)
                    .is_some_and(|s| terminal(&text(&s["status"])))
                {
                    state["ended"] = json!(true);
                    state["permissions"] = json!([]);
                    dirty = true;
                    closed = true;
                }
            }
            if dirty {
                self.live.insert(sid.clone(), state);
                self.save_codex_recovery(&sid);
            }
            if closed {
                self.codex_rollout_scans.remove(&sid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_from_automation_record_or_plain_user_text() {
        assert_eq!(
            automation_title("Automation: GitHub日榜【每日更新】\nAutomation ID: github")
                .as_deref(),
            Some("GitHub日榜【每日更新】")
        );
        assert_eq!(automation_title("something else"), None);
        let record = json!({"payload":{"role":"user","content":[
            {"type":"input_text","text":"# AGENTS.md instructions\n..."},
            {"type":"input_text","text":"<environment_context><cwd>/work</cwd></environment_context>"},
            {"type":"input_text","text":"帮我整理  今日   日报"}
        ]}});
        assert_eq!(
            user_prompt_title(&record).as_deref(),
            Some("帮我整理 今日 日报")
        );
    }
}
