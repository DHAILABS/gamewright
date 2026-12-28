//! Shared stdio transport. Never opens a network listener. It can pass on the
//! tools of one more local server, the model builder that `gw mcp` offers.
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
const PROTOCOL: &str = "2025-11-25";
/// Set by `gw mcp` for the game it starts: the model server's command as a JSON list.
pub const MODELS: &str = "GW_MODEL_SERVER";

struct Models {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    tools: Vec<Value>,
    id: u64,
}
impl Models {
    fn start(command: &str) -> Result<Self> {
        let command: Vec<String> = serde_json::from_str(command)?;
        let (program, args) = command.split_first().context("empty model command")?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().context("model server input")?;
        let output = BufReader::new(child.stdout.take().context("model server output")?);
        let mut models = Self {
            child,
            input,
            output,
            tools: Vec::new(),
            id: 0,
        };
        models.ask(
            "initialize",
            json!({"protocolVersion":PROTOCOL,"capabilities":{},"clientInfo":{"name":"gamewright","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        writeln!(
            models.input,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )?;
        let mut list = models.ask("tools/list", json!({}))?;
        models.tools = serde_json::from_value(list["result"]["tools"].take())?;
        Ok(models)
    }
    fn has(&self, tool: &str) -> bool {
        self.tools.iter().any(|t| t["name"] == tool)
    }
    /// One request and its answer. Notices in between are dropped.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        writeln!(
            self.input,
            "{}",
            json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})
        )?;
        self.input.flush()?;
        let mut line = String::new();
        loop {
            line.clear();
            anyhow::ensure!(
                self.output.read_line(&mut line)? > 0,
                "the model server stopped"
            );
            let answer: Value = serde_json::from_str(&line)?;
            if answer["id"] == self.id && answer.get("method").is_none() {
                return Ok(answer);
            }
        }
    }
}
impl Drop for Models {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub fn validate(tools: Vec<Value>, tool: &str, a: &Value) -> Result<()> {
    let spec = tools
        .into_iter()
        .find(|t| t["name"] == tool)
        .context("unknown tool")?;
    let schema = &spec["inputSchema"];
    for k in schema["required"].as_array().unwrap() {
        anyhow::ensure!(a.get(k.as_str().unwrap()).is_some(), "missing {k}");
    }
    for (k, v) in a.as_object().context("arguments must be an object")? {
        let p = schema["properties"].get(k).context("unexpected argument")?;
        match p["type"].as_str() {
            Some("string") => anyhow::ensure!(
                v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 100),
                "invalid {k}"
            ),
            Some("integer") => anyhow::ensure!(
                v.as_u64()
                    .is_some_and(|n| n >= p["minimum"].as_u64().unwrap_or(0)
                        && n <= p["maximum"].as_u64().unwrap_or(u64::MAX)),
                "invalid {k}"
            ),
            Some("boolean") => anyhow::ensure!(v.is_boolean(), "invalid {k}"),
            Some("number") => anyhow::ensure!(v.is_number(), "invalid {k}"),
            _ => {}
        }
    }
    Ok(())
}
pub fn serve(
    tools: impl Fn() -> Vec<Value>,
    execute: impl FnMut(&str, &Value, &mut Option<Vec<u8>>) -> Result<Value>,
) -> Result<()> {
    serve_with(std::env::var(MODELS).ok(), tools, execute)
}
/// As `serve`, with the command of the model server to pass on, if any.
pub fn serve_with(
    models: Option<String>,
    tools: impl Fn() -> Vec<Value>,
    mut execute: impl FnMut(&str, &Value, &mut Option<Vec<u8>>) -> Result<Value>,
) -> Result<()> {
    let mut models = models.and_then(|command| {
        Models::start(&command)
            .map_err(|e| eprintln!("No model tools: {e:#}"))
            .ok()
    });
    let input = io::stdin();
    let mut r = input.lock();
    let mut out = io::stdout().lock();
    let mut phase = 0;
    loop {
        let mut line = Vec::new();
        if r.by_ref().take(1048577).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        anyhow::ensure!(line.len() <= 1048576, "MCP input exceeds 1 MiB");
        let req: Value = match serde_json::from_slice(&line) {
            Ok(v) => v,
            Err(_) => {
                writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
                )?;
                out.flush()?;
                continue;
            }
        };
        let method = req["method"].as_str().unwrap_or("");
        let id = &req["id"];
        let mut reply = json!({"jsonrpc":"2.0","id":id});
        if req["jsonrpc"] != "2.0" || method.is_empty() {
            reply["error"] = json!({"code":-32600,"message":"Invalid Request"});
        } else if req.get("id").is_none() {
            if method == "notifications/initialized" && phase == 1 {
                phase = 2;
            }
            continue;
        } else if method == "initialize" && phase == 0 {
            phase = 1;
            reply["result"] = json!({"protocolVersion":PROTOCOL,"capabilities":{"tools":{}},"serverInfo":{"name":"gamewright","version":env!("CARGO_PKG_VERSION")}});
        } else if method == "ping" {
            reply["result"] = json!({});
        } else if phase != 2 {
            reply["error"] = json!({"code":-32600,"message":"Complete MCP initialization first"});
        } else if method == "tools/list" {
            let mut all = tools();
            if let Some(models) = &models {
                all.extend(models.tools.iter().cloned());
            }
            reply["result"] = json!({"tools":all});
        } else if method == "tools/call"
            && let Some(models) = &mut models
            && models.has(req["params"]["name"].as_str().unwrap_or(""))
        {
            match models.ask("tools/call", req["params"].clone()) {
                Ok(mut answer) => {
                    let part = if answer.get("error").is_some() {
                        "error"
                    } else {
                        "result"
                    };
                    reply[part] = answer[part].take();
                }
                Err(e) => {
                    reply["result"] =
                        json!({"content":[{"type":"text","text":format!("{e:#}")}],"isError":true})
                }
            }
        } else if method == "tools/call" {
            let a = &req["params"];
            let mut image = None;
            match execute(
                a["name"].as_str().unwrap_or(""),
                a.get("arguments").unwrap_or(&json!({})),
                &mut image,
            ) {
                Ok(v) => {
                    let mut content = vec![json!({"type":"text","text":v.to_string()})];
                    if let Some(data) = image {
                        content.push(json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(data)}));
                    }
                    reply["result"] = json!({"content":content,"structuredContent":v});
                }
                Err(e) => {
                    reply["result"] =
                        json!({"content":[{"type":"text","text":format!("{e:#}")}],"isError":true})
                }
            }
        } else {
            reply["error"] = json!({"code":-32601,"message":"Method not found"});
        }
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
