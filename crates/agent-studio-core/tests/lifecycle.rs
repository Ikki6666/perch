#[cfg(any(target_os = "macos", target_os = "linux"))]
use agent_studio_core::host_process::{HostPresence, Presence};
use agent_studio_core::{adapters::Collector, atomic_json, hub::Hub, now, settings, tail::Tail};
use serde_json::json;
use std::path::PathBuf;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::time::Duration;
struct Home(PathBuf);
impl Home {
    fn new() -> Self {
        // The wall clock alone can repeat inside one process, and a duplicated
        // home lets one test's Drop delete another test's directory.
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn collector(&self, source: &str) -> Collector {
        let mut s = settings::defaults();
        for id in settings::SOURCES {
            s["sources"][id]["enabled"] = json!(id == source);
        }
        atomic_json(&self.0.join(".agent-studio/settings.json"), &s).unwrap();
        // These lifecycle tests exercise integrations after explicit consent.
        atomic_json(
            &self.0.join(".agent-studio/integrations.json"),
            &json!({ (source): true }),
        )
        .unwrap();
        Collector::new(self.0.clone()).unwrap()
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[test]
fn anonymous_approval_reconciles_replayed_continuation_without_clearing_questions() {
    let mut h = Hub::new();
    for ev in [
        json!({"type":"start","roundId":"r","ts":100}),
        json!({"type":"wait","callId":"perm:110","ts":110}),
        json!({"type":"wait","callId":"question","ts":111}),
        json!({"type":"tokens","ts":200}),
        json!({"type":"activity","ts":109}),
    ] {
        h.ingest(agent_studio_core::merge(
            json!({"source":"codex","sessionId":"x"}),
            ev,
        ));
    }
    assert_eq!(
        h.sessions["codex:x"]["pending"].as_array().unwrap().len(),
        2
    );
    h.ingest(json!({"source":"codex","sessionId":"x","type":"activity","ts":120}));
    assert_eq!(h.sessions["codex:x"]["pending"][0]["id"], "question");
    assert_eq!(
        h.sessions["codex:x"]["pending"].as_array().unwrap().len(),
        1
    );
    assert_eq!(h.sessions["codex:x"]["status"], "wait");
    h.ingest(
        json!({"source":"codex","sessionId":"x","type":"resolve","callId":"question","ts":201}),
    );
    h.ingest(json!({"source":"codex","sessionId":"x","type":"wait","callId":"perm:210","ts":210}));
    h.ingest(json!({"source":"codex","sessionId":"x","type":"tokens","ts":250}));
    h.ingest(json!({"source":"codex","sessionId":"x","type":"activity","ts":220}));
    assert_eq!(h.sessions["codex:x"]["status"], "running");
    assert_eq!(h.sessions["codex:x"]["updatedAt"], 250);
}
#[test]
fn rejects_stale_round_end_and_resolves_wait() {
    let mut h = Hub::new();
    let t = now();
    for ev in [
        json!({"type":"start","roundId":"a","ts":t}),
        json!({"type":"wait","callId":"q","ts":t+1}),
        json!({"type":"start","roundId":"b","ts":t+2}),
        json!({"type":"end","roundId":"a","status":"done","ts":t+3}),
    ] {
        h.ingest(agent_studio_core::merge(
            json!({"source":"codex","sessionId":"x"}),
            ev,
        ));
    }
    assert_eq!(h.sessions["codex:x"]["status"], "running");
    assert_eq!(h.sessions["codex:x"]["pending"], json!([]));
}
#[test]
fn hosted_codex_is_hidden_but_wait_survives_staleness() {
    let mut h = Hub::new();
    h.ingest(json!({"source":"codex","sessionId":"x","type":"wait","callId":"q","ts":1}));
    h.ingest(json!({"source":"codeg","sessionId":"y","externalId":"thr_x","type":"meta"}));
    assert_eq!(h.snapshot()["sessions"].as_array().unwrap().len(), 1);
    h.sessions.remove("codeg:y");
    assert_eq!(h.snapshot()["sessions"][0]["status"], "wait");
}
#[test]
fn tail_preserves_utf8_partial_records_and_rotation() {
    use std::io::Write;
    let home = Home::new();
    let p = home.0.join("a.jsonl");
    let bytes = "{\"text\":\"中文\"}\n".as_bytes();
    std::fs::write(&p, &bytes[..11]).unwrap();
    let mut tail = Tail::default();
    assert!(tail.pump(&p, 512).unwrap().1.is_empty());
    std::fs::OpenOptions::new()
        .append(true)
        .open(&p)
        .unwrap()
        .write_all(&bytes[11..])
        .unwrap();
    assert_eq!(tail.pump(&p, 512).unwrap().1[0]["text"], "中文");
    std::fs::write(&p, b"{}\n").unwrap();
    assert!(tail.pump(&p, 512).unwrap().0);
}
#[test]
fn settings_reject_invalid_paths_without_mutating() {
    let mut s = settings::defaults();
    s["sources"]["codex"]["path"] = json!("relative/path");
    assert!(settings::validate(&s).is_err());
    s = settings::defaults();
    s["sources"]["codex"]["additionalPaths"] = json!(["relative/path"]);
    assert!(settings::validate(&s).is_err());
    s = settings::defaults();
    s["schedule"]["end"] = json!("09:00");
    assert!(settings::validate(&s).is_err());
}
#[test]
fn workbuddy_wait_and_authoritative_completion() {
    let home = Home::new();
    let mut c = home.collector("workbuddy");
    let t = now();
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"x",
        "cwd":"/p",
        "timestamp":t,
        "hook_event_name":"UserPromptSubmit",
        "prompt":"hello"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"x",
        "cwd":"/p",
        "timestamp":t+1,
        "hook_event_name":"PreToolUse",
        "tool_name":"AskUserQuestion",
        "tool_use_id":"q",
        "tool_input":{"questions":[{"question":"选哪个？"}]}
    })));
    assert_eq!(c.hub.sessions["workbuddy:x"]["status"], "wait");
    assert_eq!(
        c.hub.sessions["workbuddy:x"]["pending"][0]["text"],
        "选哪个？"
    );
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"x",
        "timestamp":t+2,
        "hook_event_name":"PostToolUse",
        "tool_name":"AskUserQuestion",
        "tool_use_id":"q"
    })));
    assert_eq!(c.hub.sessions["workbuddy:x"]["status"], "running");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"x",
        "timestamp":t+3,
        "hook_event_name":"Stop"
    })));
    assert_eq!(c.hub.sessions["workbuddy:x"]["status"], "done");
    assert_eq!(c.hub.sessions["workbuddy:x"]["agentType"], "workbuddy");
    let mut restarted = home.collector("workbuddy");
    restarted.poll();
    assert!(restarted.hub.sessions.is_empty());
}

#[test]
fn workbuddy_international_hooks_set_agent_type() {
    let home = Home::new();
    let mut c = home.collector("workbuddy");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "agent_edition":"international",
        "session_id":"ai",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"hello"
    })));
    assert_eq!(c.hub.sessions["workbuddy:ai"]["agentType"], "workbuddy-ai");
}

#[test]
fn workbuddy_permission_and_notification_become_wait() {
    let home = Home::new();
    let mut c = home.collector("workbuddy");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"p",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"read secrets"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"p",
        "hook_event_name":"PermissionRequest",
        "tool_name":"Read",
        "tool_use_id":"cred",
        "message":"Allow the model to access sensitive credentials?"
    })));
    assert_eq!(c.hub.sessions["workbuddy:p"]["status"], "wait");
    assert_eq!(
        c.hub.sessions["workbuddy:p"]["pending"][0]["text"],
        "Allow the model to access sensitive credentials?"
    );
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"p",
        "hook_event_name":"PostToolUse",
        "tool_name":"Read",
        "tool_use_id":"cred"
    })));
    assert_eq!(c.hub.sessions["workbuddy:p"]["status"], "running");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"n",
        "hook_event_name":"Notification",
        "message":"Allow the model to access sensitive credentials?"
    })));
    assert_eq!(c.hub.sessions["workbuddy:n"]["status"], "wait");
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"n",
        "hook_event_name":"Notification",
        "notification_type":"auth_success"
    })));
    assert_eq!(c.hub.sessions["workbuddy:n"]["status"], "wait");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"idle",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"idle notification test"
    })));
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"idle",
        "hook_event_name":"Notification",
        "notification_type":"idle_prompt",
        "message":"CodeBuddy is waiting for your input"
    })));
    assert_eq!(c.hub.sessions["workbuddy:idle"]["status"], "running");
    assert!(c.hub.sessions["workbuddy:idle"]["pending"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"late-idle",
        "cwd":"/Users/test/WorkBuddy/2026-12-29-14-08-35",
        "hook_event_name":"Notification",
        "notification_type":"idle_prompt",
        "message":"CodeBuddy is waiting for your input"
    })));
    assert!(!c.hub.sessions.contains_key("workbuddy:late-idle"));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"dismissed",
        "cwd":"/Users/test/WorkBuddy/2026-12-29-14-08-35",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"用户打招呼"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"dismissed",
        "hook_event_name":"Stop"
    })));
    let round = c.hub.sessions["workbuddy:dismissed"]["roundId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        c.request(
            "session_monitor_close",
            &json!({"source":"workbuddy","sessionId":"dismissed","roundId":round})
        )
        .unwrap()["closed"],
        true
    );
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"dismissed",
        "cwd":"/Users/test/WorkBuddy/2026-12-29-14-08-35",
        "hook_event_name":"Notification",
        "notification_type":"idle_prompt",
        "message":"CodeBuddy is waiting for your input"
    })));
    assert!(!c.hub.sessions.contains_key("workbuddy:dismissed"));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"duplicate-permission",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"check permission"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"duplicate-permission",
        "hook_event_name":"PreToolUse",
        "tool_name":"Read",
        "tool_use_id":"tool-1"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"duplicate-permission",
        "hook_event_name":"PermissionRequest",
        "tool_name":"Read",
        "tool_use_id":"tool-1"
    })));
    assert_eq!(
        c.hub.sessions["workbuddy:duplicate-permission"]["pending"][0]["text"],
        "需要你确认使用 Read"
    );
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"duplicate-permission",
        "hook_event_name":"Notification",
        "notification_type":"permission_prompt",
        "message":"needs your permission to use Read"
    })));
    assert_eq!(
        c.hub.sessions["workbuddy:duplicate-permission"]["pending"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        c.hub.sessions["workbuddy:duplicate-permission"]["pending"][0]["id"],
        "tool-1"
    );
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"duplicate-permission",
        "hook_event_name":"PostToolUse",
        "tool_name":"Read",
        "tool_use_id":"tool-1"
    })));
    assert_eq!(
        c.hub.sessions["workbuddy:duplicate-permission"]["status"],
        "running"
    );
    assert!(c.hub.sessions["workbuddy:duplicate-permission"]["pending"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"notify-then-permission",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"notification first"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"notify-then-permission",
        "hook_event_name":"Notification",
        "notification_type":"permission_prompt",
        "message":"needs your permission to use Read"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"notify-then-permission",
        "hook_event_name":"PermissionRequest",
        "tool_name":"Read",
        "tool_use_id":"tool-2"
    })));
    assert_eq!(
        c.hub.sessions["workbuddy:notify-then-permission"]["pending"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        c.hub.sessions["workbuddy:notify-then-permission"]["pending"][0]["id"],
        "tool-2"
    );
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"failed",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"will fail"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"failed",
        "hook_event_name":"Stop",
        "stop_reason":"failed"
    })));
    assert_eq!(c.hub.sessions["workbuddy:failed"]["status"], "error");
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"failed",
        "hook_event_name":"SessionEnd",
        "reason":"exit"
    })));
    assert_eq!(c.hub.sessions["workbuddy:failed"]["status"], "error");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"cancelled",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"will cancel"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"cancelled",
        "hook_event_name":"Stop",
        "stop_reason":"cancelled"
    })));
    assert_eq!(c.hub.sessions["workbuddy:cancelled"]["status"], "aborted");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"session-end-running",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"will close"
    })));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"session-end-running",
        "hook_event_name":"SessionEnd",
        "reason":"clear"
    })));
    assert_eq!(
        c.hub.sessions["workbuddy:session-end-running"]["status"],
        "aborted"
    );
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"late-stop",
        "hook_event_name":"Stop",
        "stop_reason":"completed"
    })));
    assert!(!c.hub.sessions.contains_key("workbuddy:late-stop"));
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"needs-input",
        "hook_event_name":"Notification",
        "notification_type":"agent_needs_input",
        "message":"请选择目标环境"
    })));
    assert_eq!(c.hub.sessions["workbuddy:needs-input"]["status"], "wait");
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy",
        "session_id":"already-completed",
        "hook_event_name":"Notification",
        "notification_type":"agent_completed",
        "message":"done"
    })));
    assert!(!c.hub.sessions.contains_key("workbuddy:already-completed"));
    assert_eq!(
        agent_studio_core::adapters::workbuddy_edition(&std::path::Path::new(
            "/tmp/.workbuddy-ai/settings.json"
        )),
        "international"
    );
    assert_eq!(
        agent_studio_core::adapters::workbuddy_edition(&std::path::Path::new(
            "/tmp/.workbuddy/settings.json"
        )),
        "domestic"
    );
}

#[test]
fn workbuddy_hooks_preserve_foreign_settings_and_skip_permissions() {
    let merged = agent_studio_core::adapters::merge_workbuddy_hooks(
        json!({
            "sandbox":{"extraAllowWrite":["~/tmp"]},
            "hooks":{"PermissionRequest":[{"hooks":[{"type":"http","url":"http://example"}]}]}
        }),
        "bin hook --home /tmp --source workbuddy",
    )
    .unwrap();
    assert_eq!(merged["sandbox"]["extraAllowWrite"][0], "~/tmp");
    assert_eq!(
        merged["hooks"]["PermissionRequest"][0]["hooks"][0]["url"],
        "http://example"
    );
    assert!(merged["hooks"].get("PermissionRequest").is_some());
    let pre = merged["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(pre.contains("--source workbuddy"));
    assert_eq!(merged["hooks"]["PreToolUse"][0]["matcher"], "");
}

#[test]
fn workbuddy_settings_cover_international_and_domestic_editions() {
    let home = Home::new();
    std::fs::create_dir_all(home.0.join(".workbuddy/binaries")).unwrap();
    std::fs::create_dir_all(home.0.join(".workbuddy-ai")).unwrap();
    let files = agent_studio_core::adapters::workbuddy_settings_files(&home.0, "");
    assert_eq!(files, vec![home.0.join(".workbuddy-ai/settings.json")]);
    std::fs::write(home.0.join(".workbuddy/settings.json"), "{}").unwrap();
    let files = agent_studio_core::adapters::workbuddy_settings_files(&home.0, "");
    assert_eq!(
        files,
        vec![
            home.0.join(".workbuddy-ai/settings.json"),
            home.0.join(".workbuddy/settings.json")
        ]
    );
    std::fs::remove_dir_all(home.0.join(".workbuddy-ai")).unwrap();
    let files = agent_studio_core::adapters::workbuddy_settings_files(&home.0, "");
    assert_eq!(files, vec![home.0.join(".workbuddy/settings.json")]);
}
#[test]
fn codeg_never_scans_existing_conversations() {
    let home = Home::new();
    let dir = home.0.join("Library/Application Support/app.codeg");
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("codeg.db")).unwrap();
    db.execute_batch("CREATE TABLE conversation(id TEXT,status TEXT); INSERT INTO conversation VALUES('old','running');").unwrap();
    let mut c = home.collector("codeg");
    c.poll();
    c.poll();
    assert!(c.hub.sessions.is_empty());
    for (event, status) in [
        ("user_prompt_sent", "running"),
        ("question_request", "wait"),
        ("turn_complete", "done"),
        ("user_prompt_sent", "running"),
        ("error", "error"),
    ] {
        assert!(c.ingest_hook(&json!({"source":"codeg","connection_id":"c","event":event,"body":"hello","fields":[{"label":"Question","value":"Pick A"}]})));
        assert_eq!(c.hub.sessions["codeg:connection:c"]["status"], status);
    }
    c.settings["sources"]["codeg"]["enabled"] = json!(false);
    assert!(
        !c.ingest_hook(&json!({"source":"codeg","connection_id":"c","event":"user_prompt_sent"}))
    );
}

/// Minimal loopback Codeg API so the native startup alignment can be exercised
/// without the real app; mirrors the Node fixture used by tests/codeg-hooks.
struct CodegApi {
    port: u16,
    state: std::sync::Arc<std::sync::Mutex<CodegApiState>>,
}
#[derive(Default)]
struct CodegApiState {
    hooks: serde_json::Value,
    connections: serde_json::Value,
    snapshots: std::collections::HashMap<String, serde_json::Value>,
    calls: Vec<String>,
    fail_list: bool,
}
impl CodegApi {
    fn start() -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = std::sync::Arc::new(std::sync::Mutex::new(CodegApiState {
            hooks: json!([]),
            connections: json!([]),
            ..Default::default()
        }));
        let shared = state.clone();
        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(i + 4);
                    }
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break None,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                };
                let Some(head_end) = head_end else { continue };
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let length: usize = head
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().ok())?
                    })
                    .unwrap_or(0);
                while buf.len() < head_end + length {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let body: serde_json::Value =
                    serde_json::from_slice(&buf[head_end..]).unwrap_or(serde_json::Value::Null);
                let method = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches("/api/")
                    .to_string();
                let (status, result) = {
                    let mut state = shared.lock().unwrap();
                    state.calls.push(method.clone());
                    match method.as_str() {
                        "get_chat_event_webhooks" => ("200 OK", state.hooks.clone()),
                        "set_chat_event_webhooks" => {
                            state.hooks = body["webhooks"].clone();
                            ("200 OK", serde_json::Value::Null)
                        }
                        "get_chat_event_filter" => {
                            ("200 OK", json!(agent_studio_core::adapters::CODEG_EVENTS))
                        }
                        "set_chat_event_filter" => ("200 OK", serde_json::Value::Null),
                        "list_chat_channels" => ("200 OK", json!([])),
                        "acp_list_connections" if state.fail_list => {
                            ("503 Service Unavailable", serde_json::Value::Null)
                        }
                        "acp_list_connections" => ("200 OK", state.connections.clone()),
                        "acp_get_session_snapshot" => (
                            "200 OK",
                            state
                                .snapshots
                                .get(body["connectionId"].as_str().unwrap_or(""))
                                .cloned()
                                .unwrap_or(serde_json::Value::Null),
                        ),
                        _ => ("404 Not Found", serde_json::Value::Null),
                    }
                };
                let payload = result.to_string();
                let _ = write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len());
                let _ = stream.flush();
            }
        });
        Self { port, state }
    }
    fn set_connections(&self, rows: serde_json::Value) {
        self.state.lock().unwrap().connections = rows;
    }
    fn set_snapshot(&self, conn: &str, snapshot: serde_json::Value) {
        self.state
            .lock()
            .unwrap()
            .snapshots
            .insert(conn.into(), snapshot);
    }
    fn set_fail_list(&self, fail: bool) {
        self.state.lock().unwrap().fail_list = fail;
    }
    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }
    fn lists(&self) -> usize {
        self.calls()
            .iter()
            .filter(|m| *m == "acp_list_connections")
            .count()
    }
}
/// Codeg database with credentials plus the conversations used by the fixtures.
fn codeg_home(home: &Home, port: u16) -> Collector {
    let dir = home.0.join("Library/Application Support/app.codeg");
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("codeg.db")).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE app_metadata(key TEXT,value TEXT);
         CREATE TABLE conversation(id INTEGER,title TEXT,agent_type TEXT,external_id TEXT,folder_id INTEGER,status TEXT,parent_id INTEGER,kind TEXT);
         CREATE TABLE folder(id INTEGER,path TEXT);
         INSERT INTO app_metadata VALUES('web_service_port','{port}');
         INSERT INTO app_metadata VALUES('web_service_token','secret-test-token');
         INSERT INTO conversation VALUES(214,'Build feature','codex','thr-native',1,'in_progress',NULL,'regular');
         INSERT INTO conversation VALUES(215,'Child task','codex','thr-child',1,'in_progress',214,'delegate');
         INSERT INTO conversation VALUES(216,'Idle task','codex','thr-idle',1,'in_progress',NULL,'regular');
         INSERT INTO folder VALUES(1,'/project/test');"
    ))
    .unwrap();
    let mut c = home.collector("codeg");
    c.configure_codeg_webhook("http://127.0.0.1:1/api/codeg-webhook/test".into());
    c
}

#[test]
fn codeg_startup_alignment_recovers_prompting_connections() {
    let home = Home::new();
    let api = CodegApi::start();
    api.set_connections(json!([{"id":"connection-1","agent_type":"codex","status":"prompting"}]));
    api.set_snapshot("connection-1",json!({"conversation_id":214,"external_id":"thr-native","folder_id":1,"event_seq":77,"status":"prompting","pending_question":{"question_id":"q1","questions":[{"question":"Pick","options":[{"label":"A"},{"label":"B"}]}]}}));
    let mut c = codeg_home(&home, api.port);
    assert!(c.is_codeg_child_codex("thr-child"));
    assert!(!c.is_codeg_child_codex("thr-native"));
    c.poll();
    let session = c.hub.sessions["codeg:214"].clone();
    assert_eq!(
        session["status"], "wait",
        "an in-flight session is seeded without a new event"
    );
    assert_eq!(session["title"], "Build feature");
    assert_eq!(session["cwd"], "/project/test");
    assert_eq!(session["pending"][0]["id"], "q1");
    assert_eq!(session["pending"][0]["text"], "Pick");
    assert_eq!(
        session["pending"][0]["questions"][0]["options"][1]["label"],
        "B"
    );
    let snapshot = c.hub.snapshot();
    let wait = snapshot["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "wait")
        .unwrap()
        .clone();
    assert!(wait["roundId"].as_str().unwrap().starts_with("hook:"));
    // One-shot: registration succeeded, no later poll scans again.
    assert_eq!(api.lists(), 1);
    c.poll();
    assert_eq!(api.lists(), 1);
    // A late completion webhook cannot end the recovered round.
    assert!(c.ingest_hook(
        &json!({"source":"codeg","connection_id":"connection-1","event":"turn_complete"})
    ));
    assert_eq!(c.hub.sessions["codeg:214"]["status"], "wait");
    // The alignment records the connection, so a stale snapshot never invents a duplicate.
    api.set_snapshot("connection-1", serde_json::Value::Null);
    assert!(c.ingest_hook(
        &json!({"source":"codeg","connection_id":"connection-1","event":"question_request"})
    ));
    assert_eq!(c.hub.sessions.len(), 1);
    assert!(c.hub.sessions.contains_key("codeg:214"));
}

#[test]
fn codeg_startup_alignment_seeds_prompting_without_pending_as_running() {
    let home = Home::new();
    let api = CodegApi::start();
    api.set_connections(json!([{"id":"connection-1","agent_type":"codex","status":"prompting"}]));
    api.set_snapshot("connection-1",json!({"conversation_id":214,"external_id":"thr-native","folder_id":1,"status":"prompting","event_seq":9}));
    let mut c = codeg_home(&home, api.port);
    c.poll();
    let session = c.hub.sessions["codeg:214"].clone();
    assert_eq!(
        session["status"], "running",
        "a prompting session without pending requests is seeded as running"
    );
    assert!(session["pending"].as_array().unwrap().is_empty());
    assert_eq!(session["title"], "Build feature");
    assert_eq!(session["cwd"], "/project/test");
    let snapshot = c.hub.snapshot();
    assert_eq!(
        snapshot["sessions"].as_array().unwrap().len(),
        1,
        "the recovered session is visible"
    );
    assert!(
        snapshot["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] != "wait"),
        "no pending request means no wait event"
    );
}

#[test]
fn codeg_startup_alignment_seeds_connected_connection_with_pending() {
    let home = Home::new();
    let api = CodegApi::start();
    api.set_connections(json!([{"id":"connection-1","agent_type":"codex","status":"connected"}]));
    api.set_snapshot("connection-1",json!({"conversation_id":214,"status":"connected","event_seq":4,"pending_question":{"question_id":"q7","questions":[{"question":"Keep waiting?"}]}}));
    let mut c = codeg_home(&home, api.port);
    c.poll();
    let session = c.hub.sessions["codeg:214"].clone();
    assert_eq!(
        session["status"], "wait",
        "a pending request outranks the connected status"
    );
    assert_eq!(session["pending"][0]["id"], "q7");
    assert_eq!(session["pending"][0]["text"], "Keep waiting?");
    assert!(c.hub.snapshot()["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "wait"));
}

#[test]
fn codeg_startup_alignment_skips_idle_child_and_snapshot_less_connections() {
    let home = Home::new();
    let api = CodegApi::start();
    api.set_connections(json!([{"id":"idle"},{"id":"child"},{"id":"orphan"},{"id":""}]));
    api.set_snapshot(
        "idle",
        json!({"conversation_id":216,"status":"connected","event_seq":3}),
    );
    api.set_snapshot("child",json!({"conversation_id":215,"status":"prompting","event_seq":4,"pending_question":{"question_id":"q9","questions":[{"question":"Child?"}]}}));
    api.set_snapshot("orphan", json!({"status":"prompting","event_seq":5}));
    let mut c = codeg_home(&home, api.port);
    c.hub.ingest(json!({"source":"codex","sessionId":"thr-child","type":"start","roundId":"r1","cwd":"/project/test"}));
    c.hub.ingest(json!({"source":"codex","sessionId":"thr-child","type":"wait","roundId":"r1","callId":"ask","text":"Child question"}));
    c.poll();
    assert_eq!(
        c.hub.sessions.len(),
        1,
        "the child Codex hook is retained internally"
    );
    assert!(
        c.hub.snapshot()["sessions"].as_array().unwrap().is_empty(),
        "the child Codex hook is hidden from the rail"
    );
    assert!(c.hub.snapshot()["events"].as_array().unwrap().is_empty());
    assert!(
        !c.ingest_codeg_stream(&json!({"type":"event","connection_id":"child"})),
        "skipped connections are never subscribed"
    );
}

#[test]
fn codeg_child_codex_hook_is_hidden_before_codeg_callback() {
    let home = Home::new();
    let mut c = codeg_home(&home, 1);
    c.settings["sources"]["codex"]["enabled"] = json!(true);
    assert!(c.ingest_hook(&json!({"session_id":"thr-child","hook_event_name":"UserPromptSubmit","prompt":"Child work"})));
    assert!(c.hub.snapshot()["sessions"].as_array().unwrap().is_empty());
    assert!(c.ingest_hook(&json!({"session_id":"native-cli","hook_event_name":"UserPromptSubmit","prompt":"Independent work"})));
    assert_eq!(c.hub.snapshot()["sessions"].as_array().unwrap().len(), 1);
}

#[test]
fn codeg_startup_alignment_never_restarts_a_known_round() {
    let home = Home::new();
    let api = CodegApi::start();
    api.set_connections(json!([{"id":"connection-1"}]));
    api.set_snapshot("connection-1",json!({"conversation_id":214,"status":"prompting","event_seq":30,"pending_question":{"question_id":"q1","questions":[{"question":"Pick"}]}}));
    let mut c = codeg_home(&home, api.port);
    // A webhook won the race: the hub already owns this round.
    c.hub.ingest(
        json!({"source":"codeg","sessionId":"214","type":"start","roundId":"hook:1:1","ts":1}),
    );
    c.poll();
    assert_eq!(c.hub.sessions["codeg:214"]["roundId"], "hook:1:1");
    assert!(c.hub.sessions["codeg:214"]["pending"]
        .as_array()
        .unwrap()
        .is_empty());
    // Re-enabling the integration re-arms exactly one more alignment.
    let before = api.lists();
    c.configure_codeg_webhook("http://127.0.0.1:1/api/codeg-webhook/test".into());
    c.poll();
    assert_eq!(api.lists(), before + 1);
    assert_eq!(c.hub.sessions.len(), 1);
}

#[test]
fn codeg_startup_alignment_failure_only_degrades_health() {
    let home = Home::new();
    let api = CodegApi::start();
    api.set_fail_list(true);
    let mut c = codeg_home(&home, api.port);
    c.poll();
    assert!(
        c.codeg.registered,
        "registration survives an alignment failure"
    );
    assert_eq!(c.hub.sources["codeg"]["state"], "error");
    assert_eq!(c.hub.sources["codeg"]["detail"], "Codeg Web Service 不可用");
    assert!(c.hub.sessions.is_empty());
    assert_eq!(api.lists(), 1);
    api.set_fail_list(false);
    let calls = api.calls().len();
    c.poll();
    assert_eq!(
        api.calls().len(),
        calls,
        "no retry storm and no second scan"
    );
    assert_eq!(api.lists(), 1);
}

#[test]
fn ide_hooks_only_lifecycle_and_shared_cli_filter() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    c.poll();
    assert!(c.hub.sessions.is_empty());
    assert!(!c.ingest_hook(&json!({"agent_source":"codebuddy-ide","session_id":"cli","hook_event_name":"UserPromptSubmit","client":"cli"})));
    let cases: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/codebuddy-ide-hooks.json"
    ))
    .unwrap();
    let t = now();
    for (i, case) in cases.as_array().unwrap().iter().enumerate() {
        let p = agent_studio_core::merge(
            json!({"agent_source":"codebuddy-ide","client":"CodeBuddyIDE","session_id":"x","cwd":"/project","timestamp":t+i as i64}),
            case["hook"].clone(),
        );
        assert_eq!(c.ingest_hook(&p), case["accepted"] != false, "case {i}");
        let status = c
            .hub
            .sessions
            .get("codebuddy-ide:x")
            .map(|s| s["status"].clone())
            .unwrap_or_default();
        assert_eq!(status, case["status"], "case {i}");
    }
    let mut restarted = home.collector("codebuddy-ide");
    restarted.poll();
    assert!(restarted.hub.sessions.is_empty());
    c.settings["sources"]["codebuddy-ide"]["enabled"] = json!(false);
    assert!(!c.ingest_hook(&json!({"agent_source":"codebuddy-ide","client":"CodeBuddyIDE","session_id":"x","hook_event_name":"UserPromptSubmit"})));
}
#[test]
fn ide_hooks_stamp_international_and_domestic_editions() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    assert!(c.ingest_hook(&json!({
        "agent_source":"codebuddy-ide",
        "client":"CodeBuddyIDE",
        "session_id":"intl",
        "hook_event_name":"UserPromptSubmit",
        "agent_edition":"international"
    })));
    assert_eq!(
        c.hub.sessions["codebuddy-ide:intl"]["agentType"],
        "codebuddy"
    );
    assert!(c.ingest_hook(&json!({
        "agent_source":"codebuddy-ide",
        "client":"CodeBuddyIDE",
        "session_id":"cn",
        "hook_event_name":"UserPromptSubmit",
        "agent_edition":"domestic"
    })));
    assert_eq!(
        c.hub.sessions["codebuddy-ide:cn"]["agentType"],
        "codebuddycn"
    );
    std::fs::create_dir_all(home.0.join(".codebuddy")).unwrap();
    std::fs::create_dir_all(home.0.join(".codebuddycn")).unwrap();
    let files = agent_studio_core::adapters::codebuddy_settings_files(&home.0, "");
    assert_eq!(
        files,
        vec![
            home.0.join(".codebuddy/settings.json"),
            home.0.join(".codebuddycn/settings.json")
        ]
    );
    assert_eq!(
        agent_studio_core::adapters::codebuddy_edition(&home.0.join(".codebuddy/settings.json")),
        "international"
    );
    assert_eq!(
        agent_studio_core::adapters::codebuddy_edition(&home.0.join(".codebuddycn/settings.json")),
        "domestic"
    );
}
#[test]
fn ide_hook_merge_preserves_user_handlers_and_is_idempotent() {
    use agent_studio_core::adapters::{merge_codebuddy_ide_hooks, CODEBUDDY_IDE_HOOK_EVENTS};
    let user = json!({"hooks":{"Stop":[{"hooks":[{"command":"echo keep"}]}],"FinalStop":[{"hooks":[{"command":"echo final"}]}]},"custom":true});
    let command = "'/tmp/agent-studio-runtime-v1' hook --source codebuddy-ide";
    let merged = merge_codebuddy_ide_hooks(user.clone(), command).unwrap();
    assert_eq!(merged["hooks"]["Stop"][0], user["hooks"]["Stop"][0]);
    assert_eq!(merged["hooks"]["FinalStop"], user["hooks"]["FinalStop"]);
    assert_eq!(merged["custom"], true);
    assert_eq!(
        merge_codebuddy_ide_hooks(merged.clone(), command).unwrap(),
        merged
    );
    for e in CODEBUDDY_IDE_HOOK_EVENTS {
        assert_eq!(
            merged["hooks"][e].as_array().unwrap().last().unwrap()["hooks"][0]["command"],
            command
        );
    }
    assert!(merge_codebuddy_ide_hooks(json!({"hooks":{"Stop":{}}}), command).is_err());
}

#[test]
fn codex_session_start_source_is_not_treated_as_agent_source() {
    let home = Home::new();
    let mut c = home.collector("codex");
    assert!(c.ingest_hook(&json!({
        "session_id":"x",
        "hook_event_name":"SessionStart",
        "source":"startup"
    })));
    assert_eq!(c.hub.sessions["codex:x"]["status"], "running");
    assert!(c.ingest_hook(&json!({
        "session_id":"x",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"hello",
        "source":"resume"
    })));
    assert_eq!(c.hub.sessions["codex:x"]["title"], "hello");
}

#[test]
fn codex_hook_lifecycle_restores_only_tracked_sessions() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/codex-hooks.json")).unwrap();
    let t = now();
    let transcript = home.0.join("transcript.jsonl");
    std::fs::write(&transcript, format!("{}\n",json!({"type":"event_msg","timestamp":t+9999,"payload":{"type":"task_complete","turn_id":"r"}}))).unwrap();
    let checkpoint = home.0.join(".agent-studio/codex-resume.json");
    let old = json!({"sessions":[{"source":"codex","sessionId":"old","id":"codex:old","status":"running","roundId":"r","updatedAt":t,"steps":[],"pending":[]}]}).to_string();
    std::fs::write(&checkpoint, &old).unwrap();
    for (i, case) in fixture.as_array().unwrap().iter().enumerate() {
        let hook = agent_studio_core::merge(
            json!({"session_id":"x","turn_id":"r","cwd":"/project","timestamp":t+i as i64,"transcript_path":transcript}),
            case["hook"].clone(),
        );
        c.ingest_hook(&hook);
        c.poll();
        assert_eq!(
            c.hub.sessions["codex:x"]["status"], case["status"],
            "case {i}"
        );
        assert_eq!(
            c.hub.sessions["codex:x"]["pending"]
                .as_array()
                .unwrap()
                .len(),
            case["pending"].as_u64().unwrap() as usize,
            "case {i}"
        );
    }
    assert_eq!(std::fs::read_to_string(&checkpoint).unwrap(), old);
    let mut restarted = Collector::new(home.0.clone()).unwrap();
    restarted.poll();
    assert_eq!(restarted.hub.sessions.len(), 1);
    assert_eq!(restarted.hub.sessions["codex:x"]["status"], "done");
    assert_eq!(restarted.hub.sessions["codex:x"]["recovered"], true);
    assert!(restarted.hub.snapshot()["events"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!restarted.hub.sessions.contains_key("codex:old"));
}

#[test]
fn codex_offline_stop_wins_over_saved_running_and_new_round_can_start() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let started = now();
    assert!(c.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","prompt":"Visible title","timestamp":started})));
    drop(c);
    let stopped = started + 100;
    assert!(agent_studio_core::codex_recovery::record_offline_terminal(&home.0, &json!({"session_id":"tracked","turn_id":"one","hook_event_name":"Stop","timestamp":stopped})).unwrap());
    assert!(!agent_studio_core::codex_recovery::record_offline_terminal(&home.0, &json!({"session_id":"unknown","turn_id":"one","hook_event_name":"Stop","timestamp":stopped})).unwrap());
    let mut restarted = Collector::new(home.0.clone()).unwrap();
    restarted.poll();
    assert_eq!(restarted.hub.sessions["codex:tracked"]["status"], "done");
    assert_eq!(restarted.hub.sessions["codex:tracked"]["endedAt"], stopped);
    assert!(!restarted.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"SessionStart","timestamp":started})));
    assert_eq!(restarted.hub.sessions["codex:tracked"]["status"], "done");
    assert!(restarted.ingest_hook(&json!({"session_id":"tracked","turn_id":"two","hook_event_name":"UserPromptSubmit","timestamp":stopped+1})));
    assert_eq!(restarted.hub.sessions["codex:tracked"]["status"], "running");
    assert_eq!(restarted.hub.sessions["codex:tracked"]["roundId"], "two");
    assert!(!restarted.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":stopped})));
    assert_eq!(restarted.hub.sessions["codex:tracked"]["roundId"], "two");
}

#[test]
fn codex_compact_session_start_keeps_the_active_round_and_stop_still_completes() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now();
    assert!(c.ingest_hook(&json!({
        "session_id":"x","turn_id":"turn-1","hook_event_name":"UserPromptSubmit",
        "prompt":"long task","timestamp":t
    })));
    assert!(c.ingest_hook(&json!({
        "session_id":"x","turn_id":"turn-1","hook_event_name":"PreToolUse",
        "tool_name":"Bash","tool_use_id":"c1","timestamp":t+1_000
    })));
    // Codex emits this after context compaction; it carries no turn id.
    assert!(!c.ingest_hook(&json!({
        "session_id":"x","hook_event_name":"SessionStart","source":"compact",
        "timestamp":t+2_000
    })));
    assert_eq!(c.hub.sessions["codex:x"]["roundId"], "turn-1");
    assert_eq!(c.hub.sessions["codex:x"]["startedAt"], t);
    assert_eq!(c.hub.sessions["codex:x"]["status"], "running");
    assert!(c.ingest_hook(&json!({
        "session_id":"x","turn_id":"turn-1","hook_event_name":"PreToolUse",
        "tool_name":"Bash","tool_use_id":"c2","timestamp":t+3_000
    })));
    assert_eq!(
        c.hub.sessions["codex:x"]["steps"].as_array().unwrap().len(),
        2
    );
    assert!(c.ingest_hook(&json!({
        "session_id":"x","turn_id":"turn-1","hook_event_name":"Stop","timestamp":t+4_000
    })));
    assert_eq!(c.hub.sessions["codex:x"]["status"], "done");
    assert_eq!(c.hub.sessions["codex:x"]["endedAt"], t+4_000);
}

#[test]
fn codex_resume_session_start_mid_turn_keeps_the_active_round() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now();
    assert!(c.ingest_hook(&json!({
        "session_id":"y","turn_id":"turn-2","hook_event_name":"UserPromptSubmit",
        "prompt":"task","timestamp":t
    })));
    assert!(c.ingest_hook(&json!({
        "session_id":"y","hook_event_name":"SessionStart","source":"resume","timestamp":t+500
    })));
    assert_eq!(c.hub.sessions["codex:y"]["roundId"], "turn-2");
    assert_eq!(c.hub.sessions["codex:y"]["startedAt"], t);
    assert!(c.ingest_hook(&json!({
        "session_id":"y","turn_id":"turn-2","hook_event_name":"Stop","timestamp":t+900
    })));
    assert_eq!(c.hub.sessions["codex:y"]["status"], "done");
}

#[test]
fn codex_normal_running_wait_and_done_sessions_are_never_scanned() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now();
    let iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339();
    let transcript = home.0.join("transcript.jsonl");
    std::fs::write(
        &transcript,
        format!(
            "{}\n",
            json!({"type":"event_msg","timestamp":iso(t+100),"payload":{"type":"task_complete","turn_id":"turn-n1"}})
        ),
    )
    .unwrap();
    // Fresh hook activity: even if a task_complete record is present on disk,
    // normal running sessions are hook-driven and never scanned from rollout.
    assert!(c.ingest_hook(&json!({
        "session_id":"s1","turn_id":"turn-n1","hook_event_name":"UserPromptSubmit",
        "transcript_path":transcript,"prompt":"普通任务","timestamp":t
    })));
    c.reconcile_codex_rollouts(now() + 30_000);
    assert_eq!(c.hub.sessions["codex:s1"]["status"], "running");
    assert!(!c.codex_rollout_scans.contains_key("s1"));

    assert!(c.ingest_hook(&json!({
        "session_id":"s1","turn_id":"turn-n1","hook_event_name":"Stop","timestamp":t+200
    })));
    assert_eq!(c.hub.sessions["codex:s1"]["status"], "done");
    c.reconcile_codex_rollouts(now() + 60_000);
    assert_eq!(c.hub.sessions["codex:s1"]["status"], "done");
    assert!(!c.codex_rollout_scans.contains_key("s1"));

    // Quiet `wait` sessions are never scanned either.
    assert!(c.ingest_hook(&json!({
        "session_id":"s2","turn_id":"turn-w","hook_event_name":"UserPromptSubmit",
        "transcript_path":transcript,"prompt":"问个问题","timestamp":t-1_200_000
    })));
    assert!(c.ingest_hook(&json!({
        "session_id":"s2","turn_id":"turn-w","hook_event_name":"PreToolUse",
        "tool_name":"request_user_input","tool_use_id":"q1","tool_input":{"questions":[{"question":"选A还是B"}]},
        "timestamp":t-1_100_000
    })));
    assert_eq!(c.hub.sessions["codex:s2"]["status"], "wait");
    c.reconcile_codex_rollouts(now() + 120_000);
    assert_eq!(c.hub.sessions["codex:s2"]["status"], "wait");
    assert!(!c.codex_rollout_scans.contains_key("s2"));
}

#[test]
fn codex_lost_stop_quiet_session_reconciles_exact_turn_only() {
    use std::io::Write;
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now() - 20 * 60_000; // 20 minutes without any hook activity.
    let iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339();
    let dir = home.0.join(format!(
        ".codex/sessions/{}",
        chrono::Local::now().format("%Y/%m/%d")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("rollout-2026-01-01T09-00-00-{}.jsonl", "tracked-quiet"));
    std::fs::write(
        &path,
        format!(
            "{}\n{}\n",
            json!({"type":"event_msg","timestamp":iso(t-500),"payload":{"type":"task_started","turn_id":"turn-A","started_at":(t-500)/1000}}),
            json!({"type":"event_msg","timestamp":iso(now()-120_000),"payload":{"type":"task_complete","turn_id":"turn-B"}})
        ),
    )
    .unwrap();
    assert!(c.ingest_hook(&json!({
        "session_id":"tracked-quiet","turn_id":"turn-A","hook_event_name":"UserPromptSubmit",
        "transcript_path":path,"cwd":"/work","prompt":"真实用户请求","timestamp":t
    })));
    // Quiet session is scanned, but an unrelated turn's completion must not close it.
    c.reconcile_codex_rollouts(now());
    assert_eq!(c.hub.sessions["codex:tracked-quiet"]["status"], "running");
    assert!(c.codex_rollout_scans.contains_key("tracked-quiet"));

    let end_ts = now() - 60_000;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(
            format!(
                "{}\n",
                json!({"type":"event_msg","timestamp":iso(end_ts),"payload":{"type":"turn_aborted","turn_id":"turn-A"}})
            )
            .as_bytes(),
        )
        .unwrap();
    // Drop transcript path from recovery to exercise bounded path rediscovery.
    let store = home.0.join(".agent-studio/codex-recovery-v1.json");
    let mut data =
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&store).unwrap()).unwrap();
    data["sessions"]["tracked-quiet"]["live"]["transcript"] = serde_json::Value::Null;
    atomic_json(&store, &data).unwrap();
    let mut restored = Collector::new(home.0.clone()).unwrap();
    restored.reconcile_codex_rollouts(now());
    assert_eq!(restored.hub.sessions["codex:tracked-quiet"]["status"], "aborted");
    assert_eq!(restored.hub.sessions["codex:tracked-quiet"]["endedAt"], end_ts);
}

#[test]
fn codex_automation_session_keeps_root_round_title_and_closes_without_stop_hook() {
    use std::io::Write;
    let home = Home::new();
    let mut c = home.collector("codex");
    let dir = home.0.join(format!(
        ".codex/sessions/{}",
        chrono::Local::now().format("%Y/%m/%d")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rollout-auto.jsonl");
    let t = now() - 60_000;
    let iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339();
    std::fs::write(
        &path,
        format!(
            "{}\n{}\n{}\n",
            json!({"type":"session_meta","timestamp":iso(t),"payload":{"id":"auto-1","originator":"Codex Desktop","thread_source":"automation","cwd":"/work"}}),
            json!({"type":"event_msg","timestamp":iso(t+50),"payload":{"type":"task_started","turn_id":"root-turn","started_at":t/1000}}),
            json!({"type":"response_item","timestamp":iso(t+500),"payload":{"type":"function_call_output","name":"automation_run","output":"Automation: GitHub日榜【每日更新】\nAutomation ID: github"}})
        ),
    )
    .unwrap();
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-1","hook_event_name":"SessionStart",
        "transcript_path":path,"cwd":"/work","timestamp":t
    })));
    assert_eq!(c.live["auto-1"]["automation"], true);
    c.reconcile_codex_rollouts(now() + 10_000);
    assert_eq!(c.hub.sessions["codex:auto-1"]["title"], "GitHub日榜【每日更新】");
    let round = c.hub.sessions["codex:auto-1"]["roundId"].clone();
    let started = c.hub.sessions["codex:auto-1"]["startedAt"].clone();

    // System envelope hooks during automation must not change round, start time
    // or title, and must keep live.roundId aligned with the Hub round.
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-1","turn_id":"root-turn","hook_event_name":"UserPromptSubmit",
        "prompt":"<subagent_notification>{\"status\":\"completed\"}</subagent_notification>",
        "timestamp":t+30_000
    })));
    assert_eq!(c.hub.sessions["codex:auto-1"]["roundId"], round);
    assert_eq!(c.live["auto-1"]["roundId"], round);
    assert_eq!(c.hub.sessions["codex:auto-1"]["startedAt"], started);
    assert_eq!(c.hub.sessions["codex:auto-1"]["title"], "GitHub日榜【每日更新】");

    let end_ts = now() - 5_000;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(
            format!(
                "{}\n",
                json!({"type":"event_msg","timestamp":iso(end_ts),"payload":{"type":"task_complete","turn_id":"root-turn"}})
            )
            .as_bytes(),
        )
        .unwrap();
    c.reconcile_codex_rollouts(now() + 120_000);
    assert_eq!(c.hub.sessions["codex:auto-1"]["status"], "done");
    assert_eq!(c.hub.sessions["codex:auto-1"]["endedAt"], end_ts);
}

#[test]
fn codex_offline_stop_with_equal_timestamp_wins_over_running_memory() {
    let home = Home::new();
    let mut collector = home.collector("codex");
    let timestamp = now();
    assert!(collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":timestamp})));
    assert!(agent_studio_core::codex_recovery::record_offline_terminal(&home.0, &json!({"session_id":"tracked","turn_id":"one","hook_event_name":"Stop","timestamp":timestamp})).unwrap());
    collector.poll();
    assert_eq!(collector.hub.sessions["codex:tracked"]["status"], "done");
    assert!(!collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"PreToolUse","timestamp":timestamp})));
    assert_eq!(collector.hub.sessions["codex:tracked"]["status"], "done");
}

#[test]
fn codex_monitor_close_forgets_only_matching_round_and_next_hook_recreates_it() {
    let home = Home::new();
    let mut collector = home.collector("codex");
    let timestamp = now();
    assert!(collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":timestamp})));
    assert!(collector.ingest_hook(&json!({"session_id":"other","turn_id":"other-round","hook_event_name":"UserPromptSubmit","timestamp":timestamp})));
    assert!(collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"PreToolUse","tool_name":"request_user_input","tool_use_id":"ask","timestamp":timestamp+1})));
    assert!(collector
        .hub
        .events
        .iter()
        .any(|event| event["sessionId"] == "codex:tracked"));
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"codex","sessionId":"tracked","roundId":"stale"})
            )
            .unwrap(),
        json!({"closed":false})
    );
    assert_eq!(collector.hub.sessions["codex:tracked"]["roundId"], "one");
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"codex","sessionId":"tracked","roundId":"one"})
            )
            .unwrap(),
        json!({"closed":true})
    );
    assert!(!collector.hub.sessions.contains_key("codex:tracked"));
    assert!(!collector.live.contains_key("tracked"));
    assert!(!collector
        .hub
        .events
        .iter()
        .any(|event| event["sessionId"] == "codex:tracked" && event["roundId"] == "one"));
    assert!(collector.hub.sessions.contains_key("codex:other"));
    drop(collector);
    assert!(!agent_studio_core::codex_recovery::record_offline_terminal(&home.0, &json!({"session_id":"tracked","turn_id":"one","hook_event_name":"Stop","timestamp":timestamp+2})).unwrap());
    let mut restarted = Collector::new(home.0.clone()).unwrap();
    assert!(!restarted.hub.sessions.contains_key("codex:tracked"));
    assert!(restarted.hub.sessions.contains_key("codex:other"));
    assert!(!restarted.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"Stop","timestamp":timestamp+2})));
    assert!(restarted.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"PreToolUse","tool_name":"functions.exec","tool_use_id":"next","timestamp":timestamp+3})));
    assert_eq!(restarted.hub.sessions["codex:tracked"]["status"], "running");
}

#[test]
fn session_monitor_close_targets_only_selected_source_session_and_round() {
    let home = Home::new();
    let mut collector = home.collector("workbuddy");
    for sid in ["selected", "other"] {
        assert!(collector.ingest_workbuddy_hook(&json!({
            "session_id":sid,"hook_event_name":"UserPromptSubmit","turn_id":"round-one"
        })));
    }
    collector.hub.ingest(json!({"source":"codebuddy-ide","sessionId":"selected","type":"start","roundId":"round-one","ts":now()}));
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"codebuddy-ide","sessionId":"selected","roundId":"wrong"})
            )
            .unwrap(),
        json!({"closed":false})
    );
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"workbuddy","sessionId":"selected","roundId":"round-one"})
            )
            .unwrap(),
        json!({"closed":true})
    );
    assert!(!collector.hub.sessions.contains_key("workbuddy:selected"));
    assert!(!collector.workbuddy_live.contains_key("selected"));
    assert!(collector.hub.sessions.contains_key("workbuddy:other"));
    assert!(collector
        .hub
        .sessions
        .contains_key("codebuddy-ide:selected"));
    assert!(!collector.ingest_workbuddy_hook(
        &json!({"session_id":"selected","hook_event_name":"Stop","turn_id":"round-one"})
    ));
    assert!(!collector.hub.sessions.contains_key("workbuddy:selected"));
    assert!(collector.ingest_workbuddy_hook(
        &json!({"session_id":"selected","hook_event_name":"UserPromptSubmit","turn_id":"round-two"})
    ));
    assert_eq!(
        collector.hub.sessions["workbuddy:selected"]["roundId"],
        "round-two"
    );
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"codebuddy-ide","sessionId":"selected","roundId":"round-one"})
            )
            .unwrap(),
        json!({"closed":true})
    );
    assert!(!collector
        .hub
        .sessions
        .contains_key("codebuddy-ide:selected"));
}

#[test]
fn session_monitor_close_handles_codeg_and_custom_without_disabling_sources() {
    let home = Home::new();
    let mut collector = home.collector("codeg");
    collector.hub.ingest(
        json!({"source":"codeg","sessionId":"one","type":"start","roundId":"r1","ts":now()}),
    );
    collector.hub.ingest(
        json!({"source":"codeg","sessionId":"two","type":"start","roundId":"r2","ts":now()}),
    );
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"codeg","sessionId":"one","roundId":"r1"})
            )
            .unwrap(),
        json!({"closed":true})
    );
    assert!(!collector.hub.sessions.contains_key("codeg:one"));
    assert!(collector.hub.sessions.contains_key("codeg:two"));
    assert_eq!(collector.settings["sources"]["codeg"]["enabled"], true);

    collector.hub.ingest(json!({"source":"custom:sample","sessionId":"one","type":"start","roundId":"r1","ts":now()}));
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"custom:sample","sessionId":"one","roundId":"r1"})
            )
            .unwrap(),
        json!({"closed":true})
    );
    assert!(!collector.hub.sessions.contains_key("custom:sample:one"));
    assert!(collector
        .request(
            "session_monitor_close",
            &json!({"source":"custom:INVALID","sessionId":"one","roundId":"r1"})
        )
        .is_err());
}

#[test]
fn completed_dsh_round_stays_closed_until_a_new_turn_starts() {
    let home = Home::new();
    let sessions = home.0.join(".dsh/storages/session_projcache/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let path = sessions.join("session-dsh-close.json");
    let write = |open: bool, turn: i64, stamp: i64| {
        std::fs::write(
            &path,
            json!({
                "version":1,
                "record":{
                    "identity":{"createdAt":stamp-1000,"cwd":"/project"},
                    "rows":{
                        "title":{"val":"DSH close"},
                        "turnBoundary":{"val":{"openTurnStartSeq":if open {Some(9)} else {None},"lastTurn":turn}},
                        "sessionStats":{"val":{"lastTurn":turn}},
                        "userQuestions":{"val":{"questions":{"active":[]}}},
                        "sessionListMetadata":{"val":{"lastPromptAt":stamp}}
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    };
    write(true, 3, now());
    let mut c = home.collector("dsh");
    c.poll();
    assert_eq!(c.hub.sessions["dsh:dsh-close"]["status"], "running");
    write(false, 3, now());
    c.poll();
    let round = c.hub.sessions["dsh:dsh-close"]["roundId"].clone();
    assert_eq!(
        c.request(
            "session_monitor_close",
            &json!({"source":"dsh","sessionId":"dsh-close","roundId":round})
        )
        .unwrap(),
        json!({"closed":true})
    );
    // Even if a delayed projection still says the old turn is open, the
    // completed card that the user clicked must not come back.
    c.poll();
    assert!(!c.hub.sessions.contains_key("dsh:dsh-close"));
    write(true, 3, now() + 1);
    c.poll();
    assert!(!c.hub.sessions.contains_key("dsh:dsh-close"));
    // A genuinely new turn is allowed through immediately.
    write(true, 4, now() + 2);
    c.poll();
    assert_eq!(c.hub.sessions["dsh:dsh-close"]["status"], "running");
}

#[test]
fn codex_monitor_close_error_preserves_memory_and_recovery() {
    let home = Home::new();
    let mut collector = home.collector("codex");
    assert!(collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":now()})));
    let lock = home.0.join(".agent-studio/codex-recovery-v1.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    assert!(collector
        .request(
            "session_monitor_close",
            &json!({"source":"codex","sessionId":"tracked","roundId":"one"})
        )
        .is_err());
    assert!(collector.hub.sessions.contains_key("codex:tracked"));
    assert!(collector.live.contains_key("tracked"));
    std::fs::remove_dir(&lock).unwrap();
    assert!(Collector::new(home.0.clone())
        .unwrap()
        .hub
        .sessions
        .contains_key("codex:tracked"));
}

#[test]
fn codex_monitor_close_forgets_legacy_memory_without_a_recovery_record() {
    let home = Home::new();
    let mut collector = home.collector("codex");
    let timestamp = now();
    assert!(collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":timestamp})));
    let store = home.0.join(".agent-studio/codex-recovery-v1.json");
    std::fs::remove_file(&store).unwrap();
    assert_eq!(
        collector
            .request(
                "session_monitor_close",
                &json!({"source":"codex","sessionId":"tracked","roundId":"one"})
            )
            .unwrap(),
        json!({"closed":true})
    );
    assert!(!collector.hub.sessions.contains_key("codex:tracked"));
    assert!(!Collector::new(home.0.clone())
        .unwrap()
        .hub
        .sessions
        .contains_key("codex:tracked"));
}

#[test]
fn codex_recovery_respects_policy_path_age_and_corruption() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let timestamp = now();
    c.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":timestamp}));
    drop(c);
    let mut settings = settings::defaults();
    settings["sources"]["codex"]["path"] = json!("~/other-codex");
    atomic_json(&home.0.join(".agent-studio/settings.json"), &settings).unwrap();
    let changed = Collector::new(home.0.clone()).unwrap();
    assert!(changed.hub.sessions.is_empty());
    assert!(agent_studio_core::codex_recovery::record_offline_terminal(&home.0, &json!({"session_id":"tracked","turn_id":"one","hook_event_name":"Stop","timestamp":timestamp+1})).is_ok_and(|accepted| !accepted));
    settings["sources"]["codex"]["enabled"] = json!(false);
    atomic_json(&home.0.join(".agent-studio/settings.json"), &settings).unwrap();
    assert!(Collector::new(home.0.clone())
        .unwrap()
        .hub
        .sessions
        .is_empty());
    assert!(agent_studio_core::codex_recovery::record_offline_terminal(
        &home.0,
        &json!({"session_id":"tracked","hook_event_name":"Stop"})
    )
    .is_err());
    settings["sources"]["codex"] = json!({"enabled":true,"path":""});
    atomic_json(&home.0.join(".agent-studio/settings.json"), &settings).unwrap();
    let file = home.0.join(".agent-studio/codex-recovery-v1.json");
    std::fs::write(&file, "broken").unwrap();
    assert!(Collector::new(home.0.clone())
        .unwrap()
        .hub
        .sessions
        .is_empty());
    atomic_json(&file, &json!({"version":1,"path":"","sessions":{"tracked":{"session":{"id":"codex:tracked","source":"codex","sessionId":"tracked","roundId":"one","status":"running","updatedAt":timestamp},"live":{"roundId":"one","ended":false}}}})).unwrap();
    assert!(
        Collector::new(home.0.clone())
            .unwrap()
            .hub
            .sessions
            .is_empty(),
        "a recent but incomplete record is discarded"
    );
    atomic_json(&file, &json!({"version":1,"path":"","sessions":{"tracked":{"session":{"id":"codex:tracked","source":"codex","sessionId":"tracked","roundId":"one","status":"done","updatedAt":timestamp-3_600_001,"endedAt":timestamp-3_600_001},"live":{"roundId":"one","ended":true}}}})).unwrap();
    assert!(Collector::new(home.0.clone())
        .unwrap()
        .hub
        .sessions
        .is_empty());
}

#[test]
fn codex_recovery_preserves_the_session_host_for_click_routing() {
    let home = Home::new();
    let mut collector = home.collector("codex");
    collector.ingest_hook(&json!({
        "session_id":"terminal-thread",
        "turn_id":"one",
        "hook_event_name":"UserPromptSubmit",
        "prompt":"run locally",
        "timestamp":now(),
        "host":{
            "TERM_PROGRAM":"iTerm.app",
            "ITERM_SESSION_ID":"w0t1p0:ABC-123",
            "__CFBundleIdentifier":"com.googlecode.iterm2"
        }
    }));
    assert_eq!(
        collector.hub.sessions["codex:terminal-thread"]["hostKind"],
        "terminal"
    );
    drop(collector);
    let restored = Collector::new(home.0.clone()).unwrap();
    let session = &restored.hub.sessions["codex:terminal-thread"];
    assert_eq!(session["hostKind"], "terminal");
    assert_eq!(session["terminalBundleId"], "com.googlecode.iterm2");
    assert_eq!(session["itermSessionId"], "ABC-123");
}

#[test]
fn uninstalling_codex_clears_recovery_and_visible_sessions() {
    let home = Home::new();
    let mut collector = home.collector("codex");
    collector.ingest_hook(&json!({"session_id":"tracked","turn_id":"one","hook_event_name":"UserPromptSubmit","timestamp":now()}));
    assert!(home.0.join(".agent-studio/codex-recovery-v1.json").exists());
    collector.set_integration_automatic("codex", false).unwrap();
    assert!(collector.hub.sessions.is_empty());
    assert!(!home.0.join(".agent-studio/codex-recovery-v1.json").exists());
    assert!(Collector::new(home.0.clone())
        .unwrap()
        .hub
        .sessions
        .is_empty());
}

#[test]
fn permission_checks_do_not_generate_wait_notifications() {
    let home = Home::new();
    let mut c = home.collector("codex");
    for (event, tool, id) in [
        ("UserPromptSubmit", "", ""),
        ("PermissionRequest", "Bash", "a"),
    ] {
        c.ingest_hook(&json!({"session_id":"x","turn_id":"r","hook_event_name":event,"tool_name":tool,"tool_use_id":id}));
    }
    assert_eq!(c.hub.sessions["codex:x"]["status"], "running");
    assert_eq!(
        c.hub.sessions["codex:x"]["permissionChecks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        c.hub.sessions["codex:x"]["permissionChecks"][0]["id"],
        "perm:a"
    );
    assert!(c.hub.sessions["codex:x"]["permissionChecks"][0]["ts"].is_number());
    assert!(c.hub.snapshot()["events"].as_array().unwrap().is_empty());
    c.ingest_hook(&json!({"session_id":"x","turn_id":"r","hook_event_name":"PreToolUse","tool_name":"request_user_input","tool_use_id":"q"}));
    c.ingest_hook(&json!({"session_id":"x","turn_id":"r","hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"a"}));
    assert_eq!(c.hub.sessions["codex:x"]["status"], "wait");
    assert_eq!(c.hub.sessions["codex:x"]["permissionChecks"], json!([]));
    assert_eq!(c.hub.snapshot()["events"].as_array().unwrap().len(), 1);
}

#[test]
fn internal_codex_tasks_never_reappear_on_late_hooks() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let prompts: Vec<String> = serde_json::from_str(include_str!(
        "../../../src/monitor/codex-internal-prompts.json"
    ))
    .unwrap();
    for (i, prompt) in prompts.iter().enumerate() {
        let id = format!("internal-{i}");
        c.ingest_hook(&json!({"session_id":id,"hook_event_name":"SessionStart"}));
        assert!(!c.ingest_hook(
            &json!({"session_id":id,"hook_event_name":"UserPromptSubmit","prompt":prompt})
        ));
        for event in ["PreToolUse", "PostToolUse", "Stop", "SessionStart"] {
            assert!(!c.ingest_hook(&json!({"session_id":id,"hook_event_name":event})));
        }
        assert!(!c.hub.sessions.contains_key(&format!("codex:{id}")));
    }
    assert!(c.ingest_hook(&json!({"session_id":"user","hook_event_name":"UserPromptSubmit","prompt":"帮我实现个性化建议和 memory consolidation"})));
    assert!(c.hub.sessions.contains_key("codex:user"));
}

// 这批集成用例验证的是「宿主进程消失 → 会话被标记 aborted」，判定依赖外部 ps，只在 macOS/Linux 上启用；
// 不支持的平台上 observe() 恒为 Unknown，没有可断言的行为，故整组只在支持探测的平台上运行。
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn host_exit_marks_unfinished_sessions_aborted_and_recovers() {
    let home = Home::new();
    let mut c = home.collector("workbuddy");
    c.ingest_workbuddy_hook(&json!({
        "session_id":"s1","hook_event_name":"UserPromptSubmit","prompt":"build","timestamp":now()
    }));
    assert_eq!(c.hub.sessions["workbuddy:s1"]["status"], json!("running"));
    *c.presence_mut("workbuddy", "workbuddy").unwrap() = HostPresence::with_runner(
        "workbuddy",
        Duration::ZERO,
        2,
        Box::new(|| Ok("/sbin/launchd\n".into())),
    );
    c.presence_mut("workbuddy", "workbuddy")
        .unwrap()
        .note_hook();
    c.poll_workbuddy().unwrap();
    assert_eq!(c.hub.sessions["workbuddy:s1"]["status"], json!("running"));
    c.poll_workbuddy().unwrap();
    assert_eq!(c.hub.sessions["workbuddy:s1"]["status"], json!("aborted"));
    assert_eq!(c.hub.sessions["workbuddy:s1"]["endedBy"], json!("host"));
    assert_eq!(c.hub.sources["workbuddy"]["state"], json!("exited"));
    c.ingest_workbuddy_hook(&json!({
        "session_id":"s1","hook_event_name":"UserPromptSubmit","prompt":"again","timestamp":now()+1
    }));
    assert_eq!(c.hub.sources["workbuddy"]["state"], json!("ok"));
    assert_eq!(c.hub.sessions["workbuddy:s1"]["status"], json!("running"));
    assert!(c.hub.sessions["workbuddy:s1"]["endedBy"].is_null());
}

// The VS Code plugin shares the IDE settings file, so a session belongs to the
// host kind its hook payload named; each kind is probed and ended on its own.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const PS_NO_HOST: &str = "/sbin/launchd\n";
#[cfg(any(target_os = "macos", target_os = "linux"))]
const PS_VSCODE: &str = "/Applications/Visual Studio Code.app/Contents/MacOS/Electron\n";
#[cfg(any(target_os = "macos", target_os = "linux"))]
const PS_IDE: &str = "/Applications/CodeBuddy.app/Contents/MacOS/CodeBuddy\n";

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn ide_presence(kind: &str, output: &'static str) -> HostPresence {
    HostPresence::with_runner(kind, Duration::ZERO, 2, Box::new(move || Ok(output.into())))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn ide_hook(c: &mut Collector, client: &str, sid: &str, ts: i64) {
    assert!(c.ingest_hook(&json!({
        "agent_source":"codebuddy-ide","client":client,"session_id":sid,"cwd":"/project",
        "timestamp":ts,"hook_event_name":"UserPromptSubmit","prompt":"work"
    })));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn ide_host_kinds_are_probed_and_ended_independently() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    let t = now();
    ide_hook(&mut c, "CodeBuddyIDE", "ide", t);
    ide_hook(&mut c, "VSCode", "code", t);
    assert_eq!(
        c.hub.sessions["codebuddy-ide:ide"]["hostKind"],
        json!("codebuddy-ide")
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:code"]["hostKind"],
        json!("vscode")
    );
    // Only VS Code is still running.
    *c.presence_mut("codebuddy-ide", "codebuddy-ide").unwrap() =
        ide_presence("codebuddy-ide", PS_NO_HOST);
    *c.presence_mut("codebuddy-ide", "vscode").unwrap() = ide_presence("vscode", PS_VSCODE);
    for kind in ["codebuddy-ide", "vscode"] {
        c.presence_mut("codebuddy-ide", kind).unwrap().note_hook();
    }
    c.poll_ide().unwrap();
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("ok"));
    c.poll_ide().unwrap();
    assert_eq!(
        c.presence_mut("codebuddy-ide", "codebuddy-ide")
            .unwrap()
            .observe(),
        Presence::Gone
    );
    assert_eq!(
        c.presence_mut("codebuddy-ide", "vscode").unwrap().observe(),
        Presence::Alive
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:ide"]["status"],
        json!("aborted")
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:ide"]["endedBy"],
        json!("host")
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:code"]["status"],
        json!("running")
    );
    assert!(c.hub.sessions["codebuddy-ide:code"]["endedBy"].is_null());
    // A live kind keeps the source connected even while its sibling exited.
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("ok"));
    assert_eq!(
        c.hub.sources["codebuddy-ide"]["detail"],
        json!("已连接 CodeBuddy Hook（不读取会话文件）")
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn ide_exit_names_only_the_exited_kind() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    ide_hook(&mut c, "CodeBuddyIDE", "ide", now());
    *c.presence_mut("codebuddy-ide", "codebuddy-ide").unwrap() =
        ide_presence("codebuddy-ide", PS_NO_HOST);
    // The VS Code kind never saw a hook: it must stay unknown and unmentioned.
    *c.presence_mut("codebuddy-ide", "vscode").unwrap() = ide_presence("vscode", PS_NO_HOST);
    c.presence_mut("codebuddy-ide", "codebuddy-ide")
        .unwrap()
        .note_hook();
    c.poll_ide().unwrap();
    c.poll_ide().unwrap();
    assert_eq!(
        c.hub.sessions["codebuddy-ide:ide"]["status"],
        json!("aborted")
    );
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("exited"));
    assert_eq!(
        c.hub.sources["codebuddy-ide"]["detail"],
        json!("CodeBuddy IDE 已退出，未完成的任务已标记中止")
    );
    assert_eq!(
        c.presence_mut("codebuddy-ide", "vscode").unwrap().observe(),
        Presence::Unknown
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn vscode_exit_names_only_the_exited_kind() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    ide_hook(&mut c, "VSCode", "code", now());
    *c.presence_mut("codebuddy-ide", "vscode").unwrap() = ide_presence("vscode", PS_NO_HOST);
    *c.presence_mut("codebuddy-ide", "codebuddy-ide").unwrap() =
        ide_presence("codebuddy-ide", PS_NO_HOST);
    c.presence_mut("codebuddy-ide", "vscode")
        .unwrap()
        .note_hook();
    c.poll_ide().unwrap();
    c.poll_ide().unwrap();
    assert_eq!(
        c.hub.sessions["codebuddy-ide:code"]["status"],
        json!("aborted")
    );
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("exited"));
    assert_eq!(
        c.hub.sources["codebuddy-ide"]["detail"],
        json!("VS Code 已退出，未完成的任务已标记中止")
    );
    assert_eq!(
        c.presence_mut("codebuddy-ide", "codebuddy-ide")
            .unwrap()
            .observe(),
        Presence::Unknown
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn vscode_exit_ends_only_vscode_sessions() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    let t = now();
    ide_hook(&mut c, "CodeBuddyIDE", "ide", t);
    ide_hook(&mut c, "VSCode", "code", t);
    *c.presence_mut("codebuddy-ide", "vscode").unwrap() = ide_presence("vscode", PS_NO_HOST);
    *c.presence_mut("codebuddy-ide", "codebuddy-ide").unwrap() =
        ide_presence("codebuddy-ide", PS_IDE);
    for kind in ["codebuddy-ide", "vscode"] {
        c.presence_mut("codebuddy-ide", kind).unwrap().note_hook();
    }
    c.poll_ide().unwrap();
    c.poll_ide().unwrap();
    assert_eq!(
        c.hub.sessions["codebuddy-ide:code"]["status"],
        json!("aborted")
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:code"]["endedBy"],
        json!("host")
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:ide"]["status"],
        json!("running")
    );
    assert!(c.hub.sessions["codebuddy-ide:ide"]["endedBy"].is_null());
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("ok"));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn both_kinds_gone_reports_once_for_both() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    let t = now();
    ide_hook(&mut c, "CodeBuddyIDE", "ide", t);
    ide_hook(&mut c, "VSCode", "code", t);
    for kind in ["codebuddy-ide", "vscode"] {
        *c.presence_mut("codebuddy-ide", kind).unwrap() = ide_presence(kind, PS_NO_HOST);
        c.presence_mut("codebuddy-ide", kind).unwrap().note_hook();
    }
    c.poll_ide().unwrap();
    c.poll_ide().unwrap();
    assert_eq!(
        c.hub.sessions["codebuddy-ide:ide"]["status"],
        json!("aborted")
    );
    assert_eq!(
        c.hub.sessions["codebuddy-ide:code"]["status"],
        json!("aborted")
    );
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("exited"));
    assert_eq!(
        c.hub.sources["codebuddy-ide"]["detail"],
        json!("CodeBuddy IDE 与 VS Code 已退出，未完成的任务已标记中止")
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn unhooked_host_kinds_never_conclude_an_exit() {
    let home = Home::new();
    let mut c = home.collector("codebuddy-ide");
    for kind in ["codebuddy-ide", "vscode"] {
        *c.presence_mut("codebuddy-ide", kind).unwrap() = ide_presence(kind, PS_NO_HOST);
    }
    c.poll_ide().unwrap();
    c.poll_ide().unwrap();
    assert_eq!(c.hub.sources["codebuddy-ide"]["state"], json!("ok"));
    assert_eq!(
        c.hub.sources["codebuddy-ide"]["detail"],
        json!("等待新的 CodeBuddy Hook；不恢复历史会话")
    );
    assert!(c.hub.sessions.is_empty());
}

#[test]
fn codex_async_questions_wait_and_clear_by_reply_prompt_or_end() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let mut ts = now();
    let mut hook = |c: &mut Collector, p: serde_json::Value| {
        ts += 1;
        c.ingest_hook(&agent_studio_core::merge(
            json!({"session_id":"x","turn_id":"r","timestamp":ts}),
            p,
        ));
    };
    let reply = |tool: &str| {
        json!({"hook_event_name":"UserPromptSubmit","prompt":format!(
            "<send_user_message_question_reply>\n{}\n</send_user_message_question_reply>",
            json!([{"questionItemId":json!([tool, tool, 0]).to_string(),"answer":"甲"}]).to_string())})
    };
    hook(
        &mut c,
        json!({"hook_event_name":"UserPromptSubmit","prompt":"Start"}),
    );
    // Async questions now notify like synchronous ones, and their own completion
    // must not clear them.
    for tool in [
        "request_user_input_async",
        "functions.request_user_input_async",
        "mcp__codex__request_user_input_async",
    ] {
        hook(
            &mut c,
            json!({
                "hook_event_name":"PreToolUse","tool_name":tool,"tool_use_id":tool,
                "tool_input":{"questions":[{"title":"偏好","options":[{"label":"A","description":"甲"}]}]}
            }),
        );
        assert_eq!(c.hub.sessions["codex:x"]["status"], "wait");
        let pending = c.hub.sessions["codex:x"]["pending"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["id"], tool);
        assert_eq!(pending[0]["optional"], json!(true));
        assert_eq!(pending[0]["text"], "偏好");
        assert_eq!(
            pending[0]["questions"][0]["options"][0]["description"],
            "甲"
        );
        hook(
            &mut c,
            json!({"hook_event_name":"PostToolUse","tool_name":tool,"tool_use_id":tool}),
        );
        assert_eq!(
            c.hub.sessions["codex:x"]["pending"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // The answer envelope clears exactly that call and never titles the session.
        hook(&mut c, reply(tool));
        assert_eq!(c.hub.sessions["codex:x"]["pending"], json!([]));
        assert_eq!(c.hub.sessions["codex:x"]["status"], "running");
        assert_eq!(c.hub.sessions["codex:x"]["title"], "Start");
    }
    // A synchronous question survives an async completion; only a real prompt
    // clears the unanswered async item, and only it is optional.
    hook(
        &mut c,
        json!({"hook_event_name":"PreToolUse","tool_name":"functions.request_user_input","tool_use_id":"sync"}),
    );
    hook(
        &mut c,
        json!({"hook_event_name":"PreToolUse","tool_name":"functions.request_user_input_async","tool_use_id":"waiting"}),
    );
    hook(
        &mut c,
        json!({"hook_event_name":"PostToolUse","tool_name":"functions.request_user_input_async","tool_use_id":"waiting"}),
    );
    let pending = c.hub.sessions["codex:x"]["pending"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0]["id"], "sync");
    assert_eq!(pending[0]["optional"], json!(null));
    assert_eq!(pending[1]["id"], "waiting");
    assert_eq!(pending[1]["optional"], json!(true));
    // Another internal envelope is neither a title nor an answer.
    hook(
        &mut c,
        json!({"hook_event_name":"UserPromptSubmit","prompt":"<in-app-browser-context url=\"x\">ctx</in-app-browser-context>"}),
    );
    assert_eq!(
        c.hub.sessions["codex:x"]["pending"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(c.hub.sessions["codex:x"]["title"], "Start");
    hook(
        &mut c,
        json!({"hook_event_name":"UserPromptSubmit","prompt":"Continue"}),
    );
    let pending = c.hub.sessions["codex:x"]["pending"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["id"], "sync");
    assert_eq!(c.hub.sessions["codex:x"]["title"], "Continue");
    // Missing tool_input falls back to the generic wait copy.
    hook(
        &mut c,
        json!({"hook_event_name":"PreToolUse","tool_name":"functions.request_user_input_async","tool_use_id":"bare"}),
    );
    assert_eq!(
        c.hub.sessions["codex:x"]["pending"][1]["text"],
        "等待用户输入"
    );
    // An empty prompt is not a real message: it neither titles nor answers.
    hook(
        &mut c,
        json!({"hook_event_name":"UserPromptSubmit","prompt":"   "}),
    );
    assert_eq!(
        c.hub.sessions["codex:x"]["pending"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(c.hub.sessions["codex:x"]["title"], "Continue");
    // One envelope can clear several call ids at once.
    hook(
        &mut c,
        json!({"hook_event_name":"PreToolUse","tool_name":"functions.request_user_input_async","tool_use_id":"second"}),
    );
    let multi = json!([
        {"questionItemId": json!(["functions.request_user_input_async","bare",0]).to_string(), "answer":"A"},
        {"questionItemId": json!(["functions.request_user_input_async","second",1]).to_string(), "answer":"B"}
    ]);
    hook(
        &mut c,
        json!({"hook_event_name":"UserPromptSubmit","prompt":format!(
            "<send_user_message_question_reply>\n{multi}\n</send_user_message_question_reply>"
        )}),
    );
    let pending = c.hub.sessions["codex:x"]["pending"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["id"], "sync");
    // Evicting call bookkeeping must not keep an unanswered async wait.
    hook(
        &mut c,
        json!({"hook_event_name":"PreToolUse","tool_name":"functions.request_user_input_async","tool_use_id":"gone"}),
    );
    c.live.get_mut("x").unwrap()["calls"] = json!({});
    hook(
        &mut c,
        json!({"hook_event_name":"UserPromptSubmit","prompt":"Still here"}),
    );
    let pending = c.hub.sessions["codex:x"]["pending"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["id"], "sync");
    assert_eq!(c.hub.sessions["codex:x"]["title"], "Still here");
    // The round end clears what is left.
    hook(&mut c, json!({"hook_event_name":"Stop"}));
    assert_eq!(c.hub.sessions["codex:x"]["status"], "done");
    assert_eq!(c.hub.sessions["codex:x"]["pending"], json!([]));
}

#[test]
fn optional_waits_expire_lazily_without_clearing_synchronous_items() {
    let mut h = Hub::new();
    let t = now();
    for ev in [
        json!({"type":"start","roundId":"r","ts":t}),
        json!({"type":"wait","callId":"expired","tool":"ask","text":"旧问题","optional":true,"roundId":"r","ts":t-61_000}),
        json!({"type":"wait","callId":"live","tool":"ask","text":"新问题","optional":true,"roundId":"r","ts":t-30_000}),
        json!({"type":"wait","callId":"sync","tool":"ask","text":"同步问题","roundId":"r","ts":t-90_000}),
    ] {
        h.ingest(agent_studio_core::merge(
            json!({"source":"codex","sessionId":"x"}),
            ev,
        ));
    }
    let s = h.snapshot()["sessions"][0].clone();
    assert_eq!(s["status"], "wait");
    assert_eq!(s["pending"].as_array().unwrap().len(), 2);
    assert_eq!(s["pending"][0]["id"], "live");
    assert_eq!(s["pending"][0]["optional"], json!(true));
    assert_eq!(s["pending"][1]["id"], "sync");
    assert_eq!(s["pending"][1]["optional"], json!(null));
    // Expiry is decided on read, so the stored round still holds the old item.
    assert_eq!(
        h.sessions["codex:x"]["pending"].as_array().unwrap().len(),
        3
    );
    let mut only = Hub::new();
    for ev in [
        json!({"type":"start","roundId":"r","ts":t}),
        json!({"type":"wait","callId":"expired","tool":"ask","text":"旧问题","optional":true,"roundId":"r","ts":t-61_000}),
    ] {
        only.ingest(agent_studio_core::merge(
            json!({"source":"codex","sessionId":"y"}),
            ev,
        ));
    }
    let expired = only.snapshot()["sessions"][0].clone();
    assert_eq!(expired["status"], "running");
    assert_eq!(expired["pending"], json!([]));
    assert_eq!(
        only.sessions["codex:y"]["pending"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

const OBSERVED_MEMORY_PROMPT: &str = "Consolidate the supplied rollout summaries into `memory_summary.md` so another agent understands the user, finds relevant prior work, and continues correctly.";

#[test]
fn observed_memory_prompt_is_suppressed_with_whitespace_and_late_hooks() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let prompt = format!(
        "  {}\nAdditional summaries follow.",
        OBSERVED_MEMORY_PROMPT.replace(' ', "\n\t")
    );
    assert!(!c.ingest_hook(
        &json!({"session_id":"memory","hook_event_name":"UserPromptSubmit","prompt":prompt})
    ));
    for event in [
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "Stop",
        "Interrupt",
        "SessionEnd",
        "SessionStart",
    ] {
        assert!(!c.ingest_hook(&json!({"session_id":"memory","hook_event_name":event,"tool_name":"request_user_input","tool_use_id":"late"})));
    }
    assert!(c.hub.sessions.is_empty());
    assert!(c.hub.snapshot()["events"].as_array().unwrap().is_empty());
    for (i, prompt) in [
        "帮我整理 memory_summary.md".to_owned(),
        format!("Explain this: {OBSERVED_MEMORY_PROMPT}"),
        "Consolidate the supplied rollout summaries for my project".to_owned(),
    ]
    .iter()
    .enumerate()
    {
        assert!(c.ingest_hook(&json!({"session_id":format!("user-{i}"),"hook_event_name":"UserPromptSubmit","prompt":prompt})));
    }
    assert_eq!(c.hub.sessions.len(), 3);
}

#[test]
fn legacy_memory_recovery_is_hidden_before_late_hooks() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let timestamp = now();
    // Build a valid old-runtime recovery record without passing its prompt
    // through the updated ingestion filter.
    for sid in ["memory", "user"] {
        c.ingest_hook(&json!({"session_id":sid,"turn_id":"one","hook_event_name":"UserPromptSubmit","prompt":"ordinary user task","timestamp":timestamp}));
        c.ingest_hook(&json!({"session_id":sid,"turn_id":"one","hook_event_name":"Stop","timestamp":timestamp+1}));
    }
    let store = home.0.join(".agent-studio/codex-recovery-v1.json");
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    data["sessions"]["memory"]["session"]["title"] = json!(OBSERVED_MEMORY_PROMPT);
    data["sessions"]["user"]["session"]["title"] =
        json!(format!("Explain this: {OBSERVED_MEMORY_PROMPT}"));
    atomic_json(&store, &data).unwrap();
    drop(c);
    let mut restored = Collector::new(home.0.clone()).unwrap();
    assert!(!restored.hub.sessions.contains_key("codex:memory"));
    assert!(restored.hub.sessions.contains_key("codex:user"));
    assert_eq!(restored.live["memory"]["internal"], true);
    for event in [
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "Stop",
        "SessionStart",
    ] {
        assert!(!restored.ingest_hook(&json!({"session_id":"memory","hook_event_name":event,"tool_name":"request_user_input","tool_use_id":"late"})));
        assert!(!restored.hub.sessions.contains_key("codex:memory"));
    }
    assert_eq!(restored.hub.sessions.len(), 1);
    assert!(restored.hub.snapshot()["events"]
        .as_array()
        .unwrap()
        .is_empty());
    drop(restored);
    let mut again = Collector::new(home.0.clone()).unwrap();
    assert!(again.hub.sessions.contains_key("codex:user"));
    assert!(!again.ingest_hook(&json!({"session_id":"memory","hook_event_name":"PreToolUse","tool_name":"request_user_input","tool_use_id":"later"})));
    assert!(!again.ingest_hook(&json!({"session_id":"memory","hook_event_name":"Stop"})));
    assert!(!again.hub.sessions.contains_key("codex:memory"));
    // Recognition evidence retains the original bounded expiry time.
    let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    assert_eq!(after["sessions"]["memory"], data["sessions"]["memory"]);
}


fn write_automation_transcript(home: &Home, sid: &str) -> std::path::PathBuf {
    let path = home.0.join(format!("rollout-{sid}.jsonl"));
    std::fs::write(
        &path,
        format!(
            "{}\n",
            json!({"type":"session_meta","payload":{"id":sid,"originator":"Codex Desktop","thread_source":"automation"}})
        ),
    )
    .unwrap();
    path
}

#[test]
fn codex_automation_thread_manual_followup_after_done_starts_new_round() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now();
    let transcript = write_automation_transcript(&home, "auto-manual");
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-manual","turn_id":"turn-1","hook_event_name":"UserPromptSubmit",
        "transcript_path":transcript,"prompt":"帮我审查翻译","timestamp":t
    })));
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-manual","turn_id":"turn-1","hook_event_name":"Stop","timestamp":t+1_000
    })));
    assert_eq!(c.hub.sessions["codex:auto-manual"]["status"], "done");

    assert!(c.ingest_hook(&json!({
        "session_id":"auto-manual","turn_id":"turn-2","hook_event_name":"UserPromptSubmit",
        "transcript_path":transcript,"prompt":"开始修","timestamp":t+30_000
    })));
    assert_eq!(c.hub.sessions["codex:auto-manual"]["status"], "running");
    assert_eq!(c.hub.sessions["codex:auto-manual"]["roundId"], "turn-2");
    assert_eq!(c.hub.sessions["codex:auto-manual"]["title"], "开始修");
    assert_eq!(c.hub.sessions["codex:auto-manual"]["startedAt"], t+30_000);
    assert_eq!(c.live["auto-manual"]["roundId"], "turn-2");
    assert_eq!(c.live["auto-manual"]["turnId"], "turn-2");

    assert!(c.ingest_hook(&json!({
        "session_id":"auto-manual","turn_id":"turn-2","hook_event_name":"PreToolUse",
        "tool_name":"exec_command","tool_use_id":"cmd-1","timestamp":t+31_000
    })));
    assert_eq!(c.hub.sessions["codex:auto-manual"]["status"], "running");
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-manual","turn_id":"turn-2","hook_event_name":"Stop","timestamp":t+32_000
    })));
    assert_eq!(c.hub.sessions["codex:auto-manual"]["status"], "done");
    assert_eq!(c.hub.sessions["codex:auto-manual"]["endedAt"], t+32_000);
}

#[test]
fn codex_automation_done_card_monitor_close_then_followup_recreates_and_persists() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now();
    let transcript = write_automation_transcript(&home, "auto-close");
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-close","turn_id":"turn-1","hook_event_name":"UserPromptSubmit",
        "transcript_path":transcript,"prompt":"审查一下","timestamp":t
    })));
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-close","turn_id":"turn-1","hook_event_name":"Stop","timestamp":t+1_000
    })));
    let closed = c
        .request(
            "session_monitor_close",
            &json!({"source":"codex","sessionId":"auto-close","roundId":"turn-1"}),
        )
        .unwrap();
    assert_eq!(closed["closed"], true);
    assert!(!c.hub.sessions.contains_key("codex:auto-close"));
    assert!(c.live.get("auto-close").is_none());

    assert!(c.ingest_hook(&json!({
        "session_id":"auto-close","turn_id":"turn-2","hook_event_name":"UserPromptSubmit",
        "transcript_path":transcript,"prompt":"开始修","timestamp":t+10_000
    })));
    let session = &c.hub.sessions["codex:auto-close"];
    assert_eq!(session["status"], "running");
    assert_eq!(session["roundId"], "turn-2");
    assert_eq!(session["title"], "开始修");
    assert_eq!(c.live["auto-close"]["roundId"], "turn-2");
    assert!(
        agent_studio_core::codex_recovery::save(
            &home.0,
            &c.settings,
            &c.integrations,
            "auto-close",
            session,
            &c.live["auto-close"],
        )
        .is_ok()
    );
    let loaded = agent_studio_core::codex_recovery::load(&home.0, &c.settings, &c.integrations);
    assert!(loaded
        .iter()
        .any(|r| r["session"]["sessionId"] == "auto-close" && r["session"]["roundId"] == "turn-2"));
}

#[test]
fn codex_automation_orphan_tool_and_stop_hooks_recover_empty_live_round() {
    let home = Home::new();
    let mut c = home.collector("codex");
    let t = now();
    c.live.insert(
        "auto-orphan".to_owned(),
        json!({"roundId":"","cwd":"","calls":{},"permissions":[],"automation":true}),
    );
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-orphan","turn_id":"turn-orphan","hook_event_name":"PreToolUse",
        "tool_name":"exec_command","tool_use_id":"tool-1","timestamp":t
    })));
    assert_eq!(c.hub.sessions["codex:auto-orphan"]["roundId"], "turn-orphan");
    assert_eq!(c.hub.sessions["codex:auto-orphan"]["status"], "running");
    assert!(c.ingest_hook(&json!({
        "session_id":"auto-orphan","turn_id":"turn-orphan","hook_event_name":"Stop",
        "timestamp":t+5_000
    })));
    assert_eq!(c.hub.sessions["codex:auto-orphan"]["status"], "done");
}
