//! Native BE7000 service. Keep the public API and private disk schema compatible with 0.3.
#![allow(non_snake_case)]
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full, StreamBody};
use hyper::{
    body::{Bytes, Frame, Incoming},
    Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::{
    digest, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value as V};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, Semaphore},
};
use tokio_rustls::{
    rustls::{
        pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer},
        ServerConfig,
    },
    TlsAcceptor,
};
use tokio_stream::{wrappers::ReceiverStream, StreamExt};

mod config;
mod jobs;
mod media;
mod monitor;
type Body = UnsyncBoxBody<Bytes, io::Error>;
type Resp = Response<Body>;
type Result<T> = std::result::Result<T, Problem>;
#[derive(Debug)]
struct Problem(u16, &'static str);
fn bad(s: &'static str) -> Problem {
    Problem(400, s)
}
impl From<io::Error> for Problem {
    fn from(_: io::Error) -> Self {
        Problem(500, "读写失败，请检查存储")
    }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    SystemRandom::new().fill(&mut b).expect("random source");
    b
}
fn token() -> String {
    URL_SAFE_NO_PAD.encode(random::<19>())
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|v| format!("{v:02x}")).collect()
}
fn id(s: &str) -> String {
    hex(&digest::digest(&digest::SHA256, s.as_bytes()).as_ref()[..8])
}
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| *c >= '\u{20}' && *c != '\u{7f}')
        .take(64)
        .collect()
}
fn valid_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn safe(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 190
        && s.trim_matches(['.', ' ']) == s
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(|c| c.is_ascii_control())
}
fn read<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}
fn write(path: &Path, v: &impl Serialize) -> io::Result<()> {
    save_bytes(path, &serde_json::to_vec(v)?)
}
fn save_bytes(path: &Path, b: &[u8]) -> io::Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    f.write_all(b)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}
fn mem(path: &str) -> HashMap<String, i64> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            matches!(
                k,
                "MemAvailable"
                    | "MemTotal"
                    | "MemFree"
                    | "Buffers"
                    | "Cached"
                    | "SUnreclaim"
                    | "SReclaimable"
                    | "SwapTotal"
                    | "SwapFree"
                    | "Shmem"
                    | "VmRSS"
                    | "RssAnon"
            )
            .then_some(())?;
            Some((
                k.to_owned(),
                v.split_whitespace().next()?.parse::<i64>().ok()? * 1024,
            ))
        })
        .collect()
}
fn avail() -> i64 {
    mem("/proc/meminfo")
        .get("MemAvailable")
        .copied()
        .unwrap_or(0)
        / 1024
}
fn header<'a>(r: &'a Request<Incoming>, k: &str) -> &'a str {
    r.headers()
        .get(k)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
}
fn cookie<'a>(r: &'a Request<Incoming>, key: &str) -> &'a str {
    r.headers()
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
        .unwrap_or("")
}
fn full(b: impl Into<Bytes>) -> Body {
    Full::new(b.into()).map_err(|e| match e {}).boxed_unsync()
}
fn json_resp<T: Serialize>(data: T) -> Resp {
    Response::builder()
        .header("Content-Type", "application/json; charset=utf-8")
        .body(full(serde_json::to_vec(&data).unwrap()))
        .unwrap()
}
fn problem(e: Problem) -> Resp {
    let mut r = json_resp(json!({"error":e.1}));
    *r.status_mut() = StatusCode::from_u16(e.0).unwrap();
    r
}
fn set_cookie(r: &mut Resp, k: &str, v: &str, age: u64) {
    r.headers_mut().append(
        "set-cookie",
        format!("{k}={v}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={age}")
            .parse()
            .unwrap(),
    );
}
fn stream<F>(writer: F) -> Body
where
    F: FnOnce(&mut Pipe) -> io::Result<()> + Send + 'static,
{
    let (tx, rx) = mpsc::channel(2);
    tokio::task::spawn_blocking(move || {
        let mut out = Pipe(tx);
        if let Err(e) = writer(&mut out) {
            let _ = out.0.blocking_send(Err(e));
        }
    });
    StreamBody::new(ReceiverStream::new(rx).map(|res| res.map(Frame::data))).boxed_unsync()
}
struct Pipe(mpsc::Sender<io::Result<Bytes>>);
impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        self.0
            .blocking_send(Ok(Bytes::copy_from_slice(b)))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn consume(r: &mut Request<Incoming>, max: usize, mut out: impl Write) -> Result<usize> {
    let mut n = 0;
    Handle::current().block_on(async {
        while let Some(frame) = r.body_mut().frame().await {
            let frame = frame.map_err(|_| bad("传输中断"))?;
            if let Some(b) = frame.data_ref() {
                n += b.len();
                if n > max {
                    return Err(Problem(413, "文件或参数过大"));
                }
                out.write_all(b)?;
            }
        }
        Ok(n)
    })
}
fn parse<T: DeserializeOwned>(r: &mut Request<Incoming>) -> Result<T> {
    if r.method() != "POST" || header(r, "content-type") != "application/json" {
        return Err(bad("请求格式错误"));
    }
    let mut b = Vec::new();
    consume(
        r,
        if r.uri().path() == "/api/jobs" {
            2 << 20
        } else {
            4096
        },
        &mut b,
    )?;
    serde_json::from_slice(&b).map_err(|_| bad("参数错误"))
}
#[derive(Default, Deserialize)]
struct Account {
    Salt: String,
    Key: String,
}
#[derive(Default)]
struct Sessions {
    tokens: HashMap<String, i64>,
    errors: Vec<i64>,
}
type Map = HashMap<String, String>;
struct App {
    dir: PathBuf,
    photos: PathBuf,
    media: PathBuf,
    origin: String,
    account: (Vec<u8>, Vec<u8>),
    sessions: Mutex<Sessions>,
    login_lock: Mutex<()>,
    names: Map,
    aliases: Mutex<Map>,
    ledger: Mutex<monitor::Ledger>,
    jobs: Mutex<jobs::Jobs>,
    uploads: Mutex<()>,
    catalog: Mutex<()>,
    streams: Arc<Semaphore>,
    packing: Arc<Semaphore>,
    stopping: AtomicBool,
    #[cfg_attr(not(unix), allow(dead_code))]
    trial: bool,
}
impl App {
    fn load(dir: PathBuf, origin: String, trial: bool) -> io::Result<Self> {
        let a: Account = read(&dir.join("account.json"))?;
        let salt = STANDARD.decode(a.Salt).unwrap_or_default();
        let key = STANDARD.decode(a.Key).unwrap_or_default();
        if salt.len() != 24 || key.len() != 32 {
            return Err(io::Error::other("必须先配置已有账号"));
        }
        for sub in ["jobs", "clients"] {
            fs::create_dir_all(dir.join(sub))?;
        }
        let (photos, media) = if trial {
            let paths = (dir.join("test-Z"), dir.join("test-Y"));
            fs::create_dir_all(&paths.0)?;
            fs::create_dir_all(&paths.1)?;
            paths
        } else {
            ("/photos".into(), "/media".into())
        };
        let mut names: Map = read(&dir.join("mi-names.json"))?;
        names.retain(|k, v| {
            valid_hex(k, 16)
                && !v.is_empty()
                && v != "*"
                && clean(v) == *v
                && monitor::ident(v).is_none()
        });
        Ok(Self {
            account: (salt, key),
            sessions: Mutex::default(),
            login_lock: Mutex::new(()),
            names,
            aliases: Mutex::new(read(&dir.join("aliases.json"))?),
            ledger: Mutex::new(read(&dir.join("metrics.json"))?),
            jobs: Mutex::new(jobs::Jobs::load(&dir)?),
            uploads: Mutex::new(()),
            catalog: Mutex::new(()),
            streams: Arc::new(Semaphore::new(3)),
            packing: Arc::new(Semaphore::new(1)),
            stopping: AtomicBool::new(false),
            dir,
            photos,
            media,
            origin,
            trial,
        })
    }
    fn note(&self, k: &str, label: &str, detail: &str, level: &str) {
        self.ledger
            .lock()
            .unwrap()
            .note(now(), k, "", label, detail, level)
    }
    fn login(&self, r: &mut Request<Incoming>) -> Result<Resp> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Login {
            password: String,
            setup: bool,
        }
        let Login { password, setup } = parse(r)?;
        if setup {
            return Err(Problem(409, "登录状态已变化，请刷新"));
        }
        if password.len() > 256 || password.trim().chars().count() < 10 {
            return Err(bad("请使用至少 10 个字符的独立密码"));
        }
        let _hold = self
            .login_lock
            .try_lock()
            .map_err(|_| Problem(429, "请稍后再试"))?;
        let t = now();
        {
            let mut m = self.sessions.lock().unwrap();
            m.errors.retain(|v| *v > t - 60);
            if m.errors.len() >= 5 {
                return Err(Problem(429, "请稍后再试"));
            }
        }
        let pass = pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            600000.try_into().unwrap(),
            &self.account.0,
            password.as_bytes(),
            &self.account.1,
        );
        let mut m = self.sessions.lock().unwrap();
        if pass.is_err() {
            m.errors.push(t);
            return Err(Problem(401, "密码错误，请检查后重试"));
        }
        m.errors.clear();
        m.tokens.retain(|_, v| *v > t);
        if m.tokens.len() >= 12 {
            let k = m.tokens.keys().next().unwrap().clone();
            m.tokens.remove(&k);
        }
        let tok = token();
        m.tokens.insert(tok.clone(), t + 43200);
        drop(m);
        self.note("system", "管理员登录", "轻屿面板", "info");
        let mut out = json_resp(json!({"ok":true}));
        set_cookie(&mut out, "qingyu", &tok, 43200);
        Ok(out)
    }
    fn api(self: &Arc<Self>, mut r: Request<Incoming>, dev: &str) -> Result<Resp> {
        let cookie = cookie(&r, "qingyu").to_string();
        let auth = self
            .sessions
            .lock()
            .unwrap()
            .tokens
            .get(&cookie)
            .is_some_and(|e| *e > now());
        match r.uri().path() {
            "/api/login" => self.login(&mut r),
            "/api/session" => Ok(json_resp(json!({"authenticated":auth,"setup":false}))),
            _ if !auth => Err(Problem(401, "请重新登录")),
            "/api/logout" if r.method() == "POST" => {
                self.sessions.lock().unwrap().tokens.remove(&cookie);
                let mut out = json_resp(json!({"ok":true}));
                set_cookie(&mut out, "qingyu", "", 0);
                Ok(out)
            }
            "/api/data" if r.method() == "GET" => Ok(self.snapshot()),
            "/api/alias" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Alias {
                    ID: String,
                    Alias: String,
                }
                let q: Alias = parse(&mut r)?;
                let name = q.Alias.trim();
                if name.chars().count() > 36
                    || clean(name) != name
                    || !self.ledger.lock().unwrap().Devices.contains_key(&q.ID)
                {
                    return Err(bad("请选择已知设备，别名限 36 个字符"));
                }
                let mut m = self.aliases.lock().unwrap();
                let mut next = m.clone();
                if name.is_empty() {
                    next.remove(&q.ID);
                } else {
                    next.insert(q.ID.clone(), name.to_string());
                }
                write(&self.dir.join("aliases.json"), &next)?;
                *m = next;
                self.ledger.lock().unwrap().note(
                    now(),
                    "network",
                    &q.ID,
                    "修改显示名称",
                    "仅在轻屿中生效",
                    "info",
                );
                Ok(json_resp(&*m))
            }
            "/api/jobs" => self.job_api(&mut r),
            "/api/maintenance" => self.maintenance(&mut r),
            "/api/stop" => Err(Problem(403, "路由器服务不支持此操作")),
            "/api/library" => self.library(&mut r, dev),
            "/api/files" | "/api/upload" | "/api/download" | "/api/preview" | "/api/thumb"
            | "/api/package" => self.files(&mut r, dev),
            _ => Err(Problem(404, "未找到")),
        }
    }
    fn maintenance(&self, r: &mut Request<Incoming>) -> Result<Resp> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Cmd {
            Action: String,
            #[serde(default)]
            Confirm: bool,
        }
        let c: Cmd = parse(r)?;
        let b = match c.Action.as_str() {
            "status" => b'Q',
            "start" if c.Confirm => b'A',
            "stop" if c.Confirm => b'S',
            _ => return Err(Problem(403, "操作未确认")),
        };
        #[cfg(unix)]
        if !self.trial {
            use std::os::unix::{fs::MetadataExt, net::UnixStream};
            let root = self.photos.join(".maintenance");
            if fs::symlink_metadata(&root)
                .is_ok_and(|m| m.is_dir() && m.uid() == 0 && m.mode() & 0o777 == 0o700)
            {
                if let Ok(mut s) = UnixStream::connect(root.join("arcane.sock")) {
                    s.set_read_timeout(Some(Duration::from_secs(25)))?;
                    s.write_all(&[b])?;
                    let mut answer = String::new();
                    s.take(16).read_to_string(&mut answer)?;
                    if !matches!(answer.as_str(), "running" | "asleep") {
                        return Err(Problem(503, "无法确认管理服务状态"));
                    }
                    if b != b'Q' {
                        self.note(
                            "system",
                            if b == b'A' {
                                "Arcane · 启动管理服务"
                            } else {
                                "Arcane · 停止管理服务"
                            },
                            "仅影响容器管理界面",
                            "info",
                        )
                    }
                    return Ok(json_resp(json!({"state":answer})));
                }
            }
        }
        let _ = b;
        Ok(json_resp(json!({"state":"manual"})))
    }
}
fn asset(path: &str) -> Resp {
    let path = if path == "/" { "/index.html" } else { path };
    macro_rules! assets {($($file:literal => $mime:literal),*)=>{match path{$(concat!("/",$file)=>Response::builder().header("Content-Type",$mime).body(full(&include_bytes!(concat!("../static/",$file))[..])).unwrap(),)*_=>problem(Problem(404,"未找到"))}}}
    assets!("index.html"=>"text/html; charset=utf-8","base.js"=>"text/javascript","work.js"=>"text/javascript","live.js"=>"text/javascript","gallery.js"=>"text/javascript","transfer.js"=>"text/javascript","base.css"=>"text/css","live.css"=>"text/css","work.css"=>"text/css","gallery.css"=>"text/css","islet.webp"=>"image/webp","Lucide-LICENSE.txt"=>"text/plain")
}
async fn dispatch(
    app: Arc<App>,
    r: Request<Incoming>,
) -> std::result::Result<Resp, std::convert::Infallible> {
    let safe_method = matches!(r.method().as_str(), "GET" | "HEAD");
    let dev = cookie(&r, "qyDevice");
    let fresh = dev.len() != 26;
    let dev = if fresh { token() } else { dev.to_string() };
    let mut out = if header(&r, "host") != app.origin.trim_start_matches("https://")
        || (!safe_method && header(&r, "origin") != app.origin)
        || header(&r, "sec-fetch-site") == "cross-site" && !safe_method
    {
        problem(Problem(403, "仅允许同源操作"))
    } else if r.uri().path().starts_with("/api/") {
        let attach = fresh
            && matches!(
                r.uri().path(),
                "/api/login" | "/api/data" | "/api/library" | "/api/files" | "/api/upload"
            );
        let d = id(&dev);
        let mut res = match tokio::task::spawn_blocking(move || app.api(r, &d)).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => problem(e),
            Err(_) => problem(Problem(500, "服务暂时不可用")),
        };
        if attach && res.status().is_success() {
            set_cookie(&mut res, "qyDevice", &dev, 34560000)
        }
        res
    } else if safe_method {
        asset(r.uri().path())
    } else {
        problem(Problem(405, "请求方式错误"))
    };
    for (k,v) in [("cache-control","no-store"),("x-content-type-options","nosniff"),("x-frame-options","DENY"),("referrer-policy","no-referrer"),("content-security-policy","default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")]{
 out.headers_mut().entry(k).or_insert(hyper::header::HeaderValue::from_static(v));
 }
    Ok(out)
}
fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut dir, mut port, mut trial, mut lan) =
        (PathBuf::from("/private"), 17331u16, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-lan" => lan = true,
            "-trial" => trial = true,
            "-data" => dir = args.next().expect("data").into(),
            "-port" => port = args.next().expect("port").parse().expect("port"),
            _ => return Err(io::Error::other("unknown option")),
        }
    }
    if trial == lan
        || port == 0
        || (!trial && !cfg!(target_os = "linux"))
        || trial && (dir == Path::new("/private") || port == 17331)
    {
        return Err(io::Error::other("invalid mode"));
    }
    let (network, routers) = if trial {
        (
            config::Network {
                listen: std::net::Ipv4Addr::LOCALHOST,
                prefix: 32,
            },
            None,
        )
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let md = fs::symlink_metadata(&dir)?;
            if !md.is_dir() || md.mode() & 0o777 != 0o700 || md.uid() != 0 {
                return Err(io::Error::other("私有目录须归 root 所有且权限为 0700"));
            }
        }
        (config::Network::load(&dir)?, config::Routers::load(&dir)?)
    };
    let host = network.listen;
    let crt = CertificateDer::pem_file_iter(dir.join("server.crt"))
        .map_err(io::Error::other)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(io::Error::other)?;
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).map_err(io::Error::other)?;
    // Use the small ring provider for this ARM64 musl target.
    #[allow(deprecated)]
    let conf = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(io::Error::other)?
    .with_no_client_auth()
    .with_single_cert(crt, key)
    .map_err(io::Error::other)?;
    let app = Arc::new(App::load(dir, format!("https://{host}:{port}"), trial)?);
    let tls = TlsAcceptor::from(Arc::new(conf));
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(16)
        .thread_keep_alive(Duration::from_secs(3))
        .build()?
        .block_on(async move {
            let l = tokio::net::TcpListener::bind((host, port)).await?;
            if !trial {
                monitor::start(&app, routers);
                jobs::schedule(&app);
            }
            #[cfg(unix)]
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
            let sem = Arc::new(Semaphore::new(12));
            let serve = async {
                loop {
                    let Ok((socket, addr)) = l.accept().await else {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    if !network.allows(addr.ip()) {
                        continue;
                    }
                    let Ok(slot) = sem.clone().try_acquire_owned() else {
                        continue;
                    };
                    let _ = socket.set_nodelay(true);
                    let (tls, app) = (tls.clone(), app.clone());
                    tokio::spawn(async move {
                        let _slot = slot;
                        let Ok(Ok(io)) =
                            tokio::time::timeout(Duration::from_secs(6), tls.accept(socket)).await
                        else {
                            return;
                        };
                        let io = TokioIo::new(IdleDeadline::new(io));
                        let _ = hyper::server::conn::http1::Builder::new()
                            .timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(12))
                            .max_buf_size(32768)
                            .serve_connection(
                                io,
                                hyper::service::service_fn(move |r| dispatch(app.clone(), r)),
                            )
                            .await;
                    });
                }
            };
            #[cfg(unix)]
            tokio::select! {_ = serve=>{},_ = term.recv()=>{},_ = tokio::signal::ctrl_c()=>{}}
            #[cfg(not(unix))]
            tokio::select! {_ = serve=>{},_ = tokio::signal::ctrl_c()=>{}}
            app.stopping.store(true, Ordering::Relaxed);
            if !trial {
                app.save_ledger()?
            }
            Ok(())
        })
}
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
// Reset on progress, so a large download can outlive the idle timeout.
struct IdleDeadline<T> {
    inner: T,
    deadline: Pin<Box<tokio::time::Sleep>>,
}
impl<T> IdleDeadline<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            deadline: Box::pin(tokio::time::sleep(Duration::from_secs(90))),
        }
    }
    fn check<R>(
        &mut self,
        cx: &mut Context<'_>,
        result: Poll<io::Result<R>>,
    ) -> Poll<io::Result<R>> {
        if result.is_ready() {
            self.deadline
                .as_mut()
                .reset(tokio::time::Instant::now() + Duration::from_secs(90))
        } else if self.deadline.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
        }
        result
    }
}
impl<T: AsyncRead + Unpin> AsyncRead for IdleDeadline<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let v = Pin::new(&mut self.inner).poll_read(cx, buf);
        self.check(cx, v)
    }
}
impl<T: AsyncWrite + Unpin> AsyncWrite for IdleDeadline<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let v = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.check(cx, v)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
