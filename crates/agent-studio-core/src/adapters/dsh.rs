//! DeepSeek Harness local adapter.
//!
//! The primary source is DSH's own read-only session projection cache. When
//! the optional Perch DSH plugin is enabled, its append-only event spool
//! adds exact approval/question signals without changing DSH's runtime.
use crate::{hub::Hub, now, text};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const SPOOL_MAX_BYTES: u64 = 1024 * 1024;

#[derive(Default)]
struct FileState {
    fingerprint: (u64, u128),
    open: bool,
    round: String,
    questions: HashSet<String>,
    title: String,
    cwd: String,
}

#[derive(Default)]
pub struct DshWatcher {
    files: HashMap<PathBuf, FileState>,
    spool_offset: u64,
    hook_count: u64,
}

fn row_value<'a>(rows: &'a Value, name: &str) -> &'a Value {
    &rows[name]["val"]
}

fn question_items(active: &Value) -> Vec<(String, String)> {
    active
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let call = item["callId"].as_str()?.to_owned();
            let question = item["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|question| {
                    question["question"]
                        .as_str()
                        .or_else(|| question["header"].as_str())
                })
                .unwrap_or("等待你的回复")
                .chars()
                .take(500)
                .collect::<String>();
            Some((call, question))
        })
        .collect()
}

fn projection(path: &Path, bytes: &[u8]) -> Result<Option<Value>, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| "DSH 会话投影不是有效 JSON".to_string())?;
    if value["version"].as_i64().unwrap_or(0) != 1 {
        return Ok(None);
    }
    let record = &value["record"];
    let rows = &record["rows"];
    let id = path
        .file_stem()
        .and_then(|item| item.to_str())
        .map(|name| name.strip_prefix("session-").unwrap_or(name).to_owned())
        .filter(|item| !item.is_empty())
        .ok_or("DSH 会话文件名无效")?;
    let created = record["identity"]["createdAt"].as_i64().unwrap_or_else(now);
    let modified = std::fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_else(now);
    let boundary = row_value(rows, "turnBoundary");
    let stats = row_value(rows, "sessionStats");
    let open = !boundary["openTurnStartSeq"].is_null();
    let turn = boundary["lastTurn"]
        .as_i64()
        .or_else(|| stats["lastTurn"].as_i64())
        .unwrap_or(0);
    let title = row_value(rows, "title")
        .as_str()
        .unwrap_or("")
        .trim()
        .to_owned();
    let cwd = record["identity"]["cwd"].as_str().unwrap_or("").to_owned();
    let active = &row_value(rows, "userQuestions")["questions"]["active"];
    let questions = question_items(active);
    let last_prompt = row_value(rows, "sessionListMetadata")["lastPromptAt"]
        .as_i64()
        .filter(|time| *time > 0)
        .unwrap_or(modified);
    Ok(Some(json!({
        "sessionId": id,
        "title": title,
        "cwd": cwd,
        "open": open,
        "turn": turn,
        "createdAt": created,
        "ts": last_prompt,
        "flowTs": modified,
        "questions": questions,
    })))
}

impl DshWatcher {
    fn session_round(id: &str, turn: i64) -> String {
        if turn > 0 {
            format!("turn:{turn}")
        } else {
            format!("observed:{id}")
        }
    }

    fn ingest_projection(&mut self, hub: &mut Hub, path: &Path, raw: &Value) {
        let sid = text(&raw["sessionId"]);
        if sid.is_empty() {
            return;
        }
        let open = raw["open"] == true;
        let round = Self::session_round(&sid, raw["turn"].as_i64().unwrap_or(0));
        let title = text(&raw["title"]);
        let cwd = text(&raw["cwd"]);
        let previous = self.files.get(path);
        let was_open = previous.is_some_and(|state| state.open);
        let previous_round = previous
            .map(|state| state.round.clone())
            .unwrap_or_default();
        let questions: Vec<(String, String)> = raw["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                Some((
                    item.get(0)?.as_str()?.to_owned(),
                    item.get(1)?.as_str()?.to_owned(),
                ))
            })
            .collect();
        let current_questions: HashSet<String> =
            questions.iter().map(|(call, _)| call.clone()).collect();
        let previous_questions = previous
            .map(|state| state.questions.clone())
            .unwrap_or_default();
        let id = format!("dsh:{sid}");
        let existing = hub.sessions.get(&id);

        // A newly observed open turn is a real active task even at first launch.
        // Historical closed turns are deliberately not imported.
        if open && (existing.is_none() || !was_open || previous_round != round) {
            hub.ingest(json!({
                "source":"dsh",
                "sessionId":sid,
                "cwd":cwd,
                "title":title,
                "roundId":round,
                "type":"start",
                "ts":raw["ts"],
            }));
        } else if existing.is_none() && !questions.is_empty() {
            // A continued timed question can outlive its turn.
            hub.ingest(json!({
                "source":"dsh",
                "sessionId":sid,
                "cwd":cwd,
                "title":title,
                "roundId":round,
                "type":"start",
                "ts":raw["ts"],
            }));
        }

        if open || !questions.is_empty() {
            hub.ingest(json!({
                "source":"dsh",
                "sessionId":sid,
                "cwd":cwd,
                "title":title,
                "roundId":round,
                "type":"meta",
                "ts":raw["flowTs"],
            }));
        }

        for (call, question) in &questions {
            if !previous_questions.contains(call) {
                hub.ingest(json!({
                    "source":"dsh",
                    "sessionId":sid,
                    "cwd":cwd,
                    "title":title,
                    "roundId":round,
                    "type":"wait",
                    "callId":call,
                    "tool":"ask_user_question",
                    "text":question,
                    "ts":raw["ts"],
                }));
            }
        }
        for call in previous_questions.difference(&current_questions) {
            hub.ingest(json!({
                "source":"dsh",
                "sessionId":sid,
                "roundId":round,
                "type":"resolve",
                "callId":call,
                "ts":raw["flowTs"],
            }));
        }

        if !open {
            let terminal = hub
                .sessions
                .get(&id)
                .is_some_and(|session| crate::hub::terminal(&text(&session["status"])));
            if was_open && !terminal {
                hub.ingest(json!({
                    "source":"dsh",
                    "sessionId":sid,
                    "roundId":round,
                    "type":"end",
                    "status":"done",
                    "ts":raw["flowTs"],
                }));
            } else if questions.is_empty() && !terminal {
                let became_idle = hub.sessions.get(&id).is_some_and(|session| {
                    session["status"] == "wait"
                        || session["status"] == "running"
                        || session["status"] == "unknown"
                });
                if became_idle && previous_questions.len() > current_questions.len() {
                    hub.ingest(json!({
                        "source":"dsh",
                        "sessionId":sid,
                        "roundId":round,
                        "type":"end",
                        "status":"done",
                        "ts":raw["flowTs"],
                    }));
                }
            }
        }

        self.files.insert(
            path.to_path_buf(),
            FileState {
                fingerprint: (0, 0),
                open,
                round,
                questions: current_questions,
                title,
                cwd,
            },
        );
    }

    fn read_spool(&mut self, home: &Path, hub: &mut Hub) {
        let path = home.join(".agent-hub/dsh-events.jsonl");
        let Ok(meta) = std::fs::metadata(&path) else {
            return;
        };
        if meta.len() < self.spool_offset {
            self.spool_offset = 0;
        }
        if meta.len() - self.spool_offset > SPOOL_MAX_BYTES {
            self.spool_offset = meta.len();
            return;
        }
        let Ok(mut file) = File::open(&path) else {
            return;
        };
        if file.seek(SeekFrom::Start(self.spool_offset)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return;
        }
        let complete = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        self.spool_offset += complete as u64;
        for line in bytes[..complete].split(|byte| *byte == b'\n') {
            if line.is_empty() {
                continue;
            }
            let Ok(mut event) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if event["source"] != "dsh" || text(&event["sessionId"]).is_empty() {
                continue;
            }
            let host = crate::session_host::hook_metadata("dsh", &event, None);
            if let (Some(target), Some(fields)) = (event.as_object_mut(), host.as_object()) {
                target.remove("host");
                target.extend(fields.clone());
            }
            hub.ingest(event);
            self.hook_count += 1;
        }
    }

    pub fn poll(&mut self, home: &Path, dsh_home: &Path, hub: &mut Hub) -> Result<String, String> {
        self.read_spool(home, hub);
        let dir = dsh_home.join("storages/session_projcache/sessions");
        let entries = std::fs::read_dir(&dir).map_err(|_| "未找到 DSH 会话投影目录".to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|item| item.to_str()) != Some("json") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let fingerprint = (
                meta.len(),
                meta.modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_nanos())
                    .unwrap_or(0),
            );
            if self
                .files
                .get(&path)
                .is_some_and(|state| state.fingerprint == fingerprint)
            {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(Some(raw)) = projection(&path, &bytes) else {
                continue;
            };
            let previous = self.files.get(&path).cloned();
            self.ingest_projection(hub, &path, &raw);
            if let Some(state) = self.files.get_mut(&path) {
                state.fingerprint = fingerprint;
                if let Some(previous) = previous {
                    if state.title.is_empty() {
                        state.title = previous.title;
                    }
                    if state.cwd.is_empty() {
                        state.cwd = previous.cwd;
                    }
                }
            }
        }
        Ok(if self.hook_count > 0 {
            "已连接 DSH 会话投影与 Perch 插件".into()
        } else {
            "已连接 DSH 会话投影（只读）；安装可选插件可精确识别审批".into()
        })
    }

    pub fn hooks(&self) -> u64 {
        self.hook_count
    }
}

impl crate::adapters::Collector {
    pub fn poll_dsh(&mut self) -> Result<(), String> {
        let dsh_home = self.paths("dsh")[0].clone();
        let detail = self.dsh_watch.poll(&self.home, &dsh_home, &mut self.hub)?;
        // A completed DSH turn can briefly remain open in the projection after
        // its turn/end event. Suppress that same round until it closes, but let
        // a later turn in the same conversation reappear immediately.
        let repeated: Vec<(String, String)> = self
            .hub
            .sessions
            .iter()
            .filter(|(id, session)| {
                self.closed_monitor_sessions.contains(*id) && session["source"] == "dsh"
            })
            .map(|(id, session)| (id.clone(), text(&session["roundId"])))
            .collect();
        for (id, round) in repeated {
            if self
                .closed_monitor_rounds
                .get(&id)
                .is_some_and(|closed| closed == &round)
            {
                self.hub.sessions.remove(&id);
                self.hub
                    .events
                    .retain(|event| event["sessionId"] != id || event["roundId"] != round);
            } else {
                self.closed_monitor_sessions.remove(&id);
                self.closed_monitor_rounds.remove(&id);
            }
        }
        self.hub.health("dsh", "ok", &detail);
        Ok(())
    }
}

impl Clone for FileState {
    fn clone(&self) -> Self {
        Self {
            fingerprint: self.fingerprint,
            open: self.open,
            round: self.round.clone(),
            questions: self.questions.clone(),
            title: self.title.clone(),
            cwd: self.cwd.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_marks_open_turn_and_active_question() {
        let dir =
            std::env::temp_dir().join(format!("agent-hub-dsh-{}-{}", std::process::id(), now()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session-demo.json");
        let raw = json!({
            "version":1,
            "record":{
                "identity":{"createdAt":1000,"cwd":"/tmp/project"},
                "rows":{
                    "title":{"val":"修复登录"},
                    "turnBoundary":{"val":{"openTurnStartSeq":10,"lastTurn":2}},
                    "sessionStats":{"val":{"lastTurn":2}},
                    "userQuestions":{"val":{"questions":{"active":[{"callId":"q1","questions":[{"question":"继续吗？"}]}]}}},
                    "sessionListMetadata":{"val":{"lastPromptAt":2000}}
                }
            }
        });
        std::fs::write(&path, raw.to_string()).unwrap();
        let parsed = projection(&path, raw.to_string().as_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(parsed["sessionId"], "demo");
        assert_eq!(parsed["open"], true);
        assert_eq!(parsed["questions"][0][0], "q1");
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn watcher_turns_a_real_projection_transition_into_done_once() {
        let root = std::env::temp_dir().join(format!(
            "agent-hub-dsh-watch-{}-{}",
            std::process::id(),
            now()
        ));
        let sessions = root.join("dsh/storages/session_projcache/sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let path = sessions.join("session-watch-demo.json");
        let write = |open: bool| {
            let raw = json!({
                "version":1,
                "record":{
                    "identity":{"createdAt":1000,"cwd":"/tmp/project"},
                    "rows":{
                        "title":{"val":"真实投影任务"},
                        "turnBoundary":{"val":{"openTurnStartSeq":if open {Some(10)} else {None},"lastTurn":3}},
                        "sessionStats":{"val":{"lastTurn":3}},
                        "userQuestions":{"val":{"questions":{"active":[]}}},
                        "sessionListMetadata":{"val":{"lastPromptAt":2000}}
                    }
                }
            });
            std::fs::write(&path, raw.to_string()).unwrap()
        };
        write(true);
        let mut watcher = DshWatcher::default();
        let mut hub = Hub::new();
        watcher.poll(&root, &root.join("dsh"), &mut hub).unwrap();
        assert_eq!(hub.sessions["dsh:watch-demo"]["status"], "running");
        write(false);
        watcher.poll(&root, &root.join("dsh"), &mut hub).unwrap();
        assert_eq!(hub.sessions["dsh:watch-demo"]["status"], "done");
        let events = hub.events.len();
        watcher.poll(&root, &root.join("dsh"), &mut hub).unwrap();
        assert_eq!(
            hub.events.len(),
            events,
            "unchanged projection is not replayed"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
