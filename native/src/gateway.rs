//! HTTP sign-in and the JSON-RPC socket of a Hermes gateway.
//!
//! Mirrors `shared/hermes.ts` (sign-in, tickets) and `shared/gateway-socket.ts`
//! (framing, heartbeat) so both clients speak the same contract.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use reqwest::{Method, StatusCode, header::SET_COOKIE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use url::Url;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Credentials {
    pub url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

/// Never let a derived Debug print the secrets.
impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("url", &self.url).finish_non_exhaustive()
    }
}

/// The socket died before the answer came; the call may still have run.
pub const LOST: &str = "The chat connection closed.";
const UNCONNECTED: &str = "Not connected to Hermes.";

#[derive(Debug)]
pub enum SocketEvent {
    Event { kind: String, session: String, generation: Option<i64>, payload: Value },
    Request { id: Value, method: String, params: Value },
    Closed(String),
}

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

pub struct Conn {
    http: reqwest::Client,
    base: Url,
    creds: Credentials,
    provider: String,
    cookie: RwLock<String>,
    pending: Pending,
    out: mpsc::UnboundedSender<Message>,
    next: AtomicU64,
}

pub fn parse_base(raw: &str) -> Result<Url, String> {
    let mut url = Url::parse(raw.trim())
        .map_err(|_| "Enter a full gateway URL, such as http://127.0.0.1:9119".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("The gateway URL needs to start with http:// or https://".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Put the credentials in their fields, not inside the URL.".into());
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

fn join(base: &Url, path: &str) -> String {
    format!("{}{}", base.as_str().trim_end_matches('/'), path)
}

fn socket_url(base: &Url, query: &[(&str, &str)]) -> Result<Url, String> {
    let mut url = Url::parse(&join(base, "/api/ws")).map_err(|e| e.to_string())?;
    let scheme = if base.scheme() == "https" { "wss" } else { "ws" };
    url.set_scheme(scheme).map_err(|_| "Invalid gateway URL.".to_string())?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url)
}

/// Transport errors can quote the dialled URL, whose query may hold the token.
fn network_error(error: reqwest::Error) -> String {
    let error = error.without_url();
    if error.is_timeout() {
        "The gateway did not answer in time.".into()
    } else if error.is_connect() {
        "Could not reach the gateway.".into()
    } else {
        error.to_string()
    }
}

pub fn cookie_header<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let mut pairs: Vec<&str> = Vec::new();
    for value in values {
        let pair = value.split(';').next().unwrap_or("").trim();
        if pair.contains('=') && !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }
    pairs.join("; ")
}

async fn password_login(
    http: &reqwest::Client,
    base: &Url,
    provider: &str,
    creds: &Credentials,
) -> Result<String, String> {
    let response = http
        .post(join(base, "/auth/password-login"))
        .json(&json!({ "provider": provider, "username": creds.username, "password": creds.password }))
        .send()
        .await
        .map_err(network_error)?;
    match response.status().as_u16() {
        200..=299 => {}
        401 => return Err("Hermes refused that username or password.".into()),
        404 => return Err("This gateway does not offer password login.".into()),
        429 => return Err("Too many login attempts. Try again shortly.".into()),
        status => return Err(format!("Hermes rejected the login ({status}).")),
    }
    let cookie = cookie_header(response.headers().get_all(SET_COOKIE).iter().filter_map(|v| v.to_str().ok()));
    if cookie.is_empty() {
        return Err("Hermes signed you in but sent back no session cookie.".into());
    }
    Ok(cookie)
}

/// Builds a `reqwest::ClientBuilder` that works on Android without requiring
/// `rustls-platform-verifier` Java initialization (uses bundled WebPKI roots).
pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    #[cfg(not(target_os = "android"))]
    {
        reqwest::Client::builder()
    }
    #[cfg(target_os = "android")]
    {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut tls = rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        reqwest::Client::builder().use_preconfigured_tls(tls)
    }
}

/// A picture for a link preview. Never carries anything of the gateway's.
pub async fn picture(url: &str) -> Result<Vec<u8>, String> {
    const LIMIT: usize = 2_000_000;
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| client_builder().build().expect("http client"));
    let response = client.get(url).timeout(Duration::from_secs(10)).send().await.map_err(network_error)?;
    let response = response.error_for_status().map_err(network_error)?;
    if response.content_length().is_some_and(|size| size > LIMIT as u64) {
        return Err("That picture is too large.".into());
    }
    let bytes = response.bytes().await.map_err(network_error)?;
    if bytes.len() > LIMIT { Err("That picture is too large.".into()) } else { Ok(bytes.to_vec()) }
}

/// The start of a web page, for its title. Never carries anything of the gateway's.
pub async fn page(url: &str) -> Result<String, String> {
    use futures_util::StreamExt;
    const LIMIT: usize = 400_000;
    let client = client_builder()
        .user_agent("Mozilla/5.0 (compatible; IcyteruNative)")
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(network_error)?;
    let response = client.get(url).send().await.map_err(network_error)?;
    let response = response.error_for_status().map_err(network_error)?;
    let (mut stream, mut bytes) = (response.bytes_stream(), Vec::new());
    while let Some(part) = stream.next().await {
        bytes.extend_from_slice(&part.map_err(network_error)?);
        if bytes.len() > LIMIT {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The query stays out: it can hold names and paths.
fn note_answer(method: &Method, path: &str, status: StatusCode, detail: &str) {
    let route = path.split('?').next().unwrap_or("");
    crate::report::note("request", &format!("{method} {route}: {} {detail}", status.as_u16()));
}

impl Conn {
    /// Sign in, dial the socket, and wait briefly for `gateway.ready`.
    pub async fn connect(
        mut creds: Credentials,
        events: mpsc::UnboundedSender<SocketEvent>,
    ) -> Result<(Arc<Self>, String), String> {
        creds.token = creds.token.trim().to_string();
        creds.username = creds.username.trim().to_string();
        let base = parse_base(&creds.url)?;
        let http = client_builder()
            .user_agent(concat!("IcyteruNative/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(network_error)?;

        let response = http.get(join(&base, "/api/status")).send().await.map_err(network_error)?;
        if !response.status().is_success() {
            return Err(format!("The gateway status check returned {}.", response.status().as_u16()));
        }
        let status: Value =
            response.json().await.map_err(|_| "That address is not a Hermes gateway.".to_string())?;
        let version = status["version"].as_str().unwrap_or("").to_string();
        let providers: Vec<&str> = status["auth_providers"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let provider = if !providers.contains(&"basic") && providers.contains(&"password") {
            "password"
        } else {
            "basic"
        };

        let has_password = !creds.username.is_empty() && !creds.password.is_empty();
        let mut cookie = String::new();
        if has_password {
            cookie = password_login(&http, &base, provider, &creds).await?;
        } else if status["auth_required"] == true && creds.token.is_empty() {
            return Err("This gateway needs a username and password, or a session token.".into());
        }

        let (out, out_rx) = mpsc::unbounded_channel();
        let conn = Arc::new(Self {
            http,
            base,
            creds,
            provider: provider.into(),
            cookie: RwLock::new(cookie),
            pending: Default::default(),
            out,
            next: AtomicU64::new(1),
        });
        let socket = conn.dial().await?;
        let (ready_tx, ready_rx) = oneshot::channel();
        tokio::spawn(pump(socket, out_rx, conn.pending.clone(), events, ready_tx));
        let _ = tokio::time::timeout(Duration::from_millis(800), ready_rx).await;
        tokio::spawn(heartbeat(Arc::downgrade(&conn)));
        Ok((conn, version))
    }

    async fn dial(&self) -> Result<Socket, String> {
        let mut attempts: Vec<(Url, Option<String>)> = Vec::new();
        if let Some(ticket) = self.mint_ticket().await {
            attempts.push((
                socket_url(&self.base, &[("native_dial", "browser")])?,
                Some(format!("hermes-gateway-v1, hermes-gateway-ticket.{ticket}")),
            ));
        }
        if !self.creds.token.is_empty() {
            attempts.push((socket_url(&self.base, &[("token", &self.creds.token)])?, None));
        }
        attempts.push((socket_url(&self.base, &[])?, None));

        let mut last = String::new();
        for (url, protocol) in attempts {
            let mut request = url.as_str().into_client_request().map_err(|_| "Invalid gateway URL.")?;
            if let Some(protocol) = protocol {
                let value = protocol.parse().map_err(|_| "Invalid socket ticket.".to_string())?;
                request.headers_mut().insert("Sec-WebSocket-Protocol", value);
            }
            let dial = tokio_tungstenite::connect_async(request);
            match tokio::time::timeout(Duration::from_secs(10), dial).await {
                Ok(Ok((socket, _))) => return Ok(socket),
                Ok(Err(tokio_tungstenite::tungstenite::Error::Http(response))) => {
                    last = format!("HTTP {}", response.status().as_u16());
                }
                Ok(Err(_)) => last = "the connection was refused".into(),
                Err(_) => last = "the handshake timed out".into(),
            }
        }
        Err(format!("Reached the gateway, but its chat connection failed: {last}."))
    }

    async fn mint_ticket(&self) -> Option<String> {
        if self.cookie.read().unwrap().is_empty() && self.creds.token.is_empty() {
            return None;
        }
        for path in ["/api/auth/ws-ticket", "/api/webapp/socket-ticket?socket=gateway"] {
            let Ok(response) = self.request(Method::POST, path).send().await else { continue };
            if !response.status().is_success() {
                continue;
            }
            if let Ok(body) = response.json::<Value>().await
                && let Some(ticket) = body["ticket"].as_str().filter(|t| !t.is_empty())
            {
                return Some(ticket.to_string());
            }
        }
        None
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let mut request = self.http.request(method, join(&self.base, path));
        if !self.creds.token.is_empty() {
            request = request.header("X-Hermes-Session-Token", &self.creds.token);
        }
        let cookie = self.cookie.read().unwrap().clone();
        if !cookie.is_empty() {
            request = request.header("Cookie", cookie);
        }
        request
    }

    async fn get(&self, path: &str) -> Result<reqwest::Response, String> {
        let mut response = self.request(Method::GET, path).send().await.map_err(network_error)?;
        if response.status() == StatusCode::UNAUTHORIZED && !self.creds.password.is_empty() {
            let cookie = password_login(&self.http, &self.base, &self.provider, &self.creds).await?;
            *self.cookie.write().unwrap() = cookie;
            response = self.request(Method::GET, path).send().await.map_err(network_error)?;
        }
        if !response.status().is_success() {
            // Looking whether something exists is no failure.
            if response.status() != StatusCode::NOT_FOUND {
                note_answer(&Method::GET, path, response.status(), "");
            }
            let status = response.status().as_u16();
            let answer: Value = response.json().await.unwrap_or(Value::Null);
            // Without a route the server only says "Not Found", which tells nothing.
            let detail =
                answer["detail"].as_str().filter(|detail| !detail.is_empty() && *detail != "Not Found");
            return Err(detail.map_or_else(|| format!("Hermes returned {status}."), str::to_string));
        }
        Ok(response)
    }

    pub async fn get_json(&self, path: &str) -> Result<Value, String> {
        let response = self.get(path).await?;
        response.json().await.map_err(|_| "Hermes sent an unreadable answer.".to_string())
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.send_json(Method::POST, path, body).await
    }

    pub async fn put_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.send_json(Method::PUT, path, body).await
    }

    pub async fn patch_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.send_json(Method::PATCH, path, body).await
    }

    pub async fn delete_json(&self, path: &str) -> Result<Value, String> {
        self.send_json(Method::DELETE, path, &Value::Null).await
    }

    async fn send_json(&self, method: Method, path: &str, body: &Value) -> Result<Value, String> {
        let send = || self.request(method.clone(), path).json(body).send();
        let mut response = send().await.map_err(network_error)?;
        if response.status() == StatusCode::UNAUTHORIZED && !self.creds.password.is_empty() {
            let cookie = password_login(&self.http, &self.base, &self.provider, &self.creds).await?;
            *self.cookie.write().unwrap() = cookie;
            response = send().await.map_err(network_error)?;
        }
        let status = response.status();
        let answer: Value = response.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(answer);
        }
        note_answer(&method, path, status, &answer["detail"].to_string());
        Err(match &answer["detail"] {
            Value::String(detail) => detail.clone(),
            Value::Null => format!("Hermes returned {}.", status.as_u16()),
            detail => detail.to_string(),
        })
    }

    /// A file on the Hermes host, through the same route as the main app.
    pub async fn media(&self, path: &str) -> Result<Vec<u8>, String> {
        let path: String = url::form_urlencoded::byte_serialize(path.as_bytes()).collect();
        let response = self.get(&format!("/api/plugins/icyteru-push/media?path={path}")).await?;
        response.bytes().await.map(|bytes| bytes.to_vec()).map_err(network_error)
    }

    pub async fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        self.rpc_within(method, params, Duration::from_secs(120)).await
    }

    pub async fn rpc_within(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        let result = self.call(method, params, limit).await;
        // A lost connection is noted once, not for everything that waited on it.
        if let Err(error) = &result
            && error != LOST
            && error != UNCONNECTED
        {
            crate::report::note("request", &format!("{method}: {error}"));
        }
        result
    }

    async fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        let id = format!("n{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), tx);
        let frame = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.out.send(Message::Text(frame.to_string().into())).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err(UNCONNECTED.into());
        }
        match tokio::time::timeout(limit, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(LOST.into()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(format!("{method} timed out."))
            }
        }
    }

    pub fn respond(&self, id: Value, result: Value) {
        let frame = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        let _ = self.out.send(Message::Text(frame.to_string().into()));
    }

    pub fn respond_error(&self, id: Value, message: &str) {
        let frame = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": message } });
        let _ = self.out.send(Message::Text(frame.to_string().into()));
    }

    pub fn close(&self) {
        let _ = self.out.send(Message::Close(None));
    }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn heartbeat(conn: std::sync::Weak<Conn>) {
    let mut missed = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(12)).await;
        let Some(conn) = conn.upgrade() else { return };
        if conn.out.is_closed() {
            return;
        }
        match conn.rpc_within("gateway.ping", json!({}), Duration::from_secs(6)).await {
            Err(error) if error.ends_with("timed out.") => missed += 1,
            _ => missed = 0,
        }
        if missed >= 2 {
            conn.close();
            return;
        }
    }
}

async fn pump(
    socket: Socket,
    mut out: mpsc::UnboundedReceiver<Message>,
    pending: Pending,
    events: mpsc::UnboundedSender<SocketEvent>,
    ready: oneshot::Sender<()>,
) {
    let (mut writer, mut reader) = socket.split();
    let mut ready = Some(ready);
    let reason = loop {
        tokio::select! {
            command = out.recv() => match command {
                Some(message) => {
                    let closing = matches!(message, Message::Close(_));
                    if writer.send(message).await.is_err() {
                        break "The chat connection dropped.".to_string();
                    }
                    if closing {
                        break "Disconnected.".to_string();
                    }
                }
                None => break "Disconnected.".to_string(),
            },
            message = reader.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    for line in text.lines() {
                        dispatch(line, &pending, &events, &mut ready);
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    let code = frame.as_ref().map(|f| u16::from(f.code)).unwrap_or(1000);
                    break match code {
                        1008 | 4401 => "Hermes refused the session.".to_string(),
                        4403 => "Hermes refused the chat connection.".to_string(),
                        _ => "The gateway closed the connection.".to_string(),
                    };
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break "The chat connection dropped.".to_string(),
            }
        }
    };
    // Dropping the senders fails every waiter; nothing may hang on a dead socket.
    pending.lock().unwrap().clear();
    let _ = events.send(SocketEvent::Closed(reason));
}

fn dispatch(
    line: &str,
    pending: &Pending,
    events: &mpsc::UnboundedSender<SocketEvent>,
    ready: &mut Option<oneshot::Sender<()>>,
) {
    let Ok(mut frame) = serde_json::from_str::<Value>(line.trim()) else { return };
    if frame["method"] == "event" {
        let params = frame["params"].take();
        let Some(kind) = params["type"].as_str().map(str::to_string) else { return };
        if kind == "gateway.ready"
            && let Some(ready) = ready.take()
        {
            let _ = ready.send(());
        }
        let _ = events.send(SocketEvent::Event {
            kind,
            session: params["session_id"].as_str().unwrap_or("").to_string(),
            generation: params["execution_generation"].as_i64(),
            payload: params["payload"].clone(),
        });
        return;
    }
    let id = frame["id"].clone();
    if id.is_null() {
        return;
    }
    let answered = frame.get("result").is_some() || frame.get("error").is_some();
    if let (Some(method), false) = (frame["method"].as_str(), answered) {
        let method = method.to_string();
        let _ = events.send(SocketEvent::Request { id, method, params: frame["params"].take() });
        return;
    }
    let key = id.as_str().map(str::to_string).unwrap_or_else(|| id.to_string());
    let Some(waiter) = pending.lock().unwrap().remove(&key) else { return };
    let result = match frame.get("error").filter(|e| !e.is_null()) {
        Some(error) => Err(error["message"].as_str().unwrap_or("Hermes rejected the request.").to_string()),
        None => Ok(frame["result"].take()),
    };
    let _ = waiter.send(result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_keep_a_path_prefix_and_never_a_query() {
        let base = parse_base(" https://host.example/hermes/?token=x#y ").unwrap();
        assert_eq!(join(&base, "/api/status"), "https://host.example/hermes/api/status");
        assert_eq!(
            socket_url(&base, &[("token", "a b")]).unwrap().as_str(),
            "wss://host.example/hermes/api/ws?token=a+b"
        );
        assert!(parse_base("ftp://host").is_err());
        assert!(parse_base("https://user:pw@host").is_err());
    }

    #[test]
    fn cookies_keep_only_unique_pairs() {
        let raw = ["a=1; Path=/; HttpOnly", "b=2; Secure", "a=1", "junk"];
        assert_eq!(cookie_header(raw.into_iter()), "a=1; b=2");
    }

    #[test]
    fn debug_never_prints_secrets() {
        let creds = Credentials {
            url: "u".into(),
            token: "tok".into(),
            username: "me".into(),
            password: "pw".into(),
        };
        let text = format!("{creds:?}");
        assert!(!text.contains("tok") && !text.contains("pw"));
    }
}
