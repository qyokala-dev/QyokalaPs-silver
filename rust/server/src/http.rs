use crate::{
    accounts::{Account, Accounts, TutorialMode},
    game::{Game, console, content::Content},
};
use anyhow::Context;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Body, Bytes},
    header,
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{convert::Infallible, path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, watch},
    task::JoinSet,
    time::timeout,
};

pub type Reply = Response<Full<Bytes>>;
#[derive(Debug)]
enum HistoryError {
    Authentication,
    Database(anyhow::Error),
}
fn history_html(value: &Value) -> String {
    fn escape(value: &Value) -> String {
        let text = value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string());
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;")
    }
    let rows = value["records"]
        .as_array()
        .map(|records| {
            records
                .iter()
                .map(|row| {
                    let columns = ["sequence", "pool", "item", "tier", "created"]
                        .iter()
                        .map(|key| format!("<td>{}</td>", escape(&row[*key])))
                        .collect::<String>();
                    format!("<tr>{columns}</tr>")
                })
                .collect::<String>()
        })
        .unwrap_or_default();
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><link rel=\"stylesheet\" href=\"/assets/history.css\"><title>Qyokala Gacha History</title><h1>Gacha history</h1><p class=\"note\">Your local profile only. Revelation uses configurable private-server rules. Times are Unix seconds in UTC.</p><table><tr><th>Draw</th><th>Pool</th><th>Reward ID</th><th>Tier</th><th>Time (UTC)</th></tr>{rows}</table></html>"
    )
}
#[derive(Clone)]
pub struct App {
    pub accounts: Arc<Accounts>,
    /// Loaded content enables the web GM console; tests may omit it.
    pub content: Option<Arc<Content>>,
    /// Root of the local wiki icon tree served at /icons/ for the GM console.
    pub icons_root: Option<PathBuf>,
    pub http_port: u16,
    pub hash_capacity: Arc<Semaphore>,
    pub experimental_gate: Option<u16>,
}
impl App {
    fn server_info(&self) -> Value {
        json!({"http_port":self.http_port,"gateway":self.experimental_gate,"version":env!("CARGO_PKG_VERSION")})
    }
    /// Resolves the GM console target account: an explicit username, else the
    /// online game client, else the first registered account.
    fn console_target(accounts: &Accounts, requested: Option<&str>) -> anyhow::Result<Account> {
        match requested {
            Some(name) => accounts.find(name),
            None => {
                let online = accounts.online();
                if let Some(entry) = online.first() {
                    accounts.find(&entry.username)
                } else {
                    let summary = accounts
                        .list()?
                        .into_iter()
                        .next()
                        .context("No accounts registered yet")?;
                    Ok(Account {
                        id: summary.id,
                        username: summary.username,
                        tutorial: summary.tutorial,
                        role_id: summary.role_id,
                    })
                }
            }
        }
    }
}
impl App {
    pub async fn handle<B>(self, request: Request<B>) -> Result<Reply, Infallible>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: std::error::Error + Send + Sync + 'static,
    {
        let mut response = self.dispatch(request).await;
        let h = response.headers_mut();
        h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
        h.insert("x-content-type-options", "nosniff".parse().unwrap());
        h.insert("referrer-policy", "no-referrer".parse().unwrap());
        h.insert("content-security-policy","default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'".parse().unwrap());
        Ok(response)
    }
    async fn dispatch<B>(self, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: std::error::Error + Send + Sync + 'static,
    {
        let host = request
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        if host != format!("127.0.0.1:{}", self.http_port)
            && host != format!("localhost:{}", self.http_port)
        {
            return error(
                StatusCode::BAD_REQUEST,
                "Use the loopback hostname and configured port",
            );
        }
        if let Some(origin) = request.headers().get(header::ORIGIN)
            && origin.to_str().ok() != Some(format!("http://{host}").as_str())
        {
            return error(StatusCode::FORBIDDEN, "Cross-origin request rejected");
        }
        let raw_path = request.uri().path();
        let path = [
            "/query_client_url",
            "/server_info",
            "/announcement",
            "/records",
            "/records.json",
        ]
        .into_iter()
        .find(|path| raw_path.ends_with(path))
        .unwrap_or(raw_path);
        let method = request.method();
        let ticket = request
            .headers()
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.split(';')
                    .find_map(|p| p.trim().strip_prefix("qyokala_session="))
            })
            .map(str::to_owned);
        match (method, path) {
            (&Method::GET, "/" | "/login") => reply(
                StatusCode::OK,
                "text/html; charset=utf-8",
                include_str!("../ui/login.html"),
            ),
            (&Method::GET, "/assets/login.css") => reply(
                StatusCode::OK,
                "text/css; charset=utf-8",
                include_str!("../ui/login.css"),
            ),
            (&Method::GET, "/assets/login.js") => reply(
                StatusCode::OK,
                "text/javascript; charset=utf-8",
                include_str!("../ui/login.js"),
            ),
            (&Method::GET, "/assets/history.css") => reply(
                StatusCode::OK,
                "text/css; charset=utf-8",
                include_str!("../ui/history.css"),
            ),
            (&Method::GET, "/gm") => reply(
                StatusCode::OK,
                "text/html; charset=utf-8",
                include_str!("../ui/gm.html"),
            ),
            (&Method::GET, "/assets/gm.css") => reply(
                StatusCode::OK,
                "text/css; charset=utf-8",
                include_str!("../ui/gm.css"),
            ),
            (&Method::GET, "/assets/gm.js") => reply(
                StatusCode::OK,
                "text/javascript; charset=utf-8",
                include_str!("../ui/gm.js"),
            ),
            (&Method::GET, "/assets/gm_catalog.json") => reply(
                StatusCode::OK,
                "application/json",
                include_str!("../../../server/content/gm_catalog.json"),
            ),
            (&Method::GET, path) if path.starts_with("/icons/") => {
                let Some(root) = self.icons_root.clone() else {
                    return error(StatusCode::NOT_FOUND, "Icon directory is not configured");
                };
                let relative = &path["/icons/".len()..];
                let segments = relative.split('/').collect::<Vec<_>>();
                let safe = segments.len() <= 6
                    && segments.iter().all(|segment| {
                        let segment = *segment;
                        !segment.is_empty()
                            && segment.len() <= 128
                            && segment != "."
                            && segment != ".."
                            && segment.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
                            })
                    });
                if !safe {
                    return error(StatusCode::BAD_REQUEST, "Invalid icon path");
                }
                let file = root.join(relative);
                let kind = match file.extension().and_then(|e| e.to_str()) {
                    Some("webp") => "image/webp",
                    Some("png") => "image/png",
                    Some("jpg" | "jpeg") => "image/jpeg",
                    Some("gif") => "image/gif",
                    _ => "application/octet-stream",
                };
                let read = tokio::task::spawn_blocking(move || std::fs::read(file)).await;
                let bytes = match read {
                    Ok(Ok(bytes)) if bytes.len() <= 4 * 1024 * 1024 => bytes,
                    Ok(Ok(_)) => return error(StatusCode::PAYLOAD_TOO_LARGE, "Icon exceeds bound"),
                    Ok(Err(_)) => return error(StatusCode::NOT_FOUND, "Icon not found"),
                    Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Icon read failed"),
                };
                reply(StatusCode::OK, kind, bytes)
            }
            (&Method::GET | &Method::POST, "/announcement") => reply(
                StatusCode::OK,
                "text/html; charset=utf-8",
                include_str!("../ui/announcement.html"),
            ),
            (&Method::GET, "/records" | "/records.json" | "/api/gacha/history") => {
                let Some(ticket) = ticket else {
                    return error(
                        StatusCode::UNAUTHORIZED,
                        "Sign in at /login to view your own gacha history",
                    );
                };
                let json = path != "/records";
                match tokio::task::spawn_blocking(move || -> Result<Value, HistoryError> {
                    let account = self
                        .accounts
                        .authenticate(&ticket)
                        .map_err(|_| HistoryError::Authentication)?;
                    let db = self
                        .accounts
                        .profile(&account)
                        .map_err(HistoryError::Database)?;
                    let rows = crate::game::history_rows(&db, account.role_id)
                        .map_err(HistoryError::Database)?;
                    Ok(serde_json::json!({"records":rows}))
                })
                .await
                {
                    Ok(Ok(value)) => {
                        if json {
                            json_reply(StatusCode::OK, value)
                        } else {
                            reply(
                                StatusCode::OK,
                                "text/html; charset=utf-8",
                                history_html(&value),
                            )
                        }
                    }
                    Ok(Err(HistoryError::Authentication)) => {
                        error(StatusCode::UNAUTHORIZED, "Session expired; sign in again")
                    }
                    Ok(Err(HistoryError::Database(cause))) => {
                        tracing::error!(event="GACHA_HISTORY_FAILED",error=%cause);
                        error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Could not read this profile's gacha history",
                        )
                    }
                    other => {
                        tracing::error!(event="GACHA_HISTORY_FAILED",error=?other);
                        error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Could not read this profile's gacha history",
                        )
                    }
                }
            }
            (&Method::GET, "/health") => json_reply(
                StatusCode::OK,
                json!({"runtime":"rust","http":"hyper","version":env!("CARGO_PKG_VERSION"),"gameplay_ready":false,"gateway_port":self.experimental_gate,"client_sha256":crate::CLIENT_SHA256}),
            ),
            (&Method::GET | &Method::POST, "/query_client_url") => {
                let root = format!("http://127.0.0.1:{}", self.http_port);
                json_reply(
                    StatusCode::OK,
                    json!({"ReqResult":"OK","Data":{"audit":false,"area":"ASIA","urls":{"ASIA":{"worlds":[{"world":1,"name":"Qyokala"}],"urls":{"HotUpdateUrl":format!("{root}/hotupdate"),"ServerUrl":format!("{root}/server_info"),"AnnouncementUrl":format!("{root}/announcement"),"GachaRecordUrl":format!("{root}/records")}}}}}),
                )
            }
            (&Method::GET | &Method::POST, "/server_info") => {
                if let Some(port) = self.experimental_gate {
                    let address = json!({"ip":"127.0.0.1","port":port});
                    json_reply(
                        StatusCode::OK,
                        json!({"Code":200,"ErrorMsg":"","server_info":[{"id":1,"world_id":1,"name":"Qyokala Rust (experimental)","addr":address,"addrs":[address],"branch":"1.0","private":0,"tag":"Release","status":1}],"auth_info":{"phone":"","mail":""}}),
                    )
                } else {
                    json_reply(
                        StatusCode::SERVICE_UNAVAILABLE,
                        json!({"Code":503,"ErrorMsg":"Rust gameplay parity is incomplete; no gateway is advertised","server_info":[]}),
                    )
                }
            }
            (&Method::POST, "/api/login") => {
                if request
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_none_or(|v| v.split(';').next() != Some("application/json"))
                {
                    return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Use application/json");
                }
                if request.body().size_hint().lower() > 4096 {
                    return error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "Login body exceeds 4096 bytes",
                    );
                }
                let bytes = match timeout(
                    Duration::from_secs(10),
                    Limited::new(request.into_body(), 4096).collect(),
                )
                .await
                {
                    Ok(Ok(body)) => body.to_bytes(),
                    Ok(Err(_)) => {
                        return error(StatusCode::PAYLOAD_TOO_LARGE, "Invalid or oversized body");
                    }
                    Err(_) => return error(StatusCode::REQUEST_TIMEOUT, "Body deadline exceeded"),
                };
                let c: Credentials = match serde_json::from_slice(&bytes) {
                    Ok(c) => c,
                    Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid login fields"),
                };
                self.login(c).await
            }
            (&Method::GET, "/api/profile") => {
                let Some(ticket) = ticket else {
                    return error(StatusCode::UNAUTHORIZED, "Sign in first");
                };
                match tokio::task::spawn_blocking(move || {
                    let account = self.accounts.authenticate(&ticket)?;
                    self.accounts.inspect(&account)
                })
                .await
                {
                    Ok(Ok(value)) => json_reply(StatusCode::OK, value),
                    _ => error(StatusCode::UNAUTHORIZED, "Session expired; sign in again"),
                }
            }
            (&Method::POST, "/api/logout") => {
                if let Some(ticket) = ticket {
                    match tokio::task::spawn_blocking(move || self.accounts.revoke(&ticket)).await {
                        Ok(Ok(())) => {}
                        other => {
                            tracing::error!(event="LOGOUT_FAILED",error=?other);
                            return error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "Could not revoke session",
                            );
                        }
                    }
                }
                let mut r = reply(StatusCode::NO_CONTENT, "application/json", "");
                r.headers_mut().insert(
                    header::SET_COOKIE,
                    "qyokala_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
                        .parse()
                        .unwrap(),
                );
                r
            }
            (&Method::GET, "/api/gm/state") => {
                match tokio::task::spawn_blocking({
                    let accounts = self.accounts.clone();
                    move || accounts.list()
                })
                .await
                {
                    Ok(Ok(accounts)) => json_reply(
                        StatusCode::OK,
                        json!({
                            "server": self.server_info(),
                            "online": self.accounts.online(),
                            "accounts": accounts,
                            "icons": self.icons_root.is_some(),
                        }),
                    ),
                    _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not list accounts"),
                }
            }
            (&Method::GET, "/api/gm/overview") => {
                let requested = request.uri().query().and_then(|query| {
                    query.split('&').find_map(|pair| {
                        pair.strip_prefix("username=")
                            .filter(|value| !value.is_empty())
                            .map(str::to_owned)
                    })
                });
                let Some(content) = self.content.clone() else {
                    return error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "GM console requires loaded server content",
                    );
                };
                let accounts = self.accounts.clone();
                match tokio::task::spawn_blocking(move || {
                    let target = App::console_target(&accounts, requested.as_deref())?;
                    console::console_overview(accounts.clone(), content, target)
                })
                .await
                {
                    Ok(Ok(value)) => json_reply(StatusCode::OK, value),
                    Ok(Err(e)) => {
                        tracing::warn!(event="GM_OVERVIEW_REJECTED",reason=%e);
                        let text = e.to_string();
                        error(StatusCode::BAD_REQUEST, &text)
                    }
                    Err(e) => {
                        tracing::error!(event="GM_OVERVIEW_FAILED",error=%e);
                        error(StatusCode::INTERNAL_SERVER_ERROR, "Overview worker failed")
                    }
                }
            }
            (&Method::POST, "/api/gm/command") => {
                if request
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_none_or(|v| v.split(';').next() != Some("application/json"))
                {
                    return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Use application/json");
                }
                if request.body().size_hint().lower() > 4096 {
                    return error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "Command body exceeds 4096 bytes",
                    );
                }
                let bytes = match timeout(
                    Duration::from_secs(10),
                    Limited::new(request.into_body(), 4096).collect(),
                )
                .await
                {
                    Ok(Ok(body)) => body.to_bytes(),
                    Ok(Err(_)) => {
                        return error(StatusCode::PAYLOAD_TOO_LARGE, "Invalid or oversized body");
                    }
                    Err(_) => return error(StatusCode::REQUEST_TIMEOUT, "Body deadline exceeded"),
                };
                let Ok(request) = serde_json::from_slice::<ConsoleRequest>(&bytes) else {
                    return error(StatusCode::BAD_REQUEST, "Invalid command fields");
                };
                let Some(content) = self.content.clone() else {
                    return error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "GM console requires loaded server content",
                    );
                };
                let accounts = self.accounts.clone();
                match tokio::task::spawn_blocking(move || {
                    // The GM console is a loopback admin tool: it no longer
                    // requires a browser login, and any request may target any
                    // local account.
                    let target = App::console_target(&accounts, Some(&request.username))
                        .or_else(|_| App::console_target(&accounts, None))?;
                    Game::console_command(accounts.clone(), content, target, &request.command)
                })
                .await
                {
                    Ok(Ok(reply)) => json_reply(StatusCode::OK, json!({"reply":reply})),
                    Ok(Err(e)) => {
                        tracing::warn!(event="GM_CONSOLE_REJECTED",reason=%e);
                        let text = e.to_string();
                        error(StatusCode::BAD_REQUEST, &text)
                    }
                    Err(e) => {
                        tracing::error!(event="GM_CONSOLE_FAILED",error=%e);
                        error(StatusCode::INTERNAL_SERVER_ERROR, "Command worker failed")
                    }
                }
            }
            (
                _,
                "/api/login"
                | "/api/profile"
                | "/api/logout"
                | "/health"
                | "/login"
                | "/gm"
                | "/assets/gm.css"
                | "/assets/gm.js"
                | "/assets/gm_catalog.json"
                | "/api/gm/state"
                | "/api/gm/overview"
                | "/api/gm/command",
            ) => error(StatusCode::METHOD_NOT_ALLOWED, "Method unavailable"),
            _ => error(StatusCode::NOT_FOUND, "Route unavailable"),
        }
    }
    async fn login(self, c: Credentials) -> Reply {
        let permit = match self.hash_capacity.try_acquire_owned() {
            Ok(p) => p,
            Err(_) => {
                return error(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Login is busy; retry shortly",
                );
            }
        };
        match tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let password = zeroize::Zeroizing::new(c.password);
            self.accounts.login(&c.username, &password, c.tutorial)
        })
        .await
        {
            Ok(Ok(login)) => {
                tracing::info!(event="ACCOUNT_LOGIN",account_id=login.account.id,created=login.created,tutorial=?login.account.tutorial);
                let cookie = format!(
                    "qyokala_session={}; HttpOnly; SameSite=Strict; Path=/; Max-Age=600",
                    login.ticket
                );
                let mut r = json_reply(
                    StatusCode::OK,
                    json!({"account":login.account,"created":login.created,"expires_at":login.expires_at,"gameplay_ready":false,"message":"Profile is ready. Native client integration remains under migration."}),
                );
                r.headers_mut()
                    .insert(header::SET_COOKIE, cookie.parse().unwrap());
                r
            }
            Ok(Err(e)) => {
                tracing::warn!(event="ACCOUNT_LOGIN_REJECTED",reason=%e);
                error(
                    StatusCode::UNAUTHORIZED,
                    "Login failed. Check username and password (username: 1-32 ASCII letters, digits, dot, underscore or hyphen).",
                )
            }
            Err(e) => {
                tracing::error!(event="ACCOUNT_WORKER_FAILED",error=%e);
                error(StatusCode::INTERNAL_SERVER_ERROR, "Login worker failed")
            }
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    username: String,
    password: String,
    tutorial: TutorialMode,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsoleRequest {
    username: String,
    command: String,
}
fn reply(status: StatusCode, content_type: &'static str, body: impl Into<Bytes>) -> Reply {
    let mut r = Response::new(Full::new(body.into()));
    *r.status_mut() = status;
    r.headers_mut()
        .insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    r
}
pub fn json_reply(status: StatusCode, value: Value) -> Reply {
    reply(status, "application/json", value.to_string())
}
pub fn error(status: StatusCode, message: &str) -> Reply {
    json_reply(status, json!({"error":message}))
}
pub async fn serve(
    listener: TcpListener,
    app: App,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let capacity = Arc::new(Semaphore::new(64));
    let mut jobs = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _=stop.changed()=>break,
            Some(result)=jobs.join_next(),if !jobs.is_empty()=>{if let Err(e)=result{tracing::error!(event="HTTP_TASK_FAILED",error=%e);}},
            accepted=listener.accept()=>{
                let (stream,peer)=accepted?;if !peer.ip().is_loopback(){continue;}
                let Ok(permit)=capacity.clone().try_acquire_owned()else{continue};
                stream.set_nodelay(true)?;let app=app.clone();let mut stopping=stop.clone();
                jobs.spawn(async move {
                    let _permit=permit;
                    let mut builder=http1::Builder::new();builder.max_headers(64).max_buf_size(16384).timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                    let conn=builder.serve_connection(TokioIo::new(stream),service_fn(move|request|app.clone().handle(request)));
                    tokio::pin!(conn);
                    let result=tokio::select!{result=&mut conn=>Some(result),_=stopping.changed()=>{conn.as_mut().graceful_shutdown();timeout(Duration::from_secs(5),&mut conn).await.ok()}};
                    if let Some(Err(e))=result{tracing::debug!(event="HTTP_CONNECTION_CLOSED",error=%e);}
                });
            }
        }
    }
    if timeout(Duration::from_secs(6), async {
        while jobs.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        jobs.abort_all();
        while jobs.join_next().await.is_some() {}
    }
    Ok(())
}
