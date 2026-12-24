//! Model Context Protocol server, so an AI app on this computer can use Lumen Lab.
//!
//! Speaks Streamable HTTP on the loopback address, answering every request with one JSON
//! object. Serves the stateless revision 2026-07-28 and, for older clients, the ones with an
//! `initialize` handshake. Tool calls go to the UI thread through [`McpServer::calls`].

use std::io::Read as _;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use serde_json::{Map, Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

const MODERN: &str = "2026-07-28";
/// Newest first.
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18"];
const MAX_BODY: u64 = 1 << 20;
const CALL_TIMEOUT: Duration = Duration::from_secs(20);

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const HEADER_MISMATCH: i32 = -32020;
const UNSUPPORTED_VERSION: i32 = -32022;

/// What a tool returns: content blocks, or a message that tells the model what went wrong.
pub type ToolResult = Result<Vec<Value>, String>;

pub struct ToolCall {
    pub name: String,
    pub args: Map<String, Value>,
    pub reply: Sender<ToolResult>,
}

/// What clients are told about the server.
pub struct Description {
    /// Asked each time a client connects, as it depends on what is loaded.
    pub instructions: Box<dyn Fn() -> &'static str + Send + Sync>,
    /// Tool definitions as the protocol wants them.
    pub tools: Vec<Value>,
}

/// Stops when dropped.
pub struct McpServer {
    pub calls: Receiver<ToolCall>,
    server: Arc<Server>,
}

impl McpServer {
    pub fn start(port: u16, description: Description) -> Result<Self, String> {
        let server = Server::http(("127.0.0.1", port)).map_err(|err| err.to_string())?;
        let server = Arc::new(server);
        let (sender, calls) = channel();
        let accept = Arc::clone(&server);
        let description = Arc::new(description);
        thread::spawn(move || {
            for request in accept.incoming_requests() {
                let (sender, description) = (sender.clone(), Arc::clone(&description));
                thread::spawn(move || serve(request, &description, &sender));
            }
        });
        Ok(Self { calls, server })
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.server.unblock();
    }
}

fn serve(mut request: Request, description: &Description, calls: &Sender<ToolCall>) {
    let header = |name: &str| {
        request
            .headers()
            .iter()
            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str().to_string())
    };
    let headers = Headers {
        host: header("Host"),
        origin: header("Origin"),
        version: header("MCP-Protocol-Version"),
        method: header("Mcp-Method"),
        name: header("Mcp-Name"),
    };
    let is_post = *request.method() == Method::Post;
    let is_endpoint = request.url().split('?').next() == Some("/mcp");
    let mut body = Vec::new();
    let reply = if !is_allowed(&headers) {
        Reply::empty(403)
    } else if !is_endpoint {
        Reply::empty(404)
    } else if !is_post {
        Reply::empty(405)
    } else if request
        .as_reader()
        .take(MAX_BODY + 1)
        .read_to_end(&mut body)
        .is_err()
    {
        Reply::empty(400)
    } else if body.len() as u64 > MAX_BODY {
        Reply::empty(413)
    } else {
        respond(&headers, &body, description, &|name, args| {
            let (reply, result) = channel();
            calls
                .send(ToolCall { name, args, reply })
                .map_err(|_| "Lumen Lab closed the connection".to_string())?;
            result
                .recv_timeout(CALL_TIMEOUT)
                .map_err(|_| "Lumen Lab did not answer in time".to_string())?
        })
    };
    let text = reply.body.map(|b| b.to_string()).unwrap_or_default();
    let mut response = Response::from_string(text).with_status_code(reply.status);
    if let Ok(json) = Header::from_bytes("Content-Type", "application/json") {
        response.add_header(json);
    }
    if let Err(err) = request.respond(response) {
        log::debug!("AI app went away: {err}");
    }
}

#[derive(Default)]
struct Headers {
    host: Option<String>,
    origin: Option<String>,
    version: Option<String>,
    method: Option<String>,
    name: Option<String>,
}

#[derive(Debug)]
struct Reply {
    status: u16,
    body: Option<Value>,
}

impl Reply {
    fn empty(status: u16) -> Self {
        Self { status, body: None }
    }

    fn error(status: u16, id: &Value, code: i32, message: &str) -> Self {
        let error = json!({"code": code, "message": message});
        Self {
            status,
            body: Some(json!({"jsonrpc": "2.0", "id": id, "error": error})),
        }
    }

    fn unsupported_version(id: &Value, requested: &str) -> Self {
        let mut reply = Self::error(400, id, UNSUPPORTED_VERSION, "Unsupported protocol version");
        if let Some(body) = &mut reply.body {
            body["error"]["data"] = json!({"supported": versions(), "requested": requested});
        }
        reply
    }
}

fn versions() -> Vec<&'static str> {
    [&[MODERN], LEGACY].concat()
}

/// Whether `authority`, such as `localhost:47810`, names this computer.
fn is_local(authority: &str) -> bool {
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Web pages must not reach the server, neither directly nor by pointing their own name at
/// this computer.
fn is_allowed(headers: &Headers) -> bool {
    headers.host.as_deref().is_some_and(is_local)
        && headers.origin.as_deref().is_none_or(|origin| {
            origin
                .strip_prefix("http://")
                .or_else(|| origin.strip_prefix("https://"))
                .is_some_and(is_local)
        })
}

/// What is wrong with the headers of a request in the stateless revision.
fn header_mismatch(headers: &Headers, method: &str, params: &Value) -> Option<&'static str> {
    let version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
    if version.is_none() || headers.version.as_deref() != version {
        Some("MCP-Protocol-Version does not match the version in _meta")
    } else if headers.method.as_deref() != Some(method) {
        Some("Mcp-Method does not match the method")
    } else if method == "tools/call" && headers.name.as_deref() != params["name"].as_str() {
        Some("Mcp-Name does not match the name of the tool")
    } else {
        None
    }
}

fn respond(
    headers: &Headers,
    body: &[u8],
    description: &Description,
    call: &dyn Fn(String, Map<String, Value>) -> ToolResult,
) -> Reply {
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return Reply::error(400, &Value::Null, PARSE_ERROR, "Not valid JSON");
    };
    let Some(method) = message["method"].as_str() else {
        return Reply::error(400, &Value::Null, INVALID_REQUEST, "Expected one request");
    };
    let id = &message["id"];
    if id.is_null() {
        // A notification. None of them changes anything here.
        return Reply::empty(202);
    }
    let params = &message["params"];

    let meta_version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
    let version = meta_version.or(headers.version.as_deref());
    let modern = meta_version.is_some() || version == Some(MODERN);
    if let Some(version) = version
        && !versions().contains(&version)
    {
        return Reply::unsupported_version(id, version);
    }
    if modern && let Some(problem) = header_mismatch(headers, method, params) {
        return Reply::error(400, id, HEADER_MISMATCH, problem);
    }

    let server_info = json!({
        "name": "lumenlab",
        "title": "Lumen Lab",
        "version": env!("CARGO_PKG_VERSION"),
    });
    let mut result = match method {
        "server/discover" if modern => json!({
            "supportedVersions": versions(),
            "capabilities": {"tools": {}},
            "instructions": (description.instructions)(),
            "_meta": {"io.modelcontextprotocol/serverInfo": server_info},
            "ttlMs": 0,
            "cacheScope": "private",
        }),
        "initialize" if !modern => {
            let wanted = params["protocolVersion"].as_str().unwrap_or_default();
            let version = LEGACY.iter().find(|v| **v == wanted).unwrap_or(&LEGACY[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": server_info,
                "instructions": (description.instructions)(),
            })
        }
        "ping" if !modern => json!({}),
        "tools/list" => {
            let mut list = json!({"tools": description.tools});
            if modern {
                list["ttlMs"] = json!(0);
                list["cacheScope"] = json!("private");
            }
            list
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !description.tools.iter().any(|t| t["name"] == name) {
                return Reply::error(200, id, INVALID_PARAMS, &format!("Unknown tool: {name}"));
            }
            let args = params["arguments"].as_object().cloned().unwrap_or_default();
            match call(name.to_string(), args) {
                Ok(content) => json!({"content": content, "isError": false}),
                Err(message) => {
                    json!({"content": [{"type": "text", "text": message}], "isError": true})
                }
            }
        }
        _ => {
            let status = if modern { 404 } else { 200 };
            return Reply::error(status, id, METHOD_NOT_FOUND, "Method not found");
        }
    };
    if modern {
        result["resultType"] = json!("complete");
    }
    Reply {
        status: 200,
        body: Some(json!({"jsonrpc": "2.0", "id": id, "result": result})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(headers: &Headers, message: &Value) -> Reply {
        let description = Description {
            instructions: Box::new(|| "Test"),
            tools: vec![json!({"name": "echo"})],
        };
        respond(
            headers,
            message.to_string().as_bytes(),
            &description,
            &|_, args| match args.get("text") {
                Some(text) => Ok(vec![json!({"type": "text", "text": text})]),
                None => Err("Nothing to say".to_string()),
            },
        )
    }

    fn modern(method: &str, mut params: Value) -> (Headers, Value) {
        let headers = Headers {
            version: Some(MODERN.to_string()),
            method: Some(method.to_string()),
            name: params["name"].as_str().map(str::to_string),
            ..Headers::default()
        };
        params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion": MODERN});
        let message = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
        (headers, message)
    }

    #[test]
    fn serves_the_stateless_revision() {
        let (headers, message) = modern("server/discover", json!({}));
        let reply = ask(&headers, &message).body.unwrap();
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["result"]["supportedVersions"][0], MODERN);
        assert_eq!(reply["result"]["resultType"], "complete");

        let (mut headers, message) = modern(
            "tools/call",
            json!({"name": "echo", "arguments": {"text": "hi"}}),
        );
        let reply = ask(&headers, &message);
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body.unwrap()["result"]["content"][0]["text"], "hi");

        headers.name = Some("other".to_string());
        let reply = ask(&headers, &message);
        assert_eq!(reply.status, 400);
        assert_eq!(reply.body.unwrap()["error"]["code"], HEADER_MISMATCH);

        let (headers, message) = modern("prompts/list", json!({}));
        assert_eq!(ask(&headers, &message).status, 404);
    }

    #[test]
    fn serves_clients_that_start_with_a_handshake() {
        let none = Headers::default();
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}}});
        let reply = ask(&none, &hello).body.unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        assert!(reply["result"].get("resultType").is_none());

        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert_eq!(ask(&none, &ready).status, 202);

        let at = |version: &str| Headers {
            version: Some(version.to_string()),
            ..Headers::default()
        };
        let silent = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "echo"}});
        let reply = ask(&at("2025-06-18"), &silent).body.unwrap();
        assert_eq!(reply["result"]["isError"], true);

        let reply = ask(&at("1900-01-01"), &silent);
        assert_eq!(reply.status, 400);
        assert_eq!(reply.body.unwrap()["error"]["code"], UNSUPPORTED_VERSION);
    }

    #[test]
    fn only_this_computer_may_ask() {
        let from = |host: &str, origin: Option<&str>| {
            is_allowed(&Headers {
                host: Some(host.to_string()),
                origin: origin.map(str::to_string),
                ..Headers::default()
            })
        };
        assert!(from("127.0.0.1:47810", None));
        assert!(from("localhost:47810", Some("http://localhost:5173")));
        assert!(!from("127.0.0.1:47810", Some("https://example.com")));
        assert!(!from(
            "127.0.0.1:47810",
            Some("http://localhost.example.com")
        ));
        assert!(!from("127.0.0.1:47810", Some("null")));
        assert!(!from("rebound.example.com:47810", None));
    }
}
