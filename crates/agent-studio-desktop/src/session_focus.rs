//! Return a task to the client that owns it. CLI sessions activate their
//! terminal and use exact iTerm/tmux/kitty/WezTerm identifiers when available;
//! desktop sessions continue to use their session-scoped deep link.
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusTarget {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub bundle_id: String,
    #[serde(default)]
    pub iterm_session_id: String,
    #[serde(default)]
    pub tmux_socket: String,
    #[serde(default)]
    pub tmux_pane: String,
    #[serde(default)]
    pub kitty_window_id: String,
    #[serde(default)]
    pub kitty_listen_on: String,
    #[serde(default)]
    pub wezterm_pane: String,
    #[serde(default)]
    pub orca_terminal_handle: String,
    #[serde(default)]
    pub terminal_focus_url: String,
    #[serde(default)]
    pub terminal_tty: String,
}

fn clean(value: &str, limit: usize, allowed: impl Fn(char) -> bool) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > limit || !value.chars().all(&allowed) {
        None
    } else {
        Some(value.to_owned())
    }
}

fn bundle_id(value: &str) -> Option<String> {
    let value = clean(value, 160, |character| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '-')
    })?;
    value.contains('.').then_some(value)
}

fn pane_id(value: &str, prefix: char) -> Option<String> {
    let value = value.trim();
    let digits = value.strip_prefix(prefix).unwrap_or(value);
    (!digits.is_empty()
        && digits.len() <= 12
        && digits.chars().all(|character| character.is_ascii_digit()))
    .then(|| value.to_owned())
}

fn iterm_id(value: &str) -> Option<String> {
    clean(value, 100, |character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
    })
}

fn terminal_tty(value: &str) -> Option<String> {
    let digits = value.trim().strip_prefix("/dev/ttys")?;
    (!digits.is_empty()
        && digits.len() <= 6
        && digits.chars().all(|character| character.is_ascii_digit()))
    .then(|| format!("/dev/ttys{digits}"))
}

fn warp_focus_url(value: &str) -> Option<String> {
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

#[cfg(target_os = "macos")]
fn owned_socket(path: &std::path::Path) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    metadata.file_type().is_socket() && metadata.uid() == unsafe { libc::geteuid() }
}

#[cfg(target_os = "macos")]
fn tmux_socket(value: &str) -> Option<std::path::PathBuf> {
    let path = value.trim().split(',').next()?;
    let path = std::path::Path::new(path);
    (path.is_absolute() && owned_socket(path)).then(|| path.to_path_buf())
}

#[cfg(target_os = "macos")]
fn kitty_address(value: &str) -> Option<String> {
    let value = value.trim();
    let path = value.strip_prefix("unix:")?;
    let path = std::path::Path::new(path);
    (path.is_absolute() && owned_socket(path)).then(|| value.to_owned())
}

#[cfg(target_os = "macos")]
fn find_binary(name: &str, extra: &[String]) -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> =
        extra.iter().map(std::path::PathBuf::from).collect();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|directory| directory.join(name)));
    }
    for directory in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        candidates.push(std::path::PathBuf::from(directory).join(name));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        candidates.push(home.join(".local/bin").join(name));
        candidates.push(home.join("Applications/Orca.app/Contents/Resources/bin/orca"));
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

#[cfg(target_os = "macos")]
fn run(binary: &std::path::Path, arguments: &[&str]) -> bool {
    std::process::Command::new(binary)
        .args(arguments)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "macos")]
fn activate_application(bundle: &str) -> Result<(), String> {
    let status = std::process::Command::new("/usr/bin/open")
        .args(["-b", bundle])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|error| format!("无法调用系统打开服务：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("未找到对应的终端或宿主应用".into())
    }
}

#[cfg(target_os = "macos")]
fn focus_iterm(session: Option<&str>, tty: Option<&str>) -> bool {
    let mut conditions = Vec::new();
    if let Some(session) = session {
        let safe = session.replace('\\', "\\\\").replace('"', "\\\"");
        conditions.push(format!("unique ID of s is \"{safe}\""));
    }
    if let Some(tty) = tty {
        conditions.push(format!("tty of s is \"{tty}\""));
    }
    if conditions.is_empty() {
        return false;
    }
    let script = format!(
        "try\n tell application \"iTerm2\"\n  repeat with w in windows\n   if miniaturized of w then set miniaturized of w to false\n   repeat with t in tabs of w\n    repeat with s in sessions of t\n     if {} then\n      try\n       select w\n      end try\n      select t\n      select s\n      return\n     end if\n    end repeat\n   end repeat\n  end repeat\n end tell\nend try",
        conditions.join(" or ")
    );
    std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(target_os = "macos")]
fn open_focus_url(url: &str) -> bool {
    run(std::path::Path::new("/usr/bin/open"), &[url])
}

#[cfg(target_os = "macos")]
fn focus_tmux(target: &FocusTarget) -> bool {
    let Some(pane) = pane_id(&target.tmux_pane, '%') else {
        return false;
    };
    if !pane.starts_with('%') {
        return false;
    }
    let Some(tmux) = find_binary("tmux", &[]) else {
        return false;
    };
    let socket = tmux_socket(&target.tmux_socket);
    let mut any = false;
    for operation in ["switch-client", "select-window", "select-pane"] {
        let mut command = std::process::Command::new(&tmux);
        if let Some(socket) = &socket {
            command.arg("-S").arg(socket);
        }
        if command
            .args([operation, "-t", &pane])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
        {
            any = true;
        }
    }
    any
}

/// Terminal.app exposes each tab's TTY, so the exact tab can be selected even
/// when several windows share the same title.
#[cfg(target_os = "macos")]
fn focus_terminal(tty: &str) -> bool {
    let script = format!(
        "try\n tell application \"Terminal\"\n  repeat with w in windows\n   repeat with t in tabs of w\n    if tty of t is \"{tty}\" then\n     set selected tab of w to t\n     try\n      set frontmost of w to true\n     end try\n     set index of w to 1\n     return\n    end if\n   end repeat\n  end repeat\n end tell\nend try"
    );
    std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(target_os = "macos")]
fn focus_kitty(target: &FocusTarget) -> bool {
    let Some(window) = pane_id(&target.kitty_window_id, '\0') else {
        return false;
    };
    let Some(address) = kitty_address(&target.kitty_listen_on) else {
        return false;
    };
    let extra = vec![
        "/Applications/kitty.app/Contents/MacOS/kitten".into(),
        format!(
            "{}/Applications/kitty.app/Contents/MacOS/kitten",
            std::env::var("HOME").unwrap_or_default()
        ),
    ];
    let Some(kitten) = find_binary("kitten", &extra) else {
        return false;
    };
    run(
        &kitten,
        &[
            "@",
            "--to",
            &address,
            "focus-window",
            "--match",
            &format!("id:{window}"),
        ],
    )
}

#[cfg(target_os = "macos")]
fn focus_wezterm(target: &FocusTarget) -> bool {
    let Some(pane) = pane_id(&target.wezterm_pane, '\0') else {
        return false;
    };
    let extra = vec![
        "/Applications/WezTerm.app/Contents/MacOS/wezterm".into(),
        format!(
            "{}/Applications/WezTerm.app/Contents/MacOS/wezterm",
            std::env::var("HOME").unwrap_or_default()
        ),
        "/Applications/Kaku.app/Contents/MacOS/kaku".into(),
    ];
    let Some(binary) = find_binary("wezterm", &extra) else {
        return false;
    };
    run(&binary, &["cli", "activate-pane", "--pane-id", &pane])
}

#[cfg(target_os = "macos")]
fn focus_orca(target: &FocusTarget) -> bool {
    let Some(handle) = clean(&target.orca_terminal_handle, 160, |character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
    }) else {
        return false;
    };
    let Some(orca) = find_binary("orca", &[]) else {
        return false;
    };
    run(
        &orca,
        &["terminal", "switch", "--terminal", &handle, "--json"],
    )
}

#[cfg(target_os = "macos")]
fn focus(target: FocusTarget) -> Result<(), String> {
    if !matches!(target.kind.as_str(), "terminal" | "app") {
        return Err("不支持的会话宿主类型".into());
    }
    let requested_bundle = bundle_id(&target.bundle_id);
    let orca_bundle = (target.kind == "app").then_some("com.stablyai.orca".to_owned());
    let bundle = requested_bundle.or(orca_bundle);
    let activated = match &bundle {
        Some(bundle) => activate_application(bundle),
        None => Err("会话没有提供可定位的终端应用".into()),
    };
    let bundle_ref = bundle.as_deref();

    if target.kind == "app" {
        return if activated.is_ok() || focus_orca(&target) {
            Ok(())
        } else {
            activated
        };
    }

    // Session-scoped identifiers are only meaningful for the terminal that
    // reported them. A session resumed in another terminal keeps stale fields
    // in its snapshot, so never use an identifier that belongs to a different
    // application.
    let is_warp = bundle_ref == Some("dev.warp.Warp-Stable");
    let is_iterm = bundle_ref == Some("com.googlecode.iterm2");
    let is_kitty = bundle_ref == Some("net.kovidgoyal.kitty");
    let is_wezterm = bundle_ref == Some("com.github.wez.wezterm");
    let is_orca = bundle_ref == Some("com.stablyai.orca");
    let unknown = bundle_ref.is_none();

    let mut focused = false;
    if (is_warp || unknown) && !target.terminal_focus_url.is_empty() {
        if let Some(url) = warp_focus_url(&target.terminal_focus_url) {
            focused = open_focus_url(&url) || focused;
        }
    }
    if !target.tmux_pane.is_empty() {
        focused = focus_tmux(&target) || focused;
    }
    if (is_iterm || unknown) && (!target.iterm_session_id.is_empty() || !target.terminal_tty.is_empty())
    {
        let session = iterm_id(&target.iterm_session_id);
        let tty = terminal_tty(&target.terminal_tty);
        if session.is_some() || tty.is_some() {
            focused = focus_iterm(session.as_deref(), tty.as_deref()) || focused;
        }
    }
    if (bundle_ref == Some("com.apple.Terminal") || unknown) && !target.terminal_tty.is_empty() {
        if let Some(tty) = terminal_tty(&target.terminal_tty) {
            focused = focus_terminal(&tty) || focused;
        }
    }
    if (is_kitty || unknown) && !target.kitty_window_id.is_empty() {
        focused = focus_kitty(&target) || focused;
    }
    if (is_wezterm || unknown) && !target.wezterm_pane.is_empty() {
        focused = focus_wezterm(&target) || focused;
    }
    if (is_orca || unknown) && !target.orca_terminal_handle.is_empty() {
        focused = focus_orca(&target) || focused;
    }

    if activated.is_ok() || focused {
        Ok(())
    } else {
        activated
    }
}

#[tauri::command]
pub async fn focus_session_host(target: FocusTarget) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || focus(target))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = target;
        Err("当前平台暂不支持返回原终端".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_inputs_are_strictly_bounded_and_never_become_shell_text() {
        assert_eq!(
            bundle_id("com.googlecode.iterm2").as_deref(),
            Some("com.googlecode.iterm2")
        );
        assert_eq!(bundle_id("com.googlecode.iterm2; rm -rf /"), None);
        assert_eq!(pane_id("%12", '%').as_deref(), Some("%12"));
        assert_eq!(pane_id("%12;open", '%'), None);
        assert_eq!(pane_id("42", '\0').as_deref(), Some("42"));
        assert_eq!(iterm_id("ABC-123_def"), Some("ABC-123_def".into()));
        assert_eq!(iterm_id("ABC\" & quit"), None);
        assert_eq!(
            terminal_tty("/dev/ttys003").as_deref(),
            Some("/dev/ttys003")
        );
        assert_eq!(terminal_tty("/dev/ttys003\" & quit"), None);
        assert_eq!(
            warp_focus_url("warp://session/0123456789ABCDEF0123456789abcdef?focus=1").as_deref(),
            Some("warp://session/0123456789ABCDEF0123456789abcdef")
        );
        assert_eq!(
            warp_focus_url("warposs://session/01234567-89ab-cdef-0123-456789abcdef").as_deref(),
            Some("warposs://session/0123456789abcdef0123456789abcdef")
        );
        assert_eq!(warp_focus_url("warp://open;rm -rf /"), None);
        assert_eq!(warp_focus_url("https://example.com/session/0123456789abcdef0123456789abcdef"), None);
    }
}
