//! Best-effort terminal provenance for CLI sessions that do not store it in
//! their own transcripts. While the CLI process is alive we inspect its cwd,
//! parent chain and allow-listed terminal environment variables. Nothing is
//! written to the target process.
#[cfg(target_os = "macos")]
use crate::{now, session_host};
#[cfg(target_os = "macos")]
use serde_json::{json, Map};
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::collections::HashMap;

#[cfg(target_os = "macos")]
const ENV_KEYS: &[&str] = &[
    "TERM_PROGRAM",
    "ITERM_SESSION_ID",
    "TMUX",
    "TMUX_PANE",
    "KITTY_WINDOW_ID",
    "KITTY_LISTEN_ON",
    "WEZTERM_PANE",
    "ZELLIJ_PANE_ID",
    "ZELLIJ_SESSION_NAME",
    "CMUX_SURFACE_ID",
    "ORCA_TERMINAL_HANDLE",
    "WARP_FOCUS_URL",
    "WARP_TERMINAL_SESSION_UUID",
    "WARP_IS_LOCAL_SHELL_SESSION",
    "VSCODE_PID",
    "VSCODE_IPC_HOOK_CLI",
    "__AGENT_HUB_TTY",
];

#[cfg(target_os = "macos")]
#[derive(Clone)]
struct Process {
    pid: u32,
    ppid: u32,
    start_ms: i64,
    tty: String,
    command: String,
}

#[cfg(target_os = "macos")]
fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

#[cfg(target_os = "macos")]
fn is_shell_wrapper(command: &str) -> bool {
    let first = command.split_whitespace().next().unwrap_or("");
    matches!(basename(first), "zsh" | "bash" | "sh")
        && command.split_whitespace().any(|token| token == "-c")
}

#[cfg(target_os = "macos")]
fn command_matches(source: &str, command: &str) -> bool {
    if is_shell_wrapper(command)
        || command.contains("agent-studio-runtime")
        || command.contains("agent-companion")
    {
        return false;
    }
    let lower = command.to_ascii_lowercase();
    let tokens: Vec<&str> = command.split_whitespace().collect();
    match source {
        "pi" => {
            lower.contains("pi-coding-agent")
                || tokens.iter().any(|token| {
                    let name = basename(token);
                    name == "pi" || token.contains("/pi/dist/")
                })
        }
        "opencode" => {
            lower.contains("/opencode/") || tokens.iter().any(|token| basename(token) == "opencode")
        }
        "claude-code" => {
            lower.contains("claude-code")
                || lower.contains("@anthropic-ai/claude")
                || tokens.iter().any(|token| basename(token) == "claude")
        }
        _ => false,
    }
}

#[cfg(target_os = "macos")]
fn ancestor_terminal(command: &str) -> Option<(&'static str, &'static str, &'static str)> {
    [
        (
            "/Warp.app/",
            "dev.warp.Warp-Stable",
            "Warp",
            "WarpTerminal",
        ),
        (
            "iTermServer",
            "com.googlecode.iterm2",
            "iTerm2",
            "iTerm.app",
        ),
        (
            "/iTerm.app/",
            "com.googlecode.iterm2",
            "iTerm2",
            "iTerm.app",
        ),
        (
            "/Terminal.app/",
            "com.apple.Terminal",
            "Terminal",
            "Apple_Terminal",
        ),
        (
            "/WezTerm.app/",
            "com.github.wez.wezterm",
            "WezTerm",
            "WezTerm",
        ),
        (
            "/Ghostty.app/",
            "com.mitchellh.ghostty",
            "Ghostty",
            "ghostty",
        ),
        ("/kitty.app/", "net.kovidgoyal.kitty", "kitty", "kitty"),
        (
            "/Alacritty.app/",
            "org.alacritty",
            "Alacritty",
            "Alacritty",
        ),
        ("/Hyper.app/", "com.vercel.hyper", "Hyper", "Hyper"),
        (
            "/Visual Studio Code - Insiders.app/",
            "com.microsoft.VSCodeInsiders",
            "Visual Studio Code - Insiders",
            "vscode",
        ),
        (
            "/Visual Studio Code.app/",
            "com.microsoft.VSCode",
            "Visual Studio Code",
            "vscode",
        ),
        (
            "/VSCodium.app/",
            "com.vscodium.codium",
            "VSCodium",
            "vscodium",
        ),
        (
            "/Cursor.app/",
            "com.todesktop.230313mzl4w4u92",
            "Cursor",
            "cursor",
        ),
        (
            "/Windsurf.app/",
            "com.exafunction.windsurf",
            "Windsurf",
            "windsurf",
        ),
        (
            "/Qoder IDE.app/",
            "com.qoder.ide",
            "Qoder IDE",
            "qoder",
        ),
        (
            "/Qoder.app/",
            "com.qoder.app",
            "Qoder",
            "qoder-desktop",
        ),
        ("/Zed.app/", "dev.zed.Zed", "Zed", "Zed"),
        (
            "/Orca.app/",
            "com.stablyai.orca",
            "Orca",
            "Orca",
        ),
    ]
    .into_iter()
    .find(|(needle, _, _, _)| command.contains(needle))
    .map(|(_, bundle, app, term)| (bundle, app, term))
}

#[cfg(any(target_os = "macos", test))]
fn normalized_tty(value: &str) -> Option<String> {
    let value = value.trim();
    let digits = value
        .strip_prefix("ttys")
        .or_else(|| value.strip_prefix('s'))?;
    (!digits.is_empty()
        && digits.len() <= 6
        && digits.chars().all(|character| character.is_ascii_digit()))
    .then(|| format!("/dev/ttys{digits}"))
}

#[cfg(target_os = "macos")]
fn tmux_binary() -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|directory| directory.join("tmux")));
    }
    candidates.push("/opt/homebrew/bin/tmux".into());
    candidates.push("/usr/local/bin/tmux".into());
    candidates.into_iter().find(|candidate| candidate.is_file())
}

/// The pane shell is a direct child of the tmux server, so its pid is the
/// `pane_pid` tmux reports. Best effort: a non-default tmux socket is not
/// visible here and simply yields no pane.
#[cfg(target_os = "macos")]
fn tmux_pane_for(shell_pid: u32) -> Option<String> {
    let tmux = tmux_binary()?;
    let output = std::process::Command::new(tmux)
        .args(["list-panes", "-a", "-F", "#{pane_id} #{pane_pid}"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let pane = parts.next()?;
        let pid = parts.next()?.parse::<u32>().ok()?;
        let digits = pane.strip_prefix('%')?;
        (pid == shell_pid
            && !digits.is_empty()
            && digits.len() <= 8
            && digits.chars().all(|character| character.is_ascii_digit()))
        .then(|| pane.to_owned())
    })
}

#[cfg(target_os = "macos")]
fn tmux_pane_in_ancestors(ancestors: &[Process]) -> Option<String> {
    let index = ancestors.iter().position(|process| {
        let first = process.command.split_whitespace().next().unwrap_or("");
        basename(first) == "tmux"
    })?;
    let shell = ancestors.get(index.checked_sub(1)?)?;
    tmux_pane_for(shell.pid)
}

#[cfg(target_os = "macos")]
fn processes() -> Vec<Process> {
    let Ok(output) = std::process::Command::new("/bin/ps")
        .args(["-axww", "-o", "pid=,ppid=,etime=,tty=,command="])
        .output()
    else {
        return Vec::new();
    };
    let current = now();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse::<u32>().ok()?;
            let ppid = parts.next()?.parse::<u32>().ok()?;
            let elapsed = elapsed_seconds(parts.next()?)?;
            let tty = parts.next()?.to_owned();
            let command = parts.collect::<Vec<_>>().join(" ");
            (!command.is_empty()).then_some(Process {
                pid,
                ppid,
                start_ms: current - elapsed.max(0) * 1000,
                tty,
                command,
            })
        })
        .collect()
}

#[cfg(any(target_os = "macos", test))]
/// macOS prints `etime` as `[[dd-]hh:]mm:ss`.
fn elapsed_seconds(value: &str) -> Option<i64> {
    let (days, rest) = match value.split_once('-') {
        Some((days, rest)) => (days.parse::<i64>().ok()?, rest),
        None => (0, value),
    };
    let mut seconds = 0i64;
    for part in rest.split(':') {
        seconds = seconds.checked_mul(60)?.checked_add(part.parse::<i64>().ok()?)?;
    }
    Some(days * 86_400 + seconds)
}

#[cfg(target_os = "macos")]
fn process_cwds(pids: &[u32]) -> HashMap<u32, String> {
    let mut result = HashMap::new();
    if pids.is_empty() {
        return result;
    }
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let Ok(output) = std::process::Command::new("/usr/sbin/lsof")
        .args(["-a", "-p", &list, "-d", "cwd", "-Fn"])
        .output()
    else {
        return result;
    };
    let mut pid = None;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(value) = line.strip_prefix('p') {
            pid = value.parse::<u32>().ok();
        } else if let (Some(pid), Some(path)) = (pid, line.strip_prefix('n')) {
            result.insert(pid, path.to_owned());
        }
    }
    result
}

#[cfg(target_os = "macos")]
fn process_environment(pid: u32) -> HashMap<String, String> {
    use std::ffi::c_void;
    extern "C" {
        fn sysctl(
            name: *mut i32,
            namelen: u32,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> i32;
    }
    const CTL_KERN: i32 = 1;
    const KERN_PROCARGS2: i32 = 49;
    let mut mib = [CTL_KERN, KERN_PROCARGS2, pid as i32];
    let mut length = 0usize;
    if unsafe {
        sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || length < 4
    {
        return HashMap::new();
    }
    let mut buffer = vec![0u8; length];
    if unsafe {
        sysctl(
            mib.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return HashMap::new();
    }
    buffer.truncate(length);
    let argc = i32::from_ne_bytes(buffer[..4].try_into().unwrap_or([0; 4]));
    if !(0..=256).contains(&argc) {
        return HashMap::new();
    }
    let mut cursor = 4usize;
    while cursor < buffer.len() && buffer[cursor] != 0 {
        cursor += 1;
    }
    cursor = cursor.saturating_add(1);
    while cursor < buffer.len() && buffer[cursor] == 0 {
        cursor += 1;
    }
    for _ in 0..argc {
        while cursor < buffer.len() && buffer[cursor] != 0 {
            cursor += 1;
        }
        cursor = cursor.saturating_add(1);
    }
    while cursor < buffer.len() && buffer[cursor] == 0 {
        cursor += 1;
    }
    let mut environment = HashMap::new();
    while cursor < buffer.len() {
        let start = cursor;
        while cursor < buffer.len() && buffer[cursor] != 0 {
            cursor += 1;
        }
        if let Ok(entry) = std::str::from_utf8(&buffer[start..cursor]) {
            if let Some((key, value)) = entry.split_once('=') {
                if ENV_KEYS.contains(&key) && value.len() <= 2048 {
                    environment.insert(key.to_owned(), value.to_owned());
                }
            }
        }
        cursor = cursor.saturating_add(1);
    }
    environment
}

#[cfg(target_os = "macos")]
fn host_from_environment(
    source: &str,
    mut environment: HashMap<String, String>,
    ancestors: &[Process],
) -> Option<Value> {
    if let Some((bundle, app, term)) = ancestors
        .iter()
        .find_map(|process| ancestor_terminal(&process.command))
    {
        // The process tree is authoritative: terminals and editors export
        // their own variables to every child, so the outer terminal's
        // identifiers would otherwise leak into the inner one.
        let keep: &[&str] = match app {
            "iTerm2" => &["ITERM_SESSION_ID"],
            "Warp" => &[
                "WARP_FOCUS_URL",
                "WARP_TERMINAL_SESSION_UUID",
                "WARP_IS_LOCAL_SHELL_SESSION",
            ],
            "kitty" => &["KITTY_WINDOW_ID", "KITTY_LISTEN_ON"],
            "WezTerm" => &["WEZTERM_PANE"],
            "Visual Studio Code" => &["VSCODE_PID", "VSCODE_IPC_HOOK_CLI"],
            "Orca" => &["ORCA_TERMINAL_HANDLE"],
            _ => &[],
        };
        environment.retain(|key, _| {
            matches!(
                key.as_str(),
                "TMUX" | "TMUX_PANE" | "ZELLIJ_PANE_ID" | "ZELLIJ_SESSION_NAME" | "__AGENT_HUB_TTY"
            ) || keep.contains(&key.as_str())
        });
        environment.insert("__CFBundleIdentifier".into(), bundle.to_owned());
        environment.insert("TERM_PROGRAM".into(), term.to_owned());
        if app == "Warp" {
            environment
                .entry("WARP_IS_LOCAL_SHELL_SESSION".into())
                .or_insert_with(|| "1".into());
        }
    }
    let mut host = Map::new();
    for (key, value) in environment {
        host.insert(key, json!(value));
    }
    let metadata = session_host::hook_metadata(source, &json!({"host":Value::Object(host)}), None);
    metadata
        .as_object()
        .filter(|value| !value.is_empty())
        .cloned()
        .map(Value::Object)
}

#[cfg(target_os = "macos")]
fn common_host(hosts: &[Value]) -> Option<Value> {
    let first = hosts.first()?.as_object()?;
    let mut common = Map::new();
    for (key, value) in first {
        if hosts.iter().all(|host| host.get(key) == Some(value)) {
            common.insert(key.clone(), value.clone());
        }
    }
    (!common.is_empty()).then_some(Value::Object(common))
}

/// A resumed CLI session carries its id on the command line
/// (`pi --session <id>`, `claude --resume <id>`, `opencode --session <id>`).
#[cfg(any(target_os = "macos", test))]
fn command_mentions_session(command: &str, session_id: &str) -> bool {
    let session_id = session_id.trim();
    if session_id.len() < 8 {
        return false;
    }
    // `pi --fork <id>` names the source session but belongs to the new fork.
    if command.split_whitespace().any(|token| token == "--fork") {
        return false;
    }
    command.split_whitespace().any(|token| {
        let token = token.trim_matches(|character| character == '"' || character == '\'');
        if token.len() < 8 {
            return false;
        }
        token.contains(session_id)
            || (session_id.starts_with(token)
                && token
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_'))
    })
}

/// For new sessions the CLI process starts right before its transcript file
/// is created. Pick the youngest process that was already running at that
/// moment instead of guessing between terminals sharing one project folder.
#[cfg(target_os = "macos")]
fn created_owner<'a>(matching: &[&'a Process], created_ms: i64) -> Option<&'a Process> {
    if created_ms <= 0 {
        return None;
    }
    const SLACK_MS: i64 = 5_000;
    const WINDOW_MS: i64 = 10 * 60_000;
    let mut best: Option<&Process> = None;
    for process in matching {
        if process.start_ms > created_ms + SLACK_MS {
            continue;
        }
        if created_ms - process.start_ms > WINDOW_MS {
            continue;
        }
        if best.is_none_or(|current| process.start_ms > current.start_ms) {
            best = Some(process);
        }
    }
    best
}

#[cfg(target_os = "macos")]
fn host_for_process(
    source: &str,
    process: &Process,
    all: &[Process],
    by_pid: &HashMap<u32, usize>,
) -> Option<Value> {
    let mut ancestors = Vec::new();
    let mut next = process.ppid;
    for _ in 0..16 {
        let Some(index) = by_pid.get(&next) else {
            break;
        };
        let parent = &all[*index];
        ancestors.push(parent.clone());
        next = parent.ppid;
    }
    let mut environment = process_environment(process.pid);
    if !environment.contains_key("TMUX_PANE") {
        if let Some(pane) = tmux_pane_in_ancestors(&ancestors) {
            environment.insert("TMUX_PANE".into(), pane);
        }
    }
    if !environment.contains_key("__AGENT_HUB_TTY") {
        if let Some(tty) = normalized_tty(&process.tty) {
            environment.insert("__AGENT_HUB_TTY".into(), tty);
        }
    }
    host_from_environment(source, environment, &ancestors)
}

/// Return terminal metadata for a currently running CLI process whose cwd
/// matches `cwd`, or whose command line names the resumed session.
pub fn capture(source: &str, cwd: &str, session_id: &str, created_ms: i64) -> Option<Value> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (source, cwd, session_id, created_ms);
        None
    }
    #[cfg(target_os = "macos")]
    {
        let wanted = std::fs::canonicalize(cwd).unwrap_or_else(|_| std::path::PathBuf::from(cwd));
        let all = processes();
        let by_pid: HashMap<u32, usize> = all
            .iter()
            .enumerate()
            .map(|(index, process)| (process.pid, index))
            .collect();
        let candidates: Vec<&Process> = all
            .iter()
            .filter(|process| command_matches(source, &process.command))
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let by_argv: Option<&Process> = candidates
            .iter()
            .copied()
            .filter(|process| command_mentions_session(&process.command, session_id))
            .max_by_key(|process| process.start_ms);
        let cwds = process_cwds(
            &candidates
                .iter()
                .map(|process| process.pid)
                .collect::<Vec<_>>(),
        );
        let mut matching: Vec<&Process> = candidates
            .into_iter()
            .filter(|process| {
                cwds.get(&process.pid).is_some_and(|path| {
                    let path = std::fs::canonicalize(path)
                        .unwrap_or_else(|_| std::path::PathBuf::from(path));
                    path == wanted
                })
            })
            .collect();
        matching.sort_by_key(|process| std::cmp::Reverse(process.start_ms));
        let owner = by_argv.or_else(|| match matching.len() {
            0 => None,
            1 => Some(matching[0]),
            _ => created_owner(&matching, created_ms),
        });
        if let Some(process) = owner {
            return host_for_process(source, process, &all, &by_pid);
        }
        let hosts: Vec<Value> = matching
            .iter()
            .take(8)
            .filter_map(|process| host_for_process(source, process, &all, &by_pid))
            .collect();
        if hosts.len() == 1 {
            hosts.into_iter().next()
        } else {
            common_host(&hosts)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn warp_environment_maps_to_the_warp_terminal() {
        let mut environment = HashMap::new();
        environment.insert("TERM_PROGRAM".into(), "WarpTerminal".into());
        environment.insert("WARP_IS_LOCAL_SHELL_SESSION".into(), "1".into());
        environment.insert(
            "WARP_FOCUS_URL".into(),
            "warp://session/0123456789abcdef0123456789abcdef".into(),
        );
        let host = host_from_environment("pi", environment, &[]).unwrap();
        assert_eq!(host["hostKind"], "terminal");
        assert_eq!(host["terminalBundleId"], "dev.warp.Warp-Stable");
        assert_eq!(
            host["terminalFocusUrl"],
            "warp://session/0123456789abcdef0123456789abcdef"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn iterm_and_tmux_identifiers_are_preserved() {
        let mut environment = HashMap::new();
        environment.insert("TERM_PROGRAM".into(), "iTerm.app".into());
        environment.insert("ITERM_SESSION_ID".into(), "w0t0p0:ABC-123".into());
        environment.insert("TMUX".into(), "/tmp/tmux-501/default,1,0".into());
        environment.insert("TMUX_PANE".into(), "%7".into());
        let host = host_from_environment("claude-code", environment, &[]).unwrap();
        assert_eq!(host["terminalBundleId"], "com.googlecode.iterm2");
        assert_eq!(host["itermSessionId"], "ABC-123");
        assert_eq!(host["tmuxSocket"], "/tmp/tmux-501/default,1,0");
        assert_eq!(host["tmuxPane"], "%7");
    }

    #[test]
    fn tty_names_are_normalized_and_garbage_is_rejected() {
        assert_eq!(normalized_tty("s000").as_deref(), Some("/dev/ttys000"));
        assert_eq!(normalized_tty("ttys022").as_deref(), Some("/dev/ttys022"));
        assert_eq!(normalized_tty("??"), None);
        assert_eq!(normalized_tty("ttys003;rm"), None);
        assert_eq!(elapsed_seconds("19:05:33"), Some(19 * 3600 + 5 * 60 + 33));
        assert_eq!(elapsed_seconds("02:07"), Some(127));
        assert_eq!(elapsed_seconds("1-02:03:04"), Some(86_400 + 2 * 3600 + 3 * 60 + 4));
        assert_eq!(elapsed_seconds("bad"), None);
    }

    #[test]
    fn session_ids_on_the_command_line_mark_resumed_sessions() {
        let sid = "01a2c0fc-33a2-72ae-a914-c885ea890f79";
        assert!(command_mentions_session(
            &format!("pi --session {sid}"),
            sid
        ));
        assert!(command_mentions_session(
            &format!("claude --resume {sid}"),
            sid
        ));
        assert!(command_mentions_session(
            "opencode --session ses_dee93be54ffen8wdhfDySbh1nv",
            "ses_dee93be54ffen8wdhfDySbh1nv"
        ));
        // Pi accepts a unique prefix of the session id.
        assert!(command_mentions_session("pi --session 01a2c0fc", sid));
        assert!(!command_mentions_session("claude --resume", sid));
        assert!(!command_mentions_session("pi --session other-session-id", sid));
        assert!(!command_mentions_session(&format!("pi --fork {sid}"), sid));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn creation_time_picks_the_youngest_process_running_when_the_session_started() {
        let process = |pid, start_ms| Process {
            pid,
            ppid: 1,
            start_ms,
            tty: "??".into(),
            command: "claude".into(),
        };
        let old = process(1, 1_000_000);
        let owner = process(2, 9_998_000);
        let later = process(3, 10_500_000);
        let matching = vec![&old, &owner, &later];
        assert_eq!(created_owner(&matching, 10_000_000).unwrap().pid, 2);
        // A process from long before the session was created is not its owner.
        assert!(created_owner(&[&old], 50_000_000).is_none());
        assert!(created_owner(&matching, 0).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ambiguous_processes_only_keep_the_fields_they_agree_on() {
        let warp = host_from_environment(
            "pi",
            {
                let mut environment = HashMap::new();
                environment.insert("TERM_PROGRAM".into(), "WarpTerminal".into());
                environment.insert(
                    "WARP_FOCUS_URL".into(),
                    "warp://session/0123456789abcdef0123456789abcdef".into(),
                );
                environment
            },
            &[],
        )
        .unwrap();
        let other = host_from_environment(
            "pi",
            {
                let mut environment = HashMap::new();
                environment.insert("TERM_PROGRAM".into(), "WarpTerminal".into());
                environment.insert(
                    "WARP_FOCUS_URL".into(),
                    "warp://session/fedcba9876543210fedcba9876543210".into(),
                );
                environment
            },
            &[],
        )
        .unwrap();
        let common = common_host(&[warp.clone(), other]).unwrap();
        assert_eq!(common["hostKind"], "terminal");
        assert_eq!(common["terminalBundleId"], "dev.warp.Warp-Stable");
        assert!(common.get("terminalFocusUrl").is_none());
        assert!(common_host(&[warp.clone(), warp]).unwrap().get("terminalFocusUrl").is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn warp_terminal_server_in_the_process_tree_wins_over_inherited_variables() {
        let mut environment = HashMap::new();
        environment.insert("TERM_PROGRAM".into(), "vscode".into());
        environment.insert(
            "WARP_FOCUS_URL".into(),
            "warp://session/0123456789abcdef0123456789abcdef".into(),
        );
        environment.insert("__AGENT_HUB_TTY".into(), "/dev/ttys009".into());
        let ancestors = vec![Process {
            pid: 2,
            ppid: 1,
            start_ms: 0,
            tty: "ttys009".into(),
            command: "/Applications/Warp.app/Contents/MacOS/stable terminal-server --parent-pid=1"
                .into(),
        }];
        let host = host_from_environment("pi", environment, &ancestors).unwrap();
        assert_eq!(host["hostKind"], "terminal");
        assert_eq!(host["terminalBundleId"], "dev.warp.Warp-Stable");
        assert_eq!(host["terminalApp"], "Warp");
        assert_eq!(
            host["terminalFocusUrl"],
            "warp://session/0123456789abcdef0123456789abcdef"
        );
        assert_eq!(host["terminalTty"], "/dev/ttys009");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn outer_warp_variables_do_not_leak_into_an_editor_terminal() {
        let mut environment = HashMap::new();
        environment.insert("TERM_PROGRAM".into(), "WarpTerminal".into());
        environment.insert(
            "WARP_FOCUS_URL".into(),
            "warp://session/0123456789abcdef0123456789abcdef".into(),
        );
        environment.insert("ITERM_SESSION_ID".into(), "w0t0p0:STALE".into());
        let ancestors = vec![Process {
            pid: 3,
            ppid: 1,
            start_ms: 0,
            tty: "ttys011".into(),
            command: "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin) --type=utility".into(),
        }];
        let host = host_from_environment("claude-code", environment, &ancestors).unwrap();
        assert_eq!(host["hostKind"], "terminal");
        assert_eq!(host["terminalBundleId"], "com.microsoft.VSCode");
        assert!(host.get("terminalFocusUrl").is_none());
        assert!(host.get("itermSessionId").is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn qoder_ide_terminal_is_recognised_from_its_helper_process() {
        let ancestors = vec![Process {
            pid: 3,
            ppid: 1,
            start_ms: 0,
            tty: "ttys025".into(),
            command: "/Applications/Qoder IDE.app/Contents/Frameworks/Qoder Helper.app/Contents/MacOS/Qoder Helper --type=utility --utility-sub-type=node.mojom.NodeService".into(),
        }];
        let host = host_from_environment("pi", HashMap::new(), &ancestors).unwrap();
        assert_eq!(host["hostKind"], "terminal");
        assert_eq!(host["terminalBundleId"], "com.qoder.ide");
        assert_eq!(host["terminalApp"], "Qoder IDE");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn capture_reads_the_live_process_tree() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ah-cli-host-{}", std::process::id()));
        let project = root.join("project");
        let terminal = root.join("Warp.app/Contents/MacOS/stable");
        let cli = root.join("bin/pi");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(terminal.parent().unwrap()).unwrap();
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(
            &terminal,
            format!(
                "#!/bin/zsh\ncd '{}' || exit 1\n'{}' &\nwait\n",
                project.display(),
                cli.display()
            ),
        )
        .unwrap();
        std::fs::write(&cli, "#!/bin/zsh\nsleep 20\n").unwrap();
        for path in [&terminal, &cli] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut child = std::process::Command::new(&terminal).spawn().unwrap();
        let mut host = None;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            host = capture("pi", project.to_str().unwrap(), "", 0);
            if host.is_some() {
                break;
            }
        }
        let _ = std::process::Command::new("/usr/bin/pkill")
            .args(["-f", root.to_str().unwrap()])
            .status();
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&root);
        let host = host.expect("a live CLI process inside a terminal should be detected");
        assert_eq!(host["hostKind"], "terminal");
        assert_eq!(host["terminalBundleId"], "dev.warp.Warp-Stable");
        assert_eq!(host["terminalApp"], "Warp");
        // A process spawned without a controlling terminal has no tty; when
        // one exists it must be the normalized device path.
        assert!(host.get("terminalTty").is_none_or(|tty| tty
            .as_str()
            .is_some_and(|value| value.starts_with("/dev/ttys"))));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn capture_disambiguates_the_same_project_across_terminals() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ah-cli-ambiguous-{}", std::process::id()));
        let project = root.join("project");
        let iterm = root.join("iTerm.app/Contents/MacOS/iTerm2");
        let warp = root.join("Warp.app/Contents/MacOS/stable");
        let cli = root.join("bin/pi");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(iterm.parent().unwrap()).unwrap();
        std::fs::create_dir_all(warp.parent().unwrap()).unwrap();
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(
            &iterm,
            format!(
                "#!/bin/zsh\ncd '{}' || exit 1\n'{}' --session session-aaaa-1111 &\nwait\n",
                project.display(),
                cli.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &warp,
            format!(
                "#!/bin/zsh\ncd '{}' || exit 1\n'{}' --session session-bbbb-2222 &\nwait\n",
                project.display(),
                cli.display()
            ),
        )
        .unwrap();
        std::fs::write(&cli, "#!/bin/zsh\nsleep 20\n").unwrap();
        for path in [&iterm, &warp, &cli] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut first = std::process::Command::new(&iterm).spawn().unwrap();
        let mut second = std::process::Command::new(&warp).spawn().unwrap();
        let mut iterm_host = None;
        let mut warp_host = None;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if iterm_host.is_none() {
                iterm_host = capture("pi", project.to_str().unwrap(), "session-aaaa-1111", 0);
            }
            if warp_host.is_none() {
                warp_host = capture("pi", project.to_str().unwrap(), "session-bbbb-2222", 0);
            }
            if iterm_host.is_some() && warp_host.is_some() {
                break;
            }
        }
        let _ = std::process::Command::new("/usr/bin/pkill")
            .args(["-f", root.to_str().unwrap()])
            .status();
        let _ = first.kill();
        let _ = first.wait();
        let _ = second.kill();
        let _ = second.wait();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            iterm_host.expect("iTerm session should resolve")["terminalBundleId"],
            "com.googlecode.iterm2"
        );
        assert_eq!(
            warp_host.expect("Warp session should resolve")["terminalBundleId"],
            "dev.warp.Warp-Stable"
        );
    }
}
