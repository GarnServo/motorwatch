use serde_json::{Value, json};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Alert {
    pub title: String,
    pub url: String,
    pub photo: Option<String>,
    pub location: Option<String>,
    pub kilometres: Option<i64>,
    pub transmission: Option<String>,
    pub price: i64,
    pub median: f64,
    pub comparisons: usize,
    pub simulated: bool,
}

pub fn number(value: i64) -> String {
    let s = value.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c)
    }
    out
}

impl Alert {
    pub fn sample() -> Self {
        Self {
            title: "2014 BMW i8".into(),
            photo: None,
            price: 79000,
            median: 88250.,
            comparisons: 2,
            location: Some("Christchurch City, Canterbury".into()),
            kilometres: Some(37465),
            transmission: Some("Automatic".into()),
            url: "https://www.trademe.co.nz/a/motors/cars/bmw/i8/search".into(),
            simulated: true,
        }
    }
    pub fn discount(&self) -> f64 {
        100. * (1. - self.price as f64 / self.median)
    }
    pub fn saving(&self) -> i64 {
        (self.median - self.price as f64).round() as i64
    }
    pub fn image(&self) -> Option<String> {
        let id = self.photo.as_deref()?.strip_suffix(".jpg")?;
        (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
            .then(|| format!("https://trademe.tmcdn.co.nz/photoserver/1024sq/{id}.jpg"))
    }
    pub fn link(&self) -> Option<&str> {
        crate::vehicle_link(&self.url).then_some(&self.url)
    }
    pub fn specs(&self) -> String {
        [
            self.kilometres.map(|n| format!("{} km", number(n))),
            self.transmission.clone(),
            self.location.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
    pub fn plain(&self) -> String {
        if self.comparisons == 0 {
            return format!(
                "{}\nNZ${}\n{}\n{}",
                self.title,
                self.price,
                self.specs(),
                self.link().unwrap_or("")
            );
        }
        let prefix = if self.simulated {
            "TEST · Simulated deal\n"
        } else {
            ""
        };
        format!(
            "{prefix}{}   NZ${}\n{:.1}% below NZ${:.0} median ({} comparable listings)\n{}\n{}",
            self.title,
            self.price,
            self.discount(),
            self.median,
            self.comparisons,
            self.specs(),
            self.link().unwrap_or("")
        )
    }
    pub fn webhook(&self, channel: &str, subject: &str) -> Value {
        if self.comparisons == 0 && channel != "discord" {
            return json!({"event":"match","title":subject,"message":self.plain(),"vehicle":{"title":self.title,"price_nzd":self.price,"url":self.link(),"image":self.image(),"kilometres":self.kilometres,"transmission":self.transmission,"location":self.location}});
        }
        if channel != "discord" {
            return json!({"event":if self.simulated{"test"}else{"deal"},"title":subject,"message":self.plain(),
 "vehicle":{"title":self.title,"price_nzd":self.price,"url":self.link(),"image":self.image(),"kilometres":self.kilometres,"transmission":self.transmission,"location":self.location},
 "median_nzd":self.median,"comparisons":self.comparisons,"discount_percent":(self.discount()*10.).round()/10.});
        }
        let mut embed = json!({
        "color":0xfe551b,
        "author":{"name":if self.simulated{"Motorwatch  /  TEST · Simulated deal"}else{"Motorwatch  /  Deal alert"}},
        "title":self.title.chars().take(125).collect::<String>(),
        "description":format!("**{:.1}% below median** · NZ${} less than comparable listings\n{}",self.discount(),number(self.saving()),self.specs().chars().take(400).collect::<String>()),
        "fields":[{"name":"Listing price","value":format!("NZ${}",number(self.price)),"inline":true},
        {"name":"Median price","value":format!("NZ${}",number(self.median.round() as i64)),"inline":true},
        {"name":"Comparisons","value":self.comparisons.to_string(),"inline":true}],
        "footer":{"text":subject.chars().take(180).collect::<String>()}
        });
        if self.comparisons == 0 {
            embed["author"]["name"] = json!("Motorwatch  /  Listing match");
            embed["description"] = json!(self.specs());
            embed["fields"].as_array_mut().unwrap().truncate(1);
        }
        if let Some(url) = self.link() {
            embed["url"] = json!(url)
        }
        if let Some(url) = self.image() {
            embed["image"] = json!({"url":url})
        }
        json!({"embeds":[embed],"allowed_mentions":{"parse":[]}})
    }
}
#[test]
fn realistic_payloads() {
    let mut a = Alert::sample();
    a.photo = Some("123.jpg".into());
    let d = a.webhook("discord", "Test");
    assert_eq!(d["embeds"][0]["color"], 0xfe551b);
    assert!(
        d["embeds"][0]["description"]
            .as_str()
            .unwrap()
            .contains("10.5%")
    );
    assert!(d["embeds"][0]["image"]["url"].is_string());
    assert_eq!(d["allowed_mentions"]["parse"], json!([]));
    assert_eq!(a.webhook("generic", "Test")["event"], "test");
    a.simulated = false;
    a.photo = None;
    assert!(
        a.webhook("discord", "alert")["embeds"][0]
            .get("image")
            .is_none()
    );
    assert_eq!(a.webhook("generic", "alert")["event"], "deal");
}

pub fn digest(k: &str, subject: &str, alerts: &[&Alert]) -> (Value, Option<String>) {
    if let [a] = alerts {
        return (a.webhook(k, subject), None);
    }
    if k != "discord" {
        return (
            json!({"event":"digest","title":subject,"deals":alerts.iter().map(|a|a.webhook(k,subject)).collect::<Vec<_>>()}),
            None,
        );
    }
    let mut lines = String::new();
    let mut file = None;
    for a in alerts {
        let title: String = a
            .title
            .chars()
            .filter(|c| !c.is_control() && !"[]*_~|`\\".contains(*c))
            .take(80)
            .collect();
        let link = a
            .link()
            .map(|u| format!("[{title}]({})", u.replace(')', "%29")))
            .unwrap_or(title);
        let line = if a.comparisons == 0 {
            format!("{link}\n**NZ${}** · {}\n\n", number(a.price), a.specs())
        } else {
            format!(
                "{link}\n**NZ${}** · {:.1}% below NZ${} median\n\n",
                number(a.price),
                a.discount(),
                number(a.median.round() as i64)
            )
        };
        if lines.encode_utf16().count() + line.encode_utf16().count() > 4000 {
            lines.push_str("Full digest attached as motorwatch.txt");
            file = Some(
                alerts
                    .iter()
                    .map(|a| a.plain())
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            );
            break;
        }
        lines.push_str(&line);
    }
    (
        json!({"allowed_mentions":{"parse":[]},"embeds":[{"author":{"name":"Motorwatch  /  Deal digest"},"color":0xfe551b,"title":subject,"description":lines}]}),
        file,
    )
}
#[test]
fn digest_limits() {
    let a = Alert::sample();
    let (embed, file) = digest("discord", "test", &[&a; 10]);
    assert!(file.is_none());
    assert_eq!(
        embed["embeds"][0]["description"]
            .as_str()
            .unwrap()
            .matches("NZ$79,000")
            .count(),
        10
    );
    assert_eq!(
        digest("discord", "test", &[&a; 100])
            .1
            .unwrap()
            .matches("BMW")
            .count(),
        100
    );
    assert_eq!(
        digest("generic", "test", &[&a; 15]).0["deals"]
            .as_array()
            .unwrap()
            .len(),
        15
    );
}
