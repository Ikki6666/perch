//! Read-only host metadata for choosing the client that owns a session.
//!
//! A session id alone cannot tell whether a Codex thread was started by the
//! desktop app or by a CLI in a terminal. Hooks carry a small allow-listed
//! environment snapshot, and Codex additionally exposes its originator in the
//! first rollout record. Neither path reads conversation content.
use serde_json::{json, Map, Value};
use std::io::Read;

fn bounded(value: &Value, limit: usize) -> Option<String> {
    let value = value.as_str()?.trim();
    if value.is_empty() || value.len() > 2048 {
        return None;
    }
    let value: String = value
        .chars()
        .filter(|character| !character.is_control())
        .take(limit)
        .collect();
    (!value.is_empty()).then_some(value)
}

fn put(output: &mut Map<String, Value>, key: &str, value: Option<String>) {
    if let Some(value) = value {
        output.insert(key.to_owned(), json!(value));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexSessionMeta {
    pub originator: Option<String>,
    pub thread_source: Option<String>,
}

/// Codex writes one `session_meta` object as the first rollout record. Only
/// this bounded prefix is read once; transcript messages are never parsed.
pub fn codex_session_meta(payload: &Value) -> Option<CodexSessionMeta> {
    let path = bounded(&payload["transcript_path"], 1024)?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(64 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let line = bytes.split(|byte| *byte == b'\n').next()?;
    let record: Value = serde_json::from_slice(line).ok()?;
    if record["type"] != "session_meta" {
        return None;
    }
    let field = |key: &str, max: usize| {
        record["payload"][key]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.chars().take(max).collect::<String>())
    };
    Some(CodexSessionMeta {
        originator: field("originator", 80),
        thread_source: field("thread_source", 40),
    })
}

pub fn codex_originator(payload: &Value) -> Option<String> {
    codex_session_meta(payload).and_then(|meta| meta.originator)
}

fn originator_kind(originator: &str) -> Option<&'static str> {
    let value = originator.to_ascii_lowercase();
    if value.contains("t3") {
        Some("t3")
    } else if value.contains("orca") {
        Some("orca")
    } else if value.contains("desktop") {
        Some("desktop")
    } else if value.contains("tui") || value.contains("exec") || value.contains("cli") {
        Some("terminal")
    } else {
        None
    }
}

fn desktop_bundle(source: &str, bundle: &str) -> bool {
    match source {
        "codex" => matches!(bundle, "com.openai.codex" | "com.openai.codex.helper"),
        "workbuddy" => matches!(
            bundle,
            "com.tencent.workbuddy.mac" | "com.workbuddy.workbuddy-ai" | "com.workbuddy.workbuddy"
        ),
        "dsh" => bundle == "com.deepseek.dsh",
        "codebuddy-ide" => matches!(
            bundle,
            "com.tencent.codebuddy" | "com.tencent.codebuddycn" | "com.tencent.codebuddy.cn"
        ),
        _ => false,
    }
}

fn terminal_identity(environment: &Map<String, Value>) -> (Option<String>, Option<&'static str>) {
    if environment.get("ITERM_SESSION_ID").is_some() {
        return (Some("com.googlecode.iterm2".into()), Some("iTerm2"));
    }
    if environment.get("KITTY_WINDOW_ID").is_some() {
        return (Some("net.kovidgoyal.kitty".into()), Some("kitty"));
    }
    if environment.get("WEZTERM_PANE").is_some() {
        return (Some("com.github.wez.wezterm".into()), Some("WezTerm"));
    }
    if environment.get("VSCODE_PID").is_some() || environment.get("VSCODE_IPC_HOOK_CLI").is_some() {
        return (
            Some("com.microsoft.VSCode".into()),
            Some("Visual Studio Code"),
        );
    }
    if environment.get("WARP_FOCUS_URL").is_some()
        || environment.get("WARP_TERMINAL_SESSION_UUID").is_some()
        || environment.get("WARP_IS_LOCAL_SHELL_SESSION").is_some()
    {
        return (Some("dev.warp.Warp-Stable".into()), Some("Warp"));
    }
    let program = environment
        .get("TERM_PROGRAM")
        .and_then(Value::as_str)
        .unwrap_or("");
    match program.to_ascii_lowercase().as_str() {
        "iterm.app" => (Some("com.googlecode.iterm2".into()), Some("iTerm2")),
        "apple_terminal" => (Some("com.apple.Terminal".into()), Some("Terminal")),
        "warpterminal" => (Some("dev.warp.Warp-Stable".into()), Some("Warp")),
        "wezterm" => (Some("com.github.wez.wezterm".into()), Some("WezTerm")),
        "ghostty" => (Some("com.mitchellh.ghostty".into()), Some("Ghostty")),
        "kitty" => (Some("net.kovidgoyal.kitty".into()), Some("kitty")),
        "vscode" => (
            Some("com.microsoft.VSCode".into()),
            Some("Visual Studio Code"),
        ),
        "zed" => (Some("dev.zed.Zed".into()), Some("Zed")),
        "orca" => (Some("com.stablyai.orca".into()), Some("Orca")),
        "cursor" => (
            Some("com.todesktop.230313mzl4w4u92".into()),
            Some("Cursor"),
        ),
        "windsurf" => (
            Some("com.exafunction.windsurf".into()),
            Some("Windsurf"),
        ),
        "vscodium" => (Some("com.vscodium.codium".into()), Some("VSCodium")),
        "qoder" => (Some("com.qoder.ide".into()), Some("Qoder IDE")),
        "qoder-desktop" => (Some("com.qoder.app".into()), Some("Qoder")),
        "alacritty" => (Some("org.alacritty".into()), Some("Alacritty")),
        "hyper" => (Some("com.vercel.hyper".into()), Some("Hyper")),
        _ => (None, None),
    }
}

/// Warp exports a channel-aware focus scheme (`warp://session/<id>` and its
/// preview variants) plus a bare terminal UUID. Only a real session URL is
/// accepted; anything else must not reach `open`.
pub fn warp_focus_url(value: &str) -> Option<String> {
    let value = value.trim();
    let (scheme, rest) = value.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !scheme.starts_with("warp")
        || scheme.len() > 16
        || !scheme.chars().all(|character| character.is_ascii_alphabetic())
    {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let id = rest.strip_prefix("session/")?;
    let hex: String = id.chars().filter(|character| *character != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("{scheme}://session/{hex}"))
}

fn warp_uuid_url(value: &str) -> Option<String> {
    let hex: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    if hex.len() != 32 || !hex.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("warp://session/{hex}"))
}

fn terminal_tty(value: &str) -> Option<String> {
    let value = value.trim();
    let digits = value.strip_prefix("/dev/ttys")?;
    (!digits.is_empty()
        && digits.len() <= 6
        && digits.chars().all(|character| character.is_ascii_digit()))
    .then(|| format!("/dev/ttys{digits}"))
}

/// Convert an allow-listed hook environment into the small set of fields the
/// UI and native focus command need. Unknown hosts stay unknown; they are not
/// guessed to be the desktop app.
pub fn hook_metadata(source: &str, payload: &Value, originator: Option<&str>) -> Value {
    if source == "codebuddy-ide" {
        // This adapter already owns `hostKind` (`vscode` vs the IDE).
        return json!({});
    }
    let empty = Map::new();
    let environment = payload["host"].as_object().unwrap_or(&empty);
    let bundle = bounded(&payload["host"]["__CFBundleIdentifier"], 200);
    let has_terminal_signal = [
        "TERM_PROGRAM",
        "ITERM_SESSION_ID",
        "TERM_SESSION_ID",
        "TMUX",
        "TMUX_PANE",
        "KITTY_WINDOW_ID",
        "WEZTERM_PANE",
        "VSCODE_PID",
        "VSCODE_IPC_HOOK_CLI",
        "WARP_IS_LOCAL_SHELL_SESSION",
        "WARP_FOCUS_URL",
        "WARP_TERMINAL_SESSION_UUID",
        "ZELLIJ_PANE_ID",
        "CMUX_SURFACE_ID",
        "ORCA_TERMINAL_HANDLE",
    ]
    .iter()
    .any(|key| {
        environment
            .get(*key)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    });

    let mut kind = originator.and_then(originator_kind).map(str::to_owned);
    if kind.is_none() {
        if let Some(bundle) = bundle.as_deref() {
            if desktop_bundle(source, bundle) {
                kind = Some(
                    if has_terminal_signal && source != "workbuddy" {
                        "terminal"
                    } else {
                        "desktop"
                    }
                    .into(),
                );
            } else if has_terminal_signal {
                kind = Some("terminal".into());
            }
        } else if has_terminal_signal {
            kind = Some("terminal".into());
        }
    }
    if kind.is_none() && source == "workbuddy" {
        kind = Some("desktop".into());
    }
    let Some(kind) = kind else {
        return json!({});
    };
    let mut output = Map::new();
    output.insert("hostKind".into(), json!(kind));

    if kind == "terminal" {
        let (derived_bundle, derived_name) = terminal_identity(environment);
        put(&mut output, "terminalBundleId", bundle.or(derived_bundle));
        put(&mut output, "terminalApp", derived_name.map(str::to_owned));
        put(
            &mut output,
            "itermSessionId",
            bounded(&payload["host"]["ITERM_SESSION_ID"], 200).map(|value| {
                value
                    .rsplit_once(':')
                    .map(|(_, guid)| guid.to_owned())
                    .unwrap_or(value)
            }),
        );
        put(
            &mut output,
            "terminalFocusUrl",
            bounded(&payload["host"]["WARP_FOCUS_URL"], 600)
                .and_then(|value| warp_focus_url(&value))
                .or_else(|| {
                    bounded(&payload["host"]["WARP_TERMINAL_SESSION_UUID"], 80)
                        .and_then(|value| warp_uuid_url(&value))
                }),
        );
        put(
            &mut output,
            "terminalTty",
            bounded(&payload["host"]["__AGENT_HUB_TTY"], 60).and_then(|value| terminal_tty(&value)),
        );
        put(
            &mut output,
            "tmuxSocket",
            bounded(&payload["host"]["TMUX"], 500),
        );
        put(
            &mut output,
            "tmuxPane",
            bounded(&payload["host"]["TMUX_PANE"], 80),
        );
        put(
            &mut output,
            "kittyWindowId",
            bounded(&payload["host"]["KITTY_WINDOW_ID"], 80),
        );
        put(
            &mut output,
            "kittyListenOn",
            bounded(&payload["host"]["KITTY_LISTEN_ON"], 500),
        );
        put(
            &mut output,
            "weztermPane",
            bounded(&payload["host"]["WEZTERM_PANE"], 80),
        );
        put(
            &mut output,
            "zellijPaneId",
            bounded(&payload["host"]["ZELLIJ_PANE_ID"], 80),
        );
        put(
            &mut output,
            "zellijSessionName",
            bounded(&payload["host"]["ZELLIJ_SESSION_NAME"], 120),
        );
        put(
            &mut output,
            "cmuxSurfaceId",
            bounded(&payload["host"]["CMUX_SURFACE_ID"], 160),
        );
        put(
            &mut output,
            "orcaTerminalHandle",
            bounded(&payload["host"]["ORCA_TERMINAL_HANDLE"], 160),
        );
    } else if let Some(application_bundle) = match kind.as_str() {
        "t3" => Some("com.t3tools.t3code"),
        "orca" => Some("com.stablyai.orca"),
        _ => None,
    } {
        put(
            &mut output,
            "applicationBundle",
            Some(application_bundle.to_owned()),
        );
    }
    Value::Object(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(host: Value) -> Value {
        json!({"host": host})
    }

    #[test]
    fn codex_originator_separates_desktop_and_terminal_cli() {
        assert_eq!(originator_kind("Codex Desktop"), Some("desktop"));
        assert_eq!(originator_kind("codex-tui"), Some("terminal"));
        assert_eq!(originator_kind("codex_exec"), Some("terminal"));
        assert_eq!(originator_kind("T3 Code"), Some("t3"));
        assert_eq!(originator_kind("orca_desktop"), Some("orca"));
    }

    #[test]
    fn terminal_environment_is_reduced_to_allow_listed_fields() {
        let metadata = hook_metadata(
            "codex",
            &payload(json!({
                "TERM_PROGRAM": "iTerm.app",
                "ITERM_SESSION_ID": "w0t1p0:ABC-123",
                "__CFBundleIdentifier": "com.googlecode.iterm2",
                "SECRET_TOKEN": "never copied"
            })),
            Some("codex-tui"),
        );
        assert_eq!(metadata["hostKind"], "terminal");
        assert_eq!(metadata["terminalBundleId"], "com.googlecode.iterm2");
        assert_eq!(metadata["itermSessionId"], "ABC-123");
        assert_eq!(metadata["terminalApp"], "iTerm2");
        assert!(metadata.get("SECRET_TOKEN").is_none());
        assert!(metadata["host"].is_null());
    }

    #[test]
    fn desktop_bundle_wins_over_a_cli_originator_and_terminal_details_stay_optional() {
        let metadata = hook_metadata(
            "workbuddy",
            &payload(json!({"__CFBundleIdentifier": "com.tencent.workbuddy.mac"})),
            None,
        );
        assert_eq!(metadata, json!({"hostKind": "desktop"}));
        let metadata = hook_metadata("dsh", &payload(json!({})), None);
        assert_eq!(metadata, json!({}));
    }

    #[test]
    fn warp_uuid_and_tty_are_normalized_for_the_focus_command() {
        let metadata = hook_metadata(
            "codex",
            &payload(json!({
                "TERM_PROGRAM": "WarpTerminal",
                "__CFBundleIdentifier": "dev.warp.Warp-Stable",
                "WARP_TERMINAL_SESSION_UUID": "01234567-89ab-cdef-0123-456789abcdef",
                "__AGENT_HUB_TTY": "/dev/ttys004"
            })),
            Some("codex-tui"),
        );
        assert_eq!(metadata["terminalBundleId"], "dev.warp.Warp-Stable");
        assert_eq!(
            metadata["terminalFocusUrl"],
            "warp://session/0123456789abcdef0123456789abcdef"
        );
        assert_eq!(metadata["terminalTty"], "/dev/ttys004");
        let spoof = hook_metadata(
            "codex",
            &payload(json!({
                "TERM_PROGRAM": "WarpTerminal",
                "WARP_FOCUS_URL": "warp://open?command=rm"
            })),
            Some("codex-tui"),
        );
        assert!(spoof.get("terminalFocusUrl").is_none());
    }

    #[test]
    fn codex_originator_reads_only_the_first_bounded_session_meta_record() {
        let directory = std::env::temp_dir().join(format!(
            "agent-hub-host-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let transcript = directory.join("rollout.jsonl");
        std::fs::write(
            &transcript,
            concat!(
                "{\"type\":\"session_meta\",\"payload\":{\"originator\":\"Codex Desktop\",\"source\":\"vscode\",\"content\":\"not retained\"}}\n",
                "{\"type\":\"response_item\",\"payload\":{\"content\":\"private conversation\"}}\n"
            ),
        )
        .unwrap();
        let payload = json!({"transcript_path": transcript});
        assert_eq!(codex_originator(&payload).as_deref(), Some("Codex Desktop"));
        assert!(
            hook_metadata("codex", &payload, codex_originator(&payload).as_deref())["hostKind"]
                == "desktop"
        );
        std::fs::write(&transcript, "{\"type\":\"response_item\"}\n").unwrap();
        assert_eq!(codex_originator(&payload), None);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
