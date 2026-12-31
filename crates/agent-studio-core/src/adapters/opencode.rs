//! OpenCode read-only session database observer.
//!
//! Supports OpenCode 1's `session/message/part` tables and OpenCode 2's
//! `session_v2/session_message` tables. Only lifecycle metadata is read; no
//! database write or configuration change is performed.
use super::{open as open_database, query};
use crate::{hub::Hub, now, text};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Default)]
struct OcState {
    status: String,
    round: String,
    title: String,
    updated: i64,
    active: bool,
    wait_id: String,
    host: Option<Value>,
    host_probe: i64,
}

#[derive(Default)]
pub struct OpenCodeWatcher {
    sessions: HashMap<String, OcState>,
    fingerprint: (u64, u128, u64, u128),
    observed_events: u64,
}

fn file_fingerprint(path: &Path) -> (u64, u128) {
    std::fs::metadata(path)
        .ok()
        .map(|metadata| {
            (
                metadata.len(),
                metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_nanos())
                    .unwrap_or(0),
            )
        })
        .unwrap_or((0, 0))
}

fn table_has_rows(db: &Connection, table: &str) -> bool {
    query(db, &format!("SELECT COUNT(*) AS count FROM {table}"))
        .ok()
        .and_then(|rows| rows.first().cloned())
        .and_then(|row| row["count"].as_i64())
        .is_some_and(|count| count > 0)
}

fn one_line(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(240)
        .collect()
}

fn wait_text(data: &Value) -> String {
    let state = &data["state"];
    let value = state["input"]["question"]
        .as_str()
        .or_else(|| state["input"]["title"].as_str())
        .or_else(|| state["title"].as_str())
        .unwrap_or("OpenCode 正在等待你的操作");
    let value = one_line(value);
    if value.is_empty() {
        "OpenCode 正在等待你的操作".into()
    } else {
        value
    }
}

fn old_observation(db: &Connection, row: &Value) -> Option<OcObservation> {
    let id = text(&row["id"]);
    if id.is_empty() || !text(&row["parent_id"]).is_empty() {
        return None;
    }
    let role = text(&row["role"]);
    let completed = row["completed"].as_i64().unwrap_or(0);
    let error = text(&row["error"]);
    let finish = text(&row["finish"]);
    let mut status = if !error.is_empty() {
        if error.to_ascii_lowercase().contains("abort") {
            "aborted"
        } else {
            "error"
        }
    } else if role == "user" || (role == "assistant" && (completed == 0 || finish == "tool-calls"))
    {
        "running"
    } else {
        "done"
    };
    let mut wait_id = String::new();
    let mut wait_text_value = String::new();
    if status == "running" && role == "assistant" {
        let message_id = text(&row["last_message_id"]);
        if let Ok(parts) = query(
            db,
            &format!(
                "SELECT p.id AS id, p.data AS data FROM part p WHERE p.message_id = '{}' ORDER BY p.time_updated DESC LIMIT 8",
                message_id.replace('\'', "''")
            ),
        ) {
            for part in parts {
                let data = crate::parsed(&part["data"]);
                if text(&data["type"]) != "tool" {
                    continue;
                }
                let tool = text(&data["tool"]);
                let tool_state = text(&data["state"]["status"]);
                let lower = tool.to_ascii_lowercase();
                if !matches!(tool_state.as_str(), "completed" | "error")
                    && (crate::question_tool(&tool)
                        || lower == "question"
                        || lower.contains("permission")
                        || lower.contains("approval"))
                {
                    status = "wait";
                    wait_id = text(&part["id"]);
                    wait_text_value = wait_text(&data);
                    break;
                }
            }
        }
    }
    let user_id = text(&row["user_id"]);
    Some(OcObservation {
        id,
        title: one_line(&text(&row["title"])),
        cwd: text(&row["cwd"]),
        updated: row["updated"].as_i64().unwrap_or_else(now),
        status: status.into(),
        round: if user_id.is_empty() {
            format!("message:{}", text(&row["last_message_id"]))
        } else {
            format!("message:{user_id}")
        },
        wait_id,
        wait_text: wait_text_value,
        created: row["created"].as_i64().unwrap_or(0),
        host: None,
    })
}

fn v2_observation(row: &Value) -> Option<OcObservation> {
    let id = text(&row["id"]);
    if id.is_empty() || !text(&row["parent_id"]).is_empty() {
        return None;
    }
    let message_type = text(&row["message_type"]);
    let outcome = text(&row["outcome"]).to_ascii_lowercase();
    let error = text(&row["error"]);
    let (status, wait_id, wait_text_value) = match message_type.as_str() {
        "idle" => {
            let status = if !error.is_empty() || matches!(outcome.as_str(), "failed" | "error") {
                "error"
            } else if matches!(outcome.as_str(), "cancelled" | "canceled" | "aborted") {
                "aborted"
            } else {
                "done"
            };
            (status, String::new(), String::new())
        }
        "permission" | "approval" => (
            "wait",
            text(&row["last_message_id"]),
            "OpenCode 正在等待你的确认".into(),
        ),
        "assistant" => {
            let status = if !error.is_empty() {
                "error"
            } else {
                "running"
            };
            (status, String::new(), String::new())
        }
        "" => ("unknown", String::new(), String::new()),
        _ => ("running", String::new(), String::new()),
    };
    let user_id = text(&row["user_id"]);
    Some(OcObservation {
        id,
        title: one_line(&text(&row["title"])),
        cwd: text(&row["cwd"]),
        updated: row["updated"].as_i64().unwrap_or_else(now),
        status: status.into(),
        round: if user_id.is_empty() {
            format!("message:{}", text(&row["last_message_id"]))
        } else {
            format!("message:{user_id}")
        },
        wait_id,
        wait_text: wait_text_value,
        created: 0,
        host: None,
    })
}

struct OcObservation {
    id: String,
    title: String,
    cwd: String,
    created: i64,
    updated: i64,
    status: String,
    round: String,
    wait_id: String,
    wait_text: String,
    host: Option<Value>,
}

impl OcObservation {
    fn base(&self, ts: i64) -> Value {
        let value = json!({
            "source":"opencode",
            "sessionId":self.id,
            "cwd":self.cwd,
            "title":self.title,
            "roundId":self.round,
            "hostKind":"terminal",
            "ts":ts,
        });
        self.host
            .as_ref()
            .map(|host| crate::merge(value.clone(), host.clone()))
            .unwrap_or(value)
    }
}

fn observations(db: &Connection) -> Vec<OcObservation> {
    if table_has_rows(db, "session_v2") && table_has_rows(db, "session_message") {
        let sql = r#"
            SELECT s.id AS id, COALESCE(s.parent_id,'') AS parent_id,
                   COALESCE(s.title,'') AS title, s.directory AS cwd,
                   s.time_updated AS updated,
                   COALESCE((SELECT m.id FROM session_message m WHERE m.session_id=s.id ORDER BY m.seq DESC LIMIT 1),'') AS last_message_id,
                   COALESCE((SELECT m.type FROM session_message m WHERE m.session_id=s.id ORDER BY m.seq DESC LIMIT 1),'') AS message_type,
                   COALESCE((SELECT json_extract(m.data,'$.time.completed') FROM session_message m WHERE m.session_id=s.id ORDER BY m.seq DESC LIMIT 1),0) AS completed,
                   COALESCE((SELECT json_extract(m.data,'$.outcome') FROM session_message m WHERE m.session_id=s.id ORDER BY m.seq DESC LIMIT 1),'') AS outcome,
                   COALESCE((SELECT json_extract(m.data,'$.error.name') FROM session_message m WHERE m.session_id=s.id ORDER BY m.seq DESC LIMIT 1),'') AS error,
                   COALESCE((SELECT m.id FROM session_message m WHERE m.session_id=s.id AND m.type='user' ORDER BY m.seq DESC LIMIT 1),'') AS user_id
            FROM session_v2 s
            WHERE COALESCE(s.parent_id,'')='' AND s.time_archived IS NULL
            ORDER BY s.time_updated DESC LIMIT 200
        "#;
        return query(db, sql)
            .unwrap_or_default()
            .iter()
            .filter_map(v2_observation)
            .collect();
    }
    let sql = r#"
        SELECT s.id AS id, COALESCE(s.parent_id,'') AS parent_id,
               COALESCE(s.title,'') AS title, s.directory AS cwd,
               s.time_created AS created, s.time_updated AS updated,
               COALESCE((SELECT m.id FROM message m WHERE m.session_id=s.id ORDER BY m.time_created DESC,m.id DESC LIMIT 1),'') AS last_message_id,
               COALESCE((SELECT json_extract(m.data,'$.role') FROM message m WHERE m.session_id=s.id ORDER BY m.time_created DESC,m.id DESC LIMIT 1),'') AS role,
               COALESCE((SELECT json_extract(m.data,'$.time.completed') FROM message m WHERE m.session_id=s.id ORDER BY m.time_created DESC,m.id DESC LIMIT 1),0) AS completed,
               COALESCE((SELECT json_extract(m.data,'$.finish') FROM message m WHERE m.session_id=s.id ORDER BY m.time_created DESC,m.id DESC LIMIT 1),'') AS finish,
               COALESCE((SELECT json_extract(m.data,'$.error.name') FROM message m WHERE m.session_id=s.id ORDER BY m.time_created DESC,m.id DESC LIMIT 1),'') AS error,
               COALESCE((SELECT m.id FROM message m WHERE m.session_id=s.id AND json_extract(m.data,'$.role')='user' ORDER BY m.time_created DESC,m.id DESC LIMIT 1),'') AS user_id
        FROM session s
        WHERE COALESCE(s.parent_id,'')='' AND s.time_archived IS NULL
        ORDER BY s.time_updated DESC LIMIT 200
    "#;
    query(db, sql)
        .unwrap_or_default()
        .iter()
        .filter_map(|row| old_observation(db, row))
        .collect()
}

impl OpenCodeWatcher {
    fn is_active(status: &str) -> bool {
        matches!(status, "running" | "wait")
    }

    fn emit_state(
        events: &mut Vec<Value>,
        observation: &OcObservation,
        previous: Option<&OcState>,
    ) {
        let ts = observation.updated.max(now() - crate::hub::STALE);
        let base = observation.base(ts);
        let previous_active = previous.is_some_and(|state| state.active);
        let new_round = previous.is_none_or(|state| state.round != observation.round);
        let title_changed = previous.is_none_or(|state| state.title != observation.title);
        let active = Self::is_active(&observation.status);
        if active && (new_round || !previous_active) {
            events.push(crate::merge(base.clone(), json!({"type":"start"})));
        }
        if active && !observation.title.is_empty() && (new_round || title_changed) {
            events.push(crate::merge(
                base.clone(),
                json!({"type":"meta","title":observation.title}),
            ));
        }
        if !(active && (new_round || !previous_active))
            && previous_active
            && previous
                .is_some_and(|state| !state.wait_id.is_empty() && observation.status != "wait")
        {
            if let Some(previous) = previous {
                events.push(crate::merge(
                    base.clone(),
                    json!({"type":"resolve","callId":previous.wait_id}),
                ));
            }
        }
        if observation.status == "wait" && !observation.wait_id.is_empty() {
            events.push(crate::merge(
                base.clone(),
                json!({
                    "type":"wait",
                    "callId":observation.wait_id,
                    "tool":"question",
                    "text":observation.wait_text,
                }),
            ));
        } else if active && !previous_active {
            events.push(crate::merge(base.clone(), json!({"type":"activity"})));
        } else if active && previous.is_some_and(|state| state.updated != observation.updated) {
            events.push(crate::merge(base.clone(), json!({"type":"activity"})));
        }
        if previous_active
            && !active
            && previous.is_some_and(|state| state.round == observation.round)
        {
            let status = match observation.status.as_str() {
                "error" => "error",
                "aborted" => "aborted",
                _ => "done",
            };
            events.push(crate::merge(base, json!({"type":"end","status":status})));
        }
    }

    pub fn poll(&mut self, root: &Path, hub: &mut Hub) -> Result<String, String> {
        let db_path: PathBuf = if root.is_file() {
            root.to_path_buf()
        } else {
            root.join("opencode.db")
        };
        if !db_path.is_file() {
            return Err("未找到 OpenCode 会话数据库".into());
        }
        let wal = PathBuf::from(format!("{}-wal", db_path.to_string_lossy()));
        let fingerprint = {
            let (len, modified) = file_fingerprint(&db_path);
            let (wal_len, wal_modified) = file_fingerprint(&wal);
            (len, modified, wal_len, wal_modified)
        };
        if fingerprint == self.fingerprint && !self.sessions.is_empty() {
            return Ok("已连接 OpenCode 本地会话库（只读）".into());
        }
        let db = open_database(&[db_path])?;
        let mut current = observations(&db);
        let mut events = Vec::new();
        let current_ms = now();
        for observation in &mut current {
            let probe_at = self
                .sessions
                .get(&observation.id)
                .map(|state| state.host_probe)
                .unwrap_or(0);
            let mut host = self
                .sessions
                .get(&observation.id)
                .and_then(|state| state.host.clone());
            let mut host_probe = probe_at;
            if Self::is_active(&observation.status)
                && !observation.cwd.is_empty()
                && (host.is_none() || current_ms - probe_at >= 10_000)
            {
                host_probe = current_ms;
                if let Some(captured) = crate::cli_host::capture(
                    "opencode",
                    &observation.cwd,
                    &observation.id,
                    observation.created,
                ) {
                    host = Some(captured);
                }
            }
            observation.host = host.clone();
            let previous = self.sessions.get(&observation.id).cloned();
            if previous.is_none() {
                if Self::is_active(&observation.status)
                    && observation.updated >= now() - crate::hub::STALE
                {
                    Self::emit_state(&mut events, observation, None);
                }
            } else {
                let previous = previous.as_ref();
                if previous.is_some_and(|state| state.title != observation.title)
                    || previous.is_some_and(|state| state.status != observation.status)
                    || previous.is_some_and(|state| state.round != observation.round)
                    || previous.is_some_and(|state| state.updated != observation.updated)
                {
                    Self::emit_state(&mut events, observation, previous);
                }
            }
            self.sessions.insert(
                observation.id.clone(),
                OcState {
                    status: observation.status.clone(),
                    round: observation.round.clone(),
                    title: observation.title.clone(),
                    updated: observation.updated,
                    active: Self::is_active(&observation.status),
                    wait_id: observation.wait_id.clone(),
                    host,
                    host_probe,
                },
            );
        }
        let present: std::collections::HashSet<&str> = current
            .iter()
            .map(|observation| observation.id.as_str())
            .collect();
        self.sessions.retain(|id, _| present.contains(id.as_str()));
        self.fingerprint = fingerprint;
        if !events.is_empty() {
            self.observed_events += events.len() as u64;
            for event in events {
                hub.ingest(event);
            }
        }
        Ok("已连接 OpenCode 本地会话库（只读）".into())
    }

    pub fn events(&self) -> u64 {
        self.observed_events
    }
}

impl crate::adapters::Collector {
    pub fn poll_opencode(&mut self) -> Result<(), String> {
        let root = self.paths("opencode")[0].clone();
        let before = self.opencode_watch.events();
        let detail = self.opencode_watch.poll(&root, &mut self.hub)?;
        if self.opencode_watch.events() > before {
            self.last_hook_at.insert("opencode".into(), now());
        }
        self.hub.health("opencode", "ok", &detail);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;

    #[test]
    fn opencode_database_tracks_running_and_completion() {
        let dir = std::env::temp_dir().join(format!(
            "agent-hub-opencode-{}-{}",
            std::process::id(),
            now()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.db");
        let db = Connection::open(&path).unwrap();
        let base = now() - 3_000;
        db.execute_batch(&format!(
            r#"
            CREATE TABLE session(id text PRIMARY KEY,parent_id text,title text,directory text,time_created integer,time_updated integer,time_archived integer);
            CREATE TABLE message(id text PRIMARY KEY,session_id text,time_created integer,time_updated integer,data text);
            CREATE TABLE part(id text PRIMARY KEY,message_id text,session_id text,time_created integer,time_updated integer,data text);
            INSERT INTO session VALUES('ses_one',NULL,'修复登录','/work',{base},{base1},NULL);
            INSERT INTO message VALUES('u1','ses_one',{base},{base1},'{{"role":"user"}}');
            "#,
            base1 = base + 1_000,
        ))
        .unwrap();
        drop(db);
        let mut watcher = OpenCodeWatcher::default();
        let mut hub = Hub::new();
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(hub.sessions["opencode:ses_one"]["status"], "running");
        let db = Connection::open(&path).unwrap();
        let tool_done = base + 2_000;
        db.execute(
            "INSERT INTO message VALUES('a1','ses_one',?1,?1,?2)",
            rusqlite::params![
                tool_done,
                json!({"role":"assistant","time":{"completed":tool_done},"finish":"tool-calls"})
                    .to_string()
            ],
        )
        .unwrap();
        db.execute(
            "UPDATE session SET time_updated=?1 WHERE id='ses_one'",
            [tool_done],
        )
        .unwrap();
        drop(db);
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(
            hub.sessions["opencode:ses_one"]["status"], "running",
            "a tool-call turn is still running until the continuation arrives"
        );
        let db = Connection::open(&path).unwrap();
        let done_at = base + 3_000;
        db.execute(
            "INSERT INTO message VALUES('a2','ses_one',?1,?1,?2)",
            rusqlite::params![
                done_at,
                json!({"role":"assistant","time":{"completed":done_at},"finish":"stop"})
                    .to_string()
            ],
        )
        .unwrap();
        db.execute(
            "UPDATE session SET time_updated=?1 WHERE id='ses_one'",
            [done_at],
        )
        .unwrap();
        drop(db);
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(hub.sessions["opencode:ses_one"]["status"], "done");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
