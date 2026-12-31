//! Keep the existing root-only local protocol. No network socket, shell or container name from clients.
use std::{
    fs,
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    time::Duration,
};
const DIRECTORY: &str = "/photos/.maintenance";
const NAME: &str = "arcane.sock";

fn action(op: u8) -> io::Result<&'static str> {
    let (method, endpoint) = match op {
        b'Q' => ("GET", "json"),
        b'A' => ("POST", "start"),
        b'S' => ("POST", "stop?t=12"),
        _ => return Ok("unknown"),
    };
    let mut d = UnixStream::connect("/var/run/docker.sock")?;
    d.set_read_timeout(Some(Duration::from_secs(21)))?;
    d.set_write_timeout(Some(Duration::from_secs(2)))?;
    // HTTP/1.0 keeps responses close-delimited without a chunked transfer decoder.
    write!(d,"{method} /v1.41/containers/arcane/{endpoint} HTTP/1.0\r\nHost: docker\r\nConnection: close\r\nContent-Length: 0\r\nContent-Type: application/json\r\n\r\n")?;
    let mut v = Vec::with_capacity(1024);
    d.take(1 << 20).read_to_end(&mut v)?;
    let Some(end) = v.windows(4).position(|s| s == b"\r\n\r\n") else {
        return Ok("unknown");
    };
    let code = std::str::from_utf8(&v[..end])
        .unwrap_or("")
        .split_whitespace()
        .nth(1);
    Ok(match (op, code) {
        (b'Q', Some("200")) => {
            let info: serde_json::Value = serde_json::from_slice(&v[end + 4..])?;
            match info["State"]["Running"].as_bool() {
                Some(true) => "running",
                Some(false) => "asleep",
                None => "unknown",
            }
        }
        (b'A', Some("204" | "304")) => "running",
        (b'S', Some("204" | "304")) => "asleep",
        _ => "unknown",
    })
}

fn serve(mut c: UnixStream) -> io::Result<()> {
    let mut cred = std::mem::MaybeUninit::<libc::ucred>::uninit();
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: only read the structure after a successful full-size SO_PEERCRED result.
    let uid = unsafe {
        if libc::getsockopt(
            c.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            cred.as_mut_ptr().cast(),
            &mut len,
        ) != 0
            || len as usize != std::mem::size_of::<libc::ucred>()
        {
            return Ok(());
        }
        cred.assume_init().uid
    };
    if uid != 0 {
        return Ok(());
    }
    c.set_read_timeout(Some(Duration::from_secs(2)))?;
    c.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut op = [0];
    c.read_exact(&mut op)?;
    c.write_all(action(op[0]).unwrap_or("unknown").as_bytes())
}
fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--check") {
        println!("{}", action(b'Q')?);
        return Ok(());
    }
    unsafe {
        libc::umask(0o077);
    }
    match fs::create_dir(DIRECTORY) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let dir = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(DIRECTORY)?;
    let st = dir.metadata()?;
    if st.uid() != 0 || st.mode() & 0o777 != 0o700 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let path = format!("/proc/self/fd/{}/{NAME}", dir.as_raw_fd());
    if let Ok(m) = fs::symlink_metadata(&path) {
        if !m.file_type().is_socket() || m.uid() != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        match UnixStream::connect(&path) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
            Err(e) => return Err(e),
        }
    }
    let listener = UnixListener::bind(path)?;
    for c in listener.incoming() {
        let _ = serve(c?);
    }
    Ok(())
}
