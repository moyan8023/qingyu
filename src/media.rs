use super::*;
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{Seek, SeekFrom},
};
mod catalog;
const CHUNK: u64 = 2 << 20;
const MISSING: Problem = Problem(404, "文件不在本设备记录中或原件已移动，请刷新后重选");
const BUSY: Problem = Problem(429, "正在传输，请稍后再试");
#[derive(Serialize, Deserialize, Clone)]
struct Receipt {
    Key: String,
    Name: String,
    Category: String,
    Drive: String,
    File: String,
    Size: u64,
    Time: i64,
    #[serde(default)]
    Shared: bool,
    #[serde(default)]
    Directory: String,
    #[serde(default)]
    Stamp: u64,
    #[serde(default)]
    Page: String,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Folder {
    ID: String,
    Label: String,
    #[serde(deserialize_with = "monitor::vec_or_empty")]
    Files: Vec<Receipt>,
    Older: u32,
}
fn ext(s: &str) -> String {
    s.rsplit_once('.')
        .map(|v| v.1.to_ascii_lowercase())
        .unwrap_or_default()
}
fn category(name: &str) -> (&'static str, &'static str) {
    match ext(name).as_str() {
        "mp4" | "mov" | "m4v" | "3gp" | "mkv" | "webm" | "avi" | "ts" | "mts" | "m2ts" | "wmv"
        | "flv" | "mpg" | "mpeg" | "mxf" => ("视频", "Y"),
        "jpg" | "jpeg" | "png" | "bmp" | "gif" | "webp" | "heic" | "heif" | "avif" | "tiff"
        | "tif" | "dng" | "raw" | "cr3" | "arw" | "nef" => ("照片", "Z"),
        _ => ("资料", "Y"),
    }
}
fn mime(name: &str) -> Result<&'static str> {
    Ok(match ext(name).as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "gif" => "image/gif",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "3gp" => "video/3gpp",
        _ => return Err(Problem(415, "此格式请下载原件查看")),
    })
}
fn attach(name: &str) -> String {
    format!(
        "attachment; filename*=UTF-8''{}",
        form_urlencoded::byte_serialize(name.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
    )
}
fn numbered(name: &str, n: usize) -> String {
    let (stem, tail) = name.split_at(name.rfind('.').unwrap_or(name.len()));
    format!("{stem} ({n}){tail}")
}
fn unique(name: &str, seen: &mut HashSet<String>) -> String {
    let mut output = name.to_string();
    let mut n = 2;
    while !seen.insert(output.to_lowercase()) {
        output = numbered(name, n);
        n += 1
    }
    output
}
#[cfg(target_os = "linux")]
fn disk(path: &Path) -> (u64, u64, u64) {
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else {
        return (0, 0, 0);
    };
    let mut s = std::mem::MaybeUninit::uninit();
    unsafe {
        if libc::statvfs(c.as_ptr(), s.as_mut_ptr()) != 0 {
            return (0, 0, 0);
        }
        let s = s.assume_init();
        let n = s.f_frsize;
        (s.f_blocks * n, s.f_bfree * n, s.f_bavail * n)
    }
}
#[cfg(not(target_os = "linux"))]
fn disk(_: &Path) -> (u64, u64, u64) {
    (0, 0, 1 << 40)
}
pub fn storage(app: &App) -> V {
    V::Array(
        [
            ("Z:", "照片与应用", &app.photos),
            ("Y:", "视频与资料", &app.media),
        ]
        .into_iter()
        .map(|(d, l, p)| {
            let (total, free, available) = disk(p);
            json!({"Drive":d,"Label":l,"Total":total,"Free":free,"Available":available})
        })
        .collect(),
    )
}

// Hold an open directory for each traversal on Linux. SMB users can rename directories.
struct Dir {
    path: PathBuf,
    #[cfg(target_os = "linux")]
    _fd: File,
}
impl Dir {
    fn open(p: &Path) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
            let fd = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(p)?;
            Ok(Self {
                path: format!("/proc/self/fd/{}", fd.as_raw_fd()).into(),
                _fd: fd,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            if !fs::symlink_metadata(p)?.is_dir() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(Self { path: p.into() })
        }
    }
    fn child(&self, s: &str, create: bool) -> io::Result<Self> {
        if !safe(s) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let p = self.path.join(s);
        if create {
            match fs::create_dir(&p) {
                Ok(_) => {
                    #[cfg(target_os = "linux")]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let d = Self::open(&p)?;
                        let _ = d._fd.set_permissions(fs::Permissions::from_mode(0o777));
                        return Ok(d);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e),
            }
        }
        Self::open(&p)
    }
    fn file(&self, name: &str, write: bool) -> io::Result<File> {
        let partial = name
            .strip_prefix(".qy-")
            .and_then(|v| v.strip_suffix(".part"))
            .is_some_and(|key| valid_hex(key, 32));
        if !partial && (write || !safe(name)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let p = self.path.join(name);
        let mut opts = OpenOptions::new();
        opts.read(true).write(write).create(write);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(not(target_os = "linux"))]
        if fs::symlink_metadata(&p).is_ok_and(|m| !m.is_file()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let fd = opts.open(p)?;
        let st = fd.metadata()?;
        if !st.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        #[cfg(target_os = "linux")]
        if write {
            use std::os::unix::fs::MetadataExt;
            if st.nlink() != 1 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        Ok(fd)
    }
    fn size(&self, name: &str) -> io::Result<Option<u64>> {
        match self.file(name, false) {
            Ok(f) => Ok(Some(f.metadata()?.len())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn publish(&self, temp: &str, name: &str) -> io::Result<()> {
        let (p, q) = (self.path.join(temp), self.path.join(name));
        if fs::hard_link(&p, &q).is_ok() {
            let _ = fs::remove_file(p);
            return Ok(());
        }
        // Some NTFS drivers lack hard links. Reserve a new destination before rename.
        drop(File::create_new(&q)?);
        if let Err(e) = fs::rename(p, &q) {
            let _ = fs::remove_file(q);
            return Err(e);
        }
        Ok(())
    }
}
fn page_number(p: &str) -> Result<u32> {
    if p.is_empty() {
        return Ok(0);
    }
    p.parse().ok().filter(|n| *n <= 10000000).ok_or(MISSING)
}
fn field<'a>(m: &'a Map, k: &str) -> &'a str {
    m.get(k).map(String::as_str).unwrap_or("")
}
impl App {
    fn index(&self, dev: &str, n: u32) -> PathBuf {
        self.dir.join("clients").join(if n == 0 {
            format!("{dev}.json")
        } else {
            format!("{dev}-{n}.json")
        })
    }
    fn page(&self, dev: &str, n: u32, ua: &str) -> Result<Folder> {
        let path = self.index(dev, n);
        if n > 0 {
            let files: Vec<Receipt> = read(&path)?;
            if files.is_empty() {
                return Err(MISSING);
            }
            return Ok(Folder {
                ID: dev.into(),
                Older: n - 1,
                Files: files,
                ..Default::default()
            });
        }
        let mut f: Folder = read(&path)?;
        f.ID = dev.into();
        if f.Label.is_empty() {
            f.Label = if ["Android", "iPhone", "Mobile"]
                .iter()
                .any(|k| ua.contains(k))
            {
                "手机"
            } else {
                "电脑"
            }
            .into()
        }
        Ok(f)
    }
    fn directory(&self, dev: &str, cat: &str, drive: &str, create: bool) -> io::Result<Dir> {
        Dir::open(if drive == "Z" {
            &self.photos
        } else {
            &self.media
        })?
        .child(dev, create)?
        .child(cat, create)
    }
    fn original(&self, dev: &str, v: &Receipt) -> io::Result<File> {
        if !safe(&v.Name)
            || !safe(&v.File)
            || !matches!(v.Drive.as_str(), "Y" | "Z")
            || category(&v.Name).0 != v.Category
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let dir = if v.Stamp > 0 || v.Shared {
            self.mapped_dir(dev, v.Shared, &v.Drive, &v.Directory, false)?
        } else {
            self.directory(dev, &v.Category, &v.Drive, false)?
        };
        let fd = dir.file(&v.File, false)?;
        let m = fd.metadata()?;
        if m.len() != v.Size || v.Stamp > 0 && catalog::stamp(&m) != v.Stamp {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(fd)
    }
    fn lookup(&self, dev: &str, n: u32, k: &str) -> Result<Receipt> {
        if !valid_hex(k, 32) {
            return Err(MISSING);
        }
        self.page(dev, n, "")?
            .Files
            .into_iter()
            .find(|v| v.Key == k)
            .ok_or(MISSING)
    }
    pub fn files(self: &Arc<Self>, r: &mut Request<Incoming>, dev: &str) -> Result<Resp> {
        let q: Map = form_urlencoded::parse(r.uri().query().unwrap_or("").as_bytes())
            .into_owned()
            .collect();
        let key = field(&q, "key");
        let page = field(&q, "page");
        let head = r.method() == "HEAD";
        let path = r.uri().path().to_string();
        match (path.as_str(), r.method().as_str()) {
            ("/api/files", "GET") => {
                return Ok(json_resp(self.page(
                    dev,
                    page_number(page)?,
                    header(r, "user-agent"),
                )?))
            }
            ("/api/files", "POST") => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Edit {
                    Label: String,
                }
                let a: Edit = parse(r)?;
                let name = a.Label.trim();
                if name.chars().count() > 24 || !safe(name) {
                    return Err(bad("设备名限 1 到 24 个字符"));
                }
                let _lock = self.uploads.try_lock().map_err(|_| BUSY)?;
                let mut f = self.page(dev, 0, header(r, "user-agent"))?;
                f.Label = name.to_owned();
                write(&self.index(dev, 0), &f)?;
                let _ = self.update_public_label(dev, &f.Label, false);
                return Ok(json_resp(f));
            }
            ("/api/upload", "POST") => return self.upload(r, dev, &q),
            ("/api/package" | "/api/preview" | "/api/download", "GET" | "HEAD")
            | ("/api/thumb", "GET" | "HEAD" | "POST") => {}
            _ => return Err(Problem(405, "请求方式错误")),
        }
        let permit = self.streams.clone().try_acquire_owned().map_err(|_| BUSY)?;
        if path == "/api/package" {
            let pack = self.packing.clone().try_acquire_owned().map_err(|_| BUSY)?;
            let mut seen = HashSet::new();
            let mut pages = HashMap::new();
            let mut items = Vec::new();
            for item in field(&q, "items").split(',') {
                let (page, k) = item.split_once('.').ok_or(MISSING)?;

                if !valid_hex(k, 32) || items.len() >= 100 || !seen.insert(k) {
                    return Err(MISSING);
                }
                let i = items.len();
                items.push(None);
                if page.starts_with(['P', 'S']) {
                    let v = self.mapped_lookup(dev, page, k)?;
                    self.original(dev, &v).map_err(|_| MISSING)?;
                    items[i] = Some(v);
                } else {
                    pages
                        .entry(page_number(page)?)
                        .or_insert_with(HashMap::new)
                        .insert(k, i);
                }
            }
            for (p, keys) in pages {
                for v in self.page(dev, p, "")?.Files {
                    if let Some(i) = keys.get(v.Key.as_str()) {
                        self.original(dev, &v).map_err(|_| MISSING)?;
                        items[*i] = Some(v)
                    }
                }
            }
            let items = items
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .ok_or(MISSING)?;
            let me = self.clone();
            let dev = dev.to_string();
            let body = if head {
                full("")
            } else {
                stream(move |out| {
                    let _permits = (permit, pack);
                    let mut zip =
                        zip::ZipWriter::new_stream(io::BufWriter::with_capacity(32768, out));
                    let mut names = HashSet::new();
                    for v in items {
                        let f = me.original(&dev, &v)?;
                        let mut opt = zip::write::SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Stored)
                            .large_file(v.Size >= 0xffff_ffff);
                        use chrono::{Datelike, Timelike};
                        let tm = monitor::china(v.Time);
                        if let Ok(dt) = zip::DateTime::from_date_and_time(
                            tm.year() as u16,
                            tm.month() as u8,
                            tm.day() as u8,
                            tm.hour() as u8,
                            tm.minute() as u8,
                            tm.second() as u8,
                        ) {
                            opt = opt.last_modified_time(dt)
                        }
                        zip.start_file(unique(&v.Name, &mut names), opt)?;
                        if io::copy(&mut f.take(v.Size), &mut zip)? != v.Size {
                            return Err(io::ErrorKind::UnexpectedEof.into());
                        }
                    }
                    zip.finish()?.flush()?;
                    Ok(())
                })
            };
            return Ok(Response::builder()
                .header("content-type", "application/zip")
                .header(
                    "content-disposition",
                    attach(&format!(
                        "轻屿-{}.zip",
                        monitor::china(now()).format("%Y%m%d-%H%M%S")
                    )),
                )
                .body(body)
                .unwrap());
        }
        let v = if page.starts_with(['P', 'S']) {
            self.mapped_lookup(dev, page, key)?
        } else {
            self.lookup(dev, page_number(page)?, key)?
        };
        if path == "/api/thumb" {
            mime(&v.Name)?;
            if v.Stamp > 0 {
                self.original(dev, &v).map_err(|_| MISSING)?;
            }
            let root = self.dir.join("clients").join(format!("{dev}-covers"));
            let file = root.join(format!("{key}.jpg"));
            if r.method() == "POST" {
                let mut b = Vec::new();
                consume(r, 96 << 10, &mut b)?;
                let mut jpeg = zune_jpeg::JpegDecoder::new(&b);
                jpeg.decode_headers().map_err(|_| bad("无效缩略图"))?;
                let info = jpeg.info().ok_or(bad("无效缩略图"))?;
                if !(1..=512).contains(&info.width) || !(1..=512).contains(&info.height) {
                    return Err(bad("无效缩略图"));
                }
                fs::create_dir_all(root)?;
                save_bytes(&file, &b)?;
            } else if file.is_file() {
                let b = fs::read(file)?;
                return Ok(Response::builder()
                    .header("content-type", "image/jpeg")
                    .header("content-length", b.len())
                    .body(if head { full("") } else { full(b) })
                    .unwrap());
            }
            return Ok(Response::builder().status(204).body(full("")).unwrap());
        }
        let mut fd = self.original(dev, &v).map_err(|_| MISSING)?;
        let mut builder = Response::builder().header("accept-ranges", "bytes");
        if path == "/api/preview" {
            builder = builder
                .header("content-type", mime(&v.Name)?)
                .header("content-security-policy", "default-src 'none'; sandbox")
                .header("cross-origin-resource-policy", "same-origin")
        } else {
            builder = builder
                .header("content-type", "application/octet-stream")
                .header("content-disposition", attach(&v.Name))
        }
        let range = header(r, "range");
        let Some((a, b)) = byte_range(range, v.Size) else {
            return Ok(builder
                .status(416)
                .header("content-range", format!("bytes */{}", v.Size))
                .body(full(""))
                .unwrap());
        };
        if !range.is_empty() {
            builder = builder
                .status(206)
                .header("content-range", format!("bytes {a}-{b}/{}", v.Size))
        }
        let count = b - a + 1;
        fd.seek(SeekFrom::Start(a))?;
        let body = if head {
            full("")
        } else {
            stream(move |out| {
                let _hold = permit;
                let mut buf = [0u8; 32768];
                let mut left = count;
                while left > 0 {
                    let n = left.min(buf.len() as u64) as usize;
                    fd.read_exact(&mut buf[..n])?;
                    out.write_all(&buf[..n])?;
                    left -= n as u64
                }
                Ok(())
            })
        };
        Ok(builder.header("content-length", count).body(body).unwrap())
    }
    fn upload(&self, r: &mut Request<Incoming>, dev: &str, q: &Map) -> Result<Resp> {
        let k = field(q, "key");
        let name = field(q, "name");
        let size = field(q, "size")
            .parse::<u64>()
            .map_err(|_| bad("无效大小"))?;
        let offset = field(q, "offset")
            .parse::<u64>()
            .map_err(|_| bad("无效位置"))?;
        if !valid_hex(k, 32) || !safe(name) || size == 0 || size > 512 << 30 || offset > size {
            return Err(bad("无效文件、大小或上传位置"));
        }
        let (cat, drive) = category(name);
        let (stem, end) = name.split_at(name.rfind('.').unwrap_or(name.len()));
        let final_name = format!("{stem}_{}{end}", &k[..10]);
        if !safe(&final_name) {
            return Err(bad("文件名过长"));
        }
        let _lock = self.uploads.try_lock().map_err(|_| BUSY)?;
        let shared = match field(q, "shared") {
            "1" => true,
            "" | "0" => false,
            _ => return Err(bad("上传目标无效")),
        };
        let directory = if shared {
            format!("设备-{}/{cat}", &dev[8..])
        } else {
            cat.to_owned()
        };
        let root = self.mapped_dir(dev, shared, drive, &directory, true)?;
        let uploader = dev;
        let dev = if shared { "shared" } else { dev };
        let temp = format!(".qy-{k}.part");
        let current = root.size(&temp)?.unwrap_or(0);
        let exists = root.size(&final_name)?;
        let mut folder = if exists.is_some() || current + CHUNK >= size {
            self.page(dev, 0, header(r, "user-agent"))?
        } else {
            Folder::default()
        };
        let previous = folder.Files.iter().find(|v| v.Key == k);
        if previous.is_some_and(|v| {
            v.File != final_name || v.Size != size || shared && v.Directory != directory
        }) {
            return Err(Problem(409, "文件标识重复"));
        }
        if let Some(len) = exists {
            if len == size && previous.is_some() {
                return Ok(json_resp(json!({"offset":size,"file":previous})));
            }
            return Err(Problem(409, "同名文件已存在，为避免覆盖请重新选择"));
        }
        if current > size {
            return Err(Problem(409, "文件大小不匹配"));
        }
        if current != offset || field(q, "probe") == "1" && current < size {
            return Ok(json_resp(json!({"offset":current})));
        }
        if current < size {
            let begin = Instant::now();
            let n = CHUNK.min(size - current);
            if header(r, "content-length").parse::<u64>() != Ok(n) {
                return Err(bad("分块长度无效"));
            }
            if disk(&root.path).2 < size - current + (256 << 20) {
                return Err(Problem(507, "剩余空间不足，保留 256 MB"));
            }
            let mut fd = root.file(&temp, true)?;
            if fd.seek(SeekFrom::End(0))? != current {
                return Err(Problem(409, "目标位置变化"));
            }
            let result = consume(r, n as usize, &mut fd);
            if !matches!(result,Ok(l) if l as u64==n) {
                fd.set_len(current)?;
                return Err(Problem(503, "传输中断，重试本块"));
            }
            if current + n == size {
                fd.sync_all()?;
                #[cfg(target_os = "linux")]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fd.set_permissions(fs::Permissions::from_mode(0o666));
                }
            }
            drop(fd);
            std::thread::sleep(
                Duration::from_secs_f64(n as f64 / 6291456.).saturating_sub(begin.elapsed()),
            );
            if current + n < size {
                return Ok(json_resp(json!({"offset":current+n})));
            }
        }
        let v = Receipt {
            Key: k.into(),
            Name: name.into(),
            Category: cat.into(),
            Drive: drive.into(),
            File: final_name,
            Size: size,
            Time: now(),
            Directory: directory.clone(),
            Shared: shared,
            Stamp: 0,
            Page: String::new(),
        };
        if previous.is_none() {
            folder.Files.insert(0, v.clone());
            if folder.Files.len() > 64 {
                folder.Older += 1;
                let tail = folder.Files.split_off(32);
                write(&self.index(dev, folder.Older), &tail)?
            }
            write(&self.index(dev, 0), &folder)?;
        }
        let _index_guard = self.catalog.lock().unwrap();
        root.publish(&temp, &v.File)?;
        if self.append_catalog(dev, &root, &v).is_err() {
            let _ = fs::remove_file(self.catalog_file(dev));
        }
        drop(_index_guard);
        if shared {
            if let Ok(device) = self.page(uploader, 0, header(r, "user-agent")) {
                let _ = self.update_public_label(uploader, &device.Label, true);
            }
        }
        let group = if shared { "共享" } else { dev };
        let sub = directory.replace('/', "\\");
        self.note(
            "backup",
            &format!(
                "{} · {cat}上传完成",
                if shared {
                    "家庭共享"
                } else {
                    &folder.Label
                }
            ),
            &format!(
                "{drive}:\\Qingyu\\{group}\\{sub} · {} KB",
                size.div_ceil(1024)
            ),
            "ok",
        );
        Ok(json_resp(json!({"offset":size,"file":v})))
    }
}
fn byte_range(input: &str, size: u64) -> Option<(u64, u64)> {
    let end = size.checked_sub(1)?;
    if input.is_empty() {
        return Some((0, end));
    }
    let (a, b) = input.strip_prefix("bytes=")?.split_once('-')?;
    if a.is_empty() {
        let n = b.parse().ok()?;
        return (n > 0).then_some((size.saturating_sub(n), end));
    }
    let start = a.parse().ok()?;
    let stop = if b.is_empty() {
        end
    } else {
        end.min(b.parse().ok()?)
    };
    (start <= stop).then_some((start, stop))
}
#[test]
fn range_check() {
    assert_eq!(byte_range("bytes=-5", 12), Some((7, 11)));
    assert_eq!(byte_range("bytes=10-20", 12), Some((10, 11)));
    assert_eq!(byte_range("bytes=12-", 12), None);
    assert_eq!(byte_range("bytes=2-1", 12), None)
}
