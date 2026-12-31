// Codex is hook-driven. Rollout reads are bounded and limited to session_meta
// routing plus minimal turn-end reconciliation for automation turns and
// long-quiet running turns whose Stop hook never arrived.
use super::*;
use crate::{content, merge, question, question_reply_ids, question_tool, questions, text};
use std::hash::{Hash, Hasher};

fn internal_prompt(prompt: &str) -> bool {
    let normalized = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    let prefixes: Vec<String> = serde_json::from_str(include_str!(
        "../../../../src/monitor/codex-internal-prompts.json"
    ))
    .expect("valid internal prompt templates");
    prefixes.iter().any(|prefix| normalized.starts_with(prefix))
}

impl Collector {
    fn recovery_stamp(&self) -> Option<(u64, u128)> {
        let meta =
            std::fs::metadata(self.home.join(".agent-studio/codex-recovery-v1.json")).ok()?;
        let mtime = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some((meta.len(), mtime))
    }

    fn apply_recovery_record(&mut self, record: &Value) {
        let session = &record["session"];
        let sid = text(&session["sessionId"]);
        if sid.is_empty() || session["id"] != format!("codex:{sid}") {
            return;
        }
        let id = format!("codex:{sid}");
        if internal_prompt(&text(&session["title"])) {
            self.live
                .insert(sid, json!({"internal":true,"recoveredInternal":true}));
            self.hub.sessions.remove(&id);
            return;
        }
        let newer = self.hub.sessions.get(&id).is_some_and(|current| {
            current["roundId"] != session["roundId"]
                && current["updatedAt"].as_i64().unwrap_or(0)
                    > session["updatedAt"].as_i64().unwrap_or(0)
        });
        if newer {
            return;
        }
        let replace = self.hub.sessions.get(&id).is_none_or(|current| {
            current["roundId"] == session["roundId"]
                && (session["updatedAt"].as_i64().unwrap_or(0)
                    > current["updatedAt"].as_i64().unwrap_or(0)
                    || session["updatedAt"] == current["updatedAt"]
                        && crate::hub::terminal(&text(&session["status"]))
                        && !crate::hub::terminal(&text(&current["status"])))
        });
        if replace {
            let mut restored = session.clone();
            restored["recovered"] = json!(true);
            self.hub.sessions.insert(id, restored);
            self.live.insert(sid, record["live"].clone());
        }
    }

    pub(crate) fn restore_codex_recovery(&mut self) {
        for record in crate::codex_recovery::load(&self.home, &self.settings, &self.integrations) {
            self.apply_recovery_record(&record);
        }
        self.codex_recovery_stamp = self.recovery_stamp();
    }

    fn restore_codex_recovery_if_changed(&mut self) {
        if self.recovery_stamp() == self.codex_recovery_stamp {
            return;
        }
        self.restore_codex_recovery();
    }

    pub(crate) fn save_codex_recovery(&mut self, sid: &str) {
        if self
            .hub
            .hidden_codeg_codex_ids
            .contains(sid.trim_start_matches("thr_"))
        {
            return;
        }
        let id = format!("codex:{sid}");
        if let (Some(session), Some(live)) = (self.hub.sessions.get(&id), self.live.get(sid)) {
            if let Ok(record) = crate::codex_recovery::save(
                &self.home,
                &self.settings,
                &self.integrations,
                sid,
                session,
                live,
            ) {
                self.codex_recovery_stamp = self.recovery_stamp();
                if record["session"]["updatedAt"].as_i64().unwrap_or(0)
                    > session["updatedAt"].as_i64().unwrap_or(0)
                    || record["session"]["updatedAt"] == session["updatedAt"]
                        && crate::hub::terminal(&text(&record["session"]["status"]))
                        && !crate::hub::terminal(&text(&session["status"]))
                {
                    self.apply_recovery_record(&record);
                }
            }
        }
    }

    pub fn ingest_codex_hook(&mut self, p: &Value) -> bool {
        if self.settings["sources"]["codex"]["enabled"] != true {
            return false;
        }
        let get = |a: &str, b: &str| p[a].as_str().or(p[b].as_str()).unwrap_or("").to_owned();
        let sid = get("session_id", "sessionId");
        let event = get("hook_event_name", "hookEventName");
        if sid.is_empty()
            || sid.len() > 200
            || !matches!(
                event.as_str(),
                "SessionStart"
                    | "UserPromptSubmit"
                    | "PreToolUse"
                    | "PostToolUse"
                    | "PermissionRequest"
                    | "Stop"
                    | "Interrupt"
                    | "SessionEnd"
            )
        {
            return false;
        }
        // Internal feature templates (suggestions, memory, title generation)
        // are hidden regardless of thread_source. Late tool/stop hooks of an
        // internal task stay suppressed, while a real plain-text user prompt
        // revives the thread as a normal round.
        let prompt = content(&p["prompt"]);
        let trimmed = prompt.trim();
        let template_internal = event == "UserPromptSubmit" && internal_prompt(&prompt);
        let marked_internal = self.live.get(&sid).is_some_and(|s| s["internal"] == true);
        let real_user_text = event == "UserPromptSubmit"
            && !trimmed.is_empty()
            && !trimmed.starts_with('<')
            && !template_internal;
        let internal = template_internal || (marked_internal && !real_user_text);
        if internal {
            // Retain bounded legacy evidence across restarts; deleting it on
            // the first late hook would forget why this session was hidden.
            let recovered = self
                .live
                .get(&sid)
                .is_some_and(|s| s["recoveredInternal"] == true);
            self.live.insert(
                sid.clone(),
                json!({"internal":true,"recoveredInternal":recovered}),
            );
            self.hub.sessions.remove(&format!("codex:{sid}"));
            if !recovered {
                crate::codex_recovery::remove(&self.home, &self.settings, &self.integrations, &sid);
            }
            return false;
        }
        let ts = p["timestamp"]
            .as_i64()
            .filter(|n| *n > 0)
            .unwrap_or_else(now);
        let previous = self.live.get(&sid).cloned();
        if previous.is_none() && matches!(event.as_str(), "Stop" | "Interrupt" | "SessionEnd") {
            return false;
        }
        let mut state = previous
            .clone()
            .unwrap_or(json!({"roundId":"","cwd":"","calls":{},"permissions":[]}));
        let turn = get("turn_id", "turnId");
        if turn.len() > 200 {
            return false;
        }
        let session_start = event == "SessionStart";
        // Codex restarts the session context after context compaction inside
        // the same turn. That SessionStart carries no turn id; treating it as
        // a new round would replace the real turn id and every remaining hook
        // of this turn (including Stop) would be discarded as an old round.
        if session_start && get("source", "source") == "compact" {
            return false;
        }
        let prev_round_empty = state["roundId"].as_str().is_none_or(str::is_empty);
        let orphan_turn =
            previous.is_some() && prev_round_empty && !turn.is_empty() && !session_start;
        let active_round = previous.as_ref().is_some_and(|state| {
            state["ended"] != true && !state["roundId"].as_str().unwrap_or("").is_empty()
        });
        let begins = event == "UserPromptSubmit" || (session_start && !active_round);
        let round = if !turn.is_empty() {
            turn.clone()
        } else if begins {
            format!("turn:{ts}")
        } else {
            state["roundId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(format!("turn:{ts}"))
        };
        if begins && previous.is_some() && state["roundId"] != round {
            let current_ts = self
                .hub
                .sessions
                .get(&format!("codex:{sid}"))
                .and_then(|s| s["updatedAt"].as_i64())
                .unwrap_or(0);
            if ts <= current_ts {
                return false;
            }
        }
        // Tool callbacks from an older turn cannot mutate the current one.
        // Orphan state left with an empty roundId may adopt its explicit turn.
        if previous.is_some() && state["roundId"] != round && !begins && !orphan_turn {
            return false;
        }
        if state["ended"] == true && state["roundId"] == round {
            return false;
        }
        if previous.is_none() || begins || state["host"].is_null() {
            if let Some(meta) = crate::session_host::codex_session_meta(p) {
                state["host"] =
                    crate::session_host::hook_metadata("codex", p, meta.originator.as_deref());
                if meta.thread_source.as_deref() == Some("automation") {
                    state["automation"] = json!(true);
                }
            } else {
                state["host"] = crate::session_host::hook_metadata("codex", p, None);
            }
        }
        if let Some(path) = p["transcript_path"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 1024)
        {
            state["transcript"] = json!(path);
        }
        if let Some(cwd) = p["cwd"].as_str().filter(|s| !s.is_empty()) {
            state["cwd"] = json!(cwd);
        }
        if marked_internal && real_user_text {
            if let Some(obj) = state.as_object_mut() {
                obj.remove("internal");
                obj.remove("recoveredInternal");
            }
        }
        let is_automation = state["automation"] == true;
        // Scheduled cron/heartbeat automation turns submit `input: []` and never
        // emit a plain-text UserPromptSubmit. A plain-text UserPromptSubmit on an
        // automation thread is a real user follow-up and must start a new round.
        // Empty or `<...>` envelopes must not hijack the root round, and must stay
        // aligned with Hub so live.roundId never diverges or stays empty.
        if is_automation
            && event == "UserPromptSubmit"
            && (trimmed.is_empty() || trimmed.starts_with('<'))
            && !trimmed.starts_with("<send_user_message_question_reply>")
        {
            if let Some(hub_session) = self.hub.sessions.get(&format!("codex:{sid}")).cloned() {
                let hub_round = text(&hub_session["roundId"]);
                if !hub_round.is_empty() {
                    state["roundId"] = json!(hub_round);
                    if crate::hub::terminal(&text(&hub_session["status"])) {
                        state["ended"] = json!(true);
                        state["permissions"] = json!([]);
                    }
                    if state["turnId"].as_str().is_none_or(str::is_empty) && !turn.is_empty() {
                        state["turnId"] = json!(turn);
                    }
                    self.live.insert(sid.clone(), state);
                    self.save_codex_recovery(&sid);
                    self.hook_count += 1;
                    return true;
                }
            }
        }
        if previous.is_none() || state["roundId"] != round {
            state["calls"] = json!({});
            state["permissions"] = json!([]);
            state["ended"] = json!(false);
        }
        state["roundId"] = json!(round);
        if !turn.is_empty() {
            state["turnId"] = json!(turn);
        }
        // Real prompts clear Hub optional waits, not just the per-round call
        // map: PostToolUse marks async calls resolved, and that map is then
        // pruned, while the question can still be pending.
        let optional_ids: Vec<String> =
            if event == "UserPromptSubmit" && !trimmed.is_empty() && !trimmed.starts_with('<') {
                self.hub
                    .sessions
                    .get(&format!("codex:{sid}"))
                    .and_then(|session| session["pending"].as_array())
                    .map(|pending| {
                        pending
                            .iter()
                            .filter(|item| item["optional"] == true)
                            .map(|item| text(&item["id"]))
                            .filter(|id| !id.is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        let base = merge(
            json!({"source":"codex","sessionId":sid,"cwd":state["cwd"],"roundId":round,"ts":ts}),
            state["host"].clone(),
        );
        let mut emit = |ev| self.hub.ingest(merge(base.clone(), ev));
        if previous.is_none() || begins || orphan_turn {
            emit(json!({"type":"start"}));
        }
        let tool = get("tool_name", "toolName");
        let id = get("tool_use_id", "toolUseId");
        let input = p
            .get("tool_input")
            .or(p.get("toolInput"))
            .cloned()
            .unwrap_or(Value::Null);
        let command = if input["command"].is_null() {
            Value::Null
        } else {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            input["command"].to_string().hash(&mut hash);
            json!(hash.finish().to_string())
        };
        match event.as_str() {
            "UserPromptSubmit" => {
                if trimmed.starts_with("<send_user_message_question_reply>") {
                    // Answers clear their exact call and never become a session title.
                    for call in question_reply_ids(&prompt) {
                        emit(json!({"type":"resolve","callId":call}));
                    }
                } else if trimmed.starts_with('<') {
                    // Other internal envelopes (browser context, environment) neither
                    // title the session nor answer a question.
                } else if !trimmed.is_empty() {
                    for call in &optional_ids {
                        emit(json!({"type":"resolve","callId":call}));
                    }
                    // Prompt text is a hook-provided label, not the database conversation title.
                    emit(json!({"type":"meta","title":prompt}));
                }
            }
            "PreToolUse" => {
                if !id.is_empty() && state["calls"][&id]["resolved"] != true {
                    let optional = tool.ends_with("request_user_input_async");
                    state["calls"][&id] = json!({"tool":tool,"command":command,"resolved":false,"async":optional,"ts":ts});
                    if question_tool(&tool) {
                        let mut ev = json!({"type":"wait","callId":id,"tool":tool,"text":question(&input),"questions":questions(&input)});
                        // Async questions never block the Codex turn, so the Hub
                        // expires them on its own clock.
                        if optional {
                            ev["optional"] = json!(true);
                        }
                        emit(ev);
                    } else {
                        emit(json!({"type":"step","eventId":id,"label":tool}));
                    }
                }
            }
            "PermissionRequest" => {
                let matching = state["calls"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(key, c)| {
                        if !id.is_empty() {
                            *key == &id
                        } else {
                            c["tool"] == tool && c["command"] == command
                        }
                    })
                    .max_by_key(|(_, c)| (c["resolved"] != true, c["ts"].as_i64().unwrap_or(0)))
                    .map(|(key, c)| (key.clone(), c["resolved"] == true));
                if !matching.as_ref().is_some_and(|(_, resolved)| *resolved) {
                    let call = matching.map(|(id, _)| id).unwrap_or(id);
                    let key = format!(
                        "perm:{}",
                        if call.is_empty() {
                            ts.to_string()
                        } else {
                            call.clone()
                        }
                    );
                    state["permissions"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"id":key,"call":call,"tool":tool,"command":command}));
                    // PermissionRequest precedes any auto-approval or UI decision.
                    // It is not evidence that the user has an approval dialog.
                    emit(json!({"type":"permission_check","callId":key}));
                }
            }
            "PostToolUse" => {
                if !id.is_empty() {
                    let is_async = state["calls"][&id]["async"] == true
                        || tool.ends_with("request_user_input_async");
                    state["calls"][&id] = json!({"tool":tool,"command":command,"resolved":true,"async":is_async,"ts":ts});
                    // An async question returns before the user answers, so its
                    // completion must not resolve any pending question.
                    if !is_async {
                        emit(json!({"type":"resolve","callId":id}));
                    }
                    let mut remaining = vec![];
                    for permission in state["permissions"].as_array().unwrap() {
                        let matches = permission["call"] == id
                            || (text(&permission["call"]).is_empty()
                                && permission["tool"] == tool
                                && permission["command"] == command);
                        if matches {
                            emit(json!({"type":"permission_resolve","callId":permission["id"]}));
                        } else {
                            remaining.push(permission.clone());
                        }
                    }
                    state["permissions"] = json!(remaining);
                }
            }
            "Stop" | "SessionEnd" | "Interrupt" => {
                emit(
                    json!({"type":"end","status":if event=="Interrupt" {"aborted"} else {"done"}}),
                );
                state["permissions"] = json!([]);
                state["ended"] = json!(true);
            }
            _ => {}
        }
        // Bound per-round callback bookkeeping while keeping recent completions
        // so delayed PreToolUse callbacks cannot resurrect a finished wait.
        while state["calls"].as_object().unwrap().len() > 256 {
            let oldest = state["calls"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(_, v)| v["resolved"] == true)
                .min_by_key(|(_, v)| v["ts"].as_i64().unwrap_or(0))
                .map(|(k, _)| k.clone());
            if let Some(key) = oldest {
                state["calls"].as_object_mut().unwrap().remove(&key);
            } else {
                break;
            }
        }
        if self
            .hub
            .sessions
            .get(&format!("codex:{sid}"))
            .is_none_or(|session| session["roundId"] != state["roundId"])
        {
            return false;
        }
        self.live.insert(sid.clone(), state);
        self.save_codex_recovery(&sid);
        self.hook_count += 1;
        self.poll_codex().ok();
        true
    }

    pub fn poll_codex(&mut self) -> Result<(), String> {
        // Pick up an offline Stop written by the hook process only when the file changed.
        self.restore_codex_recovery_if_changed();
        self.reconcile_codex_rollouts(now());
        self.hub.health(
            "codex",
            "ok",
            if self.hook_count == 0 {
                "等待新的 Codex Hook；仅恢复本应用已跟踪的会话"
            } else {
                "已连接 Codex Hook（自动化与疑似丢失 Stop 会话做最小只读对账）"
            },
        );
        Ok(())
    }
}
