//! Pi local session observer.
//!
//! Pi writes one append-only JSONL file per session under
//! `~/.pi/agent/sessions/<encoded-cwd>/`. The watcher tails only changed files
//! and maps Pi's message/stopReason lifecycle into the existing Hub events.
use crate::{content, hub::Hub, now, text};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Default)]
struct PiFileState {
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
pub struct PiWatcher {
    files: HashMap<PathBuf, PiFileState>,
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
        .and_then(|name| name.rsplit_once('_').map(|(_, id)| id))
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

fn push_event(events: &mut Vec<Value>, historical: bool, event: Value) {
    if !historical {
        events.push(event);
    }
}

impl PiFileState {
    fn base(&self, ts: i64) -> Value {
        let value = json!({
            "source":"pi",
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
            crate::cli_host::capture("pi", &self.cwd, &self.session_id, self.created)
        {
            self.host = Some(host);
        }
    }

    fn apply_line(&mut self, line: &Value, events: &mut Vec<Value>, historical: bool) {
        let ty = text(&line["type"]);
        let ts = crate::timestamp(&line["timestamp"], now());
        match ty.as_str() {
            "session" => {
                self.session_id = text(&line["id"]);
                self.cwd = text(&line["cwd"]);
                if self.created == 0 && line["timestamp"].is_string() {
                    self.created = ts;
                }
                if self.title.is_empty() {
                    self.title = one_line(&text(&line["title"]));
                }
            }
            "session_info" => {
                let title = one_line(&text(&line["name"]));
                if !title.is_empty() {
                    self.title = title;
                    let ts = crate::timestamp(&line["timestamp"], now());
                    let meta =
                        crate::merge(self.base(ts), json!({"type":"meta","title":self.title}));
                    push_event(events, historical, meta);
                }
            }
            "title_change" => {
                let title = one_line(&text(&line["title"]));
                if !title.is_empty() {
                    self.title = title;
                    let ts = crate::timestamp(&line["timestamp"], now());
                    let meta =
                        crate::merge(self.base(ts), json!({"type":"meta","title":self.title}));
                    push_event(events, historical, meta);
                }
            }
            "message" => {
                let message = &line["message"];
                let role = text(&message["role"]);
                let message_id = text(&line["id"]);
                match role.as_str() {
                    "user" => {
                        let prompt = one_line(&content(&message["content"]));
                        let next_round = if message_id.is_empty() {
                            format!("message:{ts}")
                        } else {
                            format!("message:{message_id}")
                        };
                        let changed_round = next_round != self.round || !self.active;
                        self.round = next_round;
                        self.active = true;
                        self.status = "running".into();
                        self.pending_id.clear();
                        self.pending_text.clear();
                        if self.title.is_empty() && !prompt.is_empty() {
                            self.title = prompt;
                        }
                        self.last_ts = ts;
                        if !historical {
                            self.ensure_host();
                        }
                        if changed_round {
                            let start = crate::merge(self.base(ts), json!({"type":"start"}));
                            push_event(events, historical, start);
                        }
                        if !self.title.is_empty() {
                            let meta = crate::merge(
                                self.base(ts),
                                json!({"type":"meta","title":self.title}),
                            );
                            push_event(events, historical, meta);
                        }
                    }
                    "assistant" => {
                        self.active = true;
                        self.status = "running".into();
                        self.last_ts = ts;
                        if !historical {
                            self.ensure_host();
                        }
                        let mut question = false;
                        for (index, part) in message["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .enumerate()
                        {
                            if text(&part["type"]) != "toolCall" {
                                continue;
                            }
                            let name = text(&part["name"]);
                            let call = text(&part["id"]);
                            let call = if call.is_empty() {
                                format!("pi:{message_id}:{index}")
                            } else {
                                call
                            };
                            let lower = name.to_ascii_lowercase();
                            if crate::question_tool(&name)
                                || lower.contains("ask_user")
                                || lower == "question"
                            {
                                question = true;
                                self.status = "wait".into();
                                self.pending_id = call.clone();
                                self.pending_text = one_line(&text(&part["arguments"]));
                                if self.pending_text.is_empty() {
                                    self.pending_text = "Pi 正在等待你的回复".into();
                                }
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
                        let stop = text(&message["stopReason"]).to_ascii_lowercase();
                        let failed = !text(&message["errorMessage"]).is_empty()
                            || matches!(stop.as_str(), "error" | "length");
                        let terminal = if failed {
                            Some("error")
                        } else if stop == "aborted" || stop == "cancelled" {
                            Some("aborted")
                        } else if stop == "stop" {
                            Some("done")
                        } else {
                            None
                        };
                        if let Some(status) = terminal {
                            self.active = false;
                            self.status = status.into();
                            let end =
                                crate::merge(self.base(ts), json!({"type":"end","status":status}));
                            push_event(events, historical, end);
                        } else if !question {
                            let activity = crate::merge(self.base(ts), json!({"type":"activity"}));
                            push_event(events, historical, activity);
                        }
                    }
                    "toolResult" => {
                        self.last_ts = ts;
                        let call = text(&message["toolCallId"]).trim().to_owned();
                        if !self.pending_id.is_empty()
                            && (call.is_empty() || call == self.pending_id)
                        {
                            let resolve = crate::merge(
                                self.base(ts),
                                json!({"type":"resolve","callId":self.pending_id}),
                            );
                            push_event(events, historical, resolve);
                            self.pending_id.clear();
                            self.pending_text.clear();
                            self.status = "running".into();
                        }
                        let activity = crate::merge(self.base(ts), json!({"type":"activity"}));
                        push_event(events, historical, activity);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn import_active(&self, events: &mut Vec<Value>) {
        if !self.active || self.session_id.is_empty() || self.round.is_empty() {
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
                    "tool":"question",
                    "text":self.pending_text,
                }),
            ));
        }
    }
}

fn session_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let sessions = if root.file_name().and_then(|name| name.to_str()) == Some("sessions") {
        root.to_path_buf()
    } else {
        root.join("sessions")
    };
    if let Ok(entries) = std::fs::read_dir(&sessions) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("jsonl") {
                if seen.insert(path.clone()) {
                    files.push(path);
                }
                continue;
            }
            let Ok(children) = std::fs::read_dir(&path) else {
                continue;
            };
            for child in children.flatten() {
                let candidate = child.path();
                if candidate.is_file()
                    && candidate.extension().and_then(|ext| ext.to_str()) == Some("jsonl")
                    && seen.insert(candidate.clone())
                {
                    files.push(candidate);
                }
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path.extension().and_then(|ext| ext.to_str()) == Some("jsonl")
                && seen.insert(path.clone())
            {
                files.push(path);
            }
        }
    }
    files
}

impl PiWatcher {
    fn parse_new(
        state: &mut PiFileState,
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
                state.apply_line(&value, events, historical);
            }
        }
        if state.session_id.is_empty() {
            state.session_id = filename_id(path);
        }
        end
    }

    pub fn poll(&mut self, root: &Path, hub: &mut Hub) -> Result<String, String> {
        if !root.is_dir() {
            return Err("未找到 Pi 会话目录".into());
        }
        let files = session_files(root);
        let present: HashSet<PathBuf> = files.iter().cloned().collect();
        let mut events = Vec::new();
        for path in files {
            let Ok(metadata) = std::fs::metadata(&path) else {
                continue;
            };
            let fingerprint = (
                metadata.len(),
                metadata
                    .modified()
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
            if !self.files.contains_key(&path) {
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let mut state = PiFileState {
                    fingerprint,
                    ..Default::default()
                };
                let consumed = Self::parse_new(&mut state, &path, &bytes, &mut events, true);
                state.offset = consumed as u64;
                let active = state.active && state.last_ts >= now() - crate::hub::STALE;
                if active {
                    state.ensure_host();
                    state.import_active(&mut events);
                }
                self.files.insert(path, state);
                continue;
            }
            let state = self.files.get_mut(&path).unwrap();
            if metadata.len() < state.offset {
                *state = PiFileState {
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
        Ok("已连接 Pi 会话日志（只读）".into())
    }

    pub fn events(&self) -> u64 {
        self.observed_events
    }
}

impl crate::adapters::Collector {
    pub fn poll_pi(&mut self) -> Result<(), String> {
        let root = self.paths("pi")[0].clone();
        let before = self.pi_watch.events();
        let detail = self.pi_watch.poll(&root, &mut self.hub)?;
        if self.pi_watch.events() > before {
            self.last_hook_at.insert("pi".into(), now());
        }
        self.hub.health("pi", "ok", &detail);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;
    use std::io::Write;

    fn line(value: Value) -> String {
        format!("{value}\n")
    }

    #[test]
    fn pi_lifecycle_tracks_running_tool_use_done_and_error() {
        let dir =
            std::env::temp_dir().join(format!("agent-hub-pi-{}-{}", std::process::id(), now()));
        let cwd = dir.join("sessions/project");
        std::fs::create_dir_all(&cwd).unwrap();
        let path = cwd.join("2026-12-29T00-00-00Z_session-one.jsonl");
        let base = now() - 3_000;
        std::fs::write(
            &path,
            [
                line(json!({"type":"session","id":"session-one","cwd":"/work","timestamp":base})),
                line(json!({"type":"message","id":"u1","timestamp":base + 1_000,"message":{"role":"user","content":[{"type":"text","text":"修复登录"}]}})),
                line(json!({"type":"message","id":"a1","timestamp":base + 2_000,"message":{"role":"assistant","stopReason":"toolUse","content":[{"type":"toolCall","id":"call-1","name":"bash"}]}})),
            ]
            .concat(),
        )
        .unwrap();
        let mut watcher = PiWatcher::default();
        let mut hub = Hub::new();
        watcher.poll(&dir, &mut hub).unwrap();
        let session = &hub.sessions["pi:session-one"];
        assert_eq!(session["status"], "running");
        assert_eq!(session["title"], "修复登录");
        File::options()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(
                line(json!({"type":"message","id":"a2","timestamp":base + 3_000,"message":{"role":"assistant","stopReason":"stop","content":[]}}))
                    .as_bytes(),
            )
            .unwrap();
        watcher.poll(&dir, &mut hub).unwrap();
        assert_eq!(hub.sessions["pi:session-one"]["status"], "done");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
