//! Local settings. No secrets are serialized into the browser's API responses.
use serde::Deserialize;
use std::{
    fs, io,
    net::{IpAddr, Ipv4Addr},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    pub listen: Ipv4Addr,
    pub prefix: u8,
}

impl Network {
    pub fn load(dir: &Path) -> io::Result<Self> {
        let cfg: Self = serde_json::from_slice(&fs::read(dir.join("network.json"))?)
            .map_err(|_| io::Error::other("network.json 格式错误"))?;
        if !cfg.listen.is_private() || !(16..=30).contains(&cfg.prefix) {
            return Err(io::Error::other(
                "面板需要私有 IPv4 地址和 16–30 位网络前缀",
            ));
        }
        Ok(cfg)
    }
    pub fn allows(&self, peer: IpAddr) -> bool {
        let IpAddr::V4(ip) = peer else { return false };
        ip.is_loopback()
            || (ip.is_private()
                && (u32::from(ip) ^ u32::from(self.listen)) >> (32 - self.prefix) == 0)
    }
}

#[derive(Deserialize, Copy, Clone, PartialEq)]
pub enum Model {
    AX1500,
    BE7000,
}
impl Model {
    pub fn hardware(self) -> &'static str {
        match self {
            Self::AX1500 => "RD04",
            Self::BE7000 => "RC06",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::AX1500 => "AX1500",
            Self::BE7000 => "BE7000",
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub address: Ipv4Addr,
    pub model: Model,
    pub password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routers {
    pub primary: Endpoint,
    pub node: Option<Endpoint>,
}
impl Routers {
    pub fn load(dir: &Path) -> io::Result<Option<Self>> {
        let raw = match fs::read(dir.join("routers.json")) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let cfg: Option<Self> = serde_json::from_slice(&raw)
            .map_err(|_| io::Error::other("routers.json 格式错误，请重新运行 routers 配置"))?;
        if let Some(ref c) = cfg {
            for r in std::iter::once(&c.primary).chain(&c.node) {
                if !r.address.is_private() || r.password.trim().is_empty() || r.password.len() > 256
                {
                    return Err(io::Error::other("请检查路由器的局域网地址与管理密码"));
                }
            }
            if c.node.as_ref().is_some_and(|n| {
                n.model != Model::BE7000
                    || c.primary.model != Model::AX1500
                    || n.address == c.primary.address
            }) {
                return Err(io::Error::other(
                    "双路由需要地址不同的 AX1500 主路由与 BE7000 子节点",
                ));
            }
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn restrict_lan() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("network.json");
        for (ip, bits) in [("0.0.0.0", 24), ("203.0.113.5", 24), ("10.20.0.9", 0)] {
            fs::write(&file, json!({"listen":ip,"prefix":bits}).to_string()).unwrap();
            assert!(Network::load(dir.path()).is_err());
        }
        fs::write(&file, br#"{"listen":"10.20.2.4","prefix":23}"#).unwrap();
        let lan = Network::load(dir.path()).unwrap();
        assert!(lan.allows("10.20.3.8".parse().unwrap()));
        assert!(!lan.allows("10.20.4.8".parse().unwrap()));
    }
    #[test]
    fn no_router_single_or_mesh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("routers.json");
        assert!(Routers::load(dir.path()).unwrap().is_none());
        let mut c =
            json!({"primary":{"model":"BE7000","address":"10.0.0.2","password":"example-a"}});
        fs::write(&path, c.to_string()).unwrap();
        assert!(Routers::load(dir.path()).unwrap().unwrap().node.is_none());
        c["primary"]["model"] = json!("AX1500");
        c["node"] = json!({"model":"BE7000","address":"10.0.0.3","password":"example-b"});
        fs::write(&path, c.to_string()).unwrap();
        let r = Routers::load(dir.path()).unwrap().unwrap();
        assert_ne!(r.primary.password, r.node.unwrap().password);
        for addr in ["10.0.0.2", "203.0.113.2", "bad"] {
            c["node"]["address"] = json!(addr);
            fs::write(&path, c.to_string()).unwrap();
            assert!(Routers::load(dir.path()).is_err());
        }
    }
}
