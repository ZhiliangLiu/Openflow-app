use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use a2a::CancelTaskRequest;
use a2a::GetTaskRequest;
use a2a::Message;
use a2a::Part;
use a2a::Role;
use a2a::SendMessageRequest;
use a2a_client::ServiceParams;
use a2a_client::Transport;
use a2a_client::jsonrpc::JsonRpcTransport;
use a2a_client::rest::RestTransport;
use connectors::a2a::A2aCardSummary;
use connectors::a2a::A2aClient;
use connectors::a2a::A2aContinuation;
use connectors::a2a::A2aEndpoint;
use connectors::a2a::A2aEvent;
use connectors::a2a::A2aOutcome;
use connectors::a2a::A2aProgressState;
use connectors::a2a::A2aResultPart;
use connectors::a2a::A2aRun;
use connectors::a2a::A2aRunInput;
use connectors::a2a::A2aStatus;
use connectors::a2a::A2aTeamRecord;
use connectors::a2a::BoundedA2aTransport;
use connectors::contracts::ConnectorErrorCode;
use connectors::contracts::RequestContext;
use serde_json::Value;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use types::CancellationToken;

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

type HandlerFuture = Pin<Box<dyn Future<Output = Reply> + Send>>;
type Handler = Arc<dyn Fn(RecordedRequest) -> HandlerFuture + Send + Sync>;

struct Server {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl Server {
    async fn start(build: impl FnOnce(String) -> Handler) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let base = format!("http://{address}");
        let handler = build(base);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                let recorded = recorded.clone();
                tokio::spawn(async move {
                    let mut socket = socket;
                    let Some(request) = read_request(&mut socket).await else {
                        return;
                    };
                    recorded.lock().expect("requests").push(request.clone());
                    let reply = handler(request).await;
                    write_reply(socket, reply).await;
                });
            }
        });
        Self { address, requests }
    }

    fn origin(&self) -> String {
        format!("http://{}", self.address)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.origin(), path)
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().expect("requests").clone()
    }

    fn count(&self, predicate: impl Fn(&RecordedRequest) -> bool) -> usize {
        self.requests()
            .iter()
            .filter(|request| predicate(request))
            .count()
    }
}

enum Reply {
    Fixed {
        status: u16,
        content_type: String,
        body: Vec<u8>,
        headers: Vec<(String, String)>,
    },
    Stream {
        status: u16,
        content_type: String,
        first: Vec<u8>,
        hold: Option<Arc<Notify>>,
        rest: Vec<u8>,
    },
}

impl Reply {
    fn status(status: u16) -> Self {
        Self::Fixed {
            status,
            content_type: "text/plain".to_owned(),
            body: Vec::new(),
            headers: Vec::new(),
        }
    }

    fn json(value: Value) -> Self {
        Self::Fixed {
            status: 200,
            content_type: "application/json".to_owned(),
            body: value.to_string().into_bytes(),
            headers: Vec::new(),
        }
    }

    fn raw_json(body: String) -> Self {
        Self::Fixed {
            status: 200,
            content_type: "application/json".to_owned(),
            body: body.into_bytes(),
            headers: Vec::new(),
        }
    }

    fn sse(body: String) -> Self {
        Self::Fixed {
            status: 200,
            content_type: "text/event-stream".to_owned(),
            body: body.into_bytes(),
            headers: Vec::new(),
        }
    }

    fn rejected() -> Self {
        Self::Fixed {
            status: 400,
            content_type: "application/json".to_owned(),
            body: json!({ "error": "rejected" }).to_string().into_bytes(),
            headers: Vec::new(),
        }
    }

    fn redirect(location: String) -> Self {
        Self::Fixed {
            status: 302,
            content_type: "text/plain".to_owned(),
            body: Vec::new(),
            headers: vec![("location".to_owned(), location)],
        }
    }

    fn held(first: String, hold: Arc<Notify>, rest: String) -> Self {
        Self::Stream {
            status: 200,
            content_type: "text/event-stream".to_owned(),
            first: first.into_bytes(),
            hold: Some(hold),
            rest: rest.into_bytes(),
        }
    }

    fn held_empty(hold: Arc<Notify>) -> Self {
        Self::Stream {
            status: 200,
            content_type: "text/event-stream".to_owned(),
            first: Vec::new(),
            hold: Some(hold),
            rest: Vec::new(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        302 => "Found",
        400 => "Bad Request",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

async fn write_chunk(socket: &mut TcpStream, data: &[u8]) {
    if data.is_empty() {
        return;
    }
    let head = format!("{:x}\r\n", data.len());
    let _ = socket.write_all(head.as_bytes()).await;
    let _ = socket.write_all(data).await;
    let _ = socket.write_all(b"\r\n").await;
    let _ = socket.flush().await;
}

async fn write_reply(mut socket: TcpStream, reply: Reply) {
    match reply {
        Reply::Fixed {
            status,
            content_type,
            body,
            headers,
        } => {
            let mut head = format!(
                "HTTP/1.1 {status} {}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n",
                reason(status),
                body.len()
            );
            for (name, value) in headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&body).await;
            let _ = socket.flush().await;
        }
        Reply::Stream {
            status,
            content_type,
            first,
            hold,
            rest,
        } => {
            let head = format!(
                "HTTP/1.1 {status} {}\r\ncontent-type: {content_type}\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n",
                reason(status)
            );
            let _ = socket.write_all(head.as_bytes()).await;
            write_chunk(&mut socket, &first).await;
            if let Some(hold) = hold {
                tokio::select! {
                    _ = hold.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                }
            }
            write_chunk(&mut socket, &rest).await;
            let _ = socket.write_all(b"0\r\n\r\n").await;
            let _ = socket.flush().await;
        }
    }
}

async fn read_request(socket: &mut TcpStream) -> Option<RecordedRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let read = socket.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(end) = header_end(&buffer) {
            let head = String::from_utf8_lossy(&buffer[..end]).to_string();
            let mut lines = head.split("\r\n");
            let line = lines.next()?;
            let mut parts = line.split_whitespace();
            let method = parts.next()?.to_owned();
            let path = parts.next()?.to_owned();
            let mut headers = HashMap::new();
            for line in lines {
                if let Some((name, value)) = line.split_once(':') {
                    headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
                }
            }
            let length = headers
                .get("content-length")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let start = end + 4;
            while buffer.len() < start + length {
                let read = socket.read(&mut chunk).await.ok()?;
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
            }
            let body_end = (start + length).min(buffer.len());
            let body = String::from_utf8_lossy(&buffer[start..body_end]).to_string();
            return Some(RecordedRequest {
                method,
                path,
                headers,
                body,
            });
        }
    }
}

fn header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn context(seconds: u64, cancel: CancellationToken) -> RequestContext {
    RequestContext::new(Instant::now() + Duration::from_secs(seconds), cancel)
}

fn utf16_units(value: &str) -> usize {
    value.encode_utf16().count()
}

fn card_json(jsonrpc: &str, rest: &str, streaming: bool) -> String {
    include_str!("../fixtures/a2a/card.json")
        .replace("__JSONRPC_URL__", jsonrpc)
        .replace("__REST_URL__", rest)
        .replace(
            "\"streaming\": true",
            &format!("\"streaming\": {streaming}"),
        )
}

fn simple_card(interface: &str, binding: &str, streaming: bool) -> String {
    json!({
        "name": "Simple Team",
        "description": "A simple remote team",
        "version": "0.1.0",
        "supportedInterfaces": [{
            "url": interface,
            "protocolBinding": binding,
            "protocolVersion": "1.0"
        }],
        "capabilities": { "streaming": streaming },
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": []
    })
    .to_string()
}

fn direct_message() -> Value {
    serde_json::from_str(include_str!("../fixtures/a2a/direct-message.json")).expect("fixture")
}

fn request_value(request: &RecordedRequest) -> Value {
    serde_json::from_str(&request.body).unwrap_or(Value::Null)
}

fn rpc_id(request: &RecordedRequest) -> Value {
    request_value(request)
        .get("id")
        .cloned()
        .unwrap_or(Value::Null)
}

fn rpc_id_text(request: &RecordedRequest) -> String {
    rpc_id(request)
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| rpc_id(request).to_string())
}

fn rpc_method(request: &RecordedRequest) -> String {
    request_value(request)
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_default()
}

fn rpc_result(request: &RecordedRequest, result: Value) -> Reply {
    Reply::json(json!({
        "jsonrpc": "2.0",
        "id": rpc_id(request),
        "result": result
    }))
}

fn message_value(request: &RecordedRequest) -> Option<Value> {
    let value = request_value(request);
    value
        .get("params")
        .and_then(|params| params.get("message"))
        .or_else(|| value.get("message"))
        .cloned()
}

fn message_text(request: &RecordedRequest) -> Option<String> {
    message_value(request)?
        .get("parts")?
        .as_array()?
        .first()?
        .get("text")?
        .as_str()
        .map(str::to_owned)
}

fn message_id(request: &RecordedRequest) -> Option<String> {
    message_value(request)?
        .get("messageId")?
        .as_str()
        .map(str::to_owned)
}

fn message_task_id(request: &RecordedRequest) -> Option<String> {
    message_value(request)?
        .get("taskId")?
        .as_str()
        .map(str::to_owned)
}

fn message_context_id(request: &RecordedRequest) -> Option<String> {
    message_value(request)?
        .get("contextId")?
        .as_str()
        .map(str::to_owned)
}

fn tenant_value(request: &RecordedRequest) -> Option<String> {
    let value = request_value(request);
    value
        .get("params")
        .and_then(|params| params.get("tenant"))
        .or_else(|| value.get("tenant"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn agent_message(text: &str) -> Value {
    json!({
        "messageId": "agent-message",
        "role": "ROLE_AGENT",
        "parts": [{ "text": text }]
    })
}

fn task_value(id: &str, context_id: &str, state: &str, text: Option<&str>) -> Value {
    let mut status = json!({ "state": state });
    if let Some(text) = text {
        status["message"] = agent_message(text);
    }
    let history = text
        .map(|text| vec![agent_message(text)])
        .unwrap_or_default();
    json!({
        "id": id,
        "contextId": context_id,
        "status": status,
        "history": history
    })
}

fn sse(events: &[Value], rpc: bool, request: Option<&RecordedRequest>) -> String {
    let mut body = String::new();
    for event in events {
        if rpc {
            let id = request.map(rpc_id).unwrap_or(Value::Null);
            body.push_str(&format!(
                "data: {}\n\n",
                json!({ "jsonrpc": "2.0", "id": id, "result": event })
            ));
        } else {
            body.push_str(&format!("data: {event}\n\n"));
        }
    }
    body
}

async fn collect_events(run: &mut A2aRun) -> Vec<A2aEvent> {
    let mut events = Vec::new();
    while let Some(event) = run.next().await {
        let finished = matches!(&event, A2aEvent::Finished(_));
        events.push(event);
        if finished {
            break;
        }
    }
    events
}

fn finished(events: &[A2aEvent]) -> &A2aOutcome {
    events
        .iter()
        .find_map(|event| match event {
            A2aEvent::Finished(outcome) => Some(outcome),
            _ => None,
        })
        .expect("finished")
}

fn finished_count(events: &[A2aEvent]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, A2aEvent::Finished(_)))
        .count()
}

fn event_index(events: &[A2aEvent], predicate: impl Fn(&A2aEvent) -> bool) -> Option<usize> {
    events.iter().position(predicate)
}

fn text_of(parts: &[A2aResultPart]) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            A2aResultPart::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn wait_for_request(
    server: &Server,
    predicate: impl Fn(&RecordedRequest) -> bool,
) -> RecordedRequest {
    for _ in 0..300 {
        if let Some(found) = server
            .requests()
            .into_iter()
            .find(|request| predicate(request))
        {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("request was not observed");
}

fn rpc_param(request: &RecordedRequest, key: &str) -> Option<String> {
    request_value(request)
        .get("params")?
        .get(key)?
        .as_str()
        .map(str::to_owned)
}

fn user_send_count(server: &Server) -> usize {
    server.count(|request| rpc_method(request) == "SendStreamingMessage")
}

fn cancel_count(server: &Server) -> usize {
    server.count(|request| rpc_method(request) == "CancelTask")
}

fn query_count(server: &Server) -> usize {
    server.count(|request| rpc_method(request) == "GetTask")
}

#[tokio::test]
async fn resolves_exact_card_and_selects_jsonrpc_or_rest() {
    let jsonrpc_server = Server::start(|base| {
        let card = card_json(&format!("{base}/jsonrpc"), &format!("{base}/a2a"), true);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/agent-card.json?team=alpha" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST"
                    && request.path == "/jsonrpc"
                    && rpc_method(&request) == "SendStreamingMessage"
                {
                    let id = rpc_id_text(&request);
                    let body = include_str!("../fixtures/a2a/jsonrpc.sse").replace("{id}", &id);
                    return Reply::sse(body);
                }
                Reply::status(404)
            })
        })
    })
    .await;

    let client = A2aClient::new().expect("client");
    let endpoint =
        A2aEndpoint::new(jsonrpc_server.url("/agent-card.json?team=alpha")).expect("endpoint");
    let connection = client
        .connect(&endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    assert_eq!(connection.card().name(), "Research Team");
    assert_eq!(connection.card().description(), "A remote research team");
    assert_eq!(connection.card().version(), "1.2.3");

    let mut run = connection
        .run(
            A2aRunInput::new("delegate").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut run).await;
    let outcome = finished(&events);
    assert_eq!(outcome.status(), A2aStatus::Completed);
    assert_eq!(
        outcome.continuation().and_then(|value| value.task_id()),
        Some("task-1")
    );
    assert_eq!(
        outcome.continuation().and_then(|value| value.context_id()),
        Some("ctx-1")
    );
    assert_eq!(
        outcome.parts(),
        &[
            A2aResultPart::Text("done".to_owned()),
            A2aResultPart::Text("first more".to_owned()),
            A2aResultPart::RemoteUrl {
                filename: Some("report.txt".to_owned()),
                url: "https://files.example/report.txt".to_owned()
            },
            A2aResultPart::RemoteAttachment {
                filename: Some("note.bin".to_owned()),
                bytes: 5
            }
        ]
    );
    let identified =
        event_index(&events, |event| matches!(event, A2aEvent::Identified(_))).expect("identified");
    let progress =
        event_index(&events, |event| matches!(event, A2aEvent::Progress(_))).expect("progress");
    assert!(identified < progress);
    let working = events.iter().find_map(|event| match event {
        A2aEvent::Progress(progress)
            if progress.state() == A2aProgressState::Working && !progress.parts().is_empty() =>
        {
            Some(progress)
        }
        _ => None,
    });
    assert_eq!(
        text_of(working.expect("working progress").parts()),
        "working"
    );

    let requests = jsonrpc_server.requests();
    let card_request = requests
        .iter()
        .find(|request| request.method == "GET")
        .expect("card request");
    assert_eq!(card_request.path, "/agent-card.json?team=alpha");
    assert_eq!(
        card_request.headers.get("a2a-version").map(String::as_str),
        Some("1.0")
    );
    assert!(
        requests
            .iter()
            .all(|request| !request.path.starts_with("/.well-known"))
    );
    let send = requests
        .iter()
        .find(|request| rpc_method(request) == "SendStreamingMessage")
        .expect("send");
    assert_eq!(send.path, "/jsonrpc");
    assert_eq!(tenant_value(send).as_deref(), Some("tenant-a"));
    assert_eq!(message_text(send).as_deref(), Some("delegate"));
    assert!(message_id(send).is_some_and(|id| !id.is_empty()));
    assert_eq!(
        send.headers.get("a2a-version").map(String::as_str),
        Some("1.0")
    );
    assert!(!send.headers.contains_key("authorization"));

    let rest_stream = Server::start(|base| {
        let card = simple_card(&format!("{base}/a2a"), "HTTP+JSON", true);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/a2a/message:stream" {
                    return Reply::sse(include_str!("../fixtures/a2a/rest.sse").to_owned());
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let rest_endpoint = A2aEndpoint::new(rest_stream.url("/card")).expect("endpoint");
    let rest_connection = client
        .connect(&rest_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("rest connection");
    let mut rest_run = rest_connection
        .run(
            A2aRunInput::new("rest").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let rest_events = collect_events(&mut rest_run).await;
    assert_eq!(finished(&rest_events).status(), A2aStatus::Completed);
    assert_eq!(text_of(finished(&rest_events).parts()), "rest done");
    let rest_send = rest_stream
        .requests()
        .into_iter()
        .find(|request| request.path == "/a2a/message:stream")
        .expect("rest send");
    assert_eq!(message_text(&rest_send).as_deref(), Some("rest"));

    let rest_direct = Server::start(|base| {
        let card = simple_card(&format!("{base}/a2a"), "REST", false);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card-rest" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/a2a/message:send" {
                    return Reply::json(direct_message());
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let direct_endpoint = A2aEndpoint::new(rest_direct.url("/card-rest")).expect("endpoint");
    let direct_connection = client
        .connect(&direct_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("direct connection");
    let mut direct_run = direct_connection
        .run(
            A2aRunInput::new("direct").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let direct_events = collect_events(&mut direct_run).await;
    assert_eq!(finished(&direct_events).status(), A2aStatus::Completed);
    assert_eq!(text_of(finished(&direct_events).parts()), "direct answer");
    assert_eq!(
        rest_direct
            .requests()
            .iter()
            .filter(|request| request.method == "POST")
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/a2a/message:send"]
    );

    let unsupported = Server::start(|base| {
        let card = simple_card(&base, "GRPC", false);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let unsupported_endpoint = A2aEndpoint::new(unsupported.url("/card")).expect("endpoint");
    let error = match client
        .connect(&unsupported_endpoint, context(30, CancellationToken::new()))
        .await
    {
        Ok(_) => panic!("unsupported interface was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), ConnectorErrorCode::A2aInterfaceUnsupported);
}

fn endpoint_error(value: &str) -> ConnectorErrorCode {
    match A2aEndpoint::new(value) {
        Ok(_) => panic!("endpoint was accepted"),
        Err(error) => error.kind(),
    }
}

fn token_error(token: String) -> ConnectorErrorCode {
    let endpoint = A2aEndpoint::new("http://example.test/card").expect("endpoint");
    match endpoint.with_token(token) {
        Ok(_) => panic!("token was accepted"),
        Err(error) => error.kind(),
    }
}

#[tokio::test]
async fn rejects_redirects_and_cross_origin_bearer() {
    let client = A2aClient::new().expect("client");

    let card_redirect = Server::start(|base| {
        let target = format!("{base}/card2");
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", false);
        Arc::new(move |request| {
            let target = target.clone();
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::redirect(target);
                }
                if request.method == "GET" && request.path == "/card2" {
                    return Reply::raw_json(card);
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let endpoint = A2aEndpoint::new(card_redirect.url("/card")).expect("endpoint");
    let error = match client
        .connect(&endpoint, context(30, CancellationToken::new()))
        .await
    {
        Ok(_) => panic!("card redirect was followed"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), ConnectorErrorCode::ConnectionFailed);
    let requests = card_redirect.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/card")
            .count(),
        1
    );
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/card2")
            .count(),
        0
    );

    let interface_redirect = Server::start(|base| {
        let card = simple_card(&format!("{base}/redirect"), "JSONRPC", true);
        let evil = format!("{base}/evil");
        Arc::new(move |request| {
            let card = card.clone();
            let evil = evil.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/redirect" {
                    return Reply::redirect(evil);
                }
                if request.method == "POST" && request.path == "/evil" {
                    return rpc_result(&request, direct_message());
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let redirect_endpoint = A2aEndpoint::new(interface_redirect.url("/card")).expect("endpoint");
    let connection = client
        .connect(&redirect_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut run = connection
        .run(
            A2aRunInput::new("redirect").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut run).await;
    assert_eq!(finished(&events).status(), A2aStatus::ResultUnknown);
    assert!(
        interface_redirect
            .requests()
            .iter()
            .all(|request| request.path != "/evil")
    );

    for value in [
        "ftp://example.test/card",
        "http://user:pass@example.test/card",
        "http://example.test/card#fragment",
        "file:///tmp/card.json",
    ] {
        assert_eq!(endpoint_error(value), ConnectorErrorCode::InvalidRequest);
    }
    let long = format!("http://example.test/{}", "a".repeat(4096));
    assert_eq!(endpoint_error(&long), ConnectorErrorCode::InvalidRequest);
    assert_eq!(endpoint_error(""), ConnectorErrorCode::InvalidRequest);
    assert_eq!(
        token_error("t".repeat(8193)),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        token_error("token\ninjected".to_owned()),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        token_error(String::new()),
        ConnectorErrorCode::InvalidRequest
    );
    let base = A2aEndpoint::new("http://example.test/card").expect("endpoint");
    let error = match base.with_approved_service_origin("http://example.test/path") {
        Ok(_) => panic!("origin with a path was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);

    let interface = Server::start(|_base| {
        Arc::new(|request| {
            Box::pin(async move {
                if request.method == "POST" && request.path == "/jsonrpc" {
                    return rpc_result(&request, direct_message());
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let interface_origin = interface.origin();
    let card_server = Server::start(move |_base| {
        let card = simple_card(&format!("{interface_origin}/jsonrpc"), "JSONRPC", false);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let unapproved = A2aEndpoint::new(card_server.url("/card")).expect("endpoint");
    let error = match client
        .connect(&unapproved, context(30, CancellationToken::new()))
        .await
    {
        Ok(_) => panic!("unapproved cross-origin interface was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
    assert!(interface.requests().is_empty());

    let approved = A2aEndpoint::new(card_server.url("/card"))
        .expect("endpoint")
        .with_approved_service_origin(interface.origin())
        .expect("approved origin")
        .with_token("s3cret")
        .expect("token");
    assert!(approved.has_token());
    let connection = client
        .connect(&approved, context(30, CancellationToken::new()))
        .await
        .expect("approved connection");
    let mut run = connection
        .run(
            A2aRunInput::new("cross origin").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut run).await;
    assert_eq!(finished(&events).status(), A2aStatus::Completed);
    assert_eq!(text_of(finished(&events).parts()), "direct answer");
    let cards = card_server.requests();
    let card_request = cards
        .iter()
        .rev()
        .find(|request| request.method == "GET")
        .expect("card request");
    assert_eq!(
        card_request
            .headers
            .get("authorization")
            .map(String::as_str),
        Some("Bearer s3cret")
    );
    let interface_requests = interface.requests();
    let interface_request = interface_requests
        .iter()
        .find(|request| request.method == "POST")
        .expect("interface request");
    assert!(!interface_request.headers.contains_key("authorization"));

    let huge = Server::start(|base| {
        let body = json!({
            "name": "Huge Team",
            "description": "x".repeat(2 * 1024 * 1024 + 32),
            "version": "1.0.0",
            "supportedInterfaces": [{
                "url": format!("{base}/jsonrpc"),
                "protocolBinding": "JSONRPC",
                "protocolVersion": "1.0"
            }],
            "capabilities": { "streaming": false }
        })
        .to_string();
        Arc::new(move |_request| {
            let body = body.clone();
            Box::pin(async move { Reply::raw_json(body) })
        })
    })
    .await;
    let huge_endpoint = A2aEndpoint::new(huge.url("/huge")).expect("endpoint");
    let error = match client
        .connect(&huge_endpoint, context(30, CancellationToken::new()))
        .await
    {
        Ok(_) => panic!("oversized card was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);

    let endpoint = A2aEndpoint::new("http://127.0.0.1:9/card?secret=value")
        .expect("endpoint")
        .with_token("s3cret-token")
        .expect("token");
    let debug = format!("{endpoint:?}");
    assert!(!debug.contains("s3cret-token"));
    assert!(!debug.contains("127.0.0.1"));
    assert!(!debug.contains("secret"));
    let record = A2aTeamRecord::new(
        "http://127.0.0.1:9/card?secret=value",
        A2aCardSummary::new("Team", "description", "1.0.0"),
        42,
    )
    .with_token("s3cret-token");
    let record_debug = format!("{record:?}");
    assert!(!record_debug.contains("s3cret-token"));
    assert!(!record_debug.contains("127.0.0.1"));
    assert!(!format!("{record}").contains("s3cret-token"));
    let input = A2aRunInput::new("private text").expect("input");
    assert!(!format!("{input:?}").contains("private text"));
    let continuation =
        A2aContinuation::new(Some("task-secret"), Some("context-secret")).expect("continuation");
    let continuation_debug = format!("{continuation:?}");
    assert!(!continuation_debug.contains("task-secret"));
    assert!(!continuation_debug.contains("context-secret"));

    let source = json!({
        "card_url": "http://example.test/card",
        "approved_service_origin": "http://example.test",
        "enabled": false,
        "token": "stored-token",
        "installed_at_ms": 7,
        "card": { "name": "Stored Team", "description": "stored", "version": "2.0.0" },
        "custom": { "keep": true }
    });
    let record: A2aTeamRecord = serde_json::from_value(source).expect("record");
    assert!(!record.enabled());
    assert_eq!(record.token(), Some("stored-token"));
    assert_eq!(record.installed_at_ms(), 7);
    assert_eq!(record.card().name(), "Stored Team");
    let serialized = serde_json::to_value(&record).expect("serialized record");
    assert_eq!(serialized["custom"], json!({ "keep": true }));
    assert_eq!(serialized["token"], json!("stored-token"));
    assert_eq!(serialized["enabled"], json!(false));
}

#[tokio::test]
async fn projects_direct_reply_and_streamed_task() {
    let client = A2aClient::new().expect("client");

    let direct = Server::start(|base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", false);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST"
                    && request.path == "/jsonrpc"
                    && rpc_method(&request) == "SendMessage"
                {
                    return rpc_result(&request, direct_message());
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let direct_endpoint = A2aEndpoint::new(direct.url("/card")).expect("endpoint");
    let direct_connection = client
        .connect(&direct_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut direct_run = direct_connection
        .run(
            A2aRunInput::new("direct").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let direct_events = collect_events(&mut direct_run).await;
    assert_eq!(finished(&direct_events).status(), A2aStatus::Completed);
    assert_eq!(text_of(finished(&direct_events).parts()), "direct answer");
    assert!(
        direct_events
            .iter()
            .all(|event| !matches!(event, A2aEvent::Identified(_)))
    );

    let streamed = Server::start(|base| {
        let card = card_json(&format!("{base}/jsonrpc"), &format!("{base}/a2a"), true);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST"
                    && request.path == "/jsonrpc"
                    && rpc_method(&request) == "SendStreamingMessage"
                {
                    let id = rpc_id_text(&request);
                    let body = include_str!("../fixtures/a2a/jsonrpc.sse").replace("{id}", &id);
                    return Reply::sse(body);
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let streamed_endpoint = A2aEndpoint::new(streamed.url("/card")).expect("endpoint");
    let streamed_connection = client
        .connect(&streamed_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut streamed_run = streamed_connection
        .run(
            A2aRunInput::new("stream").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let streamed_events = collect_events(&mut streamed_run).await;
    let streamed_outcome = finished(&streamed_events);
    assert_eq!(streamed_outcome.status(), A2aStatus::Completed);
    assert_eq!(
        streamed_outcome.parts(),
        &[
            A2aResultPart::Text("done".to_owned()),
            A2aResultPart::Text("first more".to_owned()),
            A2aResultPart::RemoteUrl {
                filename: Some("report.txt".to_owned()),
                url: "https://files.example/report.txt".to_owned()
            },
            A2aResultPart::RemoteAttachment {
                filename: Some("note.bin".to_owned()),
                bytes: 5
            }
        ]
    );
    assert!(!streamed_outcome.truncated());
    let statuses = streamed_events
        .iter()
        .filter_map(|event| match event {
            A2aEvent::Progress(progress) => Some(progress.state()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        statuses,
        vec![A2aProgressState::Working, A2aProgressState::Working]
    );

    let snapshots = Server::start(|base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/jsonrpc" {
                    let id = rpc_id(&request);
                    let old = json!({ "task": {
                        "id": "snap-1",
                        "contextId": "snap-c",
                        "status": { "state": "TASK_STATE_WORKING" },
                        "history": [agent_message("old")],
                        "artifacts": [{ "artifactId": "old-a", "parts": [{ "text": "old artifact" }] }]
                    }});
                    let new = json!({ "task": {
                        "id": "snap-1",
                        "contextId": "snap-c",
                        "status": { "state": "TASK_STATE_COMPLETED", "message": agent_message("new") },
                        "history": [agent_message("new")],
                        "artifacts": [{ "artifactId": "new-a", "parts": [{ "text": "new artifact" }] }]
                    }});
                    let body = format!(
                        "data: {}\n\ndata: {}\n\n",
                        json!({ "jsonrpc": "2.0", "id": id, "result": old }),
                        json!({ "jsonrpc": "2.0", "id": rpc_id(&request), "result": new })
                    );
                    return Reply::sse(body);
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let snapshot_endpoint = A2aEndpoint::new(snapshots.url("/card")).expect("endpoint");
    let snapshot_connection = client
        .connect(&snapshot_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut snapshot_run = snapshot_connection
        .run(
            A2aRunInput::new("snapshot").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let snapshot_events = collect_events(&mut snapshot_run).await;
    let snapshot_outcome = finished(&snapshot_events);
    assert_eq!(snapshot_outcome.status(), A2aStatus::Completed);
    assert_eq!(
        snapshot_outcome.parts(),
        &[
            A2aResultPart::Text("new".to_owned()),
            A2aResultPart::Text("new artifact".to_owned())
        ]
    );
    assert!(!text_of(snapshot_outcome.parts()).contains("old"));

    let many = Server::start(|base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST"
                    && request.path == "/jsonrpc"
                    && rpc_method(&request) == "SendStreamingMessage"
                {
                    let artifacts = (0..130)
                        .map(|index| {
                            json!({
                                "artifactId": format!("artifact-{index}"),
                                "parts": [{ "text": format!("item {index}") }]
                            })
                        })
                        .collect::<Vec<_>>();
                    let task = json!({ "task": {
                        "id": "many-1",
                        "contextId": "many-c",
                        "status": { "state": "TASK_STATE_COMPLETED" },
                        "artifacts": artifacts
                    }});
                    return Reply::sse(sse(&[task], true, Some(&request)));
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let many_endpoint = A2aEndpoint::new(many.url("/card")).expect("endpoint");
    let many_connection = client
        .connect(&many_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut many_run = many_connection
        .run(
            A2aRunInput::new("many").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let many_events = collect_events(&mut many_run).await;
    let many_outcome = finished(&many_events);
    assert_eq!(many_outcome.status(), A2aStatus::Limited);
    assert!(many_outcome.truncated());
    assert_eq!(many_outcome.parts().len(), 128);
    assert_eq!(
        many_outcome.parts().first(),
        Some(&A2aResultPart::Text("item 0".to_owned()))
    );
    assert_eq!(
        many_outcome.parts().last(),
        Some(&A2aResultPart::Text("item 127".to_owned()))
    );

    let duplicate = Server::start(|base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        Arc::new(move |request| {
            let card = card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST"
                    && request.path == "/jsonrpc"
                    && rpc_method(&request) == "SendStreamingMessage"
                {
                    let task = json!({ "task": {
                        "id": "dup-1",
                        "contextId": "dup-c",
                        "status": {
                            "state": "TASK_STATE_COMPLETED",
                            "message": agent_message("same")
                        },
                        "history": [agent_message("same")],
                        "artifacts": [{
                            "artifactId": "dup-a",
                            "parts": [{ "text": "same" }]
                        }]
                    }});
                    return Reply::sse(sse(&[task], true, Some(&request)));
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let duplicate_endpoint = A2aEndpoint::new(duplicate.url("/card")).expect("endpoint");
    let duplicate_connection = client
        .connect(&duplicate_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut duplicate_run = duplicate_connection
        .run(
            A2aRunInput::new("duplicate").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let duplicate_events = collect_events(&mut duplicate_run).await;
    assert_eq!(
        finished(&duplicate_events).parts(),
        &[A2aResultPart::Text("same".to_owned())]
    );

    let bounded = Server::start(|base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        let long_text = format!("a{}", "😀".repeat(9000));
        let url = format!("https://files.example/{}", "u".repeat(500));
        Arc::new(move |request| {
            let card = card.clone();
            let long_text = long_text.clone();
            let url = url.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/jsonrpc" {
                    let task = json!({ "task": {
                        "id": "big-1",
                        "contextId": "big-c",
                        "status": { "state": "TASK_STATE_COMPLETED", "message": agent_message(&long_text) },
                        "history": [agent_message(&long_text)],
                        "artifacts": [
                            { "artifactId": "big-url", "parts": [{ "url": url, "filename": "big.txt" }] },
                            { "artifactId": "big-text", "parts": [{ "text": "x".repeat(20000) }] }
                        ]
                    }});
                    let body = sse(&[task], true, Some(&request));
                    return Reply::sse(body);
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let bounded_endpoint = A2aEndpoint::new(bounded.url("/card")).expect("endpoint");
    let bounded_connection = client
        .connect(&bounded_endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");
    let mut bounded_run = bounded_connection
        .run(
            A2aRunInput::new("bounded").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let bounded_events = collect_events(&mut bounded_run).await;
    let bounded_outcome = finished(&bounded_events);
    assert_eq!(bounded_outcome.status(), A2aStatus::Limited);
    assert!(bounded_outcome.truncated());
    assert_eq!(bounded_outcome.parts().len(), 1);
    assert!(
        bounded_outcome
            .parts()
            .iter()
            .all(|part| !matches!(part, A2aResultPart::RemoteUrl { .. }))
    );
    let bounded_text = text_of(bounded_outcome.parts());
    assert!(utf16_units(&bounded_text) <= 16000);
    assert!(bounded_text.ends_with('😀'));
    assert!(!bounded_text.contains('\u{fffd}'));
}

#[tokio::test]
async fn continues_same_task_after_input_and_rejects_mismatched_ids() {
    let hold = Arc::new(Notify::new());
    let hold_for_server = hold.clone();
    let server = Server::start(move |base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        let hold = hold_for_server.clone();
        Arc::new(move |request| {
            let card = card.clone();
            let hold = hold.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST"
                    && request.path == "/jsonrpc"
                    && rpc_method(&request) == "SendStreamingMessage"
                {
                    let text = message_text(&request).unwrap_or_default();
                    let task = match text.as_str() {
                        "start" => Some(task_value(
                            "task-1",
                            "ctx-1",
                            "TASK_STATE_INPUT_REQUIRED",
                            Some("need more"),
                        )),
                        "more" => Some(task_value(
                            "task-1",
                            "ctx-1",
                            "TASK_STATE_COMPLETED",
                            Some("finished"),
                        )),
                        "auth" => Some(task_value(
                            "task-2",
                            "ctx-2",
                            "TASK_STATE_AUTH_REQUIRED",
                            Some("sign in"),
                        )),
                        "mismatch-task" => Some(task_value(
                            "other-task",
                            "ctx-1",
                            "TASK_STATE_COMPLETED",
                            Some("wrong task"),
                        )),
                        "mismatch-context" => Some(task_value(
                            "task-1",
                            "other-ctx",
                            "TASK_STATE_COMPLETED",
                            Some("wrong context"),
                        )),
                        "ctx-only-1" => {
                            let first = sse(
                                &[json!({ "statusUpdate": {
                                    "taskId": "task-c1",
                                    "contextId": "ctx-c",
                                    "status": {
                                        "state": "TASK_STATE_WORKING",
                                        "message": agent_message("one")
                                    }
                                }})],
                                true,
                                Some(&request),
                            );
                            let rest = sse(
                                &[json!({ "statusUpdate": {
                                    "taskId": "task-c1",
                                    "contextId": "ctx-c",
                                    "status": {
                                        "state": "TASK_STATE_COMPLETED",
                                        "message": agent_message("one done")
                                    }
                                }})],
                                true,
                                Some(&request),
                            );
                            return Reply::held(first, hold.clone(), rest);
                        }
                        "ctx-only-2" => Some(task_value(
                            "task-c2",
                            "ctx-c",
                            "TASK_STATE_COMPLETED",
                            Some("two done"),
                        )),
                        _ => None,
                    };
                    if let Some(task) = task {
                        return Reply::sse(sse(&[json!({ "task": task })], true, Some(&request)));
                    }
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let client = A2aClient::new().expect("client");
    let endpoint = A2aEndpoint::new(server.url("/card")).expect("endpoint");
    let connection = client
        .connect(&endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");

    let mut start_run = connection
        .run(
            A2aRunInput::new("start").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let start_events = collect_events(&mut start_run).await;
    let start_outcome = finished(&start_events);
    assert_eq!(start_outcome.status(), A2aStatus::InputRequired);
    assert_eq!(
        start_outcome
            .continuation()
            .and_then(|value| value.task_id()),
        Some("task-1")
    );
    assert_eq!(
        start_outcome
            .continuation()
            .and_then(|value| value.context_id()),
        Some("ctx-1")
    );
    assert_eq!(text_of(start_outcome.parts()), "need more");
    let continuation = start_outcome.continuation().expect("continuation").clone();
    let start_send = server
        .requests()
        .into_iter()
        .find(|request| message_text(request).as_deref() == Some("start"))
        .expect("start send");
    let start_message_id = message_id(&start_send).expect("message id");

    let mut more_run = connection
        .run(
            A2aRunInput::new("more")
                .expect("input")
                .with_continuation(continuation),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let more_events = collect_events(&mut more_run).await;
    assert_eq!(finished(&more_events).status(), A2aStatus::Completed);
    let more_send = server
        .requests()
        .into_iter()
        .find(|request| message_text(request).as_deref() == Some("more"))
        .expect("more send");
    assert_eq!(message_task_id(&more_send).as_deref(), Some("task-1"));
    assert_eq!(message_context_id(&more_send).as_deref(), Some("ctx-1"));
    let more_message_id = message_id(&more_send).expect("message id");
    assert_ne!(start_message_id, more_message_id);

    let mut auth_run = connection
        .run(
            A2aRunInput::new("auth").expect("input"),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let auth_events = collect_events(&mut auth_run).await;
    let auth_outcome = finished(&auth_events);
    assert_eq!(auth_outcome.status(), A2aStatus::AuthRequired);
    assert_eq!(
        auth_outcome
            .continuation()
            .and_then(|value| value.task_id()),
        Some("task-2")
    );
    assert_eq!(
        auth_outcome
            .continuation()
            .and_then(|value| value.context_id()),
        Some("ctx-2")
    );
    let auth_send = server
        .requests()
        .into_iter()
        .find(|request| message_text(request).as_deref() == Some("auth"))
        .expect("auth send");
    assert_ne!(more_message_id, message_id(&auth_send).expect("message id"));

    for text in ["mismatch-task", "mismatch-context"] {
        let continuation =
            A2aContinuation::new(Some("task-1"), Some("ctx-1")).expect("continuation");
        let mut run = connection
            .run(
                A2aRunInput::new(text)
                    .expect("input")
                    .with_continuation(continuation),
                context(30, CancellationToken::new()),
            )
            .expect("run");
        let events = collect_events(&mut run).await;
        let outcome = finished(&events);
        assert_eq!(outcome.status(), A2aStatus::Failed);
        assert_eq!(
            outcome.error().map(|error| error.kind()),
            Some(ConnectorErrorCode::A2aIdentityMismatch)
        );
        assert_eq!(finished_count(&events), 1);
    }
    assert_eq!(query_count(&server), 0);

    let context_only = A2aContinuation::new(None, Some("ctx-c")).expect("continuation");
    let mut one = connection
        .run(
            A2aRunInput::new("ctx-only-1")
                .expect("input")
                .with_continuation(context_only.clone()),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    let one_send = wait_for_request(&server, |request| {
        message_text(request).as_deref() == Some("ctx-only-1")
    })
    .await;
    let mut two = connection
        .run(
            A2aRunInput::new("ctx-only-2")
                .expect("input")
                .with_continuation(context_only),
            context(30, CancellationToken::new()),
        )
        .expect("run");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        server.count(|request| message_text(request).as_deref() == Some("ctx-only-2")),
        0
    );
    hold.notify_one();
    let one_events = collect_events(&mut one).await;
    let two_events = collect_events(&mut two).await;
    assert_eq!(finished(&one_events).status(), A2aStatus::Completed);
    assert_eq!(finished(&two_events).status(), A2aStatus::Completed);
    let two_send = server
        .requests()
        .into_iter()
        .find(|request| message_text(request).as_deref() == Some("ctx-only-2"))
        .expect("second context send");
    assert_eq!(message_task_id(&one_send), None);
    assert_eq!(message_task_id(&two_send), None);
    assert_eq!(message_context_id(&one_send).as_deref(), Some("ctx-c"));
    assert_eq!(message_context_id(&two_send).as_deref(), Some("ctx-c"));
    assert_ne!(
        message_id(&one_send).expect("message id"),
        message_id(&two_send).expect("message id")
    );
}

#[tokio::test]
async fn checks_known_task_after_disconnect_without_resending() {
    let hold = Arc::new(Notify::new());
    let hold_for_server = hold.clone();
    let server = Server::start(move |base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        let hold = hold_for_server.clone();
        Arc::new(move |request| {
            let card = card.clone();
            let hold = hold.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/jsonrpc" {
                    match rpc_method(&request).as_str() {
                        "SendStreamingMessage" => {
                            let text = message_text(&request).unwrap_or_default();
                            if text == "no-id" {
                                return Reply::sse(String::new());
                            }
                            let task_id = format!("task-{text}");
                            let task =
                                task_value(&task_id, "ctx", "TASK_STATE_WORKING", Some("partial"));
                            return Reply::sse(sse(
                                &[json!({ "task": task })],
                                true,
                                Some(&request),
                            ));
                        }
                        "GetTask" => {
                            let id = rpc_param(&request, "id").unwrap_or_default();
                            match id.as_str() {
                                "task-completed" => {
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            "task-completed",
                                            "ctx",
                                            "TASK_STATE_COMPLETED",
                                            Some("recovered"),
                                        ),
                                    );
                                }
                                "task-failed" => {
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            "task-failed",
                                            "ctx",
                                            "TASK_STATE_FAILED",
                                            Some("boom"),
                                        ),
                                    );
                                }
                                "task-canceled" => {
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            "task-canceled",
                                            "ctx",
                                            "TASK_STATE_CANCELED",
                                            None,
                                        ),
                                    );
                                }
                                "task-busy" => {
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            "task-busy",
                                            "ctx",
                                            "TASK_STATE_WORKING",
                                            Some("busy"),
                                        ),
                                    );
                                }
                                "task-timeout" => {
                                    return Reply::held_empty(hold.clone());
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let client = A2aClient::new().expect("client");
    let endpoint = A2aEndpoint::new(server.url("/card")).expect("endpoint");
    let connection = client
        .connect(&endpoint, context(60, CancellationToken::new()))
        .await
        .expect("connection");

    for (text, status) in [
        ("completed", A2aStatus::Completed),
        ("failed", A2aStatus::Failed),
        ("canceled", A2aStatus::Cancelled),
        ("busy", A2aStatus::ResultUnknown),
        ("no-id", A2aStatus::ResultUnknown),
    ] {
        let mut run = connection
            .run(
                A2aRunInput::new(text).expect("input"),
                context(60, CancellationToken::new()),
            )
            .expect("run");
        let events = collect_events(&mut run).await;
        let outcome = finished(&events);
        assert_eq!(outcome.status(), status, "{text}");
        assert_eq!(finished_count(&events), 1, "{text}");
        assert_eq!(
            server.count(|request| message_text(request).as_deref() == Some(text)),
            1,
            "{text}"
        );
        match text {
            "completed" => assert_eq!(text_of(outcome.parts()), "recovered"),
            "failed" => assert_eq!(
                outcome.error().map(|error| error.kind()),
                Some(ConnectorErrorCode::A2aRemoteFailed)
            ),
            "canceled" => assert!(outcome.error().is_none()),
            "busy" | "no-id" => assert_eq!(
                outcome.error().map(|error| error.kind()),
                Some(ConnectorErrorCode::A2aResultUnknown)
            ),
            _ => {}
        }
    }

    let mut timeout_run = connection
        .run(
            A2aRunInput::new("timeout").expect("input"),
            context(60, CancellationToken::new()),
        )
        .expect("run");
    let observed = wait_for_request(&server, |request| {
        rpc_method(request) == "GetTask"
            && rpc_param(request, "id").as_deref() == Some("task-timeout")
    })
    .await;
    assert_eq!(rpc_param(&observed, "id").as_deref(), Some("task-timeout"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(16)).await;
    let timeout_events = collect_events(&mut timeout_run).await;
    tokio::time::resume();
    assert_eq!(finished(&timeout_events).status(), A2aStatus::ResultUnknown);
    assert_eq!(
        finished(&timeout_events).error().map(|error| error.kind()),
        Some(ConnectorErrorCode::A2aResultUnknown)
    );

    assert_eq!(user_send_count(&server), 6);
    assert_eq!(query_count(&server), 5);
    assert_eq!(
        server.count(|request| {
            rpc_method(request) == "GetTask"
                && rpc_param(request, "id").as_deref() == Some("task-timeout")
        }),
        1
    );
    assert!(
        server
            .requests()
            .iter()
            .all(|request| rpc_method(request) != "GetTask" || rpc_param(request, "id").is_some())
    );
}

#[tokio::test]
async fn requires_remote_confirmation_before_reporting_cancelled() {
    let late = Arc::new(Notify::new());
    let late_for_server = late.clone();
    let server = Server::start(move |base| {
        let card = simple_card(&format!("{base}/jsonrpc"), "JSONRPC", true);
        let late = late_for_server.clone();
        Arc::new(move |request| {
            let card = card.clone();
            let late = late.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/card" {
                    return Reply::raw_json(card);
                }
                if request.method == "POST" && request.path == "/jsonrpc" {
                    match rpc_method(&request).as_str() {
                        "SendStreamingMessage" => {
                            let text = message_text(&request).unwrap_or_default();
                            if text == "no-id" {
                                return Reply::held_empty(Arc::new(Notify::new()));
                            }
                            let task_id = format!("task-{text}");
                            let context_id = format!("ctx-{text}");
                            let first = sse(
                                &[json!({ "statusUpdate": {
                                    "taskId": task_id,
                                    "contextId": context_id,
                                    "status": {
                                        "state": "TASK_STATE_WORKING",
                                        "message": agent_message("started")
                                    }
                                }})],
                                true,
                                Some(&request),
                            );
                            let rest = sse(
                                &[json!({ "statusUpdate": {
                                    "taskId": task_id,
                                    "contextId": context_id,
                                    "status": {
                                        "state": "TASK_STATE_COMPLETED",
                                        "message": agent_message("late done")
                                    }
                                }})],
                                true,
                                Some(&request),
                            );
                            let hold = if text == "late" {
                                late.clone()
                            } else {
                                Arc::new(Notify::new())
                            };
                            return Reply::held(first, hold, rest);
                        }
                        "CancelTask" => {
                            let id = rpc_param(&request, "id").unwrap_or_default();
                            let context_id = format!("ctx-{}", id.trim_start_matches("task-"));
                            match id.as_str() {
                                "task-with-id" | "task-late" => {
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            &id,
                                            &context_id,
                                            "TASK_STATE_CANCELED",
                                            Some("cancelled"),
                                        ),
                                    );
                                }
                                "task-reject" => return Reply::rejected(),
                                "task-no-confirm" => {
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            &id,
                                            &context_id,
                                            "TASK_STATE_WORKING",
                                            Some("still working"),
                                        ),
                                    );
                                }
                                "task-fresh" => {
                                    tokio::time::sleep(Duration::from_millis(600)).await;
                                    return rpc_result(
                                        &request,
                                        task_value(
                                            &id,
                                            &context_id,
                                            "TASK_STATE_CANCELED",
                                            Some("cancelled"),
                                        ),
                                    );
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let client = A2aClient::new().expect("client");
    let endpoint = A2aEndpoint::new(server.url("/card")).expect("endpoint");
    let connection = client
        .connect(&endpoint, context(30, CancellationToken::new()))
        .await
        .expect("connection");

    let before = CancellationToken::new();
    before.cancel();
    let mut before_run = connection
        .run(
            A2aRunInput::new("before").expect("input"),
            context(30, before),
        )
        .expect("run");
    let before_events = collect_events(&mut before_run).await;
    assert_eq!(finished(&before_events).status(), A2aStatus::Cancelled);
    assert_eq!(finished_count(&before_events), 1);
    assert_eq!(user_send_count(&server), 0);

    let cancel = CancellationToken::new();
    let mut with_id = connection
        .run(
            A2aRunInput::new("with-id").expect("input"),
            context(30, cancel.clone()),
        )
        .expect("run");
    let identified = with_id.next().await.expect("identified");
    assert!(matches!(identified, A2aEvent::Identified(_)));
    cancel.cancel();
    let with_id_events = collect_events(&mut with_id).await;
    assert_eq!(finished(&with_id_events).status(), A2aStatus::Cancelled);
    assert_eq!(finished_count(&with_id_events), 1);
    assert!(with_id.next().await.is_none());
    assert_eq!(cancel_count(&server), 1);

    let cancel = CancellationToken::new();
    let mut no_id = connection
        .run(
            A2aRunInput::new("no-id").expect("input"),
            context(30, cancel.clone()),
        )
        .expect("run");
    wait_for_request(&server, |request| {
        message_text(request).as_deref() == Some("no-id")
    })
    .await;
    cancel.cancel();
    let no_id_events = collect_events(&mut no_id).await;
    assert_eq!(finished(&no_id_events).status(), A2aStatus::ResultUnknown);
    assert_eq!(finished_count(&no_id_events), 1);
    assert_eq!(cancel_count(&server), 1);

    let cancel = CancellationToken::new();
    let mut rejected = connection
        .run(
            A2aRunInput::new("reject").expect("input"),
            context(30, cancel.clone()),
        )
        .expect("run");
    let identified = rejected.next().await.expect("identified");
    assert!(matches!(identified, A2aEvent::Identified(_)));
    cancel.cancel();
    let rejected_events = collect_events(&mut rejected).await;
    assert_eq!(
        finished(&rejected_events).status(),
        A2aStatus::ResultUnknown
    );
    assert_eq!(finished_count(&rejected_events), 1);
    assert_eq!(cancel_count(&server), 2);

    let cancel = CancellationToken::new();
    let mut unconfirmed = connection
        .run(
            A2aRunInput::new("no-confirm").expect("input"),
            context(30, cancel.clone()),
        )
        .expect("run");
    let identified = unconfirmed.next().await.expect("identified");
    assert!(matches!(identified, A2aEvent::Identified(_)));
    cancel.cancel();
    let unconfirmed_events = collect_events(&mut unconfirmed).await;
    assert_eq!(
        finished(&unconfirmed_events).status(),
        A2aStatus::ResultUnknown
    );
    assert_eq!(finished_count(&unconfirmed_events), 1);
    assert_eq!(cancel_count(&server), 3);

    let cancel = CancellationToken::new();
    let mut fresh = connection
        .run(
            A2aRunInput::new("fresh").expect("input"),
            RequestContext::new(Instant::now() + Duration::from_millis(300), cancel.clone()),
        )
        .expect("run");
    let identified = fresh.next().await.expect("identified");
    assert!(matches!(identified, A2aEvent::Identified(_)));
    cancel.cancel();
    let fresh_events = collect_events(&mut fresh).await;
    assert_eq!(finished(&fresh_events).status(), A2aStatus::Cancelled);
    assert_eq!(finished_count(&fresh_events), 1);
    assert_eq!(cancel_count(&server), 4);

    let cancel = CancellationToken::new();
    let mut late_run = connection
        .run(
            A2aRunInput::new("late").expect("input"),
            context(30, cancel.clone()),
        )
        .expect("run");
    let identified = late_run.next().await.expect("identified");
    assert!(matches!(identified, A2aEvent::Identified(_)));
    cancel.cancel();
    let late_events = collect_events(&mut late_run).await;
    assert_eq!(finished(&late_events).status(), A2aStatus::Cancelled);
    assert_eq!(finished_count(&late_events), 1);
    late.notify_one();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(late_run.next().await.is_none());
    assert_eq!(cancel_count(&server), 5);
    assert_eq!(user_send_count(&server), 6);
}

const OVERSIZED_BYTES: usize = 8 * 1024 * 1024 + 1024;

fn oversized_json_body(request: &RecordedRequest) -> Reply {
    let text = "x".repeat(OVERSIZED_BYTES);
    let task = task_value("task-large", "ctx-large", "TASK_STATE_WORKING", Some(&text));
    let body = json!({
        "jsonrpc": "2.0",
        "id": rpc_id(request),
        "result": { "task": task }
    })
    .to_string();
    Reply::Fixed {
        status: 200,
        content_type: "application/json".to_owned(),
        body: gzip_deflate(body.as_bytes()),
        headers: vec![("content-encoding".to_owned(), "gzip".to_owned())],
    }
}

fn oversized_event() -> Value {
    let text = "x".repeat(OVERSIZED_BYTES);
    json!({
        "task": task_value("task-event", "ctx-event", "TASK_STATE_WORKING", Some(&text))
    })
}

struct BitWriter {
    bytes: Vec<u8>,
    bit: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bit: 0,
        }
    }

    fn push(&mut self, value: bool) {
        if self.bit == 0 {
            self.bytes.push(0);
        }
        if value && let Some(last) = self.bytes.last_mut() {
            *last |= 1 << self.bit;
        }
        self.bit = (self.bit + 1) % 8;
    }

    fn put(&mut self, value: u32, count: u32) {
        for index in 0..count {
            self.push((value >> index) & 1 == 1);
        }
    }

    fn code(&mut self, value: u16, count: u32) {
        for index in (0..count).rev() {
            self.push((value >> index) & 1 == 1);
        }
    }
}

fn literal_code(value: u8) -> (u16, u32) {
    match value {
        0..=143 => (0x30 + u16::from(value), 8),
        _ => (0x190 + u16::from(value) - 144, 9),
    }
}

fn length_code(length: usize) -> (u16, u32, u32) {
    let (symbol, extra, bits) = match length {
        3..=10 => (257 + (length - 3) as u16, 0, 0),
        11..=18 => (
            265 + ((length - 11) / 2) as u16,
            ((length - 11) % 2) as u32,
            1,
        ),
        19..=34 => (
            269 + ((length - 19) / 4) as u16,
            ((length - 19) % 4) as u32,
            2,
        ),
        35..=66 => (
            273 + ((length - 35) / 8) as u16,
            ((length - 35) % 8) as u32,
            3,
        ),
        67..=130 => (
            277 + ((length - 67) / 16) as u16,
            ((length - 67) % 16) as u32,
            4,
        ),
        131..=257 => (
            281 + ((length - 131) / 32) as u16,
            ((length - 131) % 32) as u32,
            5,
        ),
        _ => (285, 0, 0),
    };
    let code = if symbol < 280 {
        symbol - 256
    } else {
        0xC0 + (symbol - 280)
    };
    (code, extra, bits)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let mut value = index as u32;
        for _ in 0..8 {
            value = if value & 1 == 1 {
                (value >> 1) ^ 0xedb8_8320
            } else {
                value >> 1
            };
        }
        *slot = value;
    }
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        let index = usize::try_from((crc ^ u32::from(*byte)) & 0xff).unwrap_or(0);
        crc = (crc >> 8) ^ table[index];
    }
    !crc
}

fn gzip_deflate(input: &[u8]) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.put(1, 1);
    writer.put(1, 2);
    let mut index = 0;
    while index < input.len() {
        let byte = input[index];
        let mut run = 1;
        while index + run < input.len() && input[index + run] == byte && run < 258 {
            run += 1;
        }
        if run >= 4 {
            let (code, count) = literal_code(byte);
            writer.code(code, count);
            let mut remaining = run - 1;
            while remaining >= 3 {
                let length = remaining.min(258);
                let (code, extra, count) = length_code(length);
                writer.code(code, if code < 0xC0 { 7 } else { 8 });
                writer.put(extra, count);
                writer.put(0, 5);
                remaining -= length;
            }
            for _ in 0..remaining {
                let (code, count) = literal_code(byte);
                writer.code(code, count);
            }
            index += run;
        } else {
            let (code, count) = literal_code(byte);
            writer.code(code, count);
            index += 1;
        }
    }
    writer.code(0, 7);
    let mut gzip = vec![0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff];
    gzip.extend_from_slice(&writer.bytes);
    gzip.extend_from_slice(&crc32(input).to_le_bytes());
    let size = u32::try_from(input.len()).unwrap_or(u32::MAX);
    gzip.extend_from_slice(&size.to_le_bytes());
    gzip
}

fn user_send_requests(server: &Server) -> usize {
    server.count(|request| {
        matches!(
            rpc_method(request).as_str(),
            "SendMessage" | "SendStreamingMessage"
        )
    })
}

#[tokio::test]
async fn rejects_oversized_response_and_event() {
    let server = Server::start(|base| {
        let interface = format!("{base}/jsonrpc");
        let streaming_card = simple_card(&interface, "JSONRPC", true);
        let single_card = simple_card(&interface, "JSONRPC", false);
        Arc::new(move |request| {
            let streaming_card = streaming_card.clone();
            let single_card = single_card.clone();
            Box::pin(async move {
                if request.method == "GET" && request.path == "/stream-card" {
                    return Reply::raw_json(streaming_card);
                }
                if request.method == "GET" && request.path == "/single-card" {
                    return Reply::raw_json(single_card);
                }
                if request.method == "POST" && request.path == "/jsonrpc" {
                    match rpc_method(&request).as_str() {
                        "SendMessage" => {
                            let text = message_text(&request).unwrap_or_default();
                            if matches!(text.as_str(), "once-large" | "once-known-large") {
                                return oversized_json_body(&request);
                            }
                        }
                        "SendStreamingMessage" => {
                            let text = message_text(&request).unwrap_or_default();
                            match text.as_str() {
                                "event-large" => {
                                    return Reply::sse(sse(
                                        &[oversized_event()],
                                        true,
                                        Some(&request),
                                    ));
                                }
                                "event-known-large" => {
                                    let first = json!({ "task": task_value(
                                        "task-event",
                                        "ctx-event",
                                        "TASK_STATE_WORKING",
                                        Some("partial"),
                                    ) });
                                    let mut body = sse(&[first], true, Some(&request));
                                    body.push_str(&sse(&[oversized_event()], true, Some(&request)));
                                    return Reply::sse(body);
                                }
                                "event-bomb" => {
                                    let event = json!({ "task": task_value(
                                        "task-bomb",
                                        "ctx-bomb",
                                        "TASK_STATE_WORKING",
                                        Some(&"y".repeat(OVERSIZED_BYTES)),
                                    ) });
                                    let body = sse(&[event], true, Some(&request));
                                    return Reply::Fixed {
                                        status: 200,
                                        content_type: "text/event-stream".to_owned(),
                                        body: gzip_deflate(body.as_bytes()),
                                        headers: vec![(
                                            "content-encoding".to_owned(),
                                            "gzip".to_owned(),
                                        )],
                                    };
                                }
                                _ => {}
                            }
                        }
                        "GetTask" => {
                            let id = rpc_param(&request, "id").unwrap_or_default();
                            let context_id = match id.as_str() {
                                "task-event" => "ctx-event",
                                "task-bomb" => "ctx-bomb",
                                _ => "ctx",
                            };
                            if matches!(id.as_str(), "task-known" | "task-event") {
                                return rpc_result(
                                    &request,
                                    task_value(
                                        &id,
                                        context_id,
                                        "TASK_STATE_COMPLETED",
                                        Some("recovered"),
                                    ),
                                );
                            }
                            return rpc_result(
                                &request,
                                task_value(&id, context_id, "TASK_STATE_WORKING", Some("busy")),
                            );
                        }
                        _ => {}
                    }
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let client = A2aClient::new().expect("client");
    let single = client
        .connect(
            &A2aEndpoint::new(server.url("/single-card")).expect("endpoint"),
            context(60, CancellationToken::new()),
        )
        .await
        .expect("connection");
    let streaming = client
        .connect(
            &A2aEndpoint::new(server.url("/stream-card")).expect("endpoint"),
            context(60, CancellationToken::new()),
        )
        .await
        .expect("connection");

    let mut unknown = single
        .run(
            A2aRunInput::new("once-large").expect("input"),
            context(60, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut unknown).await;
    assert_eq!(finished(&events).status(), A2aStatus::ResultUnknown);
    assert_eq!(
        finished(&events).error().map(|error| error.kind()),
        Some(ConnectorErrorCode::TooLarge)
    );
    assert_eq!(query_count(&server), 0);

    let continuation = A2aContinuation::new(Some("task-known"), None).expect("continuation");
    let mut known = single
        .run(
            A2aRunInput::new("once-known-large")
                .expect("input")
                .with_continuation(continuation.clone()),
            context(60, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut known).await;
    assert_eq!(finished(&events).status(), A2aStatus::Completed);
    assert_eq!(finished(&events).error().map(|error| error.kind()), None);
    assert_eq!(text_of(finished(&events).parts()), "recovered");
    assert_eq!(query_count(&server), 1);

    let mut event_unknown = streaming
        .run(
            A2aRunInput::new("event-large").expect("input"),
            context(60, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut event_unknown).await;
    assert_eq!(finished(&events).status(), A2aStatus::ResultUnknown);
    assert_eq!(
        finished(&events).error().map(|error| error.kind()),
        Some(ConnectorErrorCode::TooLarge)
    );
    assert_eq!(query_count(&server), 1);

    let mut event_known = streaming
        .run(
            A2aRunInput::new("event-known-large").expect("input"),
            context(60, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut event_known).await;
    assert_eq!(finished(&events).status(), A2aStatus::Completed);
    assert_eq!(finished(&events).error().map(|error| error.kind()), None);
    assert_eq!(query_count(&server), 2);

    let bomb_continuation = A2aContinuation::new(Some("task-bomb"), None).expect("continuation");
    let mut bomb = streaming
        .run(
            A2aRunInput::new("event-bomb")
                .expect("input")
                .with_continuation(bomb_continuation),
            context(60, CancellationToken::new()),
        )
        .expect("run");
    let events = collect_events(&mut bomb).await;
    assert_eq!(finished(&events).status(), A2aStatus::ResultUnknown);
    assert_eq!(
        finished(&events).error().map(|error| error.kind()),
        Some(ConnectorErrorCode::TooLarge)
    );
    assert_eq!(query_count(&server), 3);

    assert_eq!(user_send_requests(&server), 5);
    for text in [
        "once-large",
        "once-known-large",
        "event-large",
        "event-known-large",
        "event-bomb",
    ] {
        assert_eq!(
            server.count(|request| message_text(request).as_deref() == Some(text)),
            1,
            "{text}"
        );
    }
    assert_eq!(
        server.count(|request| {
            rpc_method(request) == "GetTask"
                && rpc_param(request, "id").as_deref() == Some("task-bomb")
        }),
        1
    );
}

fn normalized_rpc_body(request: &RecordedRequest) -> Value {
    let mut value = request_value(request);
    if value.get("jsonrpc").is_some()
        && let Some(object) = value.as_object_mut()
    {
        object.remove("id");
    }
    value
}

fn last_request(server: &Server) -> RecordedRequest {
    server.requests().pop().expect("recorded request")
}

fn compare_requests(expected: &RecordedRequest, actual: &RecordedRequest) {
    assert_eq!(actual.method, expected.method);
    assert_eq!(actual.path, expected.path);
    assert_eq!(normalized_rpc_body(actual), normalized_rpc_body(expected));
    assert_eq!(
        actual.headers.get("a2a-version"),
        expected.headers.get("a2a-version")
    );
}

#[tokio::test]
async fn wire_format_matches_sdk_transports() {
    let server = Server::start(|_base| {
        Arc::new(move |request| {
            Box::pin(async move {
                if request.method == "POST" && request.path == "/jsonrpc" {
                    match rpc_method(&request).as_str() {
                        "SendMessage" => {
                            let task =
                                task_value("task-wire", "ctx-wire", "TASK_STATE_COMPLETED", None);
                            return rpc_result(&request, json!({ "task": task }));
                        }
                        "GetTask" | "CancelTask" => {
                            let id = rpc_param(&request, "id").unwrap_or_default();
                            let state = if rpc_method(&request) == "CancelTask" {
                                "TASK_STATE_CANCELED"
                            } else {
                                "TASK_STATE_COMPLETED"
                            };
                            return rpc_result(&request, task_value(&id, "ctx-wire", state, None));
                        }
                        _ => {}
                    }
                }
                if request.method == "POST" && request.path.ends_with("/message:send") {
                    return Reply::json(json!({
                        "task": task_value("task-wire", "ctx-wire", "TASK_STATE_COMPLETED", None)
                    }));
                }
                if request.method == "GET" && request.path.contains("/tasks/") {
                    return Reply::json(task_value(
                        "task/one two?three",
                        "ctx-wire",
                        "TASK_STATE_COMPLETED",
                        None,
                    ));
                }
                if request.method == "POST" && request.path.ends_with(":cancel") {
                    return Reply::json(task_value(
                        "task/one two?three",
                        "ctx-wire",
                        "TASK_STATE_CANCELED",
                        None,
                    ));
                }
                Reply::status(404)
            })
        })
    })
    .await;
    let http = reqwest::Client::builder().build().expect("http client");
    let mut message = Message::new(Role::User, vec![Part::text("wire")]);
    message.message_id = "message-wire".to_owned();
    let send = SendMessageRequest {
        message,
        configuration: None,
        metadata: None,
        tenant: Some("team/a b".to_owned()),
    };
    let get = GetTaskRequest {
        id: "task/one two?three".to_owned(),
        history_length: Some(4),
        tenant: Some("team/a b".to_owned()),
    };
    let cancel = CancelTaskRequest {
        id: "task/one two?three".to_owned(),
        metadata: None,
        tenant: Some("team/a b".to_owned()),
    };
    let mut params = ServiceParams::new();
    params.insert("A2A-Version".to_owned(), vec!["1.0".to_owned()]);

    let sdk_rpc = JsonRpcTransport::new(http.clone(), server.url("/jsonrpc"));
    let sdk_rest = RestTransport::new(http.clone(), server.url("/rest"));
    let ours_rpc = BoundedA2aTransport::json_rpc(http.clone(), server.url("/jsonrpc"));
    let ours_rest = BoundedA2aTransport::rest(http.clone(), server.url("/rest"));

    for (sdk, ours) in [
        (&sdk_rpc as &dyn Transport, &ours_rpc as &dyn Transport),
        (&sdk_rest as &dyn Transport, &ours_rest as &dyn Transport),
    ] {
        sdk.send_message(&params, &send).await.expect("sdk send");
        let expected = last_request(&server);
        ours.send_message(&params, &send)
            .await
            .expect("bounded send");
        let actual = last_request(&server);
        compare_requests(&expected, &actual);

        sdk.get_task(&params, &get).await.expect("sdk get");
        let expected = last_request(&server);
        ours.get_task(&params, &get).await.expect("bounded get");
        let actual = last_request(&server);
        compare_requests(&expected, &actual);

        sdk.cancel_task(&params, &cancel).await.expect("sdk cancel");
        let expected = last_request(&server);
        ours.cancel_task(&params, &cancel)
            .await
            .expect("bounded cancel");
        let actual = last_request(&server);
        compare_requests(&expected, &actual);
    }
}
