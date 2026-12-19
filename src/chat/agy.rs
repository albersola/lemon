use std::collections::HashSet;

use serde_json::Value;

use super::{
    AgentKind, ChatEvent, DeniedAction, TurnRequest, TurnUsage,
    driver::{AgentDriver, DriverInvocation, ParseOutput, TurnParser},
};

pub struct AgyDriver;

fn default_variant(model: &str) -> Option<&'static str> {
    match model {
        "gemini-4-neon" => Some("high"),
        "gemini-4-carbon" => Some("medium"),
        "gemini-4-hydrogen" => Some("high"),
        "claude-opus-5-5" => Some("high"),
        "claude-sonnet-5-5" => Some("high"),
        _ => None,
    }
}

fn supported_efforts(model: &str) -> &'static [&'static str] {
    match model {
        "gemini-4-neon" | "gemini-4-hydrogen" => &["low", "medium", "high", "xhigh"],
        "gemini-4-carbon" | "claude-opus-5-5" | "claude-sonnet-5-5" => &["low", "medium", "high"],
        "gemini-pro-orchestrator-neon" | "gemini-pro-orchestrator" | "gemini-pro-orchestrator-argon" => &[],
        _ => &["low", "medium", "high", "xhigh", "max"],
    }
}

pub fn resolve_model_args(model: &str, effort: Option<&str>, fallback_effort: Option<&str>) -> Vec<String> {
    let mut args = Vec::new();
    let efforts = supported_efforts(model);
    let valid_effort = effort.filter(|e| efforts.contains(e));
    if let Some(def_var) = default_variant(model) {
        let variant = valid_effort
            .or_else(|| fallback_effort.filter(|e| efforts.contains(e)))
            .unwrap_or(def_var);
        args.push("--model".into());
        args.push(format!("{model}-{variant}"));
    } else {
        args.push("--model".into());
        args.push(model.into());
        if let Some(eff) = valid_effort {
            args.push("--effort".into());
            args.push(eff.into());
        }
    }
    args
}

pub fn build_args(req: &TurnRequest) -> Vec<String> {
    let mut args = vec!["--output-format".into(), "stream-json".into()];

    if let Some(conv_id) = req.external_session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--resume".into());
        args.push(conv_id.into());
    }

    let raw_model = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default");
    let raw_effort = req
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default");

    if let Some(model) = raw_model {
        args.extend(resolve_model_args(model, raw_effort, None));
    } else if let Some(eff) = raw_effort {
        args.push("--effort".into());
        args.push(eff.into());
    }

    match req.mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some("read" | "plan" | "read-only") => {
            args.push("--mode".into());
            args.push("plan".into());
        }
        Some("unrestricted") => {
            args.push("--dangerously-skip-permissions".into());
            args.push("--sandbox=false".into());
        }
        Some("auto" | "default" | "accept-edits") | None | Some(_) => {
            args.push("--mode".into());
            args.push("auto".into());
        }
    }

    args.push(format!("--print={}", prompt_with_instructions(req, prompt_with_image_paths(req))));
    args
}

/// agy has no system-prompt flag, so global instructions are prepended to the
/// first message of a conversation; resumed turns already carry them in
/// history. Slash commands are passed through untouched.
fn prompt_with_instructions(req: &TurnRequest, prompt: String) -> String {
    let instructions = req.instructions.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let resuming = req
        .external_session_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    match instructions {
        Some(text) if !resuming && !prompt.trim_start().starts_with('/') => {
            format!("<global_instructions>\n{text}\n</global_instructions>\n\n{prompt}")
        }
        _ => prompt,
    }
}

/// agy has no image input flag, but its file tools can view images, so
/// point it at the saved files.
fn prompt_with_image_paths(req: &TurnRequest) -> String {
    if req.images.is_empty() {
        return req.prompt.clone();
    }
    let mut out = req.prompt.clone();
    out.push_str("\n\n[The user attached the following image(s). Open and look at each one before answering:]");
    for img in &req.images {
        out.push_str("\n- ");
        out.push_str(&img.path.to_string_lossy());
    }
    out
}

impl AgentDriver for AgyDriver {
    fn id(&self) -> AgentKind {
        AgentKind::Agy
    }

    fn build_invocation(&self, req: &TurnRequest) -> DriverInvocation {
        DriverInvocation {
            args: build_args(req),
            stdin: None,
        }
    }

    fn new_parser(&self, req: &TurnRequest) -> Box<dyn TurnParser> {
        Box::new(AgyTurnParser {
            turn_id: req.turn_id.clone(),
            last_conv_id: req.external_session_id.clone(),
            emitted_tools: HashSet::new(),
            streamed_text: false,
            got_result: false,
        })
    }

    fn clean_stderr(&self, raw: &str) -> String {
        let useful: Vec<&str> = raw
            .lines()
            .map(str::trim)
            .filter(|l| {
                !l.is_empty()
                    && !l.starts_with("I0")
                    && !l.starts_with("I1")
                    && !l.starts_with("W0")
                    && !l.starts_with("W1")
                    && !l.starts_with("ERROR: logging before")
            })
            .collect();
        if useful.is_empty() {
            raw.trim().chars().take(600).collect()
        } else {
            useful.join("\n").chars().take(600).collect()
        }
    }
}

fn parse_usage(v: &Value) -> Option<TurnUsage> {
    let obj = v.as_object()?;
    Some(TurnUsage {
        input_tokens: obj.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
        output_tokens: obj.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        thinking_tokens: obj.get("thinking_tokens").and_then(Value::as_u64).unwrap_or(0),
        cache_read_tokens: obj.get("cache_read_tokens").and_then(Value::as_u64).unwrap_or(0),
        total_tokens: obj.get("total_tokens").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn parse_denied_actions(v: &Value) -> Vec<DeniedAction> {
    let Some(arr) = v.as_array() else { return Vec::new() };
    arr.iter()
        .filter_map(|item| {
            let action = item.get("action").and_then(Value::as_str)?.to_string();
            let display_name = item.get("display_name").and_then(Value::as_str).map(str::to_string);
            Some(DeniedAction { action, display_name })
        })
        .collect()
}

struct AgyTurnParser {
    turn_id: String,
    last_conv_id: Option<String>,
    emitted_tools: HashSet<u64>,
    streamed_text: bool,
    got_result: bool,
}

impl TurnParser for AgyTurnParser {
    fn parse_line(&mut self, line: &str) -> ParseOutput {
        let mut out = ParseOutput::default();
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            if !trimmed.is_empty() {
                tracing::debug!(turn_id = %self.turn_id, line = trimmed, "agy non-json stdout");
            }
            return out;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            return out;
        };
        let Some(ev_name) = val.get("event").and_then(Value::as_str) else {
            return out;
        };

        match ev_name {
            "init" => {
                let conv_id = val.get("conversation_id").and_then(Value::as_str).map(str::to_string);
                let init_obj = val.get("init");
                let model = init_obj.and_then(|o| o.get("model")).and_then(Value::as_str).map(str::to_string);
                let permission_mode = init_obj
                    .and_then(|o| o.get("permission_mode"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if let Some(cid) = conv_id {
                    self.last_conv_id = Some(cid.clone());
                    out.external_session_id = Some(cid.clone());
                    out.events.push(ChatEvent::Init {
                        turn_id: self.turn_id.clone(),
                        conversation_id: cid,
                        model,
                        permission_mode,
                    });
                }
            }
            "step_update" => {
                let Some(su) = val.get("step_update") else { return out };
                if let Some(cid) = su.get("conversation_id").and_then(Value::as_str) {
                    self.last_conv_id = Some(cid.to_string());
                    out.external_session_id = Some(cid.to_string());
                }
                let step_index = su.get("step_index").and_then(Value::as_u64).unwrap_or(0);
                let state = su.get("state").and_then(Value::as_str).unwrap_or("");
                let step_type = su.get("step_type").and_then(Value::as_str).unwrap_or("");

                match step_type {
                    "agent_response" => {
                        let thought = su
                            .get("thinking_delta")
                            .or_else(|| su.get("thought_delta"))
                            .or_else(|| su.get("reasoning_delta"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty());
                        if let Some(t) = thought {
                            out.events.push(ChatEvent::ThinkingDelta {
                                turn_id: self.turn_id.clone(),
                                step_index,
                                text: t.to_string(),
                            });
                        }
                        if let Some(text) = su.get("text_delta").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                            self.streamed_text = true;
                            out.events.push(ChatEvent::TextDelta {
                                turn_id: self.turn_id.clone(),
                                step_index,
                                text: text.to_string(),
                            });
                        }
                    }
                    "tool" => {
                        let tool_info = su.get("tool_info");
                        let tool_name = su
                            .get("tool_name")
                            .or_else(|| tool_info.and_then(|ti| ti.get("name")))
                            .and_then(Value::as_str)
                            .unwrap_or("tool")
                            .to_string();
                        let params = tool_info
                            .and_then(|ti| ti.get("parameters"))
                            .cloned()
                            .unwrap_or(Value::Null);

                        if self.emitted_tools.insert(step_index) {
                            out.events.push(ChatEvent::ToolCall {
                                turn_id: self.turn_id.clone(),
                                step_index,
                                tool_name: tool_name.clone(),
                                parameters: params,
                            });
                        }

                        if state == "DONE" || state == "ERROR" || state == "FAILED" {
                            let output = tool_info.and_then(|ti| ti.get("output")).and_then(|o| {
                                o.as_str().map(str::to_string).or_else(|| Some(o.to_string()))
                            });
                            let error = tool_info
                                .and_then(|ti| ti.get("error"))
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            let duration_seconds = su.get("duration_seconds").and_then(Value::as_f64);
                            out.events.push(ChatEvent::ToolResult {
                                turn_id: self.turn_id.clone(),
                                step_index,
                                tool_name,
                                output,
                                error,
                                duration_seconds,
                            });
                        }
                    }
                    _ => {}
                }
            }
            "command" => {
                let cmd_obj = val.get("command").unwrap_or(&val);
                if let Some(text) = extract_agy_command_text(cmd_obj) {
                    self.streamed_text = true;
                    out.events.push(ChatEvent::TextDelta {
                        turn_id: self.turn_id.clone(),
                        step_index: u64::MAX - 1,
                        text,
                    });
                }
            }
            "result" => {
                let Some(res) = val.get("result") else { return out };
                self.got_result = true;
                let conv_id = res
                    .get("conversation_id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.last_conv_id.clone());
                if let Some(cid) = &conv_id {
                    self.last_conv_id = Some(cid.clone());
                    out.external_session_id = Some(cid.clone());
                }
                let response_text = res
                    .get("response")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        res.get("command")
                            .and_then(extract_agy_command_text)
                            .or_else(|| res.get("message").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string))
                    });
                if !self.streamed_text
                    && let Some(text) = response_text
                {
                    self.streamed_text = true;
                    out.events.push(ChatEvent::TextDelta {
                        turn_id: self.turn_id.clone(),
                        step_index: u64::MAX,
                        text,
                    });
                }
                let status = res
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("SUCCESS")
                    .to_string();
                let duration_seconds = res.get("duration_seconds").and_then(Value::as_f64);
                let usage = res.get("usage").and_then(parse_usage);
                let denied_actions = res.get("denied_actions").map(parse_denied_actions).unwrap_or_default();

                out.events.push(ChatEvent::TurnDone {
                    turn_id: self.turn_id.clone(),
                    status,
                    conversation_id: conv_id,
                    duration_seconds,
                    usage,
                    denied_actions,
                });
            }
            _ => {}
        }

        out
    }

    fn finished(&self) -> bool {
        self.got_result
    }

    fn external_session_id(&self) -> Option<String> {
        self.last_conv_id.clone()
    }
}

fn extract_agy_command_text(v: &Value) -> Option<String> {
    for key in ["message", "output", "text", "markdown", "response"] {
        if let Some(s) = v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
    }
    if let Some(data) = v.get("data").filter(|d| !d.is_null()) {
        if let Some(s) = data.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
        if let Ok(pretty) = serde_json::to_string_pretty(data) {
            return Some(format!("```json\n{pretty}\n```"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn req(model: Option<&str>, effort: Option<&str>, mode: Option<&str>, ext: Option<&str>) -> TurnRequest {
        TurnRequest {
            turn_id: "t1".into(),
            prompt: "-hello".into(),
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

    fn print_arg(args: &[String]) -> &str {
        args.iter().find_map(|a| a.strip_prefix("--print=")).unwrap()
    }

    #[test]
    fn prepends_global_instructions_only_on_first_turn() {
        let mut r = req(None, None, None, None);
        assert_eq!(print_arg(&build_args(&r)), "-hello");

        r.instructions = Some(" Answer in Spanish. ".into());
        assert_eq!(
            print_arg(&build_args(&r)),
            "<global_instructions>\nAnswer in Spanish.\n</global_instructions>\n\n-hello"
        );

        r.external_session_id = Some("conv-1".into());
        assert_eq!(print_arg(&build_args(&r)), "-hello");

        r.external_session_id = None;
        r.prompt = "/help".into();
        assert_eq!(print_arg(&build_args(&r)), "/help");
    }

    #[test]
    fn lists_image_paths_in_prompt() {
        let mut r = req(None, None, None, None);
        r.images = vec![crate::chat::attachments::TurnImage {
            path: PathBuf::from("/tmp/a.png"),
            media_type: "image/png".into(),
        }];
        let print = build_args(&r).into_iter().find(|a| a.starts_with("--print=")).unwrap();
        assert!(print.starts_with("--print=-hello\n\n"));
        assert!(print.ends_with("\n- /tmp/a.png"));
    }

    #[test]
    fn parses_command_event_output() {
        let r = req(Some("gemini-4-neon"), Some("high"), Some("auto"), None);
        let mut p = AgyDriver.new_parser(&r);
        let out = p.parse_line(r#"{"event":"command","command":{"name":"compact","message":"Conversation compacted."}}"#);
        assert!(matches!(
            out.events.first(),
            Some(ChatEvent::TextDelta { text, .. }) if text == "Conversation compacted."
        ));
    }

    #[test]
    fn builds_variant_model_and_resume_args() {
        let r = req(Some("gemini-4-neon"), Some("xhigh"), Some("unrestricted"), Some("conv-123"));
        let inv = AgyDriver.build_invocation(&r);
        assert_eq!(inv.stdin, None);
        assert_eq!(
            inv.args,
            vec![
                "--output-format",
                "stream-json",
                "--resume",
                "conv-123",
                "--model",
                "gemini-4-neon-xhigh",
                "--dangerously-skip-permissions",
                "--sandbox=false",
                "--print=-hello",
            ]
        );
    }

    #[test]
    fn builds_orchestrator_without_effort_suffix() {
        let mut r = req(Some("gemini-pro-orchestrator-neon"), Some("high"), Some("auto"), None);
        r.prompt = "hi".into();
        let inv = AgyDriver.build_invocation(&r);
        assert_eq!(
            inv.args,
            vec![
                "--output-format",
                "stream-json",
                "--model",
                "gemini-pro-orchestrator-neon",
                "--mode",
                "auto",
                "--print=hi",
            ]
        );
    }

    #[test]
    fn maps_read_mode_to_plan() {
        let mut r = req(None, None, Some("read"), None);
        r.prompt = "inspect".into();
        let inv = AgyDriver.build_invocation(&r);
        assert_eq!(
            inv.args,
            vec!["--output-format", "stream-json", "--mode", "plan", "--print=inspect"]
        );
    }

    #[test]
    fn parses_init_steps_and_result() {
        let r = req(Some("gemini-4-neon"), Some("high"), Some("auto"), None);
        let mut p = AgyDriver.new_parser(&r);
        let lines = [
            r#"{"event":"init","conversation_id":"conv-1","init":{"model":"gemini-4-neon-high","permission_mode":"auto"}}"#,
            r#"{"event":"step_update","step_update":{"step_index":1,"step_type":"agent_response","thinking_delta":"Checking..."}}"#,
            r#"{"event":"step_update","step_update":{"step_index":2,"step_type":"tool","tool_name":"read_file","state":"RUNNING","tool_info":{"parameters":{"Path":"Cargo.toml"}}}}"#,
            r#"{"event":"step_update","step_update":{"step_index":2,"step_type":"tool","tool_name":"read_file","state":"DONE","duration_seconds":0.2,"tool_info":{"output":"ok"}}}"#,
            r#"{"event":"step_update","step_update":{"step_index":3,"step_type":"agent_response","text_delta":"All set."}}"#,
            r#"{"event":"result","result":{"conversation_id":"conv-1","status":"SUCCESS","duration_seconds":1.5,"usage":{"input_tokens":10,"output_tokens":5,"total_tokens":15}}}"#,
        ];
        let mut events = Vec::new();
        for l in lines {
            events.extend(p.parse_line(l).events);
        }
        assert!(p.finished());
        assert_eq!(p.external_session_id().as_deref(), Some("conv-1"));
        assert_eq!(events.len(), 6);
        assert!(matches!(&events[0], ChatEvent::Init { conversation_id, .. } if conversation_id == "conv-1"));
        assert!(matches!(&events[1], ChatEvent::ThinkingDelta { text, .. } if text == "Checking..."));
        assert!(matches!(&events[2], ChatEvent::ToolCall { tool_name, .. } if tool_name == "read_file"));
        assert!(matches!(&events[3], ChatEvent::ToolResult { output: Some(o), .. } if o == "ok"));
        assert!(matches!(&events[4], ChatEvent::TextDelta { text, .. } if text == "All set."));
        assert!(matches!(&events[5], ChatEvent::TurnDone { status, .. } if status == "SUCCESS"));
    }
}
