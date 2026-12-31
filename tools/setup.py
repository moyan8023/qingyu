"""Offline, interactive setup for a new installation. Passwords never go in arguments."""
import argparse
import base64
import datetime as dt
import getpass
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import secrets
import tempfile
import warnings

PRIVATE = tuple(map(ipaddress.ip_network, ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")))


def address(prompt):
    while True:
        try:
            ip = ipaddress.IPv4Address(input(prompt).strip())
            if any(ip in net for net in PRIVATE):
                return str(ip)
        except ValueError:
            pass
        print("请填写局域网 IPv4 地址，不带协议、端口或路径。")


def password(prompt, minimum=1, confirm=False):
    while True:
        value = getpass.getpass(prompt)
        if len(value.strip()) < minimum or len(value.encode()) > 256 or len(value) > 128:
            print(f"密码至少 {minimum} 个字符，最多 128 个字符、256 字节。")
            continue
        if not confirm or value == getpass.getpass("再输入一次确认 > "):
            return value
        print("两次输入不一致。")


def routers():
    print("选择采集方式。0 关闭，1 单台 AX1500，2 单台 BE7000，3 AX1500 主路由 + BE7000 子节点")
    mode = input("请输入 0 / 1 / 2 / 3 > ").strip()
    if mode == "0":
        return None
    if mode not in ("1", "2", "3"):
        raise SystemExit("未选择有效模式，配置未修改。")
    main = {"model": "BE7000" if mode == "2" else "AX1500",
            "address": address("主路由管理地址 > "),
            "password": password("主路由后台密码 > ")}
    data = {"primary": main}
    if mode == "3":
        ip = address("BE7000 子节点管理地址 > ")
        if ip == main["address"]:
            raise SystemExit("路由器地址相同，配置未修改。")
        same = input("子节点与主路由密码相同？[y/N] ").lower().strip() == "y"
        data["node"] = {"model": "BE7000", "address": ip,
                        "password": main["password"] if same else password("子节点后台密码 > ")}
    return data


def account():
    value = password("为轻屿设置独立的 admin 密码（至少 10 个字符） > ", 10, True)
    salt = secrets.token_bytes(24)
    key = hashlib.pbkdf2_hmac("sha256", value.encode(), salt, 600000)
    return {"Salt": base64.b64encode(salt).decode(), "Key": base64.b64encode(key).decode()}


def generate_cert(host):
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(x509.oid.NameOID.COMMON_NAME, "Qingyu")])
    now = dt.datetime.now(dt.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
            .public_key(key.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - dt.timedelta(minutes=5))
            .not_valid_after(now + dt.timedelta(days=365))
            .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ipaddress.ip_address(host))]), False)
            .sign(key, hashes.SHA256()))
    pem = serialization.Encoding.PEM
    return (cert.public_bytes(pem), key.private_bytes(
        pem, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()),
        cert.fingerprint(hashes.SHA256()).hex())


def save(folder, name, data):
    if not isinstance(data, bytes):
        data = json.dumps(data, ensure_ascii=False).encode()
    with tempfile.NamedTemporaryFile(dir=folder, delete=False) as f:
        tmp = Path(f.name)
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    try:
        tmp.replace(folder / name)
    finally:
        tmp.unlink(missing_ok=True)


def setup(mode, folder):
    if mode in ("init", "preview"):
        if folder.exists() and any(folder.iterdir()):
            raise SystemExit("目录非空。初始化需要新目录，不会覆盖已有数据。")
    elif not (folder / "account.json").is_file():
        raise SystemExit("未找到轻屿账号，请先初始化或检查 --dir。")
    if folder.is_symlink():
        raise SystemExit("请使用独立的真实目录。")
    folder.mkdir(mode=0o700, exist_ok=True, parents=True)
    if os.name == "posix":
        st = folder.stat()
        if st.st_uid != os.geteuid() or st.st_mode & 0o777 != 0o700:
            raise SystemExit("私有目录须归当前用户所有且权限为 0700。")
    if mode in ("init", "listen", "preview"):
        host = "127.0.0.1" if mode == "preview" else address("轻屿服务所在设备的固定局域网 IPv4 地址 > ")
        prefix = 32
        if mode != "preview":
            prefix = input("允许访问的本地网络前缀长度 [24] > ").strip() or "24"
            if not prefix.isdecimal() or not 16 <= int(prefix) <= 30:
                raise SystemExit("请使用 16 至 30 的前缀长度。")
            prefix = int(prefix)
            net = ipaddress.ip_network(f"{host}/{prefix}", strict=False)
            if ipaddress.ip_address(host) in (net.broadcast_address, net.network_address):
                raise SystemExit("请使用可分配给设备的地址。")
        crt, key, fp = generate_cert(host)
    if mode in ("init", "preview"):
        admin = account()
    if mode in ("init", "routers"):
        cfg = routers()
    if mode in ("init", "listen", "preview"):
        save(folder, "server.key", key)
        save(folder, "server.crt", crt)
        if mode != "preview":
            save(folder, "network.json", {"listen": host, "prefix": prefix})
        print("证书 SHA-256", fp)
        print("默认访问地址", f"https://{host}:{17443 if mode == 'preview' else 17331}/")
    if mode in ("init", "preview"):
        save(folder, "account.json", admin)
    if mode in ("init", "routers"):
        save(folder, "routers.json", cfg)
        print("未启用路由器采集。" if not cfg else "路由器配置已保存。请勿公开私有目录。")
    if mode == "preview":
        for name in ("test-Z", "test-Y"):
            (folder / name / "共享").mkdir(parents=True, exist_ok=True)
    print("完成。配置在下次启动时生效。")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("mode", choices=("init", "routers", "listen", "preview"))
    cli.add_argument("--dir", required=True, type=Path)
    args = cli.parse_args()
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)
            setup(args.mode, args.dir.expanduser())
    except (getpass.GetPassWarning, EOFError, KeyboardInterrupt):
        raise SystemExit("输入已取消，或终端不支持隐藏输入。请在交互式终端运行。")
