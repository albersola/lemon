use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::AgentKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandSource {
    Builtin,
    Session,
    Project,
    User,
    Skill,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub argument_hint: Option<String>,
    pub source: CommandSource,
    pub takes_args: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodexSlashAction {
    /// Run `codex exec review` with optional parsed target flags or custom prompt.
    Review(CodexReviewTarget),
    /// Expand to a prepared prompt sent to `codex exec`.
    ExpandedPrompt(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodexReviewTarget {
    Uncommitted,
    Base(String),
    Commit(String),
    CustomPrompt(String),
}

const MAX_FRONTMATTER_BYTES: usize = 8192;
const MAX_PROMPT_FILE_BYTES: usize = 64 * 1024;
const MAX_SCAN_ENTRIES: usize = 200;

/// Split a slash-prefixed prompt into `(command_name, args_remainder)`.
/// Returns `None` if `input` does not start with `/` followed by a valid command token.
pub fn parse_slash_command(input: &str) -> Option<(&str, &str)> {
    let trimmed = input.trim();
    let rest = trimmed.strip_prefix('/')?;
    if rest.is_empty() {
        return None;
    }
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty() || !name.chars().all(is_valid_cmd_char) {
        return None;
    }
    let args = rest[end..].trim();
    Some((name, args))
}

fn is_valid_cmd_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')
}

pub fn is_session_clear_command(input: &str) -> bool {
    matches!(
        parse_slash_command(input),
        Some((name, "")) if name.eq_ignore_ascii_case("clear") || name.eq_ignore_ascii_case("new")
    )
}

fn builtin_commands(agent: AgentKind, include_session: bool) -> Vec<SlashCommand> {
    let mut list = match agent {
        AgentKind::Claude => vec![
            cmd("compact", "Summarize conversation history to free up context", Some("[instructions]"), CommandSource::Builtin, true),
            cmd("init", "Initialize project with a CLAUDE.md guide", None, CommandSource::Builtin, false),
            cmd("review", "Review code changes", Some("[target]"), CommandSource::Builtin, true),
            cmd("security-review", "Run a security review on current changes", None, CommandSource::Builtin, false),
            cmd("pr-comments", "Fetch and analyze pull request comments", Some("[pr]"), CommandSource::Builtin, true),
        ],
        AgentKind::Agy => vec![
            cmd("plan", "Research and write a step-by-step plan before editing", Some("<task>"), CommandSource::Builtin, true),
            cmd("compact", "Summarize conversation history to free up context", None, CommandSource::Builtin, false),
            cmd("grill-me", "Interactive interview to align on design decisions", Some("<topic>"), CommandSource::Builtin, true),
            cmd("boost", "Deep thinking, strategic planning, and rigorous verification", Some("<task>"), CommandSource::Builtin, true),
            cmd("goal", "Long-running thorough mode until the goal is achieved", Some("<task>"), CommandSource::Builtin, true),
            cmd("learn", "Persist corrections or setup knowledge for future tasks", Some("[topic]"), CommandSource::Builtin, true),
            cmd("teamwork", "Coordinate a team of autonomous agents", Some("<task>"), CommandSource::Builtin, true),
            cmd("browser", "Web browsing and web application interaction", Some("<task>"), CommandSource::Builtin, true),
            cmd("schedule", "Run a recurring schedule or one-shot timer", Some("<task>"), CommandSource::Builtin, true),
        ],
        AgentKind::Codex => vec![
            cmd("review", "Run Codex code review on repository changes", Some("[--base main | --commit sha | notes]"), CommandSource::Builtin, true),
            cmd("init", "Generate or update AGENTS.md for this project", None, CommandSource::Builtin, false),
        ],
    };

    if include_session {
        let clear = cmd(
            "clear",
            "Reset conversation context and start fresh in this session",
            None,
            CommandSource::Session,
            false,
        );
        let insert_idx = usize::from(!list.is_empty());
        list.insert(insert_idx, clear);
    }

    list
}

fn cmd(
    name: impl Into<String>,
    description: impl Into<String>,
    argument_hint: Option<&str>,
    source: CommandSource,
    takes_args: bool,
) -> SlashCommand {
    SlashCommand {
        name: name.into(),
        description: description.into(),
        argument_hint: argument_hint.map(str::to_string),
        source,
        takes_args,
    }
}

/// Interactive-only TUI commands that don't make sense in Lemon's headless chat UI.
fn is_tui_only_claude_command(name: &str) -> bool {
    matches!(
        name,
        "exit"
            | "quit"
            | "logout"
            | "login"
            | "vim"
            | "theme"
            | "terminal-setup"
            | "ide"
            | "resume"
            | "statusline"
            | "permissions"
            | "config"
            | "model"
            | "effort"
            | "clear"
            | "new"
            | "help"
            | "bug"
            | "feedback"
            | "doctor"
            | "upgrade"
            | "install-github-app"
            | "install-slack-app"
            | "mcp"
            | "hooks"
            | "agents"
            | "add-dir"
            | "export"
            | "memory"
            | "rename"
            | "rewind"
            | "tasks"
            | "bashes"
            | "copy"
            | "color"
            | "keybindings"
    )
}

pub fn list_commands(
    agent: AgentKind,
    cwd: Option<&Path>,
    home: &Path,
    dynamic_names: &[String],
    include_session: bool,
) -> Vec<SlashCommand> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |item: SlashCommand| {
        let key = item.name.to_ascii_lowercase();
        if !key.is_empty() && seen.insert(key) {
            out.push(item);
        }
    };

    for item in builtin_commands(agent, include_session) {
        push_unique(item);
    }

    match agent {
        AgentKind::Claude => {
            if let Some(dir) = cwd {
                for item in scan_markdown_commands(&dir.join(".claude/commands"), CommandSource::Project) {
                    push_unique(item);
                }
                for item in scan_skills_dir(&dir.join(".claude/skills")) {
                    push_unique(item);
                }
            }
            for item in scan_markdown_commands(&home.join(".claude/commands"), CommandSource::User) {
                push_unique(item);
            }
            for item in scan_skills_dir(&home.join(".claude/skills")) {
                push_unique(item);
            }
            for raw in dynamic_names {
                let name = raw.trim().trim_start_matches('/');
                if name.is_empty()
                    || !name.chars().all(is_valid_cmd_char)
                    || is_tui_only_claude_command(&name.to_ascii_lowercase())
                {
                    continue;
                }
                push_unique(cmd(
                    name,
                    "Reported by Claude session",
                    None,
                    CommandSource::Builtin,
                    true,
                ));
            }
        }
        AgentKind::Agy => {
            if let Some(dir) = cwd {
                for ancestor in ancestor_dirs_to_repo_root(dir) {
                    for sub in [".agents/skills", ".agent/skills"] {
                        for item in scan_skills_dir(&ancestor.join(sub)) {
                            push_unique(item);
                        }
                    }
                }
            }
            for sub in [".gemini/config/skills", ".gemini/antigravity/skills"] {
                for item in scan_skills_dir(&home.join(sub)) {
                    push_unique(item);
                }
            }
        }
        AgentKind::Codex => {
            if let Some(dir) = cwd {
                for ancestor in ancestor_dirs_to_repo_root(dir) {
                    for sub in [".agents/skills", ".codex/skills"] {
                        for item in scan_skills_dir(&ancestor.join(sub)) {
                            push_unique(item);
                        }
                    }
                }
            }
            for sub in [".codex/skills", ".agents/skills"] {
                for item in scan_skills_dir(&home.join(sub)) {
                    push_unique(item);
                }
            }
            for item in scan_markdown_commands(&home.join(".codex/prompts"), CommandSource::User) {
                push_unique(item);
            }
        }
    }

    out
}

/// Resolve a Codex slash command into a special CLI invocation (`codex exec review`)
/// or an expanded prompt (skills -> `$skill`, custom `~/.codex/prompts/<name>.md`, `/init`).
pub fn resolve_codex_slash(prompt: &str, cwd: &Path, home: &Path) -> Option<CodexSlashAction> {
    let (name, args) = parse_slash_command(prompt)?;
    let lower = name.to_ascii_lowercase();

    if lower == "review" {
        return Some(CodexSlashAction::Review(parse_codex_review_args(args)));
    }

    if lower == "init" && args.is_empty() {
        return Some(CodexSlashAction::ExpandedPrompt(
            "Analyze this repository's structure, build/test commands, and conventions, then create or update AGENTS.md with concise guidance for coding agents.".into(),
        ));
    }

    // Check Codex skills: rewrite `/skill-name args` to `$skill-name args`.
    let mut skill_names = HashSet::new();
    for ancestor in ancestor_dirs_to_repo_root(cwd) {
        for sub in [".agents/skills", ".codex/skills"] {
            for item in scan_skills_dir(&ancestor.join(sub)) {
                skill_names.insert(item.name.to_ascii_lowercase());
            }
        }
    }
    for sub in [".codex/skills", ".agents/skills"] {
        for item in scan_skills_dir(&home.join(sub)) {
            skill_names.insert(item.name.to_ascii_lowercase());
        }
    }
    if skill_names.contains(&lower) {
        let rewritten = if args.is_empty() {
            format!("${name}")
        } else {
            format!("${name} {args}")
        };
        return Some(CodexSlashAction::ExpandedPrompt(rewritten));
    }

    // Check custom prompts in `~/.codex/prompts/`.
    if let Some(body) = load_codex_prompt_file(&home.join(".codex/prompts"), name) {
        let expanded = expand_prompt_template(&body, args);
        return Some(CodexSlashAction::ExpandedPrompt(expanded));
    }

    None
}

fn parse_codex_review_args(args: &str) -> CodexReviewTarget {
    let trimmed = args.trim();
    if trimmed.is_empty() || trimmed == "--uncommitted" || trimmed == "uncommitted" {
        return CodexReviewTarget::Uncommitted;
    }
    if let Some(rest) = trimmed
        .strip_prefix("--base ")
        .or_else(|| trimmed.strip_prefix("base "))
    {
        let branch = rest.trim();
        if !branch.is_empty() && !branch.contains(char::is_whitespace) {
            return CodexReviewTarget::Base(branch.to_string());
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix("--commit ")
        .or_else(|| trimmed.strip_prefix("commit "))
    {
        let sha = rest.trim();
        if !sha.is_empty() && !sha.contains(char::is_whitespace) {
            return CodexReviewTarget::Commit(sha.to_string());
        }
    }
    CodexReviewTarget::CustomPrompt(trimmed.to_string())
}

fn load_codex_prompt_file(prompts_dir: &Path, name: &str) -> Option<String> {
    if !prompts_dir.is_dir() {
        return None;
    }
    let rel = name.replace(':', "/");
    if rel.contains("..") || rel.starts_with('/') {
        return None;
    }
    let path = prompts_dir.join(format!("{rel}.md"));
    let mut file = fs::File::open(path).ok()?;
    let mut buf = String::new();
    file.by_ref().take(MAX_PROMPT_FILE_BYTES as u64).read_to_string(&mut buf).ok()?;
    let body = strip_frontmatter(&buf).trim();
    (!body.is_empty()).then(|| body.to_string())
}

fn expand_prompt_template(body: &str, args: &str) -> String {
    if body.contains("$ARGUMENTS") {
        body.replace("$ARGUMENTS", args)
    } else if args.is_empty() {
        body.to_string()
    } else {
        format!("{body}\n\n{args}")
    }
}

fn ancestor_dirs_to_repo_root(start: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut cur = Some(start);
    for _ in 0..8 {
        let Some(p) = cur else { break };
        dirs.push(p.to_path_buf());
        if p.join(".git").exists() {
            break;
        }
        cur = p.parent();
    }
    dirs
}

fn scan_skills_dir(dir: &Path) -> Vec<SlashCommand> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    let mut count = 0usize;
    for entry in entries.flatten() {
        count += 1;
        if count > MAX_SCAN_ENTRIES {
            break;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let skill_md = path.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let folder_name = match path.file_name().and_then(|s| s.to_str()) {
            Some(n) if !n.is_empty() && !n.starts_with('.') => n.to_string(),
            _ => continue,
        };
        let meta = read_markdown_meta(&skill_md);
        let name = meta
            .name
            .filter(|n| !n.is_empty() && n.chars().all(is_valid_cmd_char))
            .unwrap_or(folder_name);
        let description = meta
            .description
            .unwrap_or_else(|| format!("Run {name} skill"));
        out.push(SlashCommand {
            name,
            description,
            argument_hint: meta.argument_hint,
            source: CommandSource::Skill,
            takes_args: true,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn scan_markdown_commands(root: &Path, source: CommandSource) -> Vec<SlashCommand> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut remaining = MAX_SCAN_ENTRIES;
    scan_markdown_recursive(root, root, source, 0, &mut remaining, &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn scan_markdown_recursive(
    root: &Path,
    dir: &Path,
    source: CommandSource,
    depth: usize,
    remaining: &mut usize,
    out: &mut Vec<SlashCommand>,
) {
    if depth > 3 || *remaining == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if *remaining == 0 {
            break;
        }
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            scan_markdown_recursive(root, &path, source, depth + 1, remaining, out);
            continue;
        }
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        *remaining = remaining.saturating_sub(1);
        let Ok(rel) = path.strip_prefix(root) else { continue };
        let rel_no_ext = rel.with_extension("");
        let parts: Vec<&str> = rel_no_ext
            .iter()
            .filter_map(|p| p.to_str())
            .collect();
        if parts.is_empty() {
            continue;
        }
        let name = parts.join(":");
        if !name.chars().all(is_valid_cmd_char) {
            continue;
        }
        let meta = read_markdown_meta(&path);
        let description = meta
            .description
            .unwrap_or_else(|| format!("Custom /{name} command"));
        out.push(SlashCommand {
            name,
            description,
            argument_hint: meta.argument_hint,
            source,
            takes_args: true,
        });
    }
}

#[derive(Default)]
struct MarkdownMeta {
    name: Option<String>,
    description: Option<String>,
    argument_hint: Option<String>,
}

fn read_markdown_meta(path: &Path) -> MarkdownMeta {
    let Ok(mut file) = fs::File::open(path) else {
        return MarkdownMeta::default();
    };
    let mut raw = String::new();
    let _ = file.by_ref().take(MAX_FRONTMATTER_BYTES as u64).read_to_string(&mut raw);
    parse_markdown_meta(&raw)
}

fn parse_markdown_meta(raw: &str) -> MarkdownMeta {
    let mut meta = MarkdownMeta::default();
    let trimmed = raw.trim_start_matches('\u{feff}');
    if let Some(after_open) = trimmed.strip_prefix("---\n").or_else(|| trimmed.strip_prefix("---\r\n"))
        && let Some(end_idx) = find_frontmatter_end(after_open)
    {
        let fm = &after_open[..end_idx];
        let fields = parse_simple_yaml(fm);
        meta.name = fields.get("name").cloned();
        meta.description = fields.get("description").map(|s| truncate_desc(s));
        meta.argument_hint = fields
            .get("argument-hint")
            .or_else(|| fields.get("argument_hint"))
            .map(|s| truncate_desc(s));
    }

    if meta.description.is_none() {
        let body = strip_frontmatter(trimmed);
        for line in body.lines() {
            let l = line.trim().trim_start_matches('#').trim();
            if !l.is_empty() {
                meta.description = Some(truncate_desc(l));
                break;
            }
        }
    }

    meta
}

fn find_frontmatter_end(s: &str) -> Option<usize> {
    let mut offset = 0;
    for line in s.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            return Some(offset);
        }
        offset += line.len();
    }
    None
}

fn strip_frontmatter(raw: &str) -> &str {
    let trimmed = raw.trim_start_matches('\u{feff}');
    if let Some(after_open) = trimmed.strip_prefix("---\n").or_else(|| trimmed.strip_prefix("---\r\n"))
        && let Some(end_idx) = find_frontmatter_end(after_open)
    {
        let rest = &after_open[end_idx..];
        if let Some(nl) = rest.find('\n') {
            return &rest[nl + 1..];
        }
        return "";
    }
    trimmed
}

fn parse_simple_yaml(fm: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let lines: Vec<&str> = fm.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with(' ') || line.starts_with('\t') || line.trim().is_empty() || line.trim_start().starts_with('#') {
            i += 1;
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            i += 1;
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if matches!(val, ">" | ">-" | "|" | "|-") {
            let mut block = Vec::new();
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if next.starts_with(' ') || next.starts_with('\t') {
                    let t = next.trim();
                    if !t.is_empty() {
                        block.push(t);
                    }
                    i += 1;
                } else if next.trim().is_empty() {
                    i += 1;
                } else {
                    break;
                }
            }
            let joined = block.join(" ");
            if !joined.is_empty() {
                out.insert(key, joined);
            }
            continue;
        }
        let cleaned = unquote_yaml(val);
        if !cleaned.is_empty() {
            out.insert(key, cleaned);
        }
        i += 1;
    }
    out
}

fn unquote_yaml(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\''))) {
        t[1..t.len() - 1].trim().to_string()
    } else {
        t.to_string()
    }
}

fn truncate_desc(s: &str) -> String {
    let normalized: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = normalized.chars().take(140).collect();
    if normalized.chars().count() > 140 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slash_commands() {
        assert_eq!(parse_slash_command("/plan add auth"), Some(("plan", "add auth")));
        assert_eq!(parse_slash_command("  /compact  "), Some(("compact", "")));
        assert_eq!(parse_slash_command("/ns:deploy prod"), Some(("ns:deploy", "prod")));
        assert_eq!(parse_slash_command("/"), None);
        assert_eq!(parse_slash_command("/ plan"), None);
        assert_eq!(parse_slash_command("hello /plan"), None);
        assert!(is_session_clear_command("/clear"));
        assert!(is_session_clear_command(" /NEW "));
        assert!(!is_session_clear_command("/clear something"));
    }

    #[test]
    fn parses_yaml_frontmatter_and_folded_descriptions() {
        let raw = "---\nname: my-skill\ndescription: >-\n  Does helpful\n  multi-line work.\nargument-hint: \"<target>\"\n---\n# Heading\nBody\n";
        let meta = parse_markdown_meta(raw);
        assert_eq!(meta.name.as_deref(), Some("my-skill"));
        assert_eq!(meta.description.as_deref(), Some("Does helpful multi-line work."));
        assert_eq!(meta.argument_hint.as_deref(), Some("<target>"));
        assert_eq!(strip_frontmatter(raw).trim(), "# Heading\nBody");
    }

    #[test]
    fn discovers_project_commands_and_skills() {
        let tmp = std::env::temp_dir().join(format!("lemon-cmd-test-{}", uuid::Uuid::new_v4()));
        let home = tmp.join("home");
        let proj = tmp.join("proj");
        fs::create_dir_all(proj.join(".claude/commands/git")).unwrap();
        fs::create_dir_all(proj.join(".agents/skills/my-audit")).unwrap();
        fs::create_dir_all(home.join(".codex/prompts")).unwrap();
        fs::write(
            proj.join(".claude/commands/git/pr.md"),
            "---\ndescription: Open a clean PR\nargument-hint: \"[base]\"\n---\nMake a PR",
        )
        .unwrap();
        fs::write(
            proj.join(".agents/skills/my-audit/SKILL.md"),
            "---\nname: my-audit\ndescription: Audit repository security\n---\nInstructions",
        )
        .unwrap();
        fs::write(
            home.join(".codex/prompts/explain.md"),
            "Explain this clearly:\n$ARGUMENTS",
        )
        .unwrap();

        let claude_cmds = list_commands(AgentKind::Claude, Some(&proj), &home, &["custom-plugin:run".into(), "exit".into()], true);
        assert!(claude_cmds.iter().any(|c| c.name == "compact"));
        assert!(claude_cmds.iter().any(|c| c.name == "clear" && c.source == CommandSource::Session));
        assert!(claude_cmds.iter().any(|c| c.name == "git:pr" && c.description == "Open a clean PR"));
        assert!(claude_cmds.iter().any(|c| c.name == "custom-plugin:run"));
        assert!(!claude_cmds.iter().any(|c| c.name == "exit"));

        let agy_cmds = list_commands(AgentKind::Agy, Some(&proj), &home, &[], false);
        assert!(agy_cmds.iter().any(|c| c.name == "plan"));
        assert!(!agy_cmds.iter().any(|c| c.name == "clear"));
        assert!(agy_cmds.iter().any(|c| c.name == "my-audit" && c.source == CommandSource::Skill));

        let codex_cmds = list_commands(AgentKind::Codex, Some(&proj), &home, &[], true);
        assert!(codex_cmds.iter().any(|c| c.name == "review"));
        assert!(codex_cmds.iter().any(|c| c.name == "my-audit" && c.source == CommandSource::Skill));
        assert!(codex_cmds.iter().any(|c| c.name == "explain" && c.source == CommandSource::User));

        assert_eq!(
            resolve_codex_slash("/review", &proj, &home),
            Some(CodexSlashAction::Review(CodexReviewTarget::Uncommitted))
        );
        assert_eq!(
            resolve_codex_slash("/review --base main", &proj, &home),
            Some(CodexSlashAction::Review(CodexReviewTarget::Base("main".into())))
        );
        assert_eq!(
            resolve_codex_slash("/my-audit src/", &proj, &home),
            Some(CodexSlashAction::ExpandedPrompt("$my-audit src/".into()))
        );
        assert_eq!(
            resolve_codex_slash("/explain src/main.rs", &proj, &home),
            Some(CodexSlashAction::ExpandedPrompt("Explain this clearly:\nsrc/main.rs".into()))
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
