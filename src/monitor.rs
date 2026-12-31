use super::*;
use chrono::{DateTime, FixedOffset};
use std::collections::HashSet;

pub fn vec_or_empty<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}
macro_rules! schema{($name:ident {$($tt:tt)*})=>{#[derive(Serialize,Deserialize,Default)]#[serde(default)]pub struct $name{$($tt)*}}}
schema!(Router {
    Name: String,
    RAM: i64,
    Used: i64,
    CPU: i64,
    Uptime: i64,
    UpRate: i64,
    DownRate: i64,
    Last: i64,
    Err: String
});
schema!(Volume {
    Hour: i64,
    Up: i64,
    Down: i64,
    Seconds: i64
});
schema!(Device{ID:String,Name:String,Original:String,Host:String,Node:String,Link:String,Tail:String,IP:String,Online:bool,Seen:i64,Since:i64,First:i64,Missing:i64,Offline:i64,Miss:i32,Up:i64,Down:i64,UpRate:i64,DownRate:i64,#[serde(deserialize_with="vec_or_empty")] Hours:Vec<Volume>});
schema!(Event {
    T: i64,
    Kind: String,
    Target: String,
    Label: String,
    Detail: String,
    Level: String
});
schema!(Point {
    T: i64,
    MainMem: i64,
    LeafMem: i64,
    CPU: i64,
    Up: i64,
    Down: i64,
    Count: i64
});
schema!(Ledger{Storage:V,Main:Router,Leaf:Router,pub Devices:HashMap<String,Device>,#[serde(deserialize_with="vec_or_empty")]Trend:Vec<Point>,#[serde(deserialize_with="vec_or_empty")]Events:Vec<Event>,First:i64,Last:i64,LastErr:String});

pub fn china(t: i64) -> DateTime<FixedOffset> {
    DateTime::from_timestamp(t, 0)
        .unwrap_or_default()
        .with_timezone(&FixedOffset::east_opt(28800).unwrap())
}
fn txt(v: &V) -> &str {
    v.as_str().unwrap_or("").trim()
}
fn num(v: &V) -> f64 {
    v.as_f64()
        .or_else(|| txt(v).parse().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(-1.)
}
fn stat(v: &V) -> i64 {
    let x = num(v);
    if (0.0..=(1u64 << 60) as f64).contains(&x) {
        x as i64
    } else {
        -1
    }
}
fn pct(v: &V) -> i64 {
    let mut x = num(v);
    if !(0.0..=100.0).contains(&x) {
        return -1;
    }
    if x <= 1. {
        x *= 100.
    }
    x.round() as i64
}
pub fn ident(mac: &str) -> Option<String> {
    let s = mac.replace([':', '-'], "").to_ascii_lowercase();
    valid_hex(&s, 12).then(|| id(&s))
}
fn quoted<'a>(s: &'a str, k: &str, symbol: char) -> Option<&'a str> {
    s.match_indices(k).find_map(|(i, _)| {
        s[i + k.len()..]
            .trim_start()
            .strip_prefix(symbol)?
            .trim_start()
            .strip_prefix('\'')?
            .split_once('\'')
            .map(|(s, _)| s)
    })
}
type Query<T> = std::result::Result<T, &'static str>;
struct Client {
    ip: std::net::Ipv4Addr,
    model: &'static str,
    pw: String,
    http: ureq::Agent,
    token: String,
    wait: i64,
    denied: bool,
}
impl Client {
    fn new(cfg: config::Endpoint) -> Self {
        let http = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(6)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self {
            ip: cfg.address,
            model: cfg.model.hardware(),
            pw: cfg.password,
            http,
            token: String::new(),
            wait: 0,
            denied: false,
        }
    }
    fn request(&mut self, path: &str, form: Option<String>) -> Query<Vec<u8>> {
        let root = format!("http://{}/cgi-bin/luci/", self.ip);
        let mut url = format!("{root}{path}");
        for _ in 0..4 {
            let mut r = match &form {
                Some(b) => self
                    .http
                    .post(&url)
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .send(b.as_str()),
                None => self.http.get(&url).call(),
            }
            .map_err(|_| "管理页连接异常")?;
            match r.status().as_u16() {
                200 => {
                    return r
                        .body_mut()
                        .with_config()
                        .limit(2 << 20)
                        .read_to_vec()
                        .map_err(|_| "响应不完整")
                }
                301..=303 if path == "web" => {
                    let target = r
                        .headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .ok_or("管理页地址异常")?;
                    url = if target.starts_with("/cgi-bin/luci/") {
                        format!("http://{}{target}", self.ip)
                    } else if target.starts_with(&root) {
                        target.into()
                    } else {
                        return Err("管理页地址异常");
                    };
                }
                401 | 403 | 302 => {
                    self.token.clear();
                    return Err("会话失效");
                }
                _ => return Err("管理页响应异常"),
            }
        }
        Err("重定向异常")
    }
    fn fetch(&mut self, path: &str, form: Option<String>) -> Query<V> {
        serde_json::from_slice(&self.request(path, form)?).map_err(|_| "管理页响应格式异常")
    }
    fn login(&mut self) -> Query<()> {
        if self.denied {
            return Err("登录被拒绝，检查凭据后重启应用");
        }
        if now() < self.wait {
            return Err("等待重连");
        }
        self.wait = now() + 300;
        let page = self.request("web", None)?;
        let html = String::from_utf8_lossy(&page);
        let key = quoted(&html, "key", ':')
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .ok_or("无法读取管理页配置")?;
        let dev = quoted(&html, "deviceId", '=')
            .filter(|s| s.len() <= 64)
            .ok_or("无法读取客户端配置")?;
        let info = self.fetch("api/xqsystem/init_info", None)?;
        let hw = txt(&info["hardware"]).to_ascii_uppercase();
        if !(if self.model == "RD04" {
            hw.starts_with(self.model)
        } else {
            hw == self.model
        }) {
            return Err("当前网络的硬件型号不符，已跳过登录");
        }
        let mode = stat(&info["newEncryptMode"]);
        if num(&info["code"]) != 0. || !matches!(mode, 0 | 1) {
            return Err("登录模式未知");
        }
        let hash = |s: &str| {
            if mode == 1 {
                hex(digest::digest(&digest::SHA256, s.as_bytes()).as_ref())
            } else {
                use sha1::Digest;
                hex(&sha1::Sha1::digest(s.as_bytes()))
            }
        };
        let nonce = format!("0_{dev}_{}_{}", now(), u32::from_ne_bytes(random()) % 10000);
        let pw = &self.pw;
        let pwd = hash(&format!("{}{}", nonce, hash(&format!("{pw}{key}"))));
        let form = form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("username", "admin"),
                ("logtype", "2"),
                ("nonce", &nonce),
                ("password", &pwd),
            ])
            .finish();
        let v = self.fetch("api/xqsystem/login", Some(form))?;
        let tk = txt(&v["token"]);
        if num(&v["code"]) != 0.
            || !(8..=128).contains(&tk.len())
            || !tk
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_'))
        {
            self.denied = true;
            return Err("路由器拒绝登录，已停止自动尝试");
        }
        self.token = tk.into();
        Ok(())
    }
    fn get(&mut self, path: &str) -> Query<V> {
        if self.token.is_empty() {
            self.login()?
        }
        let value = self.fetch(&format!(";stok={}/api/{path}", self.token), None)?;
        match stat(&value["code"]) {
            0 => Ok(value),
            401 | 403 => {
                self.token.clear();
                Err("会话过期")
            }
            _ => Err("管理接口状态异常"),
        }
    }
}
fn rows(v: &V) -> impl Iterator<Item = &V> {
    v["list"].as_array().into_iter().flatten()
}
fn retain_tail<T>(v: &mut Vec<T>, n: usize) {
    if v.len() > n {
        v.drain(..v.len() - n);
    }
}
impl Ledger {
    pub fn note(&mut self, t: i64, k: &str, target: &str, label: &str, detail: &str, level: &str) {
        self.Events.push(Event {
            T: t,
            Kind: k.into(),
            Target: target.into(),
            Label: clean(label),
            Detail: detail.into(),
            Level: level.into(),
        });
        retain_tail(&mut self.Events, 600)
    }
    fn router(&mut self, main: bool, data: Query<V>, t: i64) -> bool {
        let name = if main {
            self.Main.Name.clone()
        } else {
            self.Leaf.Name.clone()
        };
        let r = if main { &mut self.Main } else { &mut self.Leaf };
        let issue = !r.Err.is_empty();
        let v = match data {
            Ok(v) => v,
            Err(e) => {
                r.Err = e.to_string();
                if !issue {
                    self.note(t, "system", "", &format!("{name} · 采集暂中断"), e, "warn")
                }
                return false;
            }
        };
        let old = r.Uptime;
        r.Uptime = stat(&v["upTime"]);
        r.Last = t;
        r.Err.clear();
        r.RAM = txt(&v["mem"]["total"])
            .trim_end_matches("MB")
            .parse()
            .unwrap_or(0);
        let p = pct(&v["mem"]["usage"]);
        r.Used = if r.RAM > 0 && p >= 0 {
            (r.RAM * p + 50) / 100
        } else {
            -1
        };
        r.CPU = pct(&v["cpu"]["load"]);
        r.UpRate = stat(&v["wan"]["upspeed"]);
        r.DownRate = stat(&v["wan"]["downspeed"]);
        let reset = old > 0 && r.Uptime >= 0 && r.Uptime + 3 < old;
        if issue {
            self.note(
                t,
                "system",
                "",
                &format!("{name} · 采集恢复"),
                "已收到新的状态数据",
                "ok",
            )
        }
        if reset {
            self.note(
                t,
                "system",
                "",
                &format!("{name} · 运行时间回退"),
                "重建流量基线，不累加重启前后的差值",
                "warn",
            )
        }
        reset
    }
    fn apply(
        &mut self,
        data: Query<V>,
        peers: &HashSet<String>,
        bands: &HashMap<String, i64>,
        t: i64,
        reboot: bool,
    ) {
        let fresh: HashMap<_, _> = data
            .as_ref()
            .ok()
            .into_iter()
            .flat_map(rows)
            .filter(|a| {
                num(&a["isap"]) != 1. && num(&a["online"]) != 0. && a["statistics"].is_object()
            })
            .filter_map(|a| Some((ident(txt(&a["mac"]))?, a)))
            .collect();
        if fresh.is_empty() {
            if self.LastErr.is_empty() {
                self.note(
                    t,
                    "system",
                    "",
                    "设备列表采集暂停",
                    "保留上次状态，不推断设备离线",
                    "warn",
                )
            }
            self.LastErr = data.err().unwrap_or("本轮未取得有效设备列表").into();
            return;
        }
        let gap = self.Last > 0
            && (!self.LastErr.is_empty() || t <= self.Last || t - self.Last > 180 || reboot);
        if gap {
            self.note(
                t,
                "system",
                "",
                "设备采集恢复",
                "采集中断期间不推测流量和准确断开时间",
                "info",
            )
        }
        self.LastErr.clear();
        if self.First == 0 {
            self.First = t
        }
        for (id, a) in fresh {
            let st = &a["statistics"];
            let first = !self.Devices.contains_key(&id);
            let mut d = self.Devices.remove(&id).unwrap_or_else(|| Device {
                ID: id.clone(),
                First: t,
                Up: -1,
                Down: -1,
                ..Default::default()
            });
            d.Original = clean(txt(&a["origin_name"]));
            d.Host = clean(txt(&a["hostname"]));
            d.Tail = txt(&a["mac"]).replace([':', '-'], "")[8..].to_ascii_uppercase();
            d.IP = clean(txt(&st["ip"]));
            if d.IP.is_empty() {
                d.IP = clean(txt(&a["ip"]))
            }
            d.Name = [txt(&a["name"]), &d.Host, &d.Original]
                .into_iter()
                .find(|s| !s.is_empty() && *s != "*" && ident(s).is_none())
                .map(clean)
                .unwrap_or_else(|| format!("设备 {}", id[..5].to_uppercase()));
            let kind = txt(&a["type"]);
            let via_node = !self.Leaf.Name.is_empty()
                && (peers.contains(&id) || !txt(&a["parent"]).is_empty() || kind == "ap");
            let loc = if via_node || self.Main.Name == "BE7000" {
                "BE7000"
            } else {
                "AX1500"
            };
            let dur = stat(&st["online"]);
            let since = if (0..t).contains(&dur) { t - dur } else { 0 };
            let reconnect = d.Online && d.Since > 0 && since > d.Since + 15 && !gap;
            let (up, down) = (stat(&st["upload"]), stat(&st["download"]));
            if first {
                self.note(
                    t,
                    "network",
                    &id,
                    &format!("{} · 首次观测", d.Name),
                    &format!("{loc} · 首次发现不代表刚刚上线"),
                    "info",
                )
            } else if !d.Online || reconnect {
                self.note(
                    t,
                    "network",
                    &id,
                    &format!("{} · 再次在线", d.Name),
                    &format!("{loc} · 观测到连接恢复或在线时长重置"),
                    "ok",
                )
            } else if !d.Node.is_empty() && d.Node != loc {
                self.note(
                    t,
                    "network",
                    &id,
                    &format!("{} · 接入节点变化", d.Name),
                    &format!("{} → {loc}", d.Node),
                    "info",
                )
            }
            if !gap
                && d.Online
                && !reconnect
                && d.Miss == 0
                && [d.Up, d.Down, up, down].iter().all(|n| *n >= 0)
            {
                if up < d.Up || down < d.Down {
                    self.note(
                        t,
                        "network",
                        &id,
                        &format!("{} · 计数回退", d.Name),
                        "重新建立基线，不把回退记为流量",
                        "info",
                    )
                } else if (1..=180).contains(&(t - d.Seen)) {
                    let h = t / 3600;
                    if !d.Hours.last().is_some_and(|x| x.Hour == h) {
                        d.Hours.push(Volume {
                            Hour: h,
                            ..Default::default()
                        })
                    }
                    let v = d.Hours.last_mut().unwrap();
                    v.Up += up - d.Up;
                    v.Down += down - d.Down;
                    v.Seconds += t - d.Seen;
                    retain_tail(&mut d.Hours, 168);
                }
            }
            d.Seen = t;
            d.Online = true;
            d.Since = since;
            d.Miss = 0;
            d.Missing = 0;
            d.Node = loc.into();
            d.Link = match bands.get(&id) {
                Some(1) => "2.4 GHz",
                Some(2) => "5 GHz",
                _ => match kind {
                    "wifi" => "无线",
                    "line" => "有线",
                    "ap" => "Mesh",
                    _ => "",
                },
            }
            .into();
            d.Up = up;
            d.Down = down;
            d.UpRate = stat(&st["upspeed"]);
            d.DownRate = stat(&st["downspeed"]);
            self.Devices.insert(id, d);
        }
        let mut notes = vec![];
        self.Devices.retain(|_, d| {
            if t - d.Seen > 604800 {
                return false;
            }
            if d.Seen != t && d.Online {
                if gap || d.Miss == 0 {
                    d.Miss = 0;
                    d.Missing = t
                }
                d.Miss += 1;
                if d.Miss >= 2 {
                    d.Online = false;
                    d.Offline = d.Missing;
                    d.UpRate = -1;
                    d.DownRate = -1;
                    notes.push((
                        d.ID.clone(),
                        format!("{} · 确认离线", d.Name),
                        format!(
                            "连续两轮未见，上次在线 {}，首次未见 {}",
                            china(d.Seen).format("%m-%d %T"),
                            china(d.Offline).format("%m-%d %T")
                        ),
                    ))
                }
            }
            true
        });
        for (id, label, detail) in notes {
            self.note(t, "network", &id, &label, &detail, "warn")
        }
        self.Last = t;
    }
}
impl App {
    pub fn save_ledger(&self) -> io::Result<()> {
        write(
            &self.dir.join("metrics.json"),
            &*self.ledger.lock().unwrap(),
        )
    }
    pub fn snapshot(&self) -> Resp {
        let jobs = self.jobs.lock().unwrap().list();
        let aliases = self.aliases.lock().unwrap().clone();
        let m = mem("/proc/meminfo");
        let proc = mem("/proc/self/status");
        let l = self.ledger.lock().unwrap();
        let mut devices: Vec<_> = l.Devices.values().collect();
        devices.sort_by_key(|d| &d.Name);
        // Serialize directly, without constructing a second JSON tree for the history.
        #[derive(Serialize)]
        struct View<'a> {
            Main: &'a Router,
            Leaf: &'a Router,
            Devices: Vec<&'a Device>,
            Trend: &'a [Point],
            Events: &'a [Event],
            First: i64,
            Last: i64,
            Error: &'a str,
            Interval: i64,
            RSS: i64,
            Anon: i64,
            SystemMemory: &'a HashMap<String, i64>,
            Version: &'a str,
            Storage: &'a V,
        }
        #[derive(Serialize)]
        struct Payload<'a> {
            data: View<'a>,
            aliases: Map,
            miNames: &'a Map,
            jobs: Vec<jobs::Job>,
            lan: bool,
            available: i64,
        }
        let data = View {
            Main: &l.Main,
            Leaf: &l.Leaf,
            Devices: devices,
            Trend: &l.Trend[l.Trend.len().saturating_sub(32)..],
            Events: &l.Events,
            First: l.First,
            Last: l.Last,
            Error: &l.LastErr,
            Interval: 120,
            RSS: proc.get("VmRSS").copied().unwrap_or(0),
            Anon: proc.get("RssAnon").copied().unwrap_or(0),
            SystemMemory: &m,
            Version: "0.5.0 · Rust",
            Storage: &l.Storage,
        };
        json_resp(Payload {
            data,
            aliases,
            miNames: &self.names,
            jobs,
            lan: !self.trial,
            available: m.get("MemAvailable").copied().unwrap_or(0) / 1024,
        })
    }
}
pub fn start(app: &Arc<App>, routers: Option<config::Routers>) {
    let app = app.clone();
    {
        let mut l = app.ledger.lock().unwrap();
        l.Storage = media::storage(&app);
        let name = routers.as_ref().map_or("", |c| c.primary.model.name());
        let leaf = routers
            .as_ref()
            .and_then(|c| c.node.as_ref())
            .map_or("", |r| r.model.name());
        if l.Main.Name != name || l.Leaf.Name != leaf || routers.is_none() {
            l.Main = Router {
                Name: name.into(),
                ..Router::default()
            };
            l.Leaf = Router {
                Name: leaf.into(),
                ..Router::default()
            };
            l.Last = 0;
            l.First = 0;
            l.LastErr.clear();
            l.Trend.clear();
            l.Devices.clear();
        }
    }
    std::thread::spawn(move || {
        let Some(cfg) = routers else {
            // Disk usage and the local log are independent of router access.
            loop {
                std::thread::sleep(Duration::from_secs(600));
                app.ledger.lock().unwrap().Storage = media::storage(&app);
                if app.save_ledger().is_err() {
                    eprintln!("日志写入失败")
                }
            }
        };
        let mut main = Client::new(cfg.primary);
        let mut leaf = cfg.node.map(Client::new);
        for i in (0..5).cycle() {
            let begin = Instant::now();
            let a = main.get("misystem/status");
            let list = match &a {
                Ok(_) => main.get("xqsystem/device_list"),
                Err(e) => Err(*e),
            };
            let mut bands = HashMap::new();
            let mut peers = HashSet::new();
            let mut wifi = |client: &mut Client, is_leaf: bool| {
                if let Ok(w) = client.get("xqnetwork/wifi_connect_devices") {
                    for v in rows(&w) {
                        if let Some(k) = ident(txt(&v["mac"])) {
                            if is_leaf {
                                peers.insert(k.clone());
                            }
                            bands.insert(k, stat(&v["wifiIndex"]));
                        }
                    }
                }
            };
            if list.is_ok() {
                wifi(&mut main, false)
            }
            let b = leaf.as_mut().map(|client| {
                let result = client.get("misystem/status");
                if result.is_ok() {
                    wifi(client, true)
                }
                result
            });
            let t = now();
            {
                let mut l = app.ledger.lock().unwrap();
                let (ok_a, ok_b) = (a.is_ok(), b.as_ref().is_some_and(|r| r.is_ok()));
                let reset = l.router(true, a, t);
                if let Some(result) = b {
                    l.router(false, result, t);
                }
                l.apply(list, &peers, &bands, t, reset);
                let p = Point {
                    T: t,
                    MainMem: if ok_a { l.Main.Used } else { -1 },
                    LeafMem: if ok_b { l.Leaf.Used } else { -1 },
                    CPU: if ok_b {
                        l.Leaf.CPU
                    } else if leaf.is_none() && ok_a {
                        l.Main.CPU
                    } else {
                        -1
                    },
                    Up: if ok_a { l.Main.UpRate } else { -1 },
                    Down: if ok_a { l.Main.DownRate } else { -1 },
                    Count: if l.Last == t {
                        l.Devices.values().filter(|d| d.Seen == t).count() as i64
                    } else {
                        -1
                    },
                };
                l.Trend.push(p);
                retain_tail(&mut l.Trend, 720);
                if i == 0 {
                    l.Storage = media::storage(&app)
                }
            }
            if i == 0 && app.save_ledger().is_err() {
                eprintln!("历史数据写入失败")
            }
            std::thread::sleep(Duration::from_secs(120).saturating_sub(begin.elapsed()));
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    fn list(t: i64, n: i64, both: bool) -> V {
        let mut list = vec![
            json!({"mac":"02:00:00:00:00:01","hostname":"sample","statistics":{"upload":n,"download":n*2,"online":t-1000}}),
        ];
        if both {
            list.push(json!({"mac":"02:00:00:00:00:02","name":"other","statistics":{"upload":42,"download":1024,"online":t-990}}))
        }
        json!({"list":list})
    }
    #[test]
    fn counters() {
        let mut l = Ledger::default();
        let peers = HashSet::new();
        let bands = HashMap::new();
        let a = ident("02-00-00-00-00-01").unwrap();
        let b = ident("02:00:00:00:00:02").unwrap();
        l.apply(Ok(list(1200, 40, true)), &peers, &bands, 1200, false);
        l.apply(Ok(list(1320, 45, true)), &peers, &bands, 1320, false);
        assert_eq!(l.Devices[&a].Hours[0].Up, 5);
        l.apply(Ok(list(1440, 3, true)), &peers, &bands, 1440, false);
        l.apply(Ok(list(1560, 9, true)), &peers, &bands, 1560, true);
        l.apply(Ok(json!({"list":[]})), &peers, &bands, 1680, false);
        assert!(l.Devices[&b].Online);
        l.apply(Ok(list(1800, 60, false)), &peers, &bands, 1800, false);
        assert!(l.Devices[&b].Online);
        assert_eq!(l.Devices[&a].Hours[0].Down, 10);
        l.apply(Ok(list(1920, 65, false)), &peers, &bands, 1920, false);
        assert!(!l.Devices[&b].Online);
        assert_eq!(l.Devices[&b].Offline, 1800);
        let saved = serde_json::to_vec(&l).unwrap();
        let restored: Ledger = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.Devices[&a].Hours[0].Up, 10);
    }
    #[test]
    fn previous_schema() {
        let l: Ledger =
            serde_json::from_str(r#"{"Devices":{"x":{"Hours":null}},"Events":null,"Trend":null}"#)
                .unwrap();
        assert!(l.Devices["x"].Hours.is_empty());
        assert_eq!(quoted("deviceId = ''", "deviceId", '='), Some(""));
    }
}
