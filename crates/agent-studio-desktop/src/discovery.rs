use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub kind: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredAgent {
    pub id: String,
    pub name: String,
    pub supported: bool,
    pub evidence: Vec<Evidence>,
}

struct AppRule {
    files: &'static [&'static str],
    bundle: Option<&'static str>,
}

struct AgentRule {
    id: &'static str,
    name: &'static str,
    supported: bool,
    apps: &'static [AppRule],
    commands: &'static [&'static str],
    data: &'static [&'static str],
}

const fn app(files: &'static [&'static str], bundle: &'static str) -> AppRule {
    AppRule {
        files,
        bundle: Some(bundle),
    }
}

const RULES: &[AgentRule] = &[
    AgentRule {
        id: "codex",
        name: "Codex",
        supported: true,
        apps: &[app(&["ChatGPT.app", "Codex.app"], "com.openai.codex")],
        commands: &["codex"],
        data: &[".codex"],
    },
    AgentRule {
        id: "workbuddy",
        name: "WorkBuddy",
        supported: true,
        apps: &[
            app(&["WorkBuddy.app"], "com.tencent.workbuddy.mac"),
            app(&["WorkBuddy AI.app"], "com.workbuddy.workbuddy-ai"),
        ],
        commands: &[],
        // Magpie deliberately does not treat the data folder alone as
        // installation evidence on macOS; an uninstall leaves it behind.
        data: &[],
    },
    AgentRule {
        id: "dsh",
        name: "DeepSeek Harness",
        supported: true,
        apps: &[
            app(&["DeepSeek Harness.app"], "com.deepseek.dsh"),
            app(&["DSH NEXT.app"], "ai.deepseek.dsh.desktop.next"),
            app(&["DSH Desktop.app"], "ai.deepseek.dsh.desktop"),
        ],
        commands: &["dsh"],
        data: &[".dsh"],
    },
    AgentRule {
        id: "codebuddy-ide",
        name: "CodeBuddy",
        supported: true,
        apps: &[
            app(&["CodeBuddy.app"], "com.tencent.codebuddy"),
            app(&["CodeBuddy CN.app"], "com.tencent.codebuddycn"),
        ],
        commands: &["codebuddy"],
        data: &[".codebuddy", ".codebuddycn"],
    },
    AgentRule {
        id: "codeg",
        name: "Codeg",
        supported: true,
        apps: &[app(&["Codeg.app"], "app.codeg")],
        commands: &["codeg"],
        data: &[
            "Library/Application Support/app.codeg/codeg.db",
            "Library/Application Support/codeg/codeg.db",
            ".local/share/codeg/codeg.db",
        ],
    },
    AgentRule {
        id: "claude-code",
        name: "Claude Code",
        supported: true,
        apps: &[],
        commands: &["claude"],
        data: &[".claude", ".claude.json"],
    },
    AgentRule {
        id: "claude-desktop",
        name: "Claude Desktop",
        supported: false,
        apps: &[app(&["Claude.app"], "com.anthropic.claudefordesktop")],
        commands: &[],
        data: &[],
    },
    AgentRule {
        id: "opencode",
        name: "OpenCode",
        supported: true,
        apps: &[
            app(&["OpenCode.app"], "ai.opencode.desktop"),
            app(&["OpenCode Beta.app"], "ai.opencode.desktop.beta"),
            app(&["OpenCode Dev.app"], "ai.opencode.desktop.dev"),
            app(&["OpenCode (Rune).app"], "anomaly.opencode-rune"),
        ],
        commands: &["opencode"],
        data: &[".config/opencode", ".local/share/opencode"],
    },
    AgentRule {
        id: "pi",
        name: "Pi",
        supported: true,
        apps: &[],
        commands: &["pi"],
        data: &[".pi/agent"],
    },
    AgentRule {
        id: "vscode",
        name: "VS Code",
        supported: false,
        apps: &[app(&["Visual Studio Code.app"], "com.microsoft.VSCode")],
        commands: &["code"],
        data: &["Library/Application Support/Code/User/settings.json"],
    },
    AgentRule {
        id: "vscode-insiders",
        name: "VS Code Insiders",
        supported: false,
        apps: &[app(
            &["Visual Studio Code - Insiders.app"],
            "com.microsoft.VSCodeInsiders",
        )],
        commands: &["code-insiders"],
        data: &["Library/Application Support/Code - Insiders/User/settings.json"],
    },
    AgentRule {
        id: "vscodium",
        name: "VSCodium",
        supported: false,
        apps: &[app(&["VSCodium.app"], "com.vscodium")],
        commands: &["codium"],
        data: &["Library/Application Support/VSCodium/User/settings.json"],
    },
    AgentRule {
        id: "zed",
        name: "Zed",
        supported: false,
        apps: &[app(&["Zed.app"], "dev.zed.Zed")],
        commands: &["zed"],
        data: &[".config/zed"],
    },
    AgentRule {
        id: "openclaw",
        name: "OpenClaw",
        supported: false,
        apps: &[],
        commands: &["openclaw"],
        data: &[".openclaw/openclaw.json"],
    },
    AgentRule {
        id: "qoder",
        name: "Qoder",
        supported: false,
        apps: &[app(&["Qoder.app"], "com.qoder.app")],
        commands: &["qodercli"],
        data: &[".qoder"],
    },
    AgentRule {
        id: "qoder-cn",
        name: "Qoder CN",
        supported: false,
        apps: &[app(&["Qoder CN.app"], "com.qodercn.app")],
        commands: &["qoderclicn"],
        data: &[".qoder-cn"],
    },
    AgentRule {
        id: "qoder-ide",
        name: "Qoder IDE",
        supported: false,
        apps: &[app(&["Qoder IDE.app"], "com.qoder.ide")],
        commands: &[],
        data: &[],
    },
    AgentRule {
        id: "paseo",
        name: "Paseo",
        supported: false,
        apps: &[],
        commands: &["paseo", "getpaseo"],
        data: &[".paseo/config.json"],
    },
    AgentRule {
        id: "t3code",
        name: "T3 Code",
        supported: false,
        apps: &[
            app(&["T3 Code.app"], "com.t3tools.t3code"),
            app(&["T3 Code (Beta).app"], "com.t3tools.t3code"),
            app(&["T3 Code (Nightly).app"], "com.t3tools.t3code"),
            app(&["T3 Code (Alpha).app"], "com.t3tools.t3code"),
        ],
        commands: &[],
        data: &[".t3"],
    },
    AgentRule {
        id: "open-code-review",
        name: "Open Code Review",
        supported: false,
        apps: &[],
        commands: &[],
        data: &[".opencodereview/config.json"],
    },
    AgentRule {
        id: "alma",
        name: "Alma",
        supported: false,
        apps: &[app(&["Alma.app"], "com.yetone.alma")],
        commands: &["alma"],
        data: &[],
    },
    AgentRule {
        id: "cherrystudio",
        name: "Cherry Studio",
        supported: false,
        apps: &[app(&["Cherry Studio.app"], "com.kangfenmao.CherryStudio")],
        commands: &[],
        data: &["Library/Application Support/CherryStudio/config.json"],
    },
    AgentRule {
        id: "dbx",
        name: "DBX",
        supported: false,
        apps: &[app(&["DBX.app"], "com.dbx.app")],
        commands: &[],
        data: &[],
    },
    AgentRule {
        id: "cline",
        name: "Cline",
        supported: false,
        apps: &[],
        commands: &["cline"],
        data: &[".cline/data/settings/providers.json"],
    },
    AgentRule {
        id: "hermes",
        name: "Hermes Agent",
        supported: false,
        apps: &[],
        commands: &["hermes"],
        data: &[".hermes/config.yaml"],
    },
    AgentRule {
        id: "cursor",
        name: "Cursor",
        supported: false,
        apps: &[app(&["Cursor.app"], "com.todesktop.230313mzl4w4u92")],
        commands: &["cursor-agent"],
        data: &[".cursor"],
    },
    AgentRule {
        id: "gemini-cli",
        name: "Gemini CLI",
        supported: false,
        apps: &[],
        commands: &["gemini"],
        data: &[".gemini"],
    },
    AgentRule {
        id: "qwen-code",
        name: "Qwen Code",
        supported: false,
        apps: &[],
        commands: &["qwen"],
        data: &[".qwen"],
    },
    AgentRule {
        id: "qwen-work",
        name: "千问办公",
        supported: false,
        apps: &[app(&["QwenWorkCN.app"], "cn.qwenwork.desktop.mac")],
        commands: &[],
        data: &[],
    },
    AgentRule {
        id: "goose",
        name: "Goose",
        supported: false,
        apps: &[],
        commands: &["goose"],
        data: &[".config/goose/config.yaml"],
    },
    AgentRule {
        id: "crush",
        name: "Crush",
        supported: false,
        apps: &[],
        commands: &["crush"],
        data: &[".config/crush/crush.json"],
    },
    AgentRule {
        id: "droid",
        name: "Droid",
        supported: false,
        apps: &[],
        commands: &["droid"],
        data: &[".factory"],
    },
    AgentRule {
        id: "kimi",
        name: "Kimi Code",
        supported: false,
        apps: &[],
        commands: &["kimi", "kimi-cli"],
        data: &[".kimi"],
    },
    AgentRule {
        id: "minimax-code",
        name: "MiniMax Code",
        supported: false,
        apps: &[app(&["MiniMax Code.app"], "com.minimax.agent.cn")],
        commands: &["mcode"],
        data: &[".minimax"],
    },
    AgentRule {
        id: "zcode",
        name: "ZCode",
        supported: false,
        apps: &[
            app(&["ZCode.app"], "dev.zcode.app"),
            app(&["Z Code.app"], "ai.z.zcode"),
        ],
        commands: &["zcode"],
        data: &[".zcode"],
    },
    AgentRule {
        id: "antigravity",
        name: "Antigravity",
        supported: false,
        apps: &[app(&["Antigravity.app"], "com.google.antigravity")],
        commands: &["agy"],
        data: &[".gemini/antigravity"],
    },
    AgentRule {
        id: "pi-desktop",
        name: "PI-Desktop",
        supported: false,
        apps: &[app(&["PI-Desktop.app"], "net.aiuo.pi-desktop")],
        commands: &[],
        data: &[],
    },
];

fn home_path(home: &Path, relative: &str) -> PathBuf {
    home.join(relative)
}

fn bundle_matches(app: &Path, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        return app.is_dir();
    };
    let plist = app.join("Contents/Info.plist");
    if !plist.is_file() {
        return false;
    }
    if std::fs::read(&plist).ok().is_some_and(|bytes| {
        String::from_utf8_lossy(&bytes).contains(&format!("<string>{expected}</string>"))
    }) {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        return Command::new("/usr/bin/plutil")
            .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
            .arg(&plist)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .is_some_and(|output| String::from_utf8_lossy(&output.stdout).trim() == expected);
    }
    #[cfg(not(target_os = "macos"))]
    false
}

fn cli_dirs(home: &Path, path: Option<&OsStr>) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = path
        .into_iter()
        .flat_map(|value| {
            value
                .to_string_lossy()
                .split(':')
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect();
    directories.extend([
        home.join(".local/bin"),
        home.join(".volta/bin"),
        home.join(".bun/bin"),
        home.join(".npm-global/bin"),
        home.join(".opencode/bin"),
        home.join(".cargo/bin"),
        home.join("Library/pnpm"),
        home.join(".local/share/pnpm"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
    ]);
    for base in [
        home.join(".nvm/versions/node"),
        home.join(".fnm/node-versions"),
        home.join(".asdf/installs/nodejs"),
        home.join(".local/share/mise/installs/node"),
    ] {
        let Ok(entries) = std::fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten() {
            let root = entry.path();
            for candidate in [root.join("bin"), root.join("installation/bin")] {
                if candidate.is_dir() {
                    directories.push(candidate);
                }
            }
        }
    }
    let mut unique = HashSet::new();
    directories
        .into_iter()
        .filter(|directory| unique.insert(directory.clone()))
        .collect()
}

fn scan_app_candidates(roots: &[PathBuf]) -> HashMap<String, Vec<PathBuf>> {
    let mut candidates: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut add = |path: PathBuf| {
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            return;
        };
        if !name.ends_with(".app") {
            return;
        }
        candidates
            .entry(name.to_ascii_lowercase())
            .or_default()
            .push(path);
    };
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(OsStr::to_str) == Some("app") {
                add(path);
                continue;
            }
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(children) = std::fs::read_dir(&path) else {
                continue;
            };
            for child in children.flatten() {
                let candidate = child.path();
                if candidate.extension().and_then(OsStr::to_str) == Some("app") {
                    add(candidate);
                }
            }
        }
    }
    candidates
}

fn run_with_timeout(mut command: Command, timeout: Duration) -> Option<(bool, String)> {
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    };
    let bytes = reader.join().ok()?;
    Some((
        status.success(),
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

#[cfg(target_os = "macos")]
fn spotlight_apps(ids: &[String]) -> HashMap<String, Vec<PathBuf>> {
    let mut output = HashMap::new();
    if ids.is_empty() {
        return output;
    }
    let query = ids
        .iter()
        .map(|id| format!("kMDItemCFBundleIdentifier == '{id}'"))
        .collect::<Vec<_>>()
        .join(" || ");
    let mut command = Command::new("/usr/bin/mdfind");
    command.args(["-attr", "kMDItemCFBundleIdentifier", &query]);
    let Some((true, text)) = run_with_timeout(command, Duration::from_secs(2)) else {
        return output;
    };
    const ATTR: &str = "   kMDItemCFBundleIdentifier = ";
    for line in text.lines() {
        let Some(index) = line.rfind(ATTR) else {
            continue;
        };
        let path = PathBuf::from(line[..index].trim());
        let id = line[index + ATTR.len()..].trim();
        if path.is_dir() && !path.to_string_lossy().contains("/.Trash/") {
            output
                .entry(id.to_owned())
                .or_insert_with(Vec::new)
                .push(path);
        }
    }
    output
}

#[cfg(not(target_os = "macos"))]
fn spotlight_apps(_ids: &[String]) -> HashMap<String, Vec<PathBuf>> {
    HashMap::new()
}

fn strip_ansi(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '\u{1b}' || chars.peek() != Some(&'[') {
            output.push(character);
            continue;
        }
        chars.next();
        for code in chars.by_ref() {
            if ('@'..='~').contains(&code) {
                break;
            }
        }
    }
    output
}

fn parse_magpie_output(output: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for raw in output.lines() {
        let line = strip_ansi(raw);
        let line = line.trim();
        if line.is_empty() || line.contains("not detected") {
            continue;
        }
        let Some(index) = line.find("  ") else {
            continue;
        };
        let name = line[..index].trim();
        if name.is_empty() {
            continue;
        }
        let detail = if line.contains("CLI not found") {
            "Magpie 本机检测（配置在，CLI 未找到）"
        } else {
            "Magpie 本机检测"
        };
        found.push((name.to_owned(), detail.to_owned()));
    }
    found
}

fn magpie_binary(home: &Path, command_dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("/Applications/magpie.app/Contents/MacOS/magpie"),
        home.join("Applications/magpie.app/Contents/MacOS/magpie"),
    ];
    candidates.extend(
        command_dirs
            .iter()
            .map(|directory| directory.join("magpie")),
    );
    candidates.into_iter().find(|candidate| candidate.is_file())
}

fn magpie_findings(home: &Path, command_dirs: &[PathBuf]) -> Vec<(String, String)> {
    let Some(binary) = magpie_binary(home, command_dirs) else {
        return Vec::new();
    };
    let mut command = Command::new(binary);
    command.arg("agents");
    let Some((true, output)) = run_with_timeout(command, Duration::from_millis(1500)) else {
        return Vec::new();
    };
    parse_magpie_output(&output)
}

fn slug(value: &str) -> String {
    let mut output = String::new();
    let mut separator = false;
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            if separator && !output.is_empty() {
                output.push('-');
            }
            output.push(character.to_ascii_lowercase());
            separator = false;
        } else {
            separator = true;
        }
    }
    if output.is_empty() {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        value.hash(&mut hash);
        format!("agent-{:x}", hash.finish())
    } else {
        output
    }
}

fn magpie_rule_id(name: &str) -> String {
    let normalized = name.trim().to_ascii_lowercase();
    let alias = match normalized.as_str() {
        "workbuddy ai" | "deepseek harness" | "dsh desktop" => {
            Some(if normalized == "workbuddy ai" {
                "workbuddy"
            } else {
                "dsh"
            })
        }
        "cherry studio" => Some("cherrystudio"),
        "open code review" => Some("open-code-review"),
        "pi-desktop" => Some("pi-desktop"),
        "kimi code" => Some("kimi"),
        _ => None,
    };
    if let Some(alias) = alias {
        return alias.to_owned();
    }
    RULES
        .iter()
        .find(|rule| rule.name.eq_ignore_ascii_case(name))
        .map(|rule| rule.id.to_owned())
        .unwrap_or_else(|| slug(name))
}

fn push_evidence(evidence: &mut Vec<Evidence>, kind: &str, detail: String) {
    if !evidence
        .iter()
        .any(|item| item.kind == kind && item.detail == detail)
    {
        evidence.push(Evidence {
            kind: kind.to_owned(),
            detail,
        });
    }
}

fn discover_from_inputs(
    home: &Path,
    path: Option<&OsStr>,
    app_candidates: &HashMap<String, Vec<PathBuf>>,
    spotlight: &HashMap<String, Vec<PathBuf>>,
    extra_data: &[(&str, PathBuf)],
    magpie: &[(String, String)],
) -> Vec<DiscoveredAgent> {
    let command_dirs = cli_dirs(home, path);
    let mut agents: Vec<DiscoveredAgent> = Vec::new();
    for rule in RULES {
        let mut evidence = Vec::new();
        let mut app_seen = HashSet::new();
        for app in rule.apps {
            let mut candidates = Vec::new();
            for file in app.files {
                if let Some(paths) = app_candidates.get(&file.to_ascii_lowercase()) {
                    candidates.extend(paths.iter().cloned());
                }
            }
            if let Some(bundle) = app.bundle {
                if let Some(paths) = spotlight.get(bundle) {
                    candidates.extend(paths.iter().cloned());
                }
            }
            for candidate in candidates {
                if !bundle_matches(&candidate, app.bundle) || !app_seen.insert(candidate.clone()) {
                    continue;
                }
                push_evidence(
                    &mut evidence,
                    "app",
                    candidate.to_string_lossy().into_owned(),
                );
            }
        }
        for command in rule.commands {
            for directory in &command_dirs {
                let candidate = directory.join(command);
                if candidate.is_file() {
                    push_evidence(
                        &mut evidence,
                        "cli",
                        candidate.to_string_lossy().into_owned(),
                    );
                    break;
                }
            }
        }
        for relative in rule.data {
            let candidate = home_path(home, relative);
            if candidate.exists() {
                push_evidence(
                    &mut evidence,
                    "data",
                    candidate.to_string_lossy().into_owned(),
                );
            }
        }
        for (id, candidate) in extra_data {
            if *id == rule.id && candidate.exists() {
                push_evidence(
                    &mut evidence,
                    "data",
                    candidate.to_string_lossy().into_owned(),
                );
            }
        }
        if !evidence.is_empty() {
            agents.push(DiscoveredAgent {
                id: rule.id.into(),
                name: rule.name.into(),
                supported: rule.supported,
                evidence,
            });
        }
    }
    for (name, detail) in magpie {
        let id = magpie_rule_id(name);
        if let Some(agent) = agents.iter_mut().find(|agent| agent.id == id) {
            push_evidence(&mut agent.evidence, "detected", detail.clone());
            continue;
        }
        agents.push(DiscoveredAgent {
            id,
            name: name.clone(),
            supported: false,
            evidence: vec![Evidence {
                kind: "detected".into(),
                detail: detail.clone(),
            }],
        });
    }
    agents.sort_by_key(|agent| (!agent.supported, agent.name.to_ascii_lowercase()));
    agents
}

#[cfg(test)]
fn discovery_local(
    home: &Path,
    path: Option<&OsStr>,
    app_roots: &[PathBuf],
    extra_data: &[(&str, PathBuf)],
    magpie: &[(String, String)],
) -> Vec<DiscoveredAgent> {
    let app_candidates = scan_app_candidates(app_roots);
    discover_from_inputs(
        home,
        path,
        &app_candidates,
        &HashMap::new(),
        extra_data,
        magpie,
    )
}

fn environment_paths() -> Vec<(&'static str, PathBuf)> {
    let mut paths = Vec::new();
    for (variable, id) in [
        ("CODEX_HOME", "codex"),
        ("CLAUDE_CONFIG_DIR", "claude-code"),
        ("DSH_HOME", "dsh"),
        ("PI_CODING_AGENT_DIR", "pi"),
        ("QODER_CONFIG_DIR", "qoder"),
        ("QODERCN_CONFIG_DIR", "qoder-cn"),
        ("OPENCLAW_CONFIG_PATH", "openclaw"),
        ("OPENCLAW_STATE_DIR", "openclaw"),
    ] {
        if let Some(path) = std::env::var_os(variable).map(PathBuf::from) {
            if path.is_absolute() {
                paths.push((id, path));
            }
        }
    }
    if let Some(path) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        if path.is_absolute() {
            paths.push(("opencode", path.join("opencode")));
        }
    }
    paths
}

#[tauri::command]
pub async fn discover_agents(app: AppHandle) -> Result<Vec<DiscoveredAgent>, String> {
    let home = app.path().home_dir().map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let app_roots = [PathBuf::from("/Applications"), home.join("Applications")];
        let path = std::env::var_os("PATH");
        let command_dirs = cli_dirs(&home, path.as_deref());
        let app_candidates = scan_app_candidates(&app_roots);
        let mut bundle_ids: Vec<String> = RULES
            .iter()
            .flat_map(|rule| rule.apps.iter())
            .filter_map(|app| app.bundle.map(str::to_owned))
            .collect();
        bundle_ids.sort();
        bundle_ids.dedup();
        let spotlight = spotlight_apps(&bundle_ids);
        let magpie = magpie_findings(&home, &command_dirs);
        discover_from_inputs(
            &home,
            path.as_deref(),
            &app_candidates,
            &spotlight,
            &environment_paths(),
            &magpie,
        )
    })
    .await
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "agent-hub-discovery-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn reports_builtin_evidence_without_trusting_leftover_workbuddy_data() {
        let root = temporary("evidence");
        let home = root.join("home");
        let applications = root.join("Applications");
        let bin = root.join("bin");
        std::fs::create_dir_all(home.join(".dsh")).unwrap();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".workbuddy")).unwrap();
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        std::fs::create_dir_all(home.join(".local/share/opencode")).unwrap();
        std::fs::create_dir_all(home.join("Library/Application Support/CherryStudio")).unwrap();
        std::fs::write(
            home.join("Library/Application Support/CherryStudio/config.json"),
            "{}",
        )
        .unwrap();
        std::fs::create_dir_all(applications.join("AI/WorkBuddy.app/Contents")).unwrap();
        std::fs::write(
            applications.join("AI/WorkBuddy.app/Contents/Info.plist"),
            "<string>com.tencent.workbuddy.mac</string>",
        )
        .unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("pi"), []).unwrap();
        let found = discovery_local(&home, Some(bin.as_os_str()), &[applications], &[], &[]);
        let ids: Vec<_> = found.iter().map(|agent| agent.id.as_str()).collect();
        assert!(ids.contains(&"codex") == false);
        assert!(ids.contains(&"workbuddy"));
        assert!(ids.contains(&"dsh"));
        assert!(ids.contains(&"claude-code"));
        assert!(ids.contains(&"pi"));
        assert!(ids.contains(&"opencode"));
        assert!(ids.contains(&"cherrystudio"));
        assert!(found
            .iter()
            .find(|agent| agent.id == "workbuddy")
            .unwrap()
            .evidence
            .iter()
            .any(|evidence| evidence.detail.contains("AI/WorkBuddy.app")));
        assert!(
            found
                .iter()
                .find(|agent| agent.id == "pi")
                .unwrap()
                .supported
        );
        assert!(
            found
                .iter()
                .find(|agent| agent.id == "opencode")
                .unwrap()
                .supported
        );
        assert!(
            found
                .iter()
                .find(|agent| agent.id == "claude-code")
                .unwrap()
                .supported
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_bundle_name_alone_does_not_masquerade_as_another_edition() {
        let root = temporary("bundle");
        let home = root.join("home");
        let applications = root.join("Applications");
        std::fs::create_dir_all(applications.join("ChatGPT.app/Contents")).unwrap();
        std::fs::write(
            applications.join("ChatGPT.app/Contents/Info.plist"),
            "<string>com.openai.chat</string>",
        )
        .unwrap();
        let found = discovery_local(&home, Some(OsStr::new("")), &[applications], &[], &[]);
        assert!(found.iter().all(|agent| agent.id != "codex"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn magpie_output_adds_plugin_agents_and_ignores_not_detected_rows() {
        let parsed = parse_magpie_output(
            "  Claude Code               configured\n  DBX                       —\n  Missing Agent             not detected\n  Hermes Agent              CLI not found\n",
        );
        assert_eq!(
            parsed,
            vec![
                ("Claude Code".to_owned(), "Magpie 本机检测".to_owned()),
                ("DBX".to_owned(), "Magpie 本机检测".to_owned()),
                (
                    "Hermes Agent".to_owned(),
                    "Magpie 本机检测（配置在，CLI 未找到）".to_owned()
                ),
            ]
        );
        let root = temporary("magpie");
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let found = discovery_local(&home, Some(OsStr::new("")), &[], &[], &parsed);
        let ids: Vec<_> = found
            .iter()
            .filter(|agent| agent.evidence.iter().any(|item| item.kind == "detected"))
            .map(|agent| agent.id.as_str())
            .collect();
        assert_eq!(ids, vec!["claude-code", "dbx", "hermes"]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
