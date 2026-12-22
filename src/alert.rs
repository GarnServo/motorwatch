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
    // Why this message comes now. Filled in just before sending.
    #[serde(skip)]
    pub watches: Vec<String>,
    #[serde(skip)]
    pub dropped: Option<i64>,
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
pub fn money(value: i64) -> String {
    format!("${}", number(value))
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
            watches: vec!["BMW i8".into()],
            dropped: Some(4000),
        }
    }
    pub fn discount(&self) -> f64 {
        100. * (1. - self.price as f64 / self.median)
    }
    pub fn saving(&self) -> i64 {
        (self.median - self.price as f64).round() as i64
    }
    pub fn is_deal(&self) -> bool {
        self.comparisons > 0
    }
    // The large photo, or the crop that the dashboard's list uses.
    pub fn image(&self, large: bool) -> Option<String> {
        let id = self.photo.as_deref()?.strip_suffix(".jpg")?;
        (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit())).then(|| {
            let size = if large { "1024sq" } else { "352x264c" };
            format!("https://trademe.tmcdn.co.nz/photoserver/{size}/{id}.jpg")
        })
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
        let mut lines = vec![self.title.clone(), money(self.price)];
        if self.simulated {
            lines.insert(0, "Test. This vehicle is made up.".into());
        }
        if let Some(n) = self.dropped {
            lines
                .last_mut()
                .unwrap()
                .push_str(&format!(" (down {})", money(n)));
        }
        if self.is_deal() {
            lines.push(format!(
                "{} below ({:.1}%) the {} median of {} similar vehicles",
                money(self.saving()),
                self.discount(),
                money(self.median.round() as i64),
                self.comparisons
            ));
        }
        lines.push(self.specs());
        lines.extend(self.link().map(str::to_owned));
        lines.retain(|line| !line.is_empty());
        lines.join("\n")
    }
    pub fn webhook(&self, subject: &str) -> Value {
        if !self.is_deal() {
            return json!({"event":"match","title":subject,"message":self.plain(),"vehicle":{"title":self.title,"price_nzd":self.price,"url":self.link(),"image":self.image(true),"kilometres":self.kilometres,"transmission":self.transmission,"location":self.location}});
        }
        json!({"event":if self.simulated{"test"}else{"deal"},"title":subject,"message":self.plain(),
 "vehicle":{"title":self.title,"price_nzd":self.price,"url":self.link(),"image":self.image(true),"kilometres":self.kilometres,"transmission":self.transmission,"location":self.location},
 "median_nzd":self.median,"comparisons":self.comparisons,"discount_percent":(self.discount()*10.).round()/10.})
    }
}

pub fn plain(alerts: &[&Alert]) -> String {
    alerts
        .iter()
        .map(|a| a.plain())
        .collect::<Vec<_>>()
        .join("\n\n")
}

// "3 deals and 1 new vehicle"
pub fn headline(alerts: &[&Alert]) -> String {
    let deals = alerts.iter().filter(|a| a.is_deal()).count();
    [(deals, "deal"), (alerts.len() - deals, "new vehicle")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}{}", if n == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" and ")
}
fn best(alerts: &[&Alert]) -> Option<String> {
    let deals = alerts.iter().filter(|a| a.is_deal());
    let top = deals.map(|a| a.discount()).max_by(f64::total_cmp)?;
    let up_to = if alerts.len() > 1 { "up to " } else { "" };
    Some(format!("{up_to}{top:.0}% below similar vehicles"))
}
// The watches behind a message, so nobody wonders why it came.
pub fn found_by(alerts: &[&Alert]) -> Option<String> {
    let mut names: Vec<&str> = vec![];
    for name in alerts.iter().flat_map(|a| &a.watches) {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(3);
    names.truncate(3);
    let list = names.join(", ");
    match (names.len(), more) {
        (0, _) => None,
        (_, 0) => Some(format!("Found by {list}")),
        _ => Some(format!("Found by {list} and {more} more")),
    }
}
pub fn summary(alerts: &[&Alert]) -> String {
    let mut best = best(alerts);
    if let Some(text) = &mut best {
        text[..1].make_ascii_uppercase();
    }
    [best, found_by(alerts)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}
// Everything that decides whether to open the message.
pub fn subject(alerts: &[&Alert]) -> String {
    let what = match alerts {
        [one] => {
            let test = if one.simulated { "Test: " } else { "" };
            let title: String = one.title.chars().filter(|c| !c.is_control()).collect();
            format!("{test}{title} · {}", money(one.price))
        }
        _ => headline(alerts),
    };
    match best(alerts) {
        Some(best) => format!("{what} · {best}"),
        None => what,
    }
}

// What a generic webhook receives.
pub fn payload(alerts: &[&Alert]) -> Value {
    let subject = subject(alerts);
    if let [one] = alerts {
        return one.webhook(&subject);
    }
    json!({"event":"digest","title":subject,"deals":alerts.iter().map(|a|a.webhook(&subject)).collect::<Vec<_>>()})
}

#[test]
fn a_message_says_what_and_why() {
    let deal = Alert::sample();
    let listing = Alert {
        comparisons: 0,
        simulated: false,
        dropped: None,
        watches: ["BMW i8", "Coupes", "Hybrids", "Any"]
            .map(String::from)
            .to_vec(),
        ..deal.clone()
    };
    assert_eq!(
        subject(&[&deal]),
        "Test: 2014 BMW i8 · $79,000 · 10% below similar vehicles"
    );
    assert_eq!(subject(&[&listing]), "2014 BMW i8 · $79,000");
    assert_eq!(subject(&[&listing, &listing]), "2 new vehicles");
    let both = [&deal, &listing, &deal];
    assert_eq!(
        subject(&both),
        "2 deals and 1 new vehicle · up to 10% below similar vehicles"
    );
    assert_eq!(
        summary(&both),
        "Up to 10% below similar vehicles · Found by BMW i8, Coupes, Hybrids and 1 more"
    );
    assert_eq!(
        deal.plain().lines().collect::<Vec<_>>(),
        [
            "Test. This vehicle is made up.",
            "2014 BMW i8",
            "$79,000 (down $4,000)",
            "$9,250 below (10.5%) the $88,250 median of 2 similar vehicles",
            "37,465 km · Automatic · Christchurch City, Canterbury",
            "https://www.trademe.co.nz/a/motors/cars/bmw/i8/search"
        ]
    );
    assert!(!listing.plain().contains("median"));
    let events: Vec<_> = [payload(&[&deal]), payload(&[&listing]), payload(&both)]
        .iter()
        .map(|p| p["event"].clone())
        .collect();
    assert_eq!(events, ["test", "match", "digest"]);
}
