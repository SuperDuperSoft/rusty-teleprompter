use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket},
        ConnectInfo, DefaultBodyLimit, Path, Query, State, WebSocketUpgrade,
    },
    http::{HeaderMap, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use redb::{Database, ReadableTable, TableDefinition};
use rusty_core::{Library, Script};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use subtle::ConstantTimeEq;
pub mod paths;
pub mod voice;
use voice::Voice;

const DATA: TableDefinition<&str, &str> = TableDefinition::new("library");
const DEVICES: TableDefinition<&str, bool> = TableDefinition::new("devices");
/// Largest single recording chunk the browser may upload.
pub const RECORDING_CHUNK_LIMIT: usize = 32_000_000;
/// Most scripts one library holds. The whole library is saved and sent to
/// tablets as one piece, so it must stay a reasonable size.
pub const MAX_SCRIPTS: usize = 1_000;
/// Wrong pairing codes (from all devices together) before a new code is made
/// and pairing pauses for a minute.
pub const PAIRING_FAILURES_BEFORE_NEW_CODE: u32 = 10;
/// How long pairing pauses after that many wrong codes.
const PAIRING_PAUSE: std::time::Duration = std::time::Duration::from_secs(60);
const PAIRING_WAIT: &str = "Too many tries. Wait a minute.";
/// How long a list of this PC's network addresses is reused.
const ADDRESSES_FRESH: std::time::Duration = std::time::Duration::from_secs(5);

pub struct Store {
    db: Database,
    /// The library's generation, kept in memory so each connected tablet can
    /// check for changes without reading and parsing the whole library.
    generation: std::sync::atomic::AtomicU64,
}
impl Store {
    pub fn open(folder: &std::path::Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let db = Database::create(folder.join("rustyprompter.redb"))?;
        let write = db.begin_write()?;
        {
            let mut table = write.open_table(DATA)?;
            if table.get("snapshot")?.is_none() {
                table.insert(
                    "snapshot",
                    serde_json::to_string(&Library::default())?.as_str(),
                )?;
            }
        }
        write.open_table(DEVICES)?;
        write.commit()?;
        let mut store = Self { db, generation: Default::default() };
        *store.generation.get_mut() = store.library()?.generation;
        Ok(store)
    }
    pub fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn library(&self) -> anyhow::Result<Library> {
        let read = self.db.begin_read()?;
        let table = read.open_table(DATA)?;
        let value = table.get("snapshot")?.unwrap();
        Ok(serde_json::from_str(value.value())?)
    }
    pub fn save(&self, mut script: Script) -> Result<Script, ApiError> {
        validate(&script)?;
        let generation;
        let write = self.db.begin_write().map_err(internal)?;
        {
            let mut table = write.open_table(DATA).map_err(internal)?;
            let mut library: Library =
                serde_json::from_str(table.get("snapshot").map_err(internal)?.unwrap().value())
                    .map_err(internal)?;
            let current = library
                .scripts
                .iter()
                .find(|s| s.id == script.id)
                .map(|s| s.revision)
                .unwrap_or(0);
            if script.revision != current {
                // A retry of a save whose reply was lost: the same content is
                // already stored, so answer with it instead of a conflict.
                if let Some(stored) = library.scripts.iter().find(|s| s.id == script.id) {
                    if stored.title == script.title && stored.slides == script.slides {
                        return Ok(stored.clone());
                    }
                }
                return Err(ApiError(StatusCode::CONFLICT, "A newer version exists.".into()));
            }
            // Never reused, even after a script is deleted and its id saved
            // again, so an old copy can't pass the check above by coincidence.
            script.revision = library.generation + 1;
            if let Some(old) = library.scripts.iter_mut().find(|s| s.id == script.id) {
                *old = script.clone();
            } else {
                if library.scripts.len() >= MAX_SCRIPTS {
                    return Err(ApiError(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "Library full (1,000 scripts). Delete one first.".into(),
                    ));
                }
                library.scripts.push(script.clone());
            }
            library.generation += 1;
            generation = library.generation;
            table
                .insert(
                    "snapshot",
                    serde_json::to_string(&library).map_err(internal)?.as_str(),
                )
                .map_err(internal)?;
        }
        write.commit().map_err(internal)?;
        // Two saves can finish out of order; the counter never goes back.
        self.generation.fetch_max(generation, std::sync::atomic::Ordering::SeqCst);
        Ok(script)
    }
    pub fn delete(&self, id: &str, revision: u64) -> Result<(), ApiError> {
        let generation;
        let write = self.db.begin_write().map_err(internal)?;
        {
            let mut table = write.open_table(DATA).map_err(internal)?;
            let mut library: Library =
                serde_json::from_str(table.get("snapshot").map_err(internal)?.unwrap().value())
                    .map_err(internal)?;
            // Nothing to delete: leave the library (and its generation) alone,
            // so a repeated delete does not make every tablet reload.
            let Some(s) = library.scripts.iter().find(|s| s.id == id) else {
                return Ok(());
            };
            if s.revision != revision {
                return Err(ApiError(StatusCode::CONFLICT, "A newer version exists. Reload first.".into()));
            }
            library.scripts.retain(|s| s.id != id);
            library.generation += 1;
            generation = library.generation;
            table
                .insert(
                    "snapshot",
                    serde_json::to_string(&library).map_err(internal)?.as_str(),
                )
                .map_err(internal)?;
        }
        write.commit().map_err(internal)?;
        // Two saves can finish out of order; the counter never goes back.
        self.generation.fetch_max(generation, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    pub fn pair(&self, token: &str) -> anyhow::Result<()> {
        let write = self.db.begin_write()?;
        {
            write
                .open_table(DEVICES)?
                .insert(digest(token).as_str(), true)?;
        }
        write.commit()?;
        Ok(())
    }
    pub fn is_device(&self, token: &str) -> bool {
        self.db
            .begin_read()
            .ok()
            .and_then(|r| r.open_table(DEVICES).ok())
            .and_then(|t| t.get(digest(token).as_str()).ok().flatten().map(|_| true))
            .unwrap_or(false)
    }
    pub fn unpair(&self) -> anyhow::Result<()> {
        let write = self.db.begin_write()?;
        {
            let mut table = write.open_table(DEVICES)?;
            table.retain(|_, _| false)?;
        }
        write.commit()?;
        Ok(())
    }
}
fn digest(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}
pub fn secret() -> String {
    (0..32)
        .map(|_| format!("{:02x}", rand::random::<u8>()))
        .collect()
}
fn pairing_code() -> String {
    format!("{:06}", rand::random::<u32>() % 1_000_000)
}
fn equal(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}
pub fn validate(script: &Script) -> Result<(), ApiError> {
    let invalid = script.id.is_empty()
        || script.id.len() > 80
        || script.title.trim().is_empty()
        || script.title.chars().count() > 200
        || script.slides.len() > 500
        || script.slides.iter().any(|s| {
            s.id.is_empty()
                || s.id.len() > 80
                || s.title.chars().count() > 200
                || s.text.chars().count() > 100_000
        })
        || script.slides.iter().map(|s| s.text.len()).sum::<usize>() > 1_000_000;
    let unique: std::collections::HashSet<_> = script.slides.iter().map(|s| &s.id).collect();
    if invalid || unique.len() != script.slides.len() {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "Needs a title (max 200 characters), unique slide IDs, and at most 100,000 characters per slide.".into()));
    }
    Ok(())
}
pub struct ApiError(pub StatusCode, pub String);
impl std::fmt::Debug for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.0, self.1)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({"detail": self.1}))).into_response()
    }
}
fn internal(e: impl std::fmt::Display) -> ApiError {
    eprintln!("RustyPrompter storage error: {e}");
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Script database error.".into(),
    )
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Tablet {
    pub phase: String,
    pub script: String,
    pub pending: bool,
}
pub struct Pairing {
    pub code: String,
    attempts: HashMap<String, Vec<Instant>>,
    /// Wrong codes since the code was last changed, from every device.
    failures: u32,
    /// Pairing is paused for every device until then.
    pub locked_until: Option<Instant>,
}
pub struct AppState {
    pub store: Store,
    pub editor_key: String,
    pub pairing: Mutex<Pairing>,
    pub tablets: Mutex<HashMap<u64, Tablet>>,
    pub web: PathBuf,
    pub port: u16,
    /// Offline voice for reading on this PC.
    pub voice: Arc<Voice>,
    /// Camera recordings made while reading on this PC go here.
    pub recordings: PathBuf,
    /// Next chunk number each in-progress recording expects.
    recording_parts: Mutex<HashMap<PathBuf, u32>>,
    /// The last list of network addresses and when it was read.
    addresses: Mutex<Option<(Instant, Vec<String>)>>,
}
impl AppState {
    /// Voice files are looked for in a `voice` folder next to `web`.
    pub fn new(folder: &std::path::Path, web: PathBuf, port: u16) -> anyhow::Result<Arc<Self>> {
        let voice = web.parent().map(|p| p.join("voice")).unwrap_or_default();
        Self::with_voice(folder, web, voice, port)
    }
    pub fn with_voice(
        folder: &std::path::Path,
        web: PathBuf,
        voice: PathBuf,
        port: u16,
    ) -> anyhow::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            store: Store::open(folder)?,
            editor_key: secret(),
            pairing: Mutex::new(Pairing {
                code: pairing_code(),
                attempts: HashMap::new(),
                failures: 0,
                locked_until: None,
            }),
            tablets: Mutex::new(HashMap::new()),
            web,
            port,
            voice: Voice::new(voice),
            recordings: paths::videos_folder().unwrap_or_else(|_| folder.join("Recordings")),
            recording_parts: Mutex::new(HashMap::new()),
            addresses: Mutex::new(None),
        }))
    }
    /// This PC's addresses for tablets. Listing network adapters is slow, and
    /// the window and the editor both ask every couple of seconds, so the
    /// list is reused for a few seconds.
    pub fn addresses(&self) -> Vec<String> {
        let mut cached = self.addresses.lock().unwrap();
        if let Some((read, list)) = cached.as_ref() {
            if read.elapsed() < ADDRESSES_FRESH {
                return list.clone();
            }
        }
        let list = self.list_addresses();
        *cached = Some((Instant::now(), list.clone()));
        list
    }
    fn list_addresses(&self) -> Vec<String> {
        let mut addresses = local_ip_address::list_afinet_netifas()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, ip)| {
                match ip {
                    std::net::IpAddr::V4(v) if !v.is_loopback() && !v.is_unspecified() && !v.is_link_local() => Some(v),
                    _ => None,
                }
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        addresses.sort_by_key(|ip| (!ip.is_private(), *ip));
        addresses.into_iter().map(|ip| format!("http://{ip}:{}", self.port)).collect()
    }
    pub fn launch_url(&self) -> String {
        format!("http://127.0.0.1:{}/?key={}", self.port, self.editor_key)
    }
}
pub fn router(state: Arc<AppState>) -> Router {
    // These run before a request body is read, so a stranger cannot make the
    // PC hold large uploads in memory just to be refused afterwards.
    let editor_only = middleware::from_fn_with_state(state.clone(), editor_only);
    let device_only = middleware::from_fn_with_state(state.clone(), device_only);
    Router::new()
        .route("/", get(index))
        .route("/api/state", get(editor_state))
        .route(
            "/api/scripts/{id}",
            put(save_script).delete(delete_script).layer(editor_only.clone()),
        )
        .route("/api/pair", post(pair))
        .route("/api/library", get(library))
        .route("/api/unpair", post(unpair))
        .route(
            "/api/device/scripts/{id}",
            put(device_save).delete(device_delete).layer(device_only),
        )
        .route("/api/voice", get(voice_socket))
        // Video arrives in ~1 s chunks; this route alone allows big bodies.
        .route(
            "/api/recordings/{stem}",
            post(save_recording)
                .layer(DefaultBodyLimit::max(RECORDING_CHUNK_LIMIT))
                .layer(editor_only),
        )
        .route("/ws", get(ws))
        .route("/assets/{*path}", get(asset))
        .route("/favicon.ico", get(asset_icon))
        .layer(DefaultBodyLimit::max(2_000_000))
        .layer(middleware::from_fn(known_host))
        .layer(middleware::from_fn(safety_headers))
        .with_state(state)
}
/// Whether a `Host` value names this PC the way the editor and tablets do:
/// an IP address, `localhost`, or a local network name (`MYPC`, `mypc.local`),
/// each with an optional port. A web page elsewhere can point its own domain
/// name at this PC (DNS rebinding) to read replies as if it were the editor;
/// such a name always has dots and is refused here.
pub fn host_allowed(host: &str) -> bool {
    let port = |p: &str| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(ip, after)| {
            ip.parse::<std::net::Ipv6Addr>().is_ok()
                && (after.is_empty() || after.strip_prefix(':').is_some_and(port))
        });
    }
    let name = match host.rsplit_once(':') {
        Some((name, p)) if port(p) => name,
        Some(_) => return false,
        None => host,
    };
    let lower = name.to_ascii_lowercase();
    let label = lower.strip_suffix(".local").unwrap_or(&lower);
    name.parse::<std::net::Ipv4Addr>().is_ok()
        || (!label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}
/// The looser rule for requests from another device on the network: any
/// well-formed DNS name is fine too (`mypc.lan`, `mypc.home.arpa`), since a
/// tablet may have been paired by the router's name for this PC. Rebinding
/// only gains an attacker something from loopback, where the editor lives;
/// from the network every route but pairing and public assets needs a token
/// that a web page cannot have.
pub fn network_host_allowed(host: &str) -> bool {
    if host_allowed(host) {
        return true;
    }
    let name = match host.rsplit_once(':') {
        Some((name, p)) if !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) => name,
        Some(_) => return false,
        None => host,
    };
    name.len() <= 253
        && name.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
async fn known_host(request: Request<Body>, next: Next) -> Response {
    // HTTP/1 names the host in `Host`; HTTP/2 puts it in the request target.
    // Browsers always send one. Simple clients that send none are not at risk.
    // Loopback (or an unknown peer) gets the strict rule.
    let from_network = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|c| !c.0.ip().is_loopback());
    let allowed: fn(&str) -> bool = if from_network { network_host_allowed } else { host_allowed };
    let headers_ok = request
        .headers()
        .get_all("host")
        .iter()
        .all(|v| v.to_str().is_ok_and(allowed));
    let target_ok = request
        .uri()
        .authority()
        .is_none_or(|a| allowed(a.as_str()));
    if !headers_ok || !target_ok {
        return ApiError(
            StatusCode::FORBIDDEN,
            "Use this PC's address, not a website name.".into(),
        )
        .into_response();
    }
    next.run(request).await
}
async fn editor_only(
    State(state): State<Arc<AppState>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let allowed = match peer {
        Some(peer) => editor(peer, request.headers(), &state),
        None => Err(internal("the connection's address is missing")),
    };
    match allowed {
        Ok(()) => next.run(request).await,
        Err(e) => e.into_response(),
    }
}
async fn device_only(
    State(state): State<Arc<AppState>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    match device(request.headers(), &state) {
        Ok(_) => next.run(request).await,
        Err(e) => e.into_response(),
    }
}
/// Runs database work off the async workers: a save rewrites the library and
/// waits for the disk.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work).await.map_err(internal)?
}
/// Reads a bundled interface file off the async workers.
async fn read_file(file: PathBuf) -> Option<Vec<u8>> {
    tokio::task::spawn_blocking(move || std::fs::read(file).ok())
        .await
        .ok()
        .flatten()
}
async fn safety_headers(request: Request<Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert("Cache-Control", HeaderValue::from_static("no-store"));
    headers.insert(
        "X-Content-Type-Options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("Content-Security-Policy", HeaderValue::from_static("default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'"));
    response
}
fn editor(peer: SocketAddr, headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    let cookie = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .find_map(|s| s.trim().strip_prefix("rusty_editor="));
    if !peer.ip().is_loopback() || !cookie.is_some_and(|v| equal(v, &state.editor_key)) {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "Open the editor from RustyPrompter on this PC.".into(),
        ));
    }
    if let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) {
        let host = headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if origin != format!("http://{host}") {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Wrong editor origin".into(),
            ));
        }
    }
    Ok(())
}
fn device(headers: &HeaderMap, state: &AppState) -> Result<String, ApiError> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if token.is_empty() || !state.store.is_device(token) {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "Connect this tablet to the PC again.".into(),
        ));
    }
    Ok(token.into())
}
async fn index(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    if let Some(key) = query.get("key") {
        if !peer.ip().is_loopback() || !equal(key, &state.editor_key) {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Invalid editor link".into(),
            ));
        }
        let mut response = StatusCode::SEE_OTHER.into_response();
        response
            .headers_mut()
            .insert("Location", HeaderValue::from_static("/"));
        response.headers_mut().insert(
            "Set-Cookie",
            HeaderValue::from_str(&format!(
                "rusty_editor={}; HttpOnly; SameSite=Strict; Path=/",
                state.editor_key
            ))
            .unwrap(),
        );
        return Ok(response);
    }
    editor(peer, &headers, &state)?;
    let html = read_file(state.web.join("index.html")).await.ok_or_else(|| {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Interface files missing. Extract the whole ZIP.".into(),
        )
    })?;
    Ok(([("Content-Type", "text/html; charset=utf-8")], html).into_response())
}
async fn asset(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(path): Path<String>,
) -> Result<Response, ApiError> {
    if !peer.ip().is_loopback() {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "Editor assets are local to this PC.".into(),
        ));
    }
    // Only plain names below web/assets. Joining an absolute path ("C:/...",
    // "/...", "//server/share") would replace the folder and read any file;
    // ':' also rules out drive letters and NTFS alternate data streams.
    let plain = std::path::Path::new(&path)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain || path.contains(':') || path.contains('\\') {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Invalid asset path".into(),
        ));
    }
    let file = state.web.join("assets").join(&path);
    let bytes = read_file(file.clone())
        .await
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Asset not found".into()))?;
    let mime = match file.extension().and_then(|s| s.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "wasm" => "application/wasm",
        "js" => "application/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    };
    Ok(([("Content-Type", mime)], bytes).into_response())
}
async fn asset_icon() -> StatusCode {
    StatusCode::NO_CONTENT
}
async fn editor_state(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    editor(peer, &headers, &state)?;
    let mut reply = serde_json::json!({"generation":state.store.generation(),"pairingCode":state.pairing.lock().unwrap().code,"addresses":state.addresses(),"tablets":state.tablets.lock().unwrap().values().cloned().collect::<Vec<_>>()});
    // An editor that says which generation it already has (`?generation=N`)
    // gets the scripts only when they changed; without it, always.
    let known = query.get("generation").and_then(|v| v.parse::<u64>().ok());
    if known != Some(state.store.generation()) {
        let library = state.store.library().map_err(internal)?;
        reply["generation"] = library.generation.into();
        reply["scripts"] = serde_json::to_value(library.scripts).map_err(internal)?;
    }
    Ok(Json(reply))
}
async fn save_script(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(script): Json<Script>,
) -> Result<Json<Script>, ApiError> {
    editor(peer, &headers, &state)?;
    if id != script.id {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Script ID mismatch".into(),
        ));
    }
    Ok(Json(blocking(move || state.store.save(script)).await?))
}
async fn delete_script(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    editor(peer, &headers, &state)?;
    let revision = query
        .get("revision")
        .and_then(|v| v.parse().ok())
        .ok_or(ApiError(StatusCode::BAD_REQUEST, "Missing revision".into()))?;
    blocking(move || state.store.delete(&id, revision)).await?;
    Ok(Json(serde_json::json!({"ok":true})))
}
/// Saves one chunk of a camera recording made while reading on this PC.
/// `part=0` creates the file (never overwriting one); later parts append,
/// so everything recorded so far is on disk even if the browser closes.
async fn save_recording(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(stem): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    editor(peer, &headers, &state)?;
    let bad = |text: &str| ApiError(StatusCode::BAD_REQUEST, text.into());
    if rusty_core::recording::safe_stem(&stem).as_deref() != Some(stem.as_str()) {
        return Err(bad("Invalid recording name"));
    }
    let ext = query.get("ext").map(String::as_str).unwrap_or("");
    if !matches!(ext, "mp4" | "webm") {
        return Err(bad("Recordings are saved as mp4 or webm"));
    }
    let part: u32 = query
        .get("part")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| bad("Missing recording part"))?;
    let folder = state.recordings.clone();
    let name = format!("{stem}.{ext}");
    let file = folder.join(&name);
    if part > 0 {
        // Only the next chunk of a recording started by this run, so a retry,
        // a lost chunk or an old file can never scramble a video. The chunk
        // is claimed (removed) under the lock, so two copies of one chunk
        // sent at once cannot both be appended.
        let mut parts = state.recording_parts.lock().unwrap();
        let expected = parts.get(&file).copied();
        if expected != Some(part) {
            drop(parts);
            return Err(if expected.is_none() && !file.exists() {
                ApiError(StatusCode::NOT_FOUND, "Recording not started.".into())
            } else {
                ApiError(StatusCode::CONFLICT, "Recording chunks arrived out of order.".into())
            });
        }
        parts.remove(&file);
    }
    let shared = state.clone();
    tokio::task::spawn_blocking(move || -> Result<(), ApiError> {
        use std::io::{ErrorKind, Seek, SeekFrom, Write};
        let write = || -> Result<(), ApiError> {
            let failed = || ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the recording.".into());
            let opened = if part == 0 {
                std::fs::create_dir_all(&folder).map_err(|_| {
                    ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Could not create the Videos folder.".into())
                })?;
                std::fs::OpenOptions::new().write(true).create_new(true).open(&file)
            } else {
                // Opened for writing (not append-only) so that a chunk that
                // fails halfway can be cut off again below.
                std::fs::OpenOptions::new().write(true).open(&file)
            };
            let mut handle = opened.map_err(|e| match e.kind() {
                ErrorKind::AlreadyExists => ApiError(StatusCode::CONFLICT, "A recording with this name already exists.".into()),
                ErrorKind::NotFound => ApiError(StatusCode::NOT_FOUND, "Recording not started.".into()),
                _ => failed(),
            })?;
            let start = handle.seek(SeekFrom::End(0)).map_err(|_| failed())?;
            if handle.write_all(&body).and_then(|_| handle.flush()).is_err() {
                // Remove whatever part of the chunk was written, so sending
                // it again cannot leave a duplicated piece inside the video.
                let _ = handle.set_len(start);
                return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the recording. Disk full?".into()));
            }
            Ok(())
        };
        let saved = write();
        // Noted here, not after the await: this still runs if the browser
        // drops the request while the chunk is being written.
        match &saved {
            Ok(()) => {
                shared.recording_parts.lock().unwrap().insert(file.clone(), part + 1);
            }
            // A later chunk that failed to write may be sent again.
            Err(_) if part > 0 => {
                shared.recording_parts.lock().unwrap().insert(file.clone(), part);
            }
            Err(_) => {}
        }
        saved
    })
    .await
    .map_err(internal)??;
    Ok(Json(serde_json::json!({
        "ok": true,
        "file": name,
        "folder": state.recordings.display().to_string(),
    })))
}
/// A paired tablet saves a script it edited. The same revision check as the
/// editor applies, so a tablet can never overwrite newer PC edits.
async fn device_save(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(script): Json<Script>,
) -> Result<Json<Script>, ApiError> {
    device(&headers, &state)?;
    if id != script.id {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Script ID mismatch".into(),
        ));
    }
    Ok(Json(blocking(move || state.store.save(script)).await?))
}
async fn device_delete(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    device(&headers, &state)?;
    let revision = query
        .get("revision")
        .and_then(|v| v.parse().ok())
        .ok_or(ApiError(StatusCode::BAD_REQUEST, "Missing revision".into()))?;
    blocking(move || state.store.delete(&id, revision)).await?;
    Ok(Json(serde_json::json!({"ok":true})))
}
#[derive(Deserialize)]
struct PairInput {
    code: String,
}
async fn pair(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<PairInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    {
        let mut pairing = state.pairing.lock().unwrap();
        // Checked first and for every address: this is what caps guessing
        // from many devices, or from one that keeps changing its address.
        if pairing.locked_until.is_some_and(|t| Instant::now() < t) {
            return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, PAIRING_WAIT.into()));
        }
        pairing
            .attempts
            .retain(|_, v| v.last().is_some_and(|t| t.elapsed().as_secs() < 60));
        let history = pairing.attempts.entry(peer.ip().to_string()).or_default();
        history.retain(|t| t.elapsed().as_secs() < 60);
        if history.len() >= 6 {
            return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, PAIRING_WAIT.into()));
        }
        history.push(Instant::now());
        if body.code.len() > 20 || !equal(body.code.trim(), &pairing.code) {
            // After enough wrong codes in total the code is replaced and
            // pairing pauses. The window and the editor show the new code
            // within a couple of seconds.
            pairing.failures += 1;
            if pairing.failures >= PAIRING_FAILURES_BEFORE_NEW_CODE {
                pairing.code = pairing_code();
                pairing.failures = 0;
                pairing.locked_until = Some(Instant::now() + PAIRING_PAUSE);
            }
            return Err(ApiError(StatusCode::FORBIDDEN, "Wrong pairing code.".into()));
        }
    }
    let token = secret();
    state.store.pair(&token).map_err(internal)?;
    let lib = state.store.library().map_err(internal)?;
    Ok(Json(
        serde_json::json!({"token":token,"generation":lib.generation,"scripts":lib.scripts}),
    ))
}
async fn library(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Library>, ApiError> {
    device(&headers, &state)?;
    Ok(Json(state.store.library().map_err(internal)?))
}
async fn unpair(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    editor(peer, &headers, &state)?;
    state.store.unpair().map_err(internal)?;
    {
        let mut pairing = state.pairing.lock().unwrap();
        pairing.code = pairing_code();
        pairing.failures = 0;
        pairing.locked_until = None;
    }
    Ok(Json(serde_json::json!({"ok":true})))
}
async fn ws(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let token = device(&headers, &state)?;
    Ok(upgrade
        .max_message_size(4096)
        .on_upgrade(move |socket| websocket(socket, state, token)))
}
async fn websocket(mut socket: WebSocket, state: Arc<AppState>, token: String) {
    let id = rand::random::<u64>();
    state.tablets.lock().unwrap().insert(id, Tablet::default());
    let mut generation = None;
    let mut ticker = tokio::time::interval(std::time::Duration::from_millis(750));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if !state.store.is_device(&token) { let _ = socket.send(Message::Close(Some(axum::extract::ws::CloseFrame { code: 4401, reason: "Pairing revoked".into() }))).await; break; }
                // Read the whole library only when it changed.
                let message = if generation != Some(state.store.generation()) {
                    let Ok(library) = state.store.library() else { break; };
                    generation = Some(library.generation);
                    serde_json::json!({"type":"library","generation":library.generation,"scripts":library.scripts})
                } else {
                    serde_json::json!({"type":"heartbeat"})
                };
                if !matches!(tokio::time::timeout(std::time::Duration::from_secs(5), socket.send(Message::Text(message.to_string().into()))).await, Ok(Ok(_))) { break; }
            }
            value = socket.recv() => {
                match value {
                    Some(Ok(Message::Text(text))) => if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) { if value["type"] == "status" { state.tablets.lock().unwrap().insert(id, Tablet { phase:value["phase"].as_str().unwrap_or("").chars().take(80).collect(), script:value["script"].as_str().unwrap_or("").chars().take(200).collect(), pending:value["pending"].as_bool().unwrap_or(false) }); } },
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
    state.tablets.lock().unwrap().remove(&id);
}
/// The PC reader's microphone bridge: the browser sends the same start, stop,
/// reset and grammar commands the Android host gets, and receives `voice`,
/// `speech`, `audio_error` and `grammar_error` events.
async fn voice_socket(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    // Authenticate before looking at the upgrade, so strangers always get 403.
    editor(peer, &headers, &state)?;
    if headers.get("origin").is_none() {
        return Err(ApiError(StatusCode::FORBIDDEN, "Wrong editor origin".into()));
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return Ok(rejection.into_response()),
    };
    state.voice.ensure_loaded();
    Ok(upgrade
        .max_message_size(1_000_000)
        .on_upgrade(move |socket| voice_session(socket, state)))
}
async fn voice_session(mut socket: WebSocket, state: Arc<AppState>) {
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let take = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let mut listener: Option<voice::Listener> = None;
    let mut grammar: Option<String> = None;
    let mut wanted = false;
    let mut status = None;
    let mut ticker = tokio::time::interval(std::time::Duration::from_millis(400));
    loop {
        let event = tokio::select! {
            _ = ticker.tick() => {
                let now = state.voice.status_event();
                if status.as_ref() == Some(&now) { continue; }
                status = Some(now.clone());
                now
            }
            Some(event) = received.recv() => event,
            value = socket.recv() => {
                let Some(Ok(Message::Text(text))) = value else {
                    if matches!(value, Some(Ok(_))) { continue; }
                    break;
                };
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
                let payload = value["payload"].as_str().unwrap_or("");
                if let Ok(tag) = payload.trim().parse() { take.store(tag, std::sync::atomic::Ordering::SeqCst); }
                match value["command"].as_str().unwrap_or("") {
                    "start" => wanted = true,
                    "stop" => { wanted = false; close_listener(listener.take()); }
                    "reset" => if let Some(l) = &listener { l.reset(); },
                    "grammar" => {
                        grammar = Some(payload.to_string()).filter(|g| !g.trim().is_empty());
                        close_listener(listener.take());
                    }
                    _ => {}
                }
                // A microphone that failed for good stays off until the next start.
                if value["command"] == "start" && listener.as_ref().is_some_and(|l| !l.alive()) {
                    listener = None;
                }
                if wanted && listener.is_none() && value["command"] != "reset" {
                    let voice = state.voice.clone();
                    let (g, t, e) = (grammar.clone(), take.clone(), events.clone());
                    listener = tokio::task::spawn_blocking(move || voice.listen(g, t, e)).await.ok().flatten();
                }
                continue;
            }
        };
        if event["type"] == "audio_error" {
            wanted = false;
        }
        if socket.send(Message::Text(event.to_string().into())).await.is_err() {
            break;
        }
    }
    // Closing the studio tab closes the microphone.
    close_listener(listener);
}
/// Closing the microphone joins its thread, so it runs off the async workers.
fn close_listener(listener: Option<voice::Listener>) {
    if listener.is_some() {
        tokio::task::spawn_blocking(move || drop(listener));
    }
}
