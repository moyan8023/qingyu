use super::*;
use chrono::{Datelike, Timelike};
use std::thread;

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Job {
    ID: String,
    Name: String,
    Lang: String,
    Cron: String,
    Status: String,
    Output: String,
    Enabled: bool,
    Last: i64,
    Duration: i64,
    Minute: i64,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Action {
    Action: String,
    ID: String,
    Name: String,
    Source: String,
    Cron: String,
    Enabled: bool,
}
pub struct Jobs {
    dir: PathBuf,
    items: HashMap<String, Job>,
    running: String,
}
impl Jobs {
    pub fn load(root: &Path) -> io::Result<Self> {
        let dir = root.join("jobs");
        let mut items: HashMap<String, Job> = read(&dir.join("index.json"))?;
        for (k, v) in &mut items {
            if k != &v.ID
                || k.is_empty()
                || !k
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || x == b'-' || x == b'_')
                || !matches!(v.Lang.as_str(), "py" | "js")
            {
                return Err(io::Error::other("invalid job data"));
            }
            if v.Status == "运行中" {
                v.Status = "已中断".into()
            }
        }
        Ok(Self {
            dir,
            items,
            running: String::new(),
        })
    }
    pub fn list(&self) -> Vec<Job> {
        let mut v: Vec<_> = self
            .items
            .values()
            .map(|j| {
                let mut item = j.clone();
                item.Output.clear();
                item
            })
            .collect();
        v.sort_by_key(|j| j.Name.clone());
        v
    }
    fn save(&self) -> io::Result<()> {
        write(&self.dir.join("index.json"), &self.items)
    }
    fn path(&self, j: &Job) -> PathBuf {
        self.dir.join(format!("{}.{}", j.ID, j.Lang))
    }
    fn start(&mut self, app: &Arc<App>, key: &str, auto: bool, t: i64) -> Result<()> {
        if !self.running.is_empty() {
            return Err(bad("另一脚本正在运行，请稍后重试"));
        }
        let mut j = self.items.get(key).ok_or(bad("脚本不存在"))?.clone();
        if !j.Enabled {
            return Err(bad("请先启用脚本"));
        }
        if !cfg!(target_os = "linux") || app.stopping.load(Ordering::Relaxed) {
            return Err(bad("请在路由器面板中运行"));
        }
        if avail() < 72 * 1024 {
            return Err(bad("可用内存低于安全余量，本轮暂停"));
        }
        j.Status = "运行中".into();
        j.Output.clear();
        j.Last = t;
        j.Minute = t / 60;
        j.Duration = 0;
        let old = self.items.insert(key.into(), j.clone()).unwrap();
        if let Err(e) = self.save() {
            self.items.insert(key.into(), old);
            return Err(e.into());
        }
        self.running = key.into();
        let why = if auto { "定时执行" } else { "手动执行" };
        app.note(
            "scripts",
            &format!("{} · {why}", j.Name),
            "单任务，限时 120 秒",
            "info",
        );
        let path = self.path(&j);
        let app = app.clone();
        thread::spawn(move || {
            let t = Instant::now();
            let (output, status) = run(&path, &j.Lang)
                .unwrap_or_else(|_| ("无法准备脚本或启动解释器".into(), "启动失败"));
            let mut set = app.jobs.lock().unwrap();
            set.running.clear();
            let elapsed = t.elapsed().as_millis() as i64;
            if let Some(item) = set.items.get_mut(&j.ID) {
                item.Output = output;
                item.Status = status.into();
                item.Duration = elapsed;
            }
            if set.save().is_err() {
                eprintln!("脚本状态写入失败")
            }
            app.note(
                "scripts",
                &format!("{} · {status}", j.Name),
                &format!("{why} · {elapsed} ms"),
                if status == "成功" { "ok" } else { "warn" },
            );
        });
        Ok(())
    }
}
impl App {
    pub fn job_api(self: &Arc<Self>, r: &mut Request<Incoming>) -> Result<Resp> {
        let a: Action = parse(r)?;
        let mut set = self.jobs.lock().unwrap();
        if a.Action == "import" {
            let lang = a
                .Name
                .rsplit_once('.')
                .map(|(_, s)| s.to_ascii_lowercase())
                .unwrap_or_default();
            if set.items.len() >= 80
                || a.Source.is_empty()
                || a.Source.len() > 256 * 1024
                || a.Source.contains('\0')
                || !matches!(lang.as_str(), "js" | "py")
                || !safe(&a.Name)
                || clean(&a.Name) != a.Name
            {
                return Err(bad(
                    "请选择不超过 256 KB 的 UTF-8 .py 或 .js 文件，最多 80 项",
                ));
            }
            if set
                .items
                .values()
                .any(|v| v.Name.to_lowercase() == a.Name.to_lowercase())
            {
                return Err(bad("已有同名脚本，请先改名"));
            }
            let j = Job {
                ID: token(),
                Name: a.Name,
                Lang: lang,
                Status: "未运行".into(),
                ..Default::default()
            };
            let path = set.path(&j);
            let mut f = File::create_new(&path)?;
            f.write_all(a.Source.as_bytes())?;
            f.sync_all()?;
            drop(f);
            set.items.insert(j.ID.clone(), j.clone());
            if let Err(e) = set.save() {
                set.items.remove(&j.ID);
                let _ = fs::remove_file(path);
                return Err(e.into());
            }
            self.note(
                "scripts",
                &format!("{} · 已导入", j.Name),
                "默认禁用，确认来源后再启用",
                "info",
            );
        } else {
            let old = set.items.get(&a.ID).ok_or(bad("脚本不存在"))?.clone();
            if a.Action == "info" {
                let src = fs::read_to_string(set.path(&old))?;
                return Ok(json_resp(json!({"item":old,"source":src})));
            }
            if set.running == a.ID {
                return Err(bad("请等待当前运行结束"));
            }
            if a.Action == "run" {
                set.start(self, &a.ID, false, now())?;
                return Ok(json_resp(set.list()));
            }
            let mut v = old.clone();
            let label = match a.Action.as_str() {
                "enable" => {
                    v.Enabled = a.Enabled;
                    if a.Enabled {
                        "已启用"
                    } else {
                        "已禁用"
                    }
                }
                "delete" => "已删除",
                "schedule" => {
                    v.Cron = a.Cron.split_whitespace().collect::<Vec<_>>().join(" ");
                    if v.Cron.len() > 100 || !v.Cron.is_empty() && cron(&v.Cron, now()).is_none() {
                        return Err(bad("请输入五段数字 Cron，检查取值范围和步长"));
                    }
                    "已更新计划"
                }
                _ => return Err(bad("未知操作")),
            };
            if a.Action == "delete" {
                set.items.remove(&a.ID);
            } else {
                set.items.insert(a.ID.clone(), v.clone());
            }
            if let Err(e) = set.save() {
                set.items.insert(a.ID, old);
                return Err(e.into());
            }
            if a.Action == "delete" {
                let _ = fs::remove_file(set.path(&old));
            }
            self.note("scripts", &format!("{} · {label}", v.Name), &v.Cron, "info");
        }
        Ok(json_resp(set.list()))
    }
}
fn cron(s: &str, stamp: i64) -> Option<bool> {
    let f: Vec<_> = s.split_whitespace().collect();
    if f.len() != 5 {
        return None;
    }
    let t = monitor::china(stamp);
    let mut hits = [false; 5];
    let parse = |x: &str| {
        if x.len() <= 2 && x.bytes().all(|b| b.is_ascii_digit()) {
            x.parse::<u32>().ok()
        } else {
            None
        }
    };
    for (i, (min, max, v)) in [
        (0, 59, t.minute()),
        (0, 23, t.hour()),
        (1, 31, t.day()),
        (1, 12, t.month()),
        (0, 7, t.weekday().num_days_from_sunday()),
    ]
    .into_iter()
    .enumerate()
    {
        for part in f[i].split(',') {
            let (range, step) = if let Some((r, z)) = part.split_once('/') {
                (r, parse(z)?)
            } else {
                (part, 1)
            };
            let (lo, hi) = if range == "*" {
                (min, max)
            } else if let Some((a, b)) = range.split_once('-') {
                (parse(a)?, parse(b)?)
            } else if range == part {
                (parse(range)?, parse(range)?)
            } else {
                return None;
            };
            if lo < min || hi > max || lo > hi || step == 0 || step > max - min + 1 {
                return None;
            }
            hits[i] |= (lo..=hi)
                .step_by(step as usize)
                .any(|n| n == v || i == 4 && n == 7 && v == 0);
        }
    }
    let day = if f[2].starts_with('*') || f[4].starts_with('*') {
        hits[2] && hits[4]
    } else {
        hits[2] || hits[4]
    };
    Some(day && hits[0] && hits[1] && hits[3])
}
pub fn schedule(app: &Arc<App>) {
    let app = app.clone();
    thread::spawn(move || {
        while !app.stopping.load(Ordering::Relaxed) {
            {
                let t = now();
                let mut set = app.jobs.lock().unwrap();
                let due: Vec<_> = set
                    .items
                    .values()
                    .filter(|v| {
                        v.Enabled
                            && !v.Cron.is_empty()
                            && v.Minute < t / 60
                            && cron(&v.Cron, t) == Some(true)
                    })
                    .map(|v| v.ID.clone())
                    .collect();
                for key in due {
                    if !set.running.is_empty() && t % 60 < 55 {
                        continue;
                    }
                    if let Err(e) = set.start(&app, &key, true, t) {
                        let item = set.items.get_mut(&key).unwrap();
                        item.Minute = t / 60;
                        app.note("scripts", &format!("{} · 计划跳过", item.Name), e.1, "warn");
                        let _ = set.save();
                    }
                }
            }
            thread::sleep(Duration::from_secs(5))
        }
    });
}
#[cfg(not(target_os = "linux"))]
fn run(_: &Path, _: &str) -> io::Result<(String, &'static str)> {
    Err(io::Error::other("Linux only"))
}
#[cfg(target_os = "linux")]
fn run(src: &Path, lang: &str) -> io::Result<(String, &'static str)> {
    use std::{
        os::unix::{fs::PermissionsExt, process::CommandExt},
        process::{Command, Stdio},
    };
    let dir = tempfile::Builder::new()
        .prefix("qy-job-")
        .tempdir_in("/tmp")?;
    let file = dir.path().join(format!("main.{lang}"));
    fs::copy(src, &file)?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444))?;
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755))?;
    let mut cmd = if lang == "py" {
        let mut c = Command::new("/usr/local/bin/python3");
        c.args(["-I", "-B", "-u", "main.py"]);
        c
    } else {
        let mut c = Command::new("/usr/local/bin/node");
        c.args(["--max-old-space-size=28", "--v8-pool-size=1", "main.js"]);
        c
    };
    let (reader, writer) = io::pipe()?;
    cmd.current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("TZ", "CST-8")
        .env("LANG", "C.UTF-8")
        .env("UV_THREADPOOL_SIZE", "1")
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0);
    // Only async-signal-safe system calls between fork and exec. Do not inherit root groups.
    unsafe {
        cmd.pre_exec(|| {
            if libc::syscall(libc::SYS_setgroups, 0, 0) != 0
                || libc::syscall(libc::SYS_setgid, 60510) != 0
                || libc::syscall(libc::SYS_setuid, 60510) != 0
                || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0
            {
                return Err(io::Error::last_os_error());
            }
            libc::setpriority(libc::PRIO_PROCESS, 0, 12);
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    drop(cmd);
    let pid = child.id() as i32;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut reader = reader;
        let mut b = [0u8; 4096];
        let mut log = Vec::new();
        while let Ok(n) = reader.read(&mut b) {
            if n == 0 {
                break;
            }
            log.extend_from_slice(&b[..n.min(12288 - log.len())]);
        }
        let _ = tx.send(log);
    });
    let start = Instant::now();
    let mut check = Instant::now();
    let status = loop {
        if let Some(e) = child.try_wait()? {
            break if e.success() {
                "成功"
            } else {
                "执行失败"
            };
        }
        if start.elapsed().as_secs() >= 120 {
            break "已超时";
        }
        if check.elapsed().as_secs() >= 1 {
            if avail() < 48 * 1024 {
                break "内存保护";
            }
            check = Instant::now()
        }
        thread::sleep(Duration::from_millis(80));
    };
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.wait();
    let log = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let mut msg = String::from_utf8_lossy(&log).into_owned();
    if log.len() >= 12288 {
        msg.push_str("\n… 已截断")
    }
    Ok((msg, status))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock() {
        let t = chrono::DateTime::parse_from_rfc3339("2026-12-30T09:00:00+08:00")
            .unwrap()
            .timestamp();
        for s in ["0 9 * * 1-5", "*/15 8-10 * * *", "0 9 1 12 3"] {
            assert_eq!(cron(s, t), Some(true))
        }
        assert_eq!(cron("0 9 * * 7", t), Some(false));
        for s in ["60 * * * *", "*/0 * * * *", "5/2 * * * *", "0 9 * 14 *"] {
            assert_eq!(cron(s, t), None)
        }
    }
}
