use super::*;
use lettre::{Message, SmtpTransport, Transport, transport::smtp::authentication::Credentials};
use ring::{
    aead::*,
    rand::{SecureRandom, SystemRandom},
};
use std::io::Write;
use zeroize::Zeroizing;

const FILE: &str = "notifications.enc";
pub const CHANNELS: [&str; 3] = ["email", "discord", "generic"];
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Random generator failed"))?;
    Ok(bytes)
}
fn key() -> Result<LessSafeKey> {
    let dir = env::var_os("KEY_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".motorwatch"));
    fs::create_dir_all(&dir)?;
    let p = dir.join("master.key");
    if !p.exists() && !path(FILE).exists() {
        let mut opts = fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&p)?;
        let material = Zeroizing::new(random::<32>()?);
        f.write_all(material.as_slice())?;
        f.sync_all()?;
    }
    let material = Zeroizing::new(fs::read(p).context("Restore the Motorwatch key volume")?);
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &material)
            .map_err(|_| anyhow::anyhow!("Invalid storage key"))?,
    ))
}
fn store(v: &V) -> Result<()> {
    let bytes = encrypt(v, &key()?)?;
    let tmp = path("notifications.enc.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path(FILE))?;
    Ok(())
}

fn encrypt(v: &V, key: &LessSafeKey) -> Result<Vec<u8>> {
    let iv = random::<12>()?;
    let mut b = Zeroizing::new(serde_json::to_vec(v)?);
    let tag = key
        .seal_in_place_separate_tag(Nonce::assume_unique_for_key(iv), Aad::empty(), &mut b)
        .map_err(|_| anyhow::anyhow!("Encryption failed"))?;
    Ok([iv.as_slice(), &b, tag.as_ref()].concat())
}
pub fn load() -> Result<V> {
    let b = Zeroizing::new(fs::read(path(FILE))?);
    ensure!(b.len() >= 28, "Invalid notification store");
    decrypt(b, &key()?)
}

fn decrypt(mut b: Zeroizing<Vec<u8>>, key: &LessSafeKey) -> Result<V> {
    let (iv, body) = b
        .split_at_mut_checked(12)
        .context("Invalid notification store")?;
    let clear = key
        .open_in_place(
            Nonce::assume_unique_for_key(iv.try_into()?),
            Aad::empty(),
            body,
        )
        .map_err(|_| anyhow::anyhow!("Cannot unlock notifications. Check key volume."))?;
    Ok(serde_json::from_slice(clear)?)
}

#[test]
fn notification_store_round_trip() -> Result<()> {
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[7; 32]).unwrap());
    let data = json!({"email":{"secret":"fixture"}});
    let mut bytes = encrypt(&data, &key)?;
    assert_ne!(bytes, encrypt(&data, &key)?);
    assert_eq!(decrypt(Zeroizing::new(bytes.clone()), &key)?, data);
    bytes[12] ^= 1;
    assert!(decrypt(Zeroizing::new(bytes), &key).is_err());
    Ok(())
}
pub fn init_store() -> Result<()> {
    if !path(FILE).exists() {
        store(&json!({"email":{},"discord":{},"generic":{}}))?;
    }
    load()?;
    Ok(())
}
pub fn public() -> Result<V> {
    Ok(public_settings(&load()?))
}

fn public_settings(data: &V) -> V {
    let mut result = json!({});
    for k in CHANNELS {
        let cfg = &data[k];
        for field in [
            "enabled",
            "provider",
            "smtp_host",
            "smtp_port",
            "starttls",
            "smtp_user",
            "email_from",
            "email_to",
        ] {
            result[k][field] = cfg[field].clone();
        }
        result[k]["configured"] = json!(cfg["secret"].as_str().is_some_and(|s| !s.is_empty()));
    }
    result
}

#[test]
fn public_settings_omit_credentials() {
    let mut data = json!({});
    for k in CHANNELS {
        data[k] = json!({"enabled":true,"secret":"fixture","extra":"fixture"});
    }
    let view = public_settings(&data);
    assert!(!view.to_string().contains("fixture"));
    for k in CHANNELS {
        assert_eq!(view[k]["configured"], true);
        assert_eq!(view[k]["enabled"], true);
        assert!(view[k].get("secret").is_none());
    }
    assert_eq!(public_settings(&json!({}))["email"]["configured"], false);
}
pub fn change(req: &mut tiny_http::Request) -> Result<V> {
    ensure!(local_run(req.headers()), "Local requests only");
    let bytes = bounded_body(req.as_reader(), 16384, "Request too large")?;
    let mut input: V =
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("Invalid input"))?;
    let k = input["channel"].as_str().unwrap_or("").to_owned();
    ensure!(CHANNELS.contains(&k.as_str()), "Unknown channel");
    let mut data = load()?;
    let mut v = input
        .get_mut("value")
        .context("Missing channel settings")?
        .take();
    if v.is_null() {
        data[&k] = json!({});
    } else {
        ensure!(
            v.is_object() && v["enabled"].is_boolean(),
            "Invalid channel"
        );
        if v["secret"].as_str().unwrap_or("").is_empty() {
            if k == "email" {
                for field in ["smtp_host", "smtp_port", "starttls", "smtp_user"] {
                    ensure!(
                        v[field] == data[&k][field],
                        "Re-enter password when changing SMTP connection"
                    );
                }
            }
            v["secret"] = data[&k]["secret"].clone();
        }
        let secret = v["secret"].as_str().unwrap_or("");
        ensure!(!secret.is_empty(), "Enter a password or webhook URL");
        match k.as_str() {
            "email" => {
                for field in ["email_from", "email_to"] {
                    ensure!(
                        v[field]
                            .as_str()
                            .unwrap_or("")
                            .parse::<lettre::message::Mailbox>()
                            .is_ok(),
                        "Check email addresses"
                    );
                }
                ensure!(
                    v["smtp_port"]
                        .as_u64()
                        .is_some_and(|n| (1..=65535).contains(&n))
                        && v["smtp_host"].as_str().is_some_and(|s| !s.is_empty())
                        && v["smtp_user"].is_string(),
                    "Check SMTP settings"
                );
            }
            "discord" => ensure!(
                secret.starts_with("https://discord.com/api/webhooks/"),
                "Use a Discord webhook URL"
            ),
            _ => ensure!(
                secret.starts_with("https://")
                    && secret
                        .parse::<ureq::http::Uri>()
                        .ok()
                        .and_then(|u| u.host().map(str::to_owned))
                        .is_some(),
                "Use an HTTPS webhook URL"
            ),
        }
        data[&k] = v;
    }
    store(&data)?;
    public()
}
// One instance per delivery job. Credentials and connections never outlive the job.
pub struct Delivery<'a> {
    config: &'a V,
    smtp: Option<SmtpTransport>,
    http: ureq::Agent,
}
impl<'a> Delivery<'a> {
    pub fn new(config: &'a V) -> Self {
        Self {
            config,
            smtp: None,
            http: ureq::Agent::new_with_defaults(),
        }
    }
    pub fn send(&mut self, k: &str, subject: &str, alerts: &[&alert::Alert]) -> Result<()> {
        let v = &self.config[k];
        let s = |field: &str| v[field].as_str().unwrap_or("");
        ensure!(!s("secret").is_empty(), "Configure the channel first");
        if k == "email" {
            let msg = Message::builder()
                .from(s("email_from").parse()?)
                .to(s("email_to").parse()?)
                .subject(subject)
                .multipart(email::parts(subject, alerts))?;
            if self.smtp.is_none() {
                let smtp = if v["starttls"] == true {
                    SmtpTransport::starttls_relay(s("smtp_host"))?
                } else {
                    SmtpTransport::relay(s("smtp_host"))?
                };
                self.smtp = Some(
                    smtp.port(v["smtp_port"].as_u64().context("Missing port")? as u16)
                        .timeout(Some(Duration::from_secs(20)))
                        .credentials(Credentials::new(s("smtp_user").into(), s("secret").into()))
                        .build(),
                );
            }
            self.smtp.as_ref().unwrap().send(&msg).map_err(|_| {
                anyhow::anyhow!("SMTP failed. Check server, TLS mode and app password.")
            })?;
        } else {
            let (payload, attachment) = alert::digest(k, subject, alerts);
            let post = self
                .http
                .post(s("secret"))
                .config()
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(20)))
                .build();
            let res = if let Some(file) = attachment {
                let boundary = format!("motorwatch{:x}",u128::from_le_bytes(random()?));
                let body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{payload}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"motorwatch.txt\"\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{file}\r\n--{boundary}--\r\n");
                post.header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
                    .send(body.as_bytes())
            } else {
                post.send_json(payload)
            }
            .map_err(|_| anyhow::anyhow!("Webhook failed. Check URL and permissions."))?;
            ensure!(
                res.status().is_success(),
                "Webhook did not accept the message"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
pub fn send(k: &str, v: &V, subject: &str, alerts: &[&alert::Alert]) -> Result<()> {
    Delivery::new(&json!({(k):v})).send(k, subject, alerts)
}
pub fn test(k: &str) -> Result<String> {
    Delivery::new(&load()?).send(
        k,
        "Motorwatch | TEST · Simulated BMW i8 deal",
        &[&alert::Alert::sample()],
    )?;
    Ok(format!("{k} test accepted"))
}
#[test]
fn deliver_simulated_webhooks_locally() -> Result<()> {
    let receiver = tiny_http::Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("{e}"))?;
    let url = format!("http://{}/", receiver.server_addr());
    let server = thread::spawn(move || {
        for channel in ["discord", "generic", "large"] {
            let mut req = receiver
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            if channel == "large" {
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                assert!(
                    body.contains("motorwatch.txt")
                        && body.contains("payload_json")
                        && body.matches("TEST · Simulated deal").count() == 100
                );
                req.respond(tiny_http::Response::empty(204)).unwrap();
                continue;
            }
            let payload: V = serde_json::from_reader(req.as_reader()).unwrap();
            if channel == "discord" {
                assert!(
                    payload["embeds"][0]["author"]["name"]
                        .as_str()
                        .unwrap()
                        .contains("TEST")
                );
                assert!(payload["embeds"][0]["url"].is_string());
            } else {
                assert_eq!(payload["event"], "test");
                assert_eq!(payload["vehicle"]["price_nzd"], 79000);
            }
            req.respond(tiny_http::Response::empty(204)).unwrap();
        }
    });
    for channel in ["discord", "generic", "large"] {
        if channel == "large" {
            send(
                "discord",
                &json!({"secret":url}),
                "Motorwatch | TEST",
                &[&alert::Alert::sample(); 100],
            )?;
            continue;
        }
        send(
            channel,
            &json!({"secret":url}),
            "Motorwatch | TEST",
            &[&alert::Alert::sample()],
        )?;
    }
    server.join().unwrap();
    Ok(())
}
