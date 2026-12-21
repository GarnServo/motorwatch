//! Dashboard-only access policy. The MCP tools never receive or edit credentials.
use super::*;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use std::{collections::BTreeMap, sync::RwLock};

const FILE: &str = "mcp-access.json";
static LAST: AtomicI64 = AtomicI64::new(0);
static ACCESS: RwLock<Policy> = RwLock::new(Policy {
    read_only: false,
    require_token: false,
    clients: BTreeMap::new(),
});

#[derive(Default, Clone, Serialize, Deserialize)]
struct Policy {
    read_only: bool,
    require_token: bool,
    clients: BTreeMap<String, Client>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Client {
    hash: Vec<u8>,
    read_only: bool,
}

pub fn init() -> Result<()> {
    if path(FILE).try_exists()? {
        *ACCESS.write().unwrap() = serde_json::from_slice(&fs::read(path(FILE))?)?;
    }
    Ok(())
}

pub fn authorize(auth: Option<&str>) -> Option<bool> {
    let policy = ACCESS.read().unwrap();
    if !policy.require_token && auth.is_none() {
        return Some(policy.read_only);
    }
    let key = auth?.strip_prefix("Bearer ")?;
    let hash = digest::digest(&digest::SHA256, key.as_bytes());
    let client = policy.clients.values().find(|v| v.hash == hash.as_ref())?;
    Some(policy.read_only || client.read_only)
}

pub fn connected() {
    LAST.store(Local::now().timestamp(), Ordering::Relaxed);
}

pub fn manage(req: &mut tiny_http::Request) -> Result<String> {
    ensure!(local_run(req.headers()), "Missing local header");
    let args: V =
        serde_json::from_slice(&bounded_body(req.as_reader(), 2048, "Request too large")?)?;
    let mut policy = ACCESS.write().unwrap();
    let mut next = policy.clone();
    let mut token = None;
    let name = args["name"].as_str().unwrap_or("").trim();
    match args["action"].as_str() {
        Some("status") => (),
        Some("mode") => {
            next.read_only = args["read_only"].as_bool().context("Missing access mode")?;
            next.require_token = args["require_token"]
                .as_bool()
                .context("Missing token mode")?;
            ensure!(
                next.require_token || next.clients.is_empty(),
                "Revoke tokens before allowing anonymous access"
            );
        }
        Some("create") => {
            ensure!(
                !name.is_empty()
                    && name.len() <= 64
                    && !next.clients.contains_key(name)
                    && next.clients.len() < 16,
                "Choose a unique client name (up to 16 clients)"
            );
            let mut bytes = [0; 32];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| anyhow::anyhow!("Unable to generate token"))?;
            let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            next.clients.insert(
                name.into(),
                Client {
                    hash: digest::digest(&digest::SHA256, key.as_bytes())
                        .as_ref()
                        .to_vec(),
                    read_only: args["read_only"].as_bool().unwrap_or(true),
                },
            );
            next.require_token = true;
            token = Some(key);
        }
        Some("revoke") => {
            next.clients.remove(name).context("Unknown client")?;
        }
        _ => anyhow::bail!("Unknown access action"),
    }
    if args["action"] != "status" {
        let tmp = path("mcp-access.json.tmp");
        fs::write(&tmp, serde_json::to_vec(&next)?)?;
        fs::rename(tmp, path(FILE))?;
        *policy = next;
    }
    let clients = policy
        .clients
        .iter()
        .map(|(name, c)| json!({"name":name,"read_only":c.read_only}))
        .collect::<Vec<_>>();
    Ok(
        json!({"read_only":policy.read_only,"require_token":policy.require_token,"clients":clients,
        "token":token,"last":LAST.load(Ordering::Relaxed)})
        .to_string(),
    )
}
