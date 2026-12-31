//! Claude Code read-only transcript observer.
//!
//! Claude Code keeps each CLI session under
//! `~/.claude/projects/<project>/<session>.jsonl`. The watcher tails only
//! changed files and maps prompt/assistant/tool-result records into Hub events.
//! No Claude Code configuration or transcript is written.
use crate::{hub::Hub, now, question, question_tool, text};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const INITIAL_TAIL_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Default)]
struct ClaudeFileState {
    offset: u64,
    fingerprint: (u64, u128),
    session_id: String,
    created: i64,
    cwd: String,
    title: String,
    round: String,
    status: String,
    active: bool,
    pending_id: String,
    pending_text: String,
    last_ts: i64,
    host: Option<Value>,
    host_probe: i64,
}

#[derive(Default)]
pub struct ClaudeWatcher {
    files: HashMap<PathBuf, ClaudeFileState>,
    observed_events: u64,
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

fn filename_id(path: &Path) -> String {
    path.file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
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

fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_else(now)
}

/// Claude Code creates its transcript when the CLI starts; the birth time
/// still identifies the owning process when only the file tail was read.
fn created_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.created().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn session_files(root: &Path) -> Vec<PathBuf> {
    let projects = if root.file_name().and_then(|name| name.to_str()) == Some("projects") {
        root.to_path_buf()
    } else {
        root.join("projects")
    };
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |path: PathBuf| {
        if path.is_file()
            && path.extension().and_then(|ext| ext.to_str()) == Some("jsonl")
            && seen.insert(path.clone())
        {
            files.push(path);
        }
    };
    if let Ok(entries) = std::fs::read_dir(&projects) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                add(path);
                continue;
            }
            let Ok(children) = std::fs::read_dir(&path) else {
                continue;
            };
            for child in children.flatten() {
                let candidate = child.path();
                if candidate.is_file() {
                    add(candidate);
                }
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                add(path);
            }
        }
    }
    files
}

fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|part| text(&part["type"]) == "text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn tool_result_ids(content: &Value) -> Vec<String> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| text(&part["type"]) == "tool_result")
        .map(|part| text(&part["tool_use_id"]))
        .filter(|id| !id.is_empty())
        .collect()
}

fn internal_prompt(value: &str) -> bool {
    let value = value.trim_start();
    value.starts_with("<command-name>")
        || value.starts_with("<local-command")
        || value.starts_with("<task-notification>")
        || value.starts_with("<system-reminder>")
        || value.starts_with("Base directory for this skill:")
        || value.starts_with("(Re-invocation of ")
}

fn prompt_title(value: &str) -> String {
    let value = one_line(value);
    if internal_prompt(&value) {
        String::new()
    } else {
        value
    }
}

fn push_event(events: &mut Vec<Value>, historical: bool, event: Value) {
    if !historical {
        events.push(event);
    }
}

impl ClaudeFileState {
    fn base(&self, ts: i64) -> Value {
        let value = json!({
            "source":"claude-code",
            "sessionId":self.session_id,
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

    fn ensure_host(&mut self) {
        if !self.active || self.cwd.is_empty() {
            return;
        }
        let current = now();
        if self.host.is_some() && current - self.host_probe < 10_000 {
            return;
        }
        self.host_probe = current;
        if let Some(host) =
            crate::cli_host::capture("claude-code", &self.cwd, &self.session_id, self.created)
        {
            self.host = Some(host);
        }
    }

    fn ensure_round(&mut self, value: &Value, ts: i64) -> String {
        let prompt = text(&value["promptId"]);
        if !prompt.is_empty() {
            return prompt;
        }
        let uuid = text(&value["uuid"]);
        if !uuid.is_empty() {
            return uuid;
        }
        if !self.round.is_empty() {
            return self.round.clone();
        }
        format!("message:{ts}")
    }

    fn apply_line(&mut self, line: &Value, path: &Path, events: &mut Vec<Value>, historical: bool) {
        if line["isSidechain"] == true {
            return;
        }
        let ty = text(&line["type"]);
        let ts = crate::timestamp(&line["timestamp"], now());
        if self.created == 0 && line["timestamp"].is_string() {
            self.created = ts;
        }
        let session = line["sessionId"]
            .as_str()
            .or_else(|| line["session_id"].as_str())
            .unwrap_or("");
        if !session.is_empty() {
            self.session_id = session.to_owned();
        }
        if self.session_id.is_empty() {
            self.session_id = filename_id(path);
        }
        if let Some(cwd) = line["cwd"].as_str().filter(|value| !value.is_empty()) {
            self.cwd = cwd.to_owned();
        }
        match ty.as_str() {
            "ai-title" => {
                let title = one_line(&text(&line["aiTitle"]));
                if !title.is_empty() && self.title != title && self.active {
                    self.title = title;
                    let meta = crate::merge(self.base(ts), json!({"type":"meta","title":self.title}));
                    push_event(events, historical, meta);
                }
            }
            "user" => {
                let content = &line["message"]["content"];
                let tool_ids = tool_result_ids(content);
                if !tool_ids.is_empty() {
                    if self.round.is_empty() {
                        let prompt = text(&line["promptId"]);
                        if !prompt.is_empty() {
                            self.round = prompt;
                        }
                    }
                    for id in tool_ids {
                        if !self.pending_id.is_empty() && id == self.pending_id {
                            let resolve = crate::merge(
                                self.base(ts),
                                json!({"type":"resolve","callId":self.pending_id}),
                            );
                            push_event(events, historical, resolve);
                            self.pending_id.clear();
                            self.pending_text.clear();
                            self.status = "running".into();
                        }
                    }
                    if self.active {
                        let activity = crate::merge(self.base(ts), json!({"type":"activity"}));
                        push_event(events, historical, activity);
                    }
                    self.last_ts = self.last_ts.max(ts);
                    return;
                }
                if line["toolUseResult"].is_object() {
                    self.last_ts = self.last_ts.max(ts);
                    return;
                }
                let prompt = content_text(content);
                if prompt.trim().is_empty() {
                    return;
                }
                let round = self.ensure_round(line, ts);
                if round == self.round && !self.round.is_empty() {
                    self.last_ts = self.last_ts.max(ts);
                    return;
                }
                self.round = round;
                self.active = true;
                self.status = "running".into();
                self.pending_id.clear();
                self.pending_text.clear();
                self.last_ts = ts;
                let title = prompt_title(&prompt);
                self.title = title;
                if !historical {
                    self.ensure_host();
                }
                let start = crate::merge(self.base(ts), json!({"type":"start"}));
                push_event(events, historical, start);
                if !self.title.is_empty() {
                    let meta = crate::merge(self.base(ts), json!({"type":"meta","title":self.title}));
                    push_event(events, historical, meta);
                }
            }
            "assistant" => {
                if self.round.is_empty() {
                    self.round = self.ensure_round(line, ts);
                }
                let message = &line["message"];
                let mut question_wait = false;
                let has_tool_use = message["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|part| text(&part["type"]) == "tool_use");
                let stop = text(&message["stop_reason"]).to_ascii_lowercase();
                if !self.active
                    && (has_tool_use || stop == "tool_use" || stop.is_empty())
                    && self.status != "done"
                    && self.status != "error"
                {
                    self.active = true;
                    self.status = "running".into();
                }
                if !historical {
                    self.ensure_host();
                }
                if let Some(parts) = message["content"].as_array() {
                    for (index, part) in parts.iter().enumerate() {
                        if text(&part["type"]) != "tool_use" {
                            continue;
                        }
                        let name = text(&part["name"]);
                        if name.is_empty() {
                            continue;
                        }
                        let call = text(&part["id"]);
                        let call = if call.is_empty() {
                            format!("claude:{}:{index}", text(&line["uuid"]))
                        } else {
                            call
                        };
                        if question_tool(&name)
                            || name.eq_ignore_ascii_case("AskUserQuestion")
                            || name.eq_ignore_ascii_case("ask_user_question")
                        {
                            question_wait = true;
                            self.status = "wait".into();
                            self.pending_id = call.clone();
                            let detail = question(&part["input"]);
                            self.pending_text = if detail.trim().is_empty() {
                                "Claude Code 正在等待你的回复".into()
                            } else {
                                detail
                            };
                            let wait = crate::merge(
                                self.base(ts),
                                json!({
                                    "type":"wait",
                                    "callId":call,
                                    "tool":name,
                                    "text":self.pending_text,
                                }),
                            );
                            push_event(events, historical, wait);
                        } else {
                            let step = crate::merge(
                                self.base(ts),
                                json!({"type":"step","eventId":call,"label":name}),
                            );
                            push_event(events, historical, step);
                        }
                    }
                }
                self.last_ts = self.last_ts.max(ts);
                if self.active && !question_wait && matches!(stop.as_str(), "end_turn" | "stop_sequence") {
                    self.active = false;
                    self.status = "done".into();
                    self.pending_id.clear();
                    self.pending_text.clear();
                    let end = crate::merge(self.base(ts), json!({"type":"end","status":"done"}));
                    push_event(events, historical, end);
                } else if self.active && matches!(stop.as_str(), "refusal" | "error") {
                    self.active = false;
                    self.status = "error".into();
                    self.pending_id.clear();
                    self.pending_text.clear();
                    let end = crate::merge(self.base(ts), json!({"type":"end","status":"error"}));
                    push_event(events, historical, end);
                } else if self.active && !question_wait {
                    if self.status != "wait" {
                        self.status = "running".into();
                    }
                    let activity = crate::merge(self.base(ts), json!({"type":"activity"}));
                    push_event(events, historical, activity);
                }
            }
            _ => {}
        }
    }

    fn import_active(&self, events: &mut Vec<Value>) {
        if !self.active || self.round.is_empty() {
            return;
        }
        let ts = self.last_ts.max(now() - crate::hub::STALE);
        events.push(crate::merge(self.base(ts), json!({"type":"start"})));
        if !self.title.is_empty() {
            events.push(crate::merge(
                self.base(ts),
                json!({"type":"meta","title":self.title}),
            ));
        }
        if self.status == "wait" && !self.pending_id.is_empty() {
            events.push(crate::merge(
                self.base(ts),
                json!({
                    "type":"wait",
                    "callId":self.pending_id,
                    "tool":"AskUserQuestion",
                    "text":self.pending_text,
                }),
            ));
        }
    }
}

impl ClaudeWatcher {
    fn parse_new(
        state: &mut ClaudeFileState,
        path: &Path,
        bytes: &[u8],
        events: &mut Vec<Value>,
        historical: bool,
    ) -> usize {
        let Some(end) = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map(|index| index + 1)
        else {
            return 0;
        };
        for line in bytes[..end].split(|byte| *byte == b'\n') {
            if line.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_slice::<Value>(line) {
                state.apply_line(&value, path, events, historical);
            }
        }
        end
    }

    fn read_initial(path: &Path, length: u64) -> (u64, Vec<u8>) {
        let start = if length > INITIAL_TAIL_BYTES {
            length - INITIAL_TAIL_BYTES
        } else {
            0
        };
        let Ok(mut file) = File::open(path) else {
            return (0, Vec::new());
        };
        if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
            return (0, Vec::new());
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return (0, Vec::new());
        }
        let mut offset = start;
        if start > 0 {
            let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') else {
                return (length, Vec::new());
            };
            offset += newline as u64 + 1;
            bytes.drain(..=newline);
        }
        (offset, bytes)
    }

    pub fn poll(&mut self, root: &Path, hub: &mut Hub) -> Result<String, String> {
        if !root.is_dir() {
            return Err("未找到 Claude Code 配置目录".into());
        }
        let files = session_files(root);
        let present: HashSet<PathBuf> = files.iter().cloned().collect();
        let mut events = Vec::new();
        for path in files {
            let fingerprint = file_fingerprint(&path);
            if self
                .files
                .get(&path)
                .is_some_and(|state| state.fingerprint == fingerprint)
            {
                continue;
            }
            if !self.files.contains_key(&path) {
                let (offset, bytes) = Self::read_initial(&path, fingerprint.0);
                let mut state = ClaudeFileState {
                    offset,
                    fingerprint,
                    created: created_ms(&path),
                    ..Default::default()
                };
                let consumed = Self::parse_new(&mut state, &path, &bytes, &mut events, true);
                state.offset = offset + consumed as u64;
                if state.last_ts == 0 {
                    state.last_ts = modified_ms(&path);
                }
                if state.active && state.last_ts >= now() - crate::hub::STALE {
                    state.ensure_host();
                    state.import_active(&mut events);
                }
                self.files.insert(path, state);
                continue;
            }
            let state = self.files.get_mut(&path).unwrap();
            if fingerprint.0 < state.offset {
                *state = ClaudeFileState {
                    fingerprint,
                    ..Default::default()
                };
            }
            let Ok(mut file) = File::open(&path) else {
                continue;
            };
            if file.seek(SeekFrom::Start(state.offset)).is_err() {
                continue;
            }
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_err() {
                continue;
            }
            let consumed = Self::parse_new(state, &path, &bytes, &mut events, false);
            state.offset += consumed as u64;
            state.fingerprint = fingerprint;
        }
        self.files.retain(|path, _| present.contains(path));
        if !events.is_empty() {
            self.observed_events += events.len() as u64;
            for event in events {
                hub.ingest(event);
            }
        }
        Ok("已连接 Claude Code 会话日志（只读）".into())
    }

    pub fn events(&self) -> u64 {
        self.observed_events
    }
}

impl crate::adapters::Collector {
    pub fn poll_claude(&mut self) -> Result<(), String> {
        let root = self.paths("claude-code")[0].clone();
        let before = self.claude_watch.events();
        let detail = self.claude_watch.poll(&root, &mut self.hub)?;
        if self.claude_watch.events() > before {
            self.last_hook_at.insert("claude-code".into(), now());
        }
        self.hub.health("claude-code", "ok", &detail);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn line(value: Value) -> String {
        format!("{value}\n")
    }

    #[test]
    fn claude_transcript_tracks_prompt_tools_wait_and_completion() {
        let dir = std::env::temp_dir().join(format!(
            "agent-hub-claude-{}-{}",
            std::process::id(),
            now()
        ));
        let project = dir.join("projects/project-a");
        std::fs::create_dir_all(&project).unwrap();
        let path = project.join("session-one.jsonl");
        let base = now() - 3_000;
        let session = "session-one";
        std::fs::write(
            &path,
            [
                line(json!({"type":"user","sessionId":session,"cwd":"/work","uuid":"u1","promptId":"round-1","timestamp":base,"message":{"role":"user","content":[{"type":"text","text":"修复登录"}]}})),
                line(json!({"type":"assistant","sessionId":session,"cwd":"/work","uuid":"a1","timestamp":base+1000,"message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","id":"call-1","name":"Read","input":{"file_path":"a.ts"}}]}})),
                line(json!({"type":"user","sessionId":session,"cwd":"/work","uuid":"u2","promptId":"round-1","timestamp":base+1500,"toolUseResult":{"success":true},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"call-1","content":"ok"}]}})),
            ]
            .concat(),
        )
        .unwrap();
        let mut watcher = ClaudeWatcher::default();
        let mut hub = Hub::new();
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(hub.sessions["claude-code:session-one"]["status"], "running");
        assert_eq!(hub.sessions["claude-code:session-one"]["title"], "修复登录");
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(
            line(json!({"type":"assistant","sessionId":session,"cwd":"/work","uuid":"a2","timestamp":base+2000,"message":{"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"完成"}]}}))
                .as_bytes(),
        )
        .unwrap();
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(hub.sessions["claude-code:session-one"]["status"], "done");
    }

    #[test]
    fn claude_ask_user_question_waits_and_resolves_on_tool_result() {
        let dir = std::env::temp_dir().join(format!(
            "agent-hub-claude-wait-{}-{}",
            std::process::id(),
            now()
        ));
        let project = dir.join("projects/project-a");
        std::fs::create_dir_all(&project).unwrap();
        let path = project.join("session-two.jsonl");
        let base = now() - 3_000;
        let session = "session-two";
        std::fs::write(
            &path,
            [
                line(json!({"type":"user","sessionId":session,"cwd":"/work","uuid":"u1","promptId":"round-2","timestamp":base,"message":{"role":"user","content":[{"type":"text","text":"选择方案"}]}})),
                line(json!({"type":"assistant","sessionId":session,"cwd":"/work","uuid":"a1","timestamp":base+1000,"message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","id":"q1","name":"AskUserQuestion","input":{"questions":[{"question":"选哪个方案？"}]}}]}})),
            ]
            .concat(),
        )
        .unwrap();
        let mut watcher = ClaudeWatcher::default();
        let mut hub = Hub::new();
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(hub.sessions["claude-code:session-two"]["status"], "wait");
        assert_eq!(
            hub.sessions["claude-code:session-two"]["pending"][0]["id"],
            "q1"
        );
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(
            line(json!({"type":"user","sessionId":session,"cwd":"/work","uuid":"u2","promptId":"round-2","timestamp":base+1500,"toolUseResult":{"answers":{}},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"q1","content":"方案 A"}]}}))
                .as_bytes(),
        )
        .unwrap();
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(
            hub.sessions["claude-code:session-two"]["status"],
            "running"
        );
        assert!(hub.sessions["claude-code:session-two"]["pending"]
            .as_array()
            .unwrap()
            .is_empty());
    }
}
