use std::collections::HashMap;

use serde_json::{Value, json};

use super::{
    AgentKind, ChatEvent, DeniedAction, TurnRequest, TurnUsage, attachments,
    driver::{AgentDriver, DriverInvocation, ParseOutput, TurnParser},
};

pub struct ClaudeDriver;

const SUPPORTED_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

pub fn build_invocation(req: &TurnRequest) -> DriverInvocation {
    let mut args = vec![
        "-p".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--include-partial-messages".into(),
        "--permission-prompts".into(),
        "none".into(),
    ];

    if let Some(session_id) = req.external_session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--resume".into());
        args.push(session_id.into());
    }

    if let Some(model) = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default")
    {
        args.push("--model".into());
        args.push(model.into());
    }

    if let Some(effort) = req
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default" && SUPPORTED_EFFORTS.contains(s))
    {
        args.push("--effort".into());
        args.push(effort.into());
    }

    if let Some(instructions) = req.instructions.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--append-system-prompt".into());
        args.push(instructions.into());
    }

    match req.mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some("read" | "plan" | "read-only") => {
            args.push("--permission-mode".into());
            args.push("plan".into());
        }
        Some("unrestricted") => {
            args.push("--dangerously-skip-permissions".into());
            args.push("--settings".into());
            args.push(r#"{"sandbox":{"enabled":false}}"#.into());
        }
        Some("auto" | "default" | "accept-edits") | None | Some(_) => {
            args.push("--permission-mode".into());
            args.push("auto".into());
        }
    }

    if let Some(payload) = stream_json_with_images(req) {
        args.push("--input-format".into());
        args.push("stream-json".into());
        return DriverInvocation { args, stdin: Some(payload) };
    }

    let prompt_trimmed = req.prompt.trim_start();
    if prompt_trimmed.starts_with('/') && req.prompt.len() <= 64 * 1024 {
        args.push("--".into());
        args.push(req.prompt.clone());
        return DriverInvocation { args, stdin: None };
    }

    DriverInvocation {
        args,
        stdin: Some(req.prompt.clone()),
    }
}

/// Claude only accepts images through `--input-format stream-json`, as
/// base64 content blocks next to the text of a single user message.
fn stream_json_with_images(req: &TurnRequest) -> Option<String> {
    let images: Vec<Value> = req
        .images
        .iter()
        .filter_map(|img| {
            let data = attachments::read_base64(&img.path)?;
            Some(json!({
                "type": "image",
                "source": { "type": "base64", "media_type": img.media_type, "data": data },
            }))
        })
        .collect();
    if images.is_empty() {
        return None;
    }
    let mut content = Vec::with_capacity(images.len() + 1);
    if !req.prompt.trim().is_empty() {
        content.push(json!({ "type": "text", "text": req.prompt }));
    }
    content.extend(images);
    let msg = json!({
        "type": "user",
        "message": { "role": "user", "content": content },
    });
    Some(format!("{msg}\n"))
}

impl AgentDriver for ClaudeDriver {
    fn id(&self) -> AgentKind {
        AgentKind::Claude
    }

    fn build_invocation(&self, req: &TurnRequest) -> DriverInvocation {
        build_invocation(req)
    }

    fn new_parser(&self, req: &TurnRequest) -> Box<dyn TurnParser> {
        Box::new(ClaudeTurnParser {
            turn_id: req.turn_id.clone(),
            last_session_id: req.external_session_id.clone(),
            next_step: 1,
            block_steps: HashMap::new(),
            tool_steps: HashMap::new(),
            streamed_text_in_msg: false,
            streamed_thinking_in_msg: false,
            streamed_any_text: false,
            got_result: false,
        })
    }
}

struct ClaudeTurnParser {
    turn_id: String,
    last_session_id: Option<String>,
    next_step: u64,
    block_steps: HashMap<u64, u64>,
    tool_steps: HashMap<String, (u64, String)>,
    streamed_text_in_msg: bool,
    streamed_thinking_in_msg: bool,
    streamed_any_text: bool,
    got_result: bool,
}

impl ClaudeTurnParser {
    fn alloc_step(&mut self) -> u64 {
        let s = self.next_step;
        self.next_step += 1;
        s
    }

    fn capture_session_id(&mut self, val: &Value, out: &mut ParseOutput) -> Option<String> {
        let sid = val.get("session_id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
        let s = sid.to_string();
        self.last_session_id = Some(s.clone());
        out.external_session_id = Some(s.clone());
        Some(s)
    }

    fn handle_stream_event(&mut self, ev: &Value, out: &mut ParseOutput) {
        let Some(kind) = ev.get("type").and_then(Value::as_str) else { return };
        match kind {
            "message_start" => {
                self.block_steps.clear();
                self.streamed_text_in_msg = false;
                self.streamed_thinking_in_msg = false;
            }
            "content_block_start" => {
                let Some(idx) = ev.get("index").and_then(Value::as_u64) else { return };
                let step = self.alloc_step();
                self.block_steps.insert(idx, step);

                if let Some(cb) = ev.get("content_block")
                    && cb.get("type").and_then(Value::as_str) == Some("tool_use")
                {
                    let tool_name = cb.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
                    if let Some(id) = cb.get("id").and_then(Value::as_str) {
                        self.tool_steps.insert(id.to_string(), (step, tool_name.clone()));
                    }
                    let params = cb.get("input").cloned().filter(|v| !v.is_null()).unwrap_or(Value::Null);
                    out.events.push(ChatEvent::ToolCall {
                        turn_id: self.turn_id.clone(),
                        step_index: step,
                        tool_name,
                        parameters: params,
                    });
                }
            }
            "content_block_delta" => {
                let idx = ev.get("index").and_then(Value::as_u64).unwrap_or(0);
                let step = match self.block_steps.get(&idx).copied() {
                    Some(s) => s,
                    None => {
                        let s = self.alloc_step();
                        self.block_steps.insert(idx, s);
                        s
                    }
                };
                let Some(delta) = ev.get("delta") else { return };
                match delta.get("type").and_then(Value::as_str) {
                    Some("thinking_delta") => {
                        if let Some(text) = delta.get("thinking").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                            self.streamed_thinking_in_msg = true;
                            out.events.push(ChatEvent::ThinkingDelta {
                                turn_id: self.turn_id.clone(),
                                step_index: step,
                                text: text.to_string(),
                            });
                        }
                    }
                    Some("text_delta") => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                            self.streamed_text_in_msg = true;
                            self.streamed_any_text = true;
                            out.events.push(ChatEvent::TextDelta {
                                turn_id: self.turn_id.clone(),
                                step_index: step,
                                text: text.to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn handle_assistant(&mut self, val: &Value, out: &mut ParseOutput) {
        if val.get("parent_tool_use_id").is_some_and(|v| !v.is_null()) {
            return;
        }
        let Some(blocks) = val.pointer("/message/content").and_then(Value::as_array) else {
            return;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    let tool_name = block.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
                    let params = block.get("input").cloned().unwrap_or(Value::Null);
                    let id = block.get("id").and_then(Value::as_str);
                    let step = match id.and_then(|k| self.tool_steps.get(k).map(|(s, _)| *s)) {
                        Some(existing) => existing,
                        None => {
                            let s = self.alloc_step();
                            if let Some(k) = id {
                                self.tool_steps.insert(k.to_string(), (s, tool_name.clone()));
                            }
                            s
                        }
                    };
                    out.events.push(ChatEvent::ToolCall {
                        turn_id: self.turn_id.clone(),
                        step_index: step,
                        tool_name,
                        parameters: params,
                    });
                }
                Some("thinking") if !self.streamed_thinking_in_msg => {
                    if let Some(text) = block.get("thinking").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        let step = self.alloc_step();
                        out.events.push(ChatEvent::ThinkingDelta {
                            turn_id: self.turn_id.clone(),
                            step_index: step,
                            text: text.to_string(),
                        });
                    }
                }
                Some("text") if !self.streamed_text_in_msg => {
                    if let Some(text) = block.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        let step = self.alloc_step();
                        self.streamed_any_text = true;
                        out.events.push(ChatEvent::TextDelta {
                            turn_id: self.turn_id.clone(),
                            step_index: step,
                            text: text.to_string(),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn handle_user(&mut self, val: &Value, out: &mut ParseOutput) {
        if val.get("parent_tool_use_id").is_some_and(|v| !v.is_null()) {
            return;
        }
        let Some(content) = val.pointer("/message/content") else {
            return;
        };
        if let Some(text) = content.as_str() {
            self.emit_local_command_tags(text, out);
            return;
        }
        let Some(blocks) = content.as_array() else {
            return;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        self.emit_local_command_tags(text, out);
                    }
                }
                Some("tool_result") => {
                    let tool_use_id = block.get("tool_use_id").and_then(Value::as_str);
                    let (step_index, tool_name) = match tool_use_id.and_then(|id| self.tool_steps.get(id).cloned()) {
                        Some(pair) => pair,
                        None => (self.alloc_step(), "tool".into()),
                    };
                    let content_text = extract_tool_result_text(block.get("content"));
                    let is_err = block.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                    let (output, error) = if is_err {
                        (None, content_text.or_else(|| Some("Tool failed".into())))
                    } else {
                        (content_text, None)
                    };
                    out.events.push(ChatEvent::ToolResult {
                        turn_id: self.turn_id.clone(),
                        step_index,
                        tool_name,
                        output,
                        error,
                        duration_seconds: None,
                    });
                }
                _ => {}
            }
        }
    }

    fn emit_local_command_tags(&mut self, raw: &str, out: &mut ParseOutput) {
        if let Some(inner) = extract_xml_tag(raw, "local-command-stdout") {
            let cleaned = strip_ansi(&inner);
            let trimmed = cleaned.trim();
            if !trimmed.is_empty() {
                let step = self.alloc_step();
                self.streamed_any_text = true;
                out.events.push(ChatEvent::TextDelta {
                    turn_id: self.turn_id.clone(),
                    step_index: step,
                    text: trimmed.to_string(),
                });
            }
        }
        if let Some(inner) = extract_xml_tag(raw, "local-command-stderr") {
            let cleaned = strip_ansi(&inner);
            let trimmed = cleaned.trim();
            if !trimmed.is_empty() {
                out.events.push(ChatEvent::Error {
                    turn_id: Some(self.turn_id.clone()),
                    message: trimmed.to_string(),
                });
            }
        }
    }

    fn handle_result(&mut self, val: &Value, out: &mut ParseOutput) {
        self.got_result = true;
        let conv_id = self.capture_session_id(val, out).or_else(|| self.last_session_id.clone());
        let is_error = val.get("is_error").and_then(Value::as_bool).unwrap_or(false);
        let result_text = val.get("result").and_then(Value::as_str).unwrap_or("");

        if is_error {
            let msg = if !result_text.is_empty() {
                result_text.to_string()
            } else if let Some(errs) = val.get("errors").and_then(Value::as_array) {
                let joined: Vec<&str> = errs.iter().filter_map(Value::as_str).collect();
                if joined.is_empty() {
                    "Claude turn failed".into()
                } else {
                    joined.join("\n")
                }
            } else {
                "Claude turn failed".into()
            };
            out.events.push(ChatEvent::Error {
                turn_id: Some(self.turn_id.clone()),
                message: msg,
            });
        } else if !self.streamed_any_text && !result_text.is_empty() {
            self.streamed_any_text = true;
            out.events.push(ChatEvent::TextDelta {
                turn_id: self.turn_id.clone(),
                step_index: u64::MAX,
                text: result_text.to_string(),
            });
        }

        let duration_seconds = val.get("duration_ms").and_then(Value::as_f64).map(|ms| ms / 1000.0);
        let usage = val.get("usage").and_then(parse_usage);
        let denied_actions = val
            .get("permission_denials")
            .map(parse_permission_denials)
            .unwrap_or_default();

        let status = if is_error {
            "ERROR".to_string()
        } else {
            match val.get("subtype").and_then(Value::as_str) {
                Some("success") | None => "SUCCESS".to_string(),
                Some(other) => other.to_ascii_uppercase(),
            }
        };

        out.events.push(ChatEvent::TurnDone {
            turn_id: self.turn_id.clone(),
            status,
            conversation_id: conv_id,
            duration_seconds,
            usage,
            denied_actions,
        });
    }
}

impl TurnParser for ClaudeTurnParser {
    fn parse_line(&mut self, line: &str) -> ParseOutput {
        let mut out = ParseOutput::default();
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            return out;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            return out;
        };
        self.capture_session_id(&val, &mut out);

        match val.get("type").and_then(Value::as_str) {
            Some("system") => match val.get("subtype").and_then(Value::as_str) {
                Some("init") => {
                    let mut discovered = Vec::new();
                    for key in ["slash_commands", "skills"] {
                        if let Some(arr) = val.get(key).and_then(Value::as_array) {
                            for item in arr {
                                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                    discovered.push(s.to_string());
                                }
                            }
                        }
                    }
                    if !discovered.is_empty() {
                        out.discovered_commands = Some(discovered);
                    }
                    if let Some(cid) = self.last_session_id.clone() {
                        let model = val.get("model").and_then(Value::as_str).map(str::to_string);
                        let permission_mode = val.get("permissionMode").and_then(Value::as_str).map(str::to_string);
                        out.events.push(ChatEvent::Init {
                            turn_id: self.turn_id.clone(),
                            conversation_id: cid,
                            model,
                            permission_mode,
                        });
                    }
                }
                Some("compact_boundary") => {
                    let pre = val.pointer("/compact_metadata/pre_tokens").and_then(Value::as_u64);
                    let msg = match pre {
                        Some(tokens) if tokens > 0 => format!("Context compacted (was {tokens} tokens)."),
                        _ => "Context compacted.".into(),
                    };
                    let step = self.alloc_step();
                    self.streamed_any_text = true;
                    out.events.push(ChatEvent::TextDelta {
                        turn_id: self.turn_id.clone(),
                        step_index: step,
                        text: msg,
                    });
                }
                Some("local_command_output") => {
                    if let Some(raw) = val.get("content").and_then(Value::as_str) {
                        let cleaned = strip_ansi(raw);
                        let trimmed = cleaned.trim();
                        if !trimmed.is_empty() {
                            let step = self.alloc_step();
                            self.streamed_any_text = true;
                            out.events.push(ChatEvent::TextDelta {
                                turn_id: self.turn_id.clone(),
                                step_index: step,
                                text: trimmed.to_string(),
                            });
                        }
                    }
                }
                _ => {}
            },
            Some("stream_event") => {
                if let Some(ev) = val.get("event") {
                    self.handle_stream_event(ev, &mut out);
                }
            }
            Some("assistant") => self.handle_assistant(&val, &mut out),
            Some("user") => self.handle_user(&val, &mut out),
            Some("result") => self.handle_result(&val, &mut out),
            _ => {}
        }

        out
    }

    fn finished(&self) -> bool {
        self.got_result
    }

    fn external_session_id(&self) -> Option<String> {
        self.last_session_id.clone()
    }
}

fn extract_xml_tag(input: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = input.find(&open)? + open.len();
    let end = input[start..].find(&close)? + start;
    Some(input[start..end].to_string())
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn extract_tool_result_text(v: Option<&Value>) -> Option<String> {
    let v = v?;
    if let Some(s) = v.as_str() {
        return (!s.is_empty()).then(|| s.to_string());
    }
    if let Some(arr) = v.as_array() {
        let parts: Vec<String> = arr
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| item.as_str().map(str::to_string))
            })
            .collect();
        if !parts.is_empty() {
            return Some(parts.join("\n"));
        }
    }
    if !v.is_null() {
        return Some(v.to_string());
    }
    None
}

fn parse_usage(v: &Value) -> Option<TurnUsage> {
    let obj = v.as_object()?;
    let input_tokens = obj.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let output_tokens = obj.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_read_tokens = obj.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_creation = obj.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let total_tokens = input_tokens
        .saturating_add(output_tokens)
        .saturating_add(cache_read_tokens)
        .saturating_add(cache_creation);
    Some(TurnUsage {
        input_tokens,
        output_tokens,
        thinking_tokens: 0,
        cache_read_tokens,
        total_tokens,
    })
}

fn parse_permission_denials(v: &Value) -> Vec<DeniedAction> {
    let Some(arr) = v.as_array() else { return Vec::new() };
    arr.iter()
        .filter_map(|item| {
            let tool = item
                .get("tool_name")
                .or_else(|| item.get("tool"))
                .and_then(Value::as_str)?
                .to_string();
            Some(DeniedAction {
                action: tool.clone(),
                display_name: Some(tool),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn req(model: Option<&str>, effort: Option<&str>, mode: Option<&str>, ext: Option<&str>) -> TurnRequest {
        TurnRequest {
            turn_id: "t1".into(),
            prompt: "-check this".into(),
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
    fn appends_global_instructions_to_system_prompt() {
        let mut r = req(Some("sonnet"), None, Some("auto"), Some("sess-1"));
        let inv = ClaudeDriver.build_invocation(&r);
        assert!(!inv.args.iter().any(|a| a == "--append-system-prompt"));

        r.instructions = Some("  Answer in Spanish.\n".into());
        let inv = ClaudeDriver.build_invocation(&r);
        let pos = inv.args.iter().position(|a| a == "--append-system-prompt").unwrap();
        assert_eq!(inv.args[pos + 1], "Answer in Spanish.");
        assert_eq!(inv.stdin.as_deref(), Some("-check this"));
    }

    #[test]
    fn passes_slash_commands_positionally_instead_of_stdin() {
        let mut r = req(Some("sonnet"), None, Some("auto"), Some("sess-1"));
        r.prompt = "/compact focus on auth".into();
        let inv = ClaudeDriver.build_invocation(&r);
        assert_eq!(inv.stdin, None);
        assert_eq!(inv.args.last().map(String::as_str), Some("/compact focus on auth"));
        assert_eq!(inv.args[inv.args.len() - 2], "--");
    }

    #[test]
    fn captures_init_slash_commands_and_local_command_output() {
        let r = req(Some("sonnet"), None, Some("auto"), None);
        let mut p = ClaudeDriver.new_parser(&r);
        let init_out = p.parse_line(
            r#"{"type":"system","subtype":"init","session_id":"c-9","slash_commands":["compact","review","my-plugin:ship"]}"#,
        );
        assert_eq!(
            init_out.discovered_commands,
            Some(vec!["compact".into(), "review".into(), "my-plugin:ship".into()])
        );

        let compact_out = p.parse_line(
            r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":42000}}"#,
        );
        assert!(matches!(
            compact_out.events.first(),
            Some(ChatEvent::TextDelta { text, .. }) if text.contains("42000")
        ));

        let local_out = p.parse_line(
            r#"{"type":"user","message":{"content":"<local-command-stdout>\u001b[32mCompacted!\u001b[0m</local-command-stdout>"}}"#,
        );
        assert!(matches!(
            local_out.events.first(),
            Some(ChatEvent::TextDelta { text, .. }) if text == "Compacted!"
        ));
    }

    #[test]
    fn builds_resume_unrestricted_invocation_with_stdin() {
        let r = req(Some("opus"), Some("high"), Some("unrestricted"), Some("sess-42"));
        let inv = ClaudeDriver.build_invocation(&r);
        assert_eq!(inv.stdin.as_deref(), Some("-check this"));
        assert_eq!(
            inv.args,
            vec![
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--permission-prompts",
                "none",
                "--resume",
                "sess-42",
                "--model",
                "opus",
                "--effort",
                "high",
                "--dangerously-skip-permissions",
                "--settings",
                r#"{"sandbox":{"enabled":false}}"#,
            ]
        );
    }

    #[test]
    fn sends_images_as_stream_json_content_blocks() {
        let dir = std::env::temp_dir().join(format!("lemon-claude-img-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, b"png-bytes").unwrap();
        let mut r = req(None, None, Some("auto"), None);
        r.images = vec![crate::chat::attachments::TurnImage { path, media_type: "image/png".into() }];

        let inv = ClaudeDriver.build_invocation(&r);
        assert!(inv.args.windows(2).any(|w| w == ["--input-format", "stream-json"]));
        let msg: Value = serde_json::from_str(inv.stdin.as_deref().unwrap().trim()).unwrap();
        let content = &msg["message"]["content"];
        assert_eq!(msg["type"], "user");
        assert_eq!(content[0]["text"], "-check this");
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["source"]["data"], "cG5nLWJ5dGVz");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn maps_read_and_auto_modes() {
        let read_inv = ClaudeDriver.build_invocation(&req(None, None, Some("read"), None));
        assert!(read_inv.args.windows(2).any(|w| w == ["--permission-mode", "plan"]));

        let auto_inv = ClaudeDriver.build_invocation(&req(Some("default"), Some("default"), Some("auto"), None));
        assert!(auto_inv.args.windows(2).any(|w| w == ["--permission-mode", "auto"]));
        assert!(!auto_inv.args.iter().any(|a| a == "--model" || a == "--effort"));
    }

    #[test]
    fn parses_streaming_thinking_tools_and_result() {
        let r = req(Some("sonnet"), Some("high"), Some("auto"), None);
        let mut p = ClaudeDriver.new_parser(&r);

        let lines = [
            r#"{"type":"system","subtype":"init","session_id":"c-1","model":"claude-sonnet-5-5","permissionMode":"auto"}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"message_start"}}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Let me read Cargo.toml"}}}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tu_1","name":"Read"}}}"#,
            r#"{"type":"assistant","session_id":"c-1","message":{"content":[{"type":"thinking","thinking":"Let me read Cargo.toml"},{"type":"tool_use","id":"tu_1","name":"Read","input":{"file_path":"Cargo.toml"}}]}}"#,
            r#"{"type":"user","session_id":"c-1","message":{"content":[{"type":"tool_result","tool_use_id":"tu_1","content":"[package]\nname = \"lemon\""}]}}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"message_start"}}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"content_block_start","index":0,"content_block":{"type":"text"}}}"#,
            r#"{"type":"stream_event","session_id":"c-1","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Done!"}}}"#,
            r#"{"type":"result","subtype":"success","session_id":"c-1","is_error":false,"result":"Done!","duration_ms":1250,"usage":{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":50},"permission_denials":[{"tool_name":"Bash"}]}"#,
        ];

        let mut events = Vec::new();
        for l in lines {
            events.extend(p.parse_line(l).events);
        }

        assert!(p.finished());
        assert_eq!(p.external_session_id().as_deref(), Some("c-1"));
        assert!(matches!(&events[0], ChatEvent::Init { conversation_id, .. } if conversation_id == "c-1"));
        assert!(matches!(&events[1], ChatEvent::ThinkingDelta { text, .. } if text == "Let me read Cargo.toml"));
        let tool_step = match &events[2] {
            ChatEvent::ToolCall { step_index, tool_name, .. } => {
                assert_eq!(tool_name, "Read");
                *step_index
            }
            other => panic!("expected ToolCall, got {other:?}"),
        };
        assert!(matches!(
            &events[3],
            ChatEvent::ToolCall { step_index, parameters, .. }
            if *step_index == tool_step && parameters["file_path"] == "Cargo.toml"
        ));
        assert!(matches!(
            &events[4],
            ChatEvent::ToolResult { step_index, output: Some(o), error: None, .. }
            if *step_index == tool_step && o.contains("lemon")
        ));
        assert!(matches!(&events[5], ChatEvent::TextDelta { text, .. } if text == "Done!"));
        match events.last().unwrap() {
            ChatEvent::TurnDone { status, duration_seconds, usage, denied_actions, .. } => {
                assert_eq!(status, "SUCCESS");
                assert_eq!(*duration_seconds, Some(1.25));
                assert_eq!(usage.as_ref().unwrap().total_tokens, 170);
                assert_eq!(denied_actions.len(), 1);
                assert_eq!(denied_actions[0].action, "Bash");
            }
            other => panic!("expected TurnDone, got {other:?}"),
        }
    }
}
