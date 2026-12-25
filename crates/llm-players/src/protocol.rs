use benchss_arena::{PlayerError, tool_defs};
use serde_json::{Map, Value, json};

use crate::{Call, Failed, Protocol, Reply};

/// The API demands a limit, and reasoning counts towards it. Some models accept no more than this.
const MAX_TOKENS: u32 = 64_000;
const TEXT_COMMANDS: &str =
    "You have no tool calling. End every reply with one line holding one command:
board
legal_moves
legal_moves e2
simulate e2e4 e7e5
move e2e4";

impl Protocol {
    pub(crate) fn request(
        self,
        model: &str,
        effort: Option<&str>,
        intro: &str,
        messages: &[Value],
    ) -> Value {
        if self == Protocol::Anthropic {
            let tools: Vec<Value> = tool_defs()
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "input_schema": tool.parameters,
                    })
                })
                .collect();
            let mut body = json!({
                "model": model,
                "max_tokens": MAX_TOKENS,
                "cache_control": { "type": "ephemeral" },
                "system": intro,
                "tools": tools,
                "messages": messages,
            });
            if let Some(effort) = effort {
                body["output_config"] = json!({ "effort": effort });
                body["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
            }
            return body;
        }
        let system = match self {
            Protocol::Text => format!("{intro}\n{TEXT_COMMANDS}"),
            _ => intro.to_owned(),
        };
        let mut all = vec![json!({ "role": "system", "content": system })];
        all.extend_from_slice(messages);
        let mut body = json!({ "model": model, "messages": all });
        if self == Protocol::OpenAi {
            body["tools"] = tool_defs()
                .iter()
                .map(|tool| json!({ "type": "function", "function": tool }))
                .collect();
        }
        if let Some(effort) = effort {
            body["reasoning_effort"] = json!(effort);
        }
        body
    }

    pub(crate) fn push_user(self, messages: &mut Vec<Value>, text: &str) {
        if self == Protocol::Anthropic {
            push_blocks(messages, vec![json!({ "type": "text", "text": text })]);
        } else if let Some(last) = messages.last_mut().filter(|last| last["role"] == "user") {
            last["content"] = json!(format!(
                "{}\n{text}",
                last["content"].as_str().unwrap_or("")
            ));
        } else {
            messages.push(json!({ "role": "user", "content": text }));
        }
    }

    pub(crate) fn push_results(self, messages: &mut Vec<Value>, results: Vec<(String, String)>) {
        match self {
            Protocol::Anthropic => {
                let blocks = results
                    .into_iter()
                    .map(|(id, text)| {
                        json!({ "type": "tool_result", "tool_use_id": id, "content": text })
                    })
                    .collect();
                push_blocks(messages, blocks);
            }
            Protocol::OpenAi => {
                messages.extend(results.into_iter().map(
                    |(id, text)| json!({ "role": "tool", "tool_call_id": id, "content": text }),
                ))
            }
            Protocol::Text => {
                for (_, text) in results {
                    self.push_user(messages, &text);
                }
            }
        }
    }

    pub(crate) fn reply(self, response: &Value) -> Result<Reply, Failed> {
        match self {
            Protocol::Anthropic => anthropic_reply(response),
            Protocol::OpenAi => {
                let (message, said) = chat_message(response)?;
                let calls = message["tool_calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|call| Call {
                        id: text(&call["id"]),
                        name: text(&call["function"]["name"]),
                        args: match &call["function"]["arguments"] {
                            Value::String(args) => serde_json::from_str(args).unwrap_or_default(),
                            args => args.clone(),
                        },
                    })
                    .collect();
                Ok(Reply {
                    said,
                    calls,
                    message,
                })
            }
            Protocol::Text => {
                let (message, said) = chat_message(response)?;
                let calls = vec![command(message["content"].as_str().unwrap_or(""))];
                Ok(Reply {
                    said,
                    calls,
                    message,
                })
            }
        }
    }
}

/// Adds blocks to the user message being written, or starts one after a model reply.
fn push_blocks(messages: &mut Vec<Value>, blocks: Vec<Value>) {
    if let Some(last) = messages.last_mut()
        && last["role"] == "user"
        && let Some(content) = last["content"].as_array_mut()
    {
        content.extend(blocks);
    } else {
        messages.push(json!({ "role": "user", "content": blocks }));
    }
}

fn no_message(response: &Value) -> Failed {
    let reason = response["error"]["message"].as_str();
    Failed::Turn(PlayerError::technical(
        reason.unwrap_or("the server sent no message"),
    ))
}

fn stopped(reason: &str) -> Failed {
    let message = format!("the model stopped: {reason}");
    match reason {
        "model_context_window_exceeded" => Failed::ContextFull(message),
        _ => Failed::Turn(PlayerError::new(message)),
    }
}

fn anthropic_reply(response: &Value) -> Result<Reply, Failed> {
    let (Some(stop), Some(blocks)) = (
        response["stop_reason"].as_str(),
        response["content"].as_array(),
    ) else {
        return Err(no_message(response));
    };
    let runs_tools = match stop {
        "tool_use" => true,
        "end_turn" => false,
        _ => return Err(stopped(stop)),
    };
    let mut said = Vec::new();
    let mut calls = Vec::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("thinking") => said.push(text(&block["thinking"])),
            Some("text") => said.push(text(&block["text"])),
            Some("tool_use") if runs_tools => calls.push(Call {
                id: text(&block["id"]),
                name: text(&block["name"]),
                args: block["input"].clone(),
            }),
            _ => {}
        }
    }
    Ok(Reply {
        said,
        calls,
        message: json!({ "role": "assistant", "content": blocks }),
    })
}

/// The assistant message with only the fields servers accept back, and its readable texts.
fn chat_message(response: &Value) -> Result<(Value, Vec<String>), Failed> {
    let choice = &response["choices"][0];
    let Some(received) = choice["message"].as_object() else {
        return Err(no_message(response));
    };
    if let Some(stop @ ("length" | "content_filter")) = choice["finish_reason"].as_str() {
        return Err(stopped(stop));
    }
    let mut message = Map::new();
    message.insert("role".to_owned(), json!("assistant"));
    message.insert("content".to_owned(), json!(text(&received["content"])));
    let kept = [
        "tool_calls",
        "reasoning",
        "reasoning_content",
        "reasoning_details",
    ];
    for field in kept {
        if let Some(value) = received.get(field).filter(|value| !value.is_null()) {
            message.insert(field.to_owned(), value.clone());
        }
    }
    let message = Value::Object(message);
    let reasoning = match &message["reasoning_content"] {
        Value::Null => text(&message["reasoning"]),
        reasoning => text(reasoning),
    };
    let said = vec![reasoning, text(&message["content"])];
    Ok((message, said))
}

fn command(reply: &str) -> Call {
    let line = reply
        .lines()
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || c == '`' || c == '*'))
        .rfind(|line| !line.is_empty())
        .unwrap_or("");
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let name = name.to_lowercase();
    let argument = match name.as_str() {
        "legal_moves" => "from",
        "simulate" => "moves",
        _ => "move",
    };
    Call {
        id: String::new(),
        args: json!({ argument: rest }),
        name,
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or("").to_owned()
}
