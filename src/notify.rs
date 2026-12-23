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
    // Two quick saves of the same length share a stamp, so forget the old view.
    let mut view = VIEW.lock().unwrap_or_else(|e| e.into_inner());
    fs::rename(tmp, path(FILE))?;
    *view = None;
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
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Email,
    Discord,
    Generic,
}

impl Channel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Discord => "discord",
            Self::Generic => "generic",
        }
    }
}

#[derive(Clone, Deserialize, Hash, Serialize)]
struct PublicFields {
    provider: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    starttls: Option<bool>,
    smtp_user: Option<String>,
    email_from: Option<String>,
    email_to: Option<String>,
}

impl PublicFields {
    fn smtp_connection(&self) -> (Option<&str>, Option<u16>, Option<bool>, Option<&str>) {
        (
            self.smtp_host.as_deref(),
            self.smtp_port,
            self.starttls,
            self.smtp_user.as_deref(),
        )
    }
}

#[derive(Clone, Hash, Serialize)]
struct PublicChannel {
    enabled: Option<bool>,
    configured: bool,
    #[serde(flatten)]
    fields: PublicFields,
}

#[derive(Clone, Hash, Serialize)]
pub struct PublicChannels {
    email: PublicChannel,
    discord: PublicChannel,
    generic: PublicChannel,
}

static VIEW: Mutex<Option<(Stamp, PublicChannels)>> = Mutex::new(None);
pub fn public() -> Result<PublicChannels> {
    let mut known_view = VIEW.lock().unwrap_or_else(|e| e.into_inner());
    let current = stamp(&path(FILE))?;
    if let Some((known, view)) = known_view.as_ref()
        && *known == current
    {
        return Ok(view.clone());
    }
    // Keep only the view without credentials in memory.
    let view = public_settings(&load()?);
    *known_view = Some((current, view.clone()));
    Ok(view)
}

fn public_channel(data: &V) -> PublicChannel {
    let text = |field: &str| data[field].as_str().map(str::to_owned);
    PublicChannel {
        enabled: data["enabled"].as_bool(),
        configured: data["secret"].as_str().is_some_and(|s| !s.is_empty()),
        fields: PublicFields {
            provider: text("provider"),
            smtp_host: text("smtp_host"),
            smtp_port: data["smtp_port"].as_u64().and_then(|n| n.try_into().ok()),
            starttls: data["starttls"].as_bool(),
            smtp_user: text("smtp_user"),
            email_from: text("email_from"),
            email_to: text("email_to"),
        },
    }
}

fn public_settings(data: &V) -> PublicChannels {
    PublicChannels {
        email: public_channel(&data["email"]),
        discord: public_channel(&data["discord"]),
        generic: public_channel(&data["generic"]),
    }
}

#[test]
fn public_settings_omit_credentials() -> Result<()> {
    let mut data = json!({});
    for k in CHANNELS {
        data[k] = json!({"enabled":true,"secret":"fixture","extra":"fixture"});
    }
    let view = serde_json::to_value(public_settings(&data))?;
    assert!(!view.to_string().contains("fixture"));
    for k in CHANNELS {
        assert_eq!(view[k]["configured"], true);
        assert_eq!(view[k]["enabled"], true);
        assert!(view[k]["smtp_host"].is_null());
        assert!(view[k].get("secret").is_none());
    }
    let unconfigured = serde_json::to_value(public_settings(&json!({})))?;
    assert_eq!(unconfigured["email"]["configured"], false);
    assert!(unconfigured["email"]["enabled"].is_null());
    Ok(())
}

#[derive(Deserialize)]
struct Mutation {
    channel: Channel,
    // Explicit null removes a connection. An omitted value is invalid.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    value: Option<ChannelValue>,
}

#[derive(Deserialize, Serialize)]
struct ChannelValue {
    enabled: bool,
    #[serde(flatten)]
    fields: PublicFields,
    secret: Option<String>,
}

impl Mutation {
    fn update(self, data: &mut V) -> Result<()> {
        let channel = self.channel.label();
        let Some(mut value) = self.value else {
            data[channel] = json!({});
            return Ok(());
        };
        if value.secret.as_deref().is_none_or(str::is_empty) {
            if matches!(self.channel, Channel::Email) {
                ensure!(
                    value.fields.smtp_connection()
                        == public_channel(&data[channel]).fields.smtp_connection(),
                    "Re-enter password when changing SMTP connection"
                );
            }
            value.secret = data[channel]["secret"].as_str().map(str::to_owned);
        }
        let secret = value
            .secret
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("Enter a password or webhook URL")?;
        match self.channel {
            Channel::Email => {
                for address in [&value.fields.email_from, &value.fields.email_to] {
                    ensure!(
                        address
                            .as_deref()
                            .unwrap_or("")
                            .parse::<lettre::message::Mailbox>()
                            .is_ok(),
                        "Check email addresses"
                    );
                }
                ensure!(
                    value.fields.smtp_port.is_some_and(|port| port != 0)
                        && value
                            .fields
                            .smtp_host
                            .as_deref()
                            .is_some_and(|host| !host.is_empty())
                        && value.fields.smtp_user.is_some(),
                    "Check SMTP settings"
                );
            }
            Channel::Discord => ensure!(
                secret.starts_with("https://discord.com/api/webhooks/") && https_webhook(secret),
                "Use a Discord webhook URL"
            ),
            Channel::Generic => ensure!(https_webhook(secret), "Use an HTTPS webhook URL"),
        }
        data[channel] = serde_json::to_value(value)?;
        Ok(())
    }
}

fn https_webhook(secret: &str) -> bool {
    secret.starts_with("https://")
        && secret
            .parse::<ureq::http::Uri>()
            .is_ok_and(|uri| uri.host().is_some())
}

fn parse_mutation(bytes: &[u8]) -> Result<Mutation> {
    serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("Invalid input"))
}

pub fn change(req: &mut tiny_http::Request) -> Result<PublicChannels> {
    ensure!(local_run(req.headers()), "Local requests only");
    let bytes = bounded_body(req.as_reader(), 16384, "Request too large")?;
    let mutation = parse_mutation(&bytes)?;
    let mut data = load()?;
    mutation.update(&mut data)?;
    store(&data)?;
    Ok(public_settings(&data))
}

#[test]
fn mutations_require_value_and_protect_saved_credentials() -> Result<()> {
    let mut data = json!({"email":{
        "enabled":true,"secret":"saved-password","smtp_host":"smtp.example.com","smtp_port":465,
        "starttls":false,"smtp_user":"from@example.com","email_from":"from@example.com","email_to":"to@example.com"
    }});
    let decode = |value: V| parse_mutation(value.to_string().as_bytes());
    assert!(decode(json!({"channel":"email"})).is_err());
    let malformed = decode(json!({"channel":"email","value":{"enabled":"saved-password"}}));
    assert_eq!(malformed.err().unwrap().to_string(), "Invalid input");
    let mut changed = data["email"].clone();
    changed["secret"] = json!("");
    changed["enabled"] = json!(false);
    decode(json!({"channel":"email","value":changed}))?.update(&mut data)?;
    assert_eq!(data["email"]["secret"], "saved-password");
    assert_eq!(data["email"]["enabled"], false);
    changed["smtp_host"] = json!("smtp.other.example.com");
    assert!(
        decode(json!({"channel":"email","value":changed}))?
            .update(&mut data)
            .is_err()
    );
    assert_eq!(data["email"]["smtp_host"], "smtp.example.com");
    decode(json!({"channel":"email","value":null}))?.update(&mut data)?;
    assert_eq!(data["email"], json!({}));
    Ok(())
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
    pub fn send(&mut self, k: &str, alerts: &[&alert::Alert]) -> Result<()> {
        let v = &self.config[k];
        let s = |field: &str| v[field].as_str().unwrap_or("");
        ensure!(!s("secret").is_empty(), "Configure the channel first");
        if k == "email" {
            let subject = alert::subject(alerts);
            let msg = Message::builder()
                .from(s("email_from").parse()?)
                .to(s("email_to").parse()?)
                .subject(&subject)
                .multipart(email::parts(&subject, alerts))?;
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
        } else if k == "discord" {
            let url = s("secret");
            let join = if url.contains('?') { '&' } else { '?' };
            for m in discord::messages(alerts) {
                self.post(
                    &format!("{url}{join}{}", discord::QUERY),
                    &m.payload,
                    m.list,
                )?;
            }
        } else {
            self.post(s("secret"), &alert::payload(alerts), None)?;
        }
        Ok(())
    }
    fn post(&self, url: &str, payload: &V, attachment: Option<String>) -> Result<()> {
        let post = self
            .http
            .post(url)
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
        Ok(())
    }
}

#[cfg(test)]
pub fn send(k: &str, v: &V, alerts: &[&alert::Alert]) -> Result<()> {
    Delivery::new(&json!({(k):v})).send(k, alerts)
}
pub fn test(k: &str) -> Result<String> {
    Delivery::new(&load()?).send(k, &[&alert::Alert::sample()])?;
    Ok(format!("{k} test accepted"))
}
#[test]
fn deliver_simulated_webhooks_locally() -> Result<()> {
    let receiver = tiny_http::Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("{e}"))?;
    let url = format!("http://{}/", receiver.server_addr());
    let server = thread::spawn(move || {
        for channel in ["discord", "generic", "cards", "large"] {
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
                        && body.matches("This vehicle is made up").count() == 100
                );
                req.respond(tiny_http::Response::empty(204)).unwrap();
                continue;
            }
            let req_url = req.url().to_owned();
            let payload: V = serde_json::from_reader(req.as_reader()).unwrap();
            if channel != "generic" {
                assert!(req_url.ends_with(discord::QUERY));
                assert_eq!(payload["components"][0]["type"], 17);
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
                &[&alert::Alert::sample(); 100],
            )?;
            continue;
        }
        send(channel, &json!({"secret":url}), &[&alert::Alert::sample()])?;
    }
    server.join().unwrap();
    Ok(())
}
