//! On-demand SSD directory snapshots. Never accept filesystem paths from a media URL.
//! Each P/S cursor points at a JSON line within the current browser/shared index.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, BufWriter},
};

const PAGE: usize = 48;
const MAX_DEPTH: usize = 12;
const MAX_ENTRIES: usize = 50000;
const MAX_LINE: u64 = 16384;
const SHARED: &str = "shared";
const SHARE_FOLDER: &str = "共享";
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Query {
    refresh: bool,
    scope: String,
    folder: String,
    day: String,
    category: String,
    cursor: String,
    oldest: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct Counts {
    skipped: usize,
    scanned: i64,
}
#[derive(Default)]
struct Scan {
    names: HashSet<String>,
    stats: Counts,
    visited: usize,
}
pub(super) fn stamp(m: &fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
        .map(|v| v.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or_default()
        .max(1)
}
fn eligible(name: &str) -> bool {
    if !safe(name) || name.starts_with(['.', '$']) || name.starts_with("~$") {
        return false;
    }
    !matches!(
        name.to_ascii_lowercase().as_str(),
        "thumbs.db" | "desktop.ini" | "system volume information" | "@eadir"
    ) && !matches!(
        ext(name).as_str(),
        "tmp" | "part" | "partial" | "crdownload" | "download" | "temp" | "filepart"
    )
}
fn identity(owner: &str, d: &str, dir: &str, file: &str, len: u64, time: u64) -> String {
    let text = format!("{owner}\0{d}\0{dir}\0{file}\0{len}\0{time}");
    hex(&digest::digest(&digest::SHA256, text.as_bytes()).as_ref()[..16])
}
fn name_id(d: &str, dir: &str, file: &str) -> String {
    id(&format!("{d}\0{dir}\0{file}"))
}
fn upload_name(file: &str) -> Option<String> {
    let (s, e) = file.split_at(file.rfind('.').unwrap_or(file.len()));
    let (stem, suffix) = s.rsplit_once('_')?;
    valid_hex(suffix, 10).then(|| format!("{stem}{e}"))
}
fn encode(
    owner: &str,
    d: &str,
    dir: &str,
    file: &str,
    meta: &fs::Metadata,
    original: Option<String>,
) -> Receipt {
    let m = stamp(meta);
    let name = original.unwrap_or_else(|| file.into());
    Receipt {
        Key: identity(owner, d, dir, file, meta.len(), m),
        Category: category(&name).0.into(),
        Name: name,
        Drive: d.into(),
        File: file.into(),
        Size: meta.len(),
        Time: (m / 1_000_000_000) as i64,
        Shared: owner == SHARED,
        Directory: dir.into(),
        Stamp: m,
        Page: String::new(),
    }
}
fn write_row(w: &mut impl Write, row: &Receipt) -> io::Result<()> {
    serde_json::to_writer(&mut *w, row)?;
    w.write_all(b"\n")
}
fn device_name(v: &Receipt) -> Option<&str> {
    let device = v.Directory.split('/').next()?;
    (v.Shared
        && device
            .strip_prefix("设备-")
            .is_some_and(|s| valid_hex(s, 8)))
    .then_some(device)
}
impl Scan {
    fn walk(
        &mut self,
        w: &mut impl Write,
        owner: &str,
        drive: &str,
        dir: &Dir,
        prefix: &str,
        depth: usize,
    ) -> io::Result<()> {
        for entry in fs::read_dir(&dir.path)? {
            self.visited += 1;
            if self.visited > MAX_ENTRIES {
                return Err(io::Error::other("limit"));
            }
            if self.visited.is_multiple_of(128) {
                std::thread::sleep(Duration::from_millis(4))
            }
            let Ok(entry) = entry else {
                self.stats.skipped += 1;
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                self.stats.skipped += 1;
                continue;
            };
            if !eligible(&name) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                self.stats.skipped += 1;
                continue;
            };
            if meta.is_dir() {
                let rel = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                if depth >= MAX_DEPTH || rel.len() > 1024 {
                    self.stats.skipped += 1;
                    continue;
                }
                match dir.child(&name, false) {
                    Ok(child) => self.walk(w, owner, drive, &child, &rel, depth + 1)?,
                    Err(_) => self.stats.skipped += 1,
                }
            } else if meta.is_file() && meta.len() > 0 {
                let original = upload_name(&name)
                    .filter(|_| self.names.contains(&name_id(drive, prefix, &name)));
                let v = encode(owner, drive, prefix, &name, &meta, original);
                write_row(w, &v)?;
            }
        }
        Ok(())
    }
}
impl App {
    pub(super) fn mapped_dir(
        &self,
        dev: &str,
        shared: bool,
        drive: &str,
        path: &str,
        create: bool,
    ) -> io::Result<Dir> {
        let root = match drive {
            "Z" => &self.photos,
            "Y" => &self.media,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        let mut dir = Dir::open(root)?.child(if shared { SHARE_FOLDER } else { dev }, create)?;
        if !path.is_empty() {
            for name in path.split('/') {
                if !eligible(name) {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                dir = dir.child(name, create)?;
            }
        }
        Ok(dir)
    }
    // Labels are only published for devices that explicitly uploaded to the shared space.
    pub(super) fn update_public_label(
        &self,
        dev: &str,
        label: &str,
        publish: bool,
    ) -> io::Result<()> {
        let file = self.dir.join("clients").join("shared-labels.json");
        let mut labels: Map = read(&file)?;
        let name = format!("设备-{}", &dev[8..]);
        if (publish || labels.contains_key(&name))
            && labels.get(&name).map(String::as_str) != Some(label)
        {
            labels.insert(name, label.to_string());
            write(&file, &labels)?;
        }
        Ok(())
    }
    pub(super) fn catalog_file(&self, owner: &str) -> PathBuf {
        self.dir.join("catalog").join(format!("{owner}.jsonl"))
    }
    // A web upload does not trigger a recursive scan. The first read will build a missing snapshot.
    pub(super) fn append_catalog(&self, owner: &str, dir: &Dir, v: &Receipt) -> io::Result<()> {
        let path = self.catalog_file(owner);
        if !path.is_file() {
            return Ok(());
        }
        let meta = dir.file(&v.File, false)?.metadata()?;
        let row = encode(
            owner,
            &v.Drive,
            &v.Directory,
            &v.File,
            &meta,
            Some(v.Name.clone()),
        );
        let mut buf = Vec::new();
        write_row(&mut buf, &row)?;
        let mut file = OpenOptions::new().append(true).open(path)?;
        file.write_all(&buf)?;
        file.sync_data()
    }
    fn rebuild(&self, owner: &str) -> Result<()> {
        let target = self.catalog_file(owner);
        let parent = target.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut staging = tempfile::NamedTempFile::new_in(parent)?;
        let mut scan = Scan::default();
        // Web filenames contain a collision suffix. Only remove it for exact journal matches.
        let mut n = 0;
        loop {
            let page = self.page(owner, n, "")?;
            for v in page.Files {
                let dir = if v.Directory.is_empty() {
                    &v.Category
                } else {
                    &v.Directory
                };
                if scan.names.len() < MAX_ENTRIES
                    && upload_name(&v.File).as_deref() == Some(v.Name.as_str())
                {
                    scan.names.insert(name_id(&v.Drive, dir, &v.File));
                }
            }
            if page.Older == 0 {
                break;
            }
            n = page.Older;
        }
        {
            let mut out = BufWriter::with_capacity(16384, &mut staging);
            for d in ["Z", "Y"] {
                let dir = match self.mapped_dir(owner, owner == SHARED, d, "", owner == SHARED) {
                    Ok(dir) => dir,
                    Err(e) if e.kind() == io::ErrorKind::NotFound && owner != SHARED => continue,
                    Err(_) => return Err(Problem(503, "无法读取备份目录，请检查硬盘挂载和权限")),
                };
                if let Err(e) = scan.walk(&mut out, owner, d, &dir, "", 0) {
                    if scan.visited > MAX_ENTRIES {
                        return Err(Problem(413, "单个空间超过 5 万项，已保留上次索引"));
                    }
                    return Err(e.into());
                }
            }
            out.flush()?;
        }
        staging.as_file().sync_all()?;
        staging.persist(&target).map_err(|e| e.error)?;
        scan.stats.scanned = now();
        write(&target.with_extension("stats"), &scan.stats)?;
        Ok(())
    }
    pub(super) fn mapped_lookup(&self, dev: &str, page: &str, key: &str) -> Result<Receipt> {
        if !valid_hex(key, 32) {
            return Err(MISSING);
        }
        let owner = match page.as_bytes().first() {
            Some(b'P') => dev,
            Some(b'S') => SHARED,
            _ => return Err(MISSING),
        };
        let offset = page[1..].parse::<u64>().map_err(|_| MISSING)?;
        let mut fd = File::open(self.catalog_file(owner)).map_err(|_| MISSING)?;
        if offset > 0 {
            fd.seek(SeekFrom::Start(offset - 1)).map_err(|_| MISSING)?;
            let mut b = [0];
            fd.read_exact(&mut b).map_err(|_| MISSING)?;
            if b[0] != b'\n' {
                return Err(MISSING);
            }
        }
        let mut line = Vec::new();
        BufReader::new(fd.take(MAX_LINE))
            .read_until(b'\n', &mut line)
            .map_err(|_| MISSING)?;
        let v: Receipt = serde_json::from_slice(&line).map_err(|_| MISSING)?;
        if v.Shared != (owner == SHARED)
            || v.Stamp == 0
            || v.Key != key
            || identity(owner, &v.Drive, &v.Directory, &v.File, v.Size, v.Stamp) != key
        {
            return Err(MISSING);
        }
        Ok(v)
    }
    pub(crate) fn library(&self, r: &mut Request<Incoming>, dev: &str) -> Result<Resp> {
        let q: Query = parse(r)?;
        if !(matches!(q.scope.as_str(), "" | "all" | "mine" | "shared")
            || q.scope
                .strip_prefix("设备-")
                .is_some_and(|s| valid_hex(s, 8)))
        {
            return Err(bad("设备范围无效"));
        }
        let date = if q.day.is_empty() {
            None
        } else {
            Some(
                chrono::NaiveDate::parse_from_str(&q.day, "%Y-%m-%d")
                    .map_err(|_| bad("日期无效"))?,
            )
        };
        let after = if q.cursor.is_empty() {
            None
        } else {
            let (n, key) = q.cursor.split_once('.').ok_or(MISSING)?;
            Some((n.parse::<i64>().map_err(|_| MISSING)?, key.to_owned()))
        };
        let _lock = self
            .catalog
            .try_lock()
            .map_err(|_| Problem(429, "备份库正在刷新，请稍后再试"))?;
        if !self.trial && avail() < 48 * 1024 {
            return Err(Problem(503, "可用内存偏低，请稍后再试"));
        }
        let mut selected = BTreeMap::new();
        let mut dirs = BTreeMap::new();
        let mut devices = BTreeSet::new();
        let mut count = 0;
        let mut skipped = 0;
        let mut scanned = i64::MAX;
        let mut limited = false;
        for owner in [dev, SHARED] {
            let shared = owner == SHARED;
            let path = self.catalog_file(owner);
            if q.refresh || !path.is_file() {
                self.rebuild(owner)?
            }
            let stats: Counts = read(&path.with_extension("stats"))?;
            skipped += stats.skipped;
            scanned = scanned.min(stats.scanned);
            let mut fd = BufReader::with_capacity(16384, File::open(path)?);
            let code = if shared { 'S' } else { 'P' };
            let mut line = Vec::new();
            let mut offset = 0;
            loop {
                line.clear();
                let len = fd.read_until(b'\n', &mut line)?;
                if len == 0 {
                    break;
                }
                let here = offset;
                offset += len;
                let mut v: Receipt = serde_json::from_slice(&line)
                    .map_err(|_| Problem(409, "索引不完整，请刷新映射盘"))?;
                if let Some(name) = device_name(&v) {
                    if devices.len() < 128 {
                        devices.insert(name.to_owned());
                    }
                }
                if (q.scope == "mine" && shared)
                    || (q.scope == "shared" && !shared)
                    || q.scope.starts_with("设备-") && device_name(&v) != Some(&q.scope)
                {
                    continue;
                }
                let dir = format!("{code}{}:{}", v.Drive, v.Directory);
                if dirs.len() < 256 {
                    if !dirs.contains_key(&dir) {
                        dirs.insert(
                            dir.clone(),
                            format!(
                                "{} · {}:/{}",
                                if shared { "共享" } else { "本机" },
                                v.Drive,
                                if v.Directory.is_empty() {
                                    "根目录"
                                } else {
                                    &v.Directory
                                }
                            ),
                        );
                    }
                } else if !dirs.contains_key(&dir) {
                    limited = true
                }
                if !q.folder.is_empty() && dir != q.folder {
                    continue;
                }
                if !q.category.is_empty() && v.Category != q.category {
                    continue;
                }
                if date.is_some_and(|day| monitor::china(v.Time).date_naive() != day) {
                    continue;
                }
                count += 1;
                let rank = (if q.oldest { v.Time } else { -v.Time }, v.Key.clone());
                if after.as_ref().is_some_and(|prev| rank <= *prev) {
                    continue;
                }
                v.Page = format!("{code}{here}");
                selected.insert(rank, v);
                if selected.len() > PAGE + 1 {
                    selected.pop_last();
                }
            }
        }
        let cursor = if selected.len() > PAGE {
            selected.pop_last();
            let ((t, key), _) = selected.last_key_value().unwrap();
            format!("{t}.{key}")
        } else {
            String::new()
        };
        let mut labels: Map = read(&self.dir.join("clients").join("shared-labels.json"))?;
        labels.retain(|key, _| devices.contains(key));
        let files = selected.into_values().collect::<Vec<_>>();
        Ok(json_resp(
            json!({"Files":files,"Total":count,"Cursor":cursor,"Folders":dirs,"Devices":devices,"DeviceLabels":labels,"Skipped":skipped,"Scanned":scanned,"Limited":limited}),
        ))
    }
}

/// Optional on-NAS integration check. Only inspect the two random QA directories
/// prepared through the mapped drives. The index and account stay in /tmp.
#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore]
fn smb_mounts() {
    let tag = std::env::var("QY_SMB_TEST_CASE").expect("QA token");
    assert!(valid_hex(&tag, 16));
    let tmp = tempfile::tempdir().unwrap();
    write(
        &tmp.path().join("account.json"),
        &json!({"Salt":STANDARD.encode(random::<24>()),"Key":STANDARD.encode(random::<32>())}),
    )
    .unwrap();
    let mut app = App::load(tmp.path().to_owned(), "https://127.0.0.1".to_string(), true).unwrap();
    app.photos = Path::new("/photos/共享").join(format!("qy-test-{tag}"));
    app.media = Path::new("/media/共享").join(format!("qy-test-{tag}"));
    for d in [&app.photos, &app.media] {
        assert!(fs::symlink_metadata(d).unwrap().is_dir());
    }
    app.rebuild(SHARED).unwrap();
    let mut offset = 0;
    let mut drives = HashSet::new();
    for line in BufReader::new(File::open(app.catalog_file(SHARED)).unwrap()).lines() {
        let line = line.unwrap();
        let v: Receipt = serde_json::from_str(&line).unwrap();
        let row = app
            .mapped_lookup("0000000000000000", &format!("S{offset}"), &v.Key)
            .unwrap();
        let fd = app.original("0000000000000000", &row).unwrap();
        let mut data = String::new();
        fd.take(128).read_to_string(&mut data).unwrap();
        assert_eq!(data, format!("{}-{tag}", v.Drive));
        drives.insert(v.Drive.clone());
        offset += line.len() + 1;
    }
    assert_eq!(drives.len(), 2);
    for d in [&app.photos, &app.media] {
        let dir = Dir::open(d).unwrap().child("共享", false).unwrap();
        let mut f = File::create_new(dir.path.join("回传.txt")).unwrap();
        f.write_all(tag.as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
}
