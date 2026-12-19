use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use serde_json::{Value, json};

use super::{
    AgentKind, ChatEvent, TurnRequest, TurnUsage,
    commands::{CodexReviewTarget, CodexSlashAction, resolve_codex_slash},
    driver::{AgentDriver, DriverInvocation, ParseOutput, TurnParser},
};

pub struct CodexDriver;

const SUPPORTED_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra"];

pub fn build_invocation(req: &TurnRequest) -> DriverInvocation {
    let slash_action = resolve_codex_slash(&req.prompt, &req.cwd, &req.home);
    if let Some(CodexSlashAction::Review(target)) = slash_action {
        return build_review_invocation(req, target);
    }

    let effective_prompt = match slash_action {
        Some(CodexSlashAction::ExpandedPrompt(expanded)) => expanded,
        _ => req.prompt.clone(),
    };

    let resume_id = req
        .external_session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut args = vec!["exec".into()];
    if resume_id.is_some() {
        args.push("resume".into());
    }
    // `--image` takes multiple values, so keep it ahead of the other flags
    // where the next `--flag` terminates it (never right before `-`).
    for img in &req.images {
        args.push("--image".into());
        args.push(img.path.to_string_lossy().into_owned());
    }
    args.push("--json".into());
    args.push("--skip-git-repo-check".into());

    push_common_codex_flags(&mut args, req, resume_id.is_some());

    if let Some(sid) = resume_id {
        args.push(sid.into());
    }
    args.push("-".into());

    DriverInvocation {
        args,
        stdin: Some(effective_prompt),
    }
}

fn build_review_invocation(req: &TurnRequest, target: CodexReviewTarget) -> DriverInvocation {
    let mut args = vec![
        "exec".into(),
        "review".into(),
        "--json".into(),
        "--skip-git-repo-check".into(),
    ];
    push_common_codex_flags(&mut args, req, true);

    let stdin = match target {
        CodexReviewTarget::Uncommitted => {
            args.push("--uncommitted".into());
            None
        }
        CodexReviewTarget::Base(branch) => {
            args.push("--base".into());
            args.push(branch);
            None
        }
        CodexReviewTarget::Commit(sha) => {
            args.push("--commit".into());
            args.push(sha);
            None
        }
        CodexReviewTarget::CustomPrompt(prompt) => {
            args.push("-".into());
            Some(prompt)
        }
    };

    DriverInvocation { args, stdin }
}

fn push_common_codex_flags(args: &mut Vec<String>, req: &TurnRequest, subcommand_mode: bool) {
    if let Some(model) = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default")
    {
        args.push("-m".into());
        args.push(model.into());
    }

    if let Some(effort) = req
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default" && SUPPORTED_EFFORTS.contains(s))
    {
        args.push("-c".into());
        args.push(format!(r#"model_reasoning_effort="{effort}""#));
    }

    if let Some(instructions) = req.instructions.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        // `-c` values are parsed as TOML, and a JSON-escaped string is a
        // valid TOML basic string, so quotes and newlines survive intact.
        let quoted = serde_json::to_string(instructions).unwrap_or_default();
        args.push("-c".into());
        args.push(format!("developer_instructions={quoted}"));
    }

    match req.mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some("read" | "plan" | "read-only") => {
            if subcommand_mode {
                args.push("-c".into());
                args.push(r#"sandbox_mode="read-only""#.into());
            } else {
                args.push("--sandbox".into());
                args.push("read-only".into());
            }
            args.push("-c".into());
            args.push(r#"approval_policy="never""#.into());
        }
        Some("unrestricted") => {
            args.push("--dangerously-bypass-approvals-and-sandbox".into());
        }
        Some("auto" | "default" | "accept-edits") | None | Some(_) => {
            if subcommand_mode {
                args.push("-c".into());
                args.push(r#"sandbox_mode="workspace-write""#.into());
            } else {
                args.push("--sandbox".into());
                args.push("workspace-write".into());
            }
            args.push("-c".into());
            args.push(r#"approval_policy="never""#.into());
        }
    }
}

impl AgentDriver for CodexDriver {
    fn id(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn build_invocation(&self, req: &TurnRequest) -> DriverInvocation {
        build_invocation(req)
    }

    fn new_parser(&self, req: &TurnRequest) -> Box<dyn TurnParser> {
        let is_review = matches!(
            resolve_codex_slash(&req.prompt, &req.cwd, &req.home),
            Some(CodexSlashAction::Review(_))
        );
        let preserve_existing_thread = is_review && req.external_session_id.is_some();
        Box::new(CodexTurnParser {
            turn_id: req.turn_id.clone(),
            requested_model: req.model.clone(),
            requested_mode: req.mode.clone(),
            last_thread_id: req.external_session_id.clone(),
            preserve_existing_thread,
            started_at: Instant::now(),
            next_step: 1,
            item_steps: HashMap::new(),
            emitted_tools: HashSet::new(),
            emitted_text_len: HashMap::new(),
            finished: false,
        })
    }
}

struct CodexTurnParser {
    turn_id: String,
    requested_model: Option<String>,
    requested_mode: Option<String>,
    last_thread_id: Option<String>,
    preserve_existing_thread: bool,
    started_at: Instant,
    next_step: u64,
    item_steps: HashMap<String, u64>,
    emitted_tools: HashSet<u64>,
    emitted_text_len: HashMap<String, usize>,
    finished: bool,
}

impl CodexTurnParser {
    fn step_for(&mut self, item: &Value) -> (String, u64) {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("anon_{}", self.next_step));
        let step = match self.item_steps.get(&id).copied() {
            Some(s) => s,
            None => {
                let s = self.next_step;
                self.next_step += 1;
                self.item_steps.insert(id.clone(), s);
                s
            }
        };
        (id, step)
    }

    fn emit_text_delta(&mut self, item_id: &str, step_index: u64, full_text: &str, thinking: bool, out: &mut ParseOutput) {
        let already = self.emitted_text_len.get(item_id).copied().unwrap_or(0);
        let delta = if full_text.len() >= already && full_text.is_char_boundary(already) {
            &full_text[already..]
        } else if already == 0 {
            full_text
        } else {
            ""
        };
        if delta.is_empty() {
            return;
        }
        self.emitted_text_len.insert(item_id.to_string(), full_text.len());
        if thinking {
            out.events.push(ChatEvent::ThinkingDelta {
                turn_id: self.turn_id.clone(),
                step_index,
                text: delta.to_string(),
            });
        } else {
            out.events.push(ChatEvent::TextDelta {
                turn_id: self.turn_id.clone(),
                step_index,
                text: delta.to_string(),
            });
        }
    }

    fn ensure_tool_call(&mut self, step_index: u64, tool_name: &str, parameters: Value, out: &mut ParseOutput) {
        if self.emitted_tools.insert(step_index) {
            out.events.push(ChatEvent::ToolCall {
                turn_id: self.turn_id.clone(),
                step_index,
                tool_name: tool_name.to_string(),
                parameters,
            });
        }
    }

    fn handle_item(&mut self, item: &Value, completed: bool, out: &mut ParseOutput) {
        let Some(kind) = item.get("type").and_then(Value::as_str) else { return };
        let (item_id, step_index) = self.step_for(item);

        match kind {
            "reasoning" => {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    self.emit_text_delta(&item_id, step_index, text, true, out);
                }
            }
            "agent_message" => {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    self.emit_text_delta(&item_id, step_index, text, false, out);
                }
            }
            "command_execution" => {
                let command = item.get("command").and_then(Value::as_str).unwrap_or("");
                self.ensure_tool_call(step_index, "shell", json!({ "command": command }), out);
                if completed {
                    let raw_out = item
                        .get("aggregated_output")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let exit_code = item.get("exit_code").and_then(Value::as_i64);
                    let status = item.get("status").and_then(Value::as_str).unwrap_or("");
                    let failed = status == "failed" || exit_code.is_some_and(|c| c != 0);
                    let error = if failed {
                        Some(match exit_code {
                            Some(code) => format!("Exited with status {code}"),
                            None => "Command failed".into(),
                        })
                    } else {
                        None
                    };
                    out.events.push(ChatEvent::ToolResult {
                        turn_id: self.turn_id.clone(),
                        step_index,
                        tool_name: "shell".into(),
                        output: raw_out,
                        error,
                        duration_seconds: None,
                    });
                }
            }
            "file_change" => {
                let changes = item.get("changes").and_then(Value::as_array);
                let first_path = changes
                    .and_then(|arr| arr.first())
                    .and_then(|c| c.get("path"))
                    .and_then(Value::as_str);
                let mut params = serde_json::Map::new();
                if let Some(p) = first_path {
                    params.insert("path".into(), Value::String(p.to_string()));
                }
                if let Some(c) = item.get("changes") {
                    params.insert("changes".into(), c.clone());
                }
                self.ensure_tool_call(step_index, "file_change", Value::Object(params), out);

                if completed {
                    let summary = changes.map(|arr| {
                        arr.iter()
                            .filter_map(|c| {
                                let p = c.get("path").and_then(Value::as_str)?;
                                let k = c.get("kind").and_then(Value::as_str).unwrap_or("update");
                                Some(format!("{k} {p}"))
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    });
                    let failed = item.get("status").and_then(Value::as_str) == Some("failed");
                    out.events.push(ChatEvent::ToolResult {
                        turn_id: self.turn_id.clone(),
                        step_index,
                        tool_name: "file_change".into(),
                        output: summary.filter(|s| !s.is_empty()),
                        error: failed.then(|| "File change failed".into()),
                        duration_seconds: None,
                    });
                }
            }
            "mcp_tool_call" => {
                let server = item.get("server").and_then(Value::as_str);
                let tool = item.get("tool").and_then(Value::as_str).unwrap_or("mcp_tool");
                let tool_name = match server {
                    Some(s) if !s.is_empty() => format!("{s}/{tool}"),
                    _ => tool.to_string(),
                };
                let params = item.get("arguments").cloned().unwrap_or(Value::Null);
                self.ensure_tool_call(step_index, &tool_name, params, out);

                if completed {
                    let output = item.get("result").and_then(|r| {
                        if r.is_null() {
                            None
                        } else {
                            r.as_str().map(str::to_string).or_else(|| Some(r.to_string()))
                        }
                    });
                    let error = item.get("error").and_then(|e| {
                        if e.is_null() {
                            None
                        } else {
                            e.get("message")
                                .and_then(Value::as_str)
                                .or_else(|| e.as_str())
                                .map(str::to_string)
                                .or_else(|| Some(e.to_string()))
                        }
                    });
                    out.events.push(ChatEvent::ToolResult {
                        turn_id: self.turn_id.clone(),
                        step_index,
                        tool_name,
                        output,
                        error,
                        duration_seconds: None,
                    });
                }
            }
            "web_search" => {
                let query = item.get("query").and_then(Value::as_str).unwrap_or("");
                self.ensure_tool_call(step_index, "web_search", json!({ "query": query }), out);
                if completed {
                    out.events.push(ChatEvent::ToolResult {
                        turn_id: self.turn_id.clone(),
                        step_index,
                        tool_name: "web_search".into(),
                        output: (!query.is_empty()).then(|| query.to_string()),
                        error: None,
                        duration_seconds: None,
                    });
                }
            }
            "error" => {
                if let Some(msg) = item.get("message").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    out.events.push(ChatEvent::Error {
                        turn_id: Some(self.turn_id.clone()),
                        message: msg.to_string(),
                    });
                }
            }
            _ => {}
        }
    }
}

impl TurnParser for CodexTurnParser {
    fn parse_line(&mut self, line: &str) -> ParseOutput {
        let mut out = ParseOutput::default();
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            return out;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            return out;
        };

        match val.get("type").and_then(Value::as_str) {
            Some("thread.started") => {
                if let Some(tid) = val.get("thread_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    let s = tid.to_string();
                    if !self.preserve_existing_thread {
                        self.last_thread_id = Some(s.clone());
                        out.external_session_id = Some(s.clone());
                    }
                    out.events.push(ChatEvent::Init {
                        turn_id: self.turn_id.clone(),
                        conversation_id: s,
                        model: self.requested_model.clone(),
                        permission_mode: self.requested_mode.clone(),
                    });
                }
            }
            Some("item.started" | "item.updated") => {
                if let Some(item) = val.get("item") {
                    self.handle_item(item, false, &mut out);
                }
            }
            Some("item.completed") => {
                if let Some(item) = val.get("item") {
                    self.handle_item(item, true, &mut out);
                }
            }
            Some("turn.completed") => {
                self.finished = true;
                let usage = val.get("usage").and_then(parse_usage);
                out.events.push(ChatEvent::TurnDone {
                    turn_id: self.turn_id.clone(),
                    status: "SUCCESS".into(),
                    conversation_id: self.last_thread_id.clone(),
                    duration_seconds: Some(self.started_at.elapsed().as_secs_f64()),
                    usage,
                    denied_actions: Vec::new(),
                });
            }
            Some("turn.failed") => {
                self.finished = true;
                let msg = val
                    .pointer("/error/message")
                    .or_else(|| val.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Codex turn failed")
                    .to_string();
                out.events.push(ChatEvent::Error {
                    turn_id: Some(self.turn_id.clone()),
                    message: msg,
                });
                out.events.push(ChatEvent::TurnDone {
                    turn_id: self.turn_id.clone(),
                    status: "ERROR".into(),
                    conversation_id: self.last_thread_id.clone(),
                    duration_seconds: Some(self.started_at.elapsed().as_secs_f64()),
                    usage: None,
                    denied_actions: Vec::new(),
                });
            }
            Some("error") => {
                if let Some(msg) = val.get("message").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    out.events.push(ChatEvent::Error {
                        turn_id: Some(self.turn_id.clone()),
                        message: msg.to_string(),
                    });
                }
            }
            _ => {}
        }

        out
    }

    fn finished(&self) -> bool {
        self.finished
    }

    fn external_session_id(&self) -> Option<String> {
        self.last_thread_id.clone()
    }
}

fn parse_usage(v: &Value) -> Option<TurnUsage> {
    let obj = v.as_object()?;
    let input_tokens = obj.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let output_tokens = obj.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_read_tokens = obj.get("cached_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let total_tokens = input_tokens.saturating_add(output_tokens);
    Some(TurnUsage {
        input_tokens,
        output_tokens,
        thinking_tokens: 0,
        cache_read_tokens,
        total_tokens,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn req(model: Option<&str>, effort: Option<&str>, mode: Option<&str>, ext: Option<&str>) -> TurnRequest {
        TurnRequest {
            turn_id: "t1".into(),
            prompt: "refactor src/main.rs".into(),
            images: Vec::new(),
            cwd: PathBuf::from("/tmp"),
            home: PathBuf::from("/tmp"),
            external_session_id: ext.map(str::to_string),
            model: model.map(str::to_string),
            effort: effort.map(str::to_string),
            mode: mode.map(str::to_string),
            instructions: None,
        }
    }

    #[test]
    fn passes_global_instructions_as_developer_instructions() {
        let mut r = req(None, None, None, None);
        assert!(!build_invocation(&r).args.iter().any(|a| a.starts_with("developer_instructions=")));

        r.instructions = Some("Use \"pnpm\".\nNever push.".into());
        let inv = build_invocation(&r);
        let pos = inv.args.iter().position(|a| a.starts_with("developer_instructions=")).unwrap();
        assert_eq!(inv.args[pos - 1], "-c");
        assert_eq!(inv.args[pos], r#"developer_instructions="Use \"pnpm\".\nNever push.""#);
        assert_eq!(inv.stdin.as_deref(), Some("refactor src/main.rs"));

        r.external_session_id = Some("th-1".into());
        let resumed = build_invocation(&r);
        assert!(resumed.args.iter().any(|a| a.starts_with("developer_instructions=")));
    }

    #[test]
    fn attaches_images_before_other_flags() {
        let mut r = req(None, None, None, Some("th-1"));
        r.images = vec![crate::chat::attachments::TurnImage {
            path: PathBuf::from("/tmp/a.png"),
            media_type: "image/png".into(),
        }];
        let inv = build_invocation(&r);
        assert_eq!(&inv.args[..5], ["exec", "resume", "--image", "/tmp/a.png", "--json"]);
        assert_eq!(inv.args.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn builds_review_subcommand_invocations() {
        let mut r = req(Some("gpt-6.2-sol"), Some("high"), Some("auto"), Some("thr-existing"));
        r.prompt = "/review".into();
        let inv = CodexDriver.build_invocation(&r);
        assert_eq!(inv.stdin, None);
        assert_eq!(
            inv.args,
            vec![
                "exec",
                "review",
                "--json",
                "--skip-git-repo-check",
                "-m",
                "gpt-6.2-sol",
                "-c",
                r#"model_reasoning_effort="high""#,
                "-c",
                r#"sandbox_mode="workspace-write""#,
                "-c",
                r#"approval_policy="never""#,
                "--uncommitted",
            ]
        );

        let mut p = CodexDriver.new_parser(&r);
        let out = p.parse_line(r#"{"type":"thread.started","thread_id":"thr-review-temp"}"#);
        assert_eq!(out.external_session_id, None);
        assert_eq!(p.external_session_id().as_deref(), Some("thr-existing"));

        r.prompt = "/review --base main".into();
        let base_inv = CodexDriver.build_invocation(&r);
        assert_eq!(base_inv.stdin, None);
        assert!(base_inv.args.windows(2).any(|w| w == ["--base", "main"]));

        r.prompt = "/review check error handling".into();
        let custom_inv = CodexDriver.build_invocation(&r);
        assert_eq!(custom_inv.stdin.as_deref(), Some("check error handling"));
        assert_eq!(custom_inv.args.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn builds_fresh_exec_invocation() {
        let r = req(Some("gpt-6.2-sol"), Some("ultra"), Some("read"), None);
        let inv = CodexDriver.build_invocation(&r);
        assert_eq!(inv.stdin.as_deref(), Some("refactor src/main.rs"));
        assert_eq!(
            inv.args,
            vec![
                "exec",
                "--json",
                "--skip-git-repo-check",
                "-m",
                "gpt-6.2-sol",
                "-c",
                r#"model_reasoning_effort="ultra""#,
                "--sandbox",
                "read-only",
                "-c",
                r#"approval_policy="never""#,
                "-",
            ]
        );
    }

    #[test]
    fn builds_resume_invocation_with_config_sandbox_and_unrestricted() {
        let r = req(Some("gpt-6.2-astra"), Some("high"), Some("auto"), Some("thr-99"));
        let inv = CodexDriver.build_invocation(&r);
        assert_eq!(
            inv.args,
            vec![
                "exec",
                "resume",
                "--json",
                "--skip-git-repo-check",
                "-m",
                "gpt-6.2-astra",
                "-c",
                r#"model_reasoning_effort="high""#,
                "-c",
                r#"sandbox_mode="workspace-write""#,
                "-c",
                r#"approval_policy="never""#,
                "thr-99",
                "-",
            ]
        );

        let u = req(None, None, Some("unrestricted"), Some("thr-99"));
        let u_inv = CodexDriver.build_invocation(&u);
        assert_eq!(
            u_inv.args,
            vec![
                "exec",
                "resume",
                "--json",
                "--skip-git-repo-check",
                "--dangerously-bypass-approvals-and-sandbox",
                "thr-99",
                "-",
            ]
        );
    }

    #[test]
    fn parses_thread_items_and_completion() {
        let r = req(Some("gpt-6.2-sol"), Some("high"), Some("auto"), None);
        let mut p = CodexDriver.new_parser(&r);

        let lines = [
            r#"{"type":"thread.started","thread_id":"0199-abc"}"#,
            r#"{"type":"turn.started"}"#,
            r#"{"type":"item.completed","item":{"id":"item_0","type":"reasoning","text":"Checking tests"}}"#,
            r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"cargo test","status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"cargo test","aggregated_output":"ok","exit_code":0,"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_2","type":"file_change","changes":[{"path":"src/main.rs","kind":"update"}],"status":"completed"}}"#,
            r#"{"type":"item.updated","item":{"id":"item_3","type":"agent_message","text":"All "}}"#,
            r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"All tests pass."}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":500,"cached_input_tokens":300,"output_tokens":40}}"#,
        ];

        let mut events = Vec::new();
        for l in lines {
            events.extend(p.parse_line(l).events);
        }

        assert!(p.finished());
        assert_eq!(p.external_session_id().as_deref(), Some("0199-abc"));
        assert!(matches!(&events[0], ChatEvent::Init { conversation_id, .. } if conversation_id == "0199-abc"));
        assert!(matches!(&events[1], ChatEvent::ThinkingDelta { text, .. } if text == "Checking tests"));
        assert!(matches!(&events[2], ChatEvent::ToolCall { tool_name, .. } if tool_name == "shell"));
        assert!(matches!(&events[3], ChatEvent::ToolResult { tool_name, output: Some(o), error: None, .. } if tool_name == "shell" && o == "ok"));
        assert!(matches!(&events[4], ChatEvent::ToolCall { tool_name, parameters, .. } if tool_name == "file_change" && parameters["path"] == "src/main.rs"));
        assert!(matches!(&events[5], ChatEvent::ToolResult { tool_name, output: Some(o), .. } if tool_name == "file_change" && o == "update src/main.rs"));
        assert!(matches!(&events[6], ChatEvent::TextDelta { text, .. } if text == "All "));
        assert!(matches!(&events[7], ChatEvent::TextDelta { text, .. } if text == "tests pass."));
        match events.last().unwrap() {
            ChatEvent::TurnDone { status, usage, .. } => {
                assert_eq!(status, "SUCCESS");
                let u = usage.as_ref().unwrap();
                assert_eq!(u.input_tokens, 500);
                assert_eq!(u.cache_read_tokens, 300);
                assert_eq!(u.output_tokens, 40);
                assert_eq!(u.total_tokens, 540);
            }
            other => panic!("expected TurnDone, got {other:?}"),
        }
    }
}
