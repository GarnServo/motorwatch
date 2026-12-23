use crate::valuation::{Rating, Worth};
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
    pub worth: Option<Worth>,
    // Whether the watch asked for deals, instead of every match.
    pub deal: bool,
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
            worth: Some(Worth {
                estimate: 88250,
                low: 80000,
                high: 97400,
                similar: 12,
            }),
            deal: true,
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
        self.worth.as_ref().map_or(0., |w| w.discount(self.price))
    }
    pub fn rating(&self) -> Option<Rating> {
        self.worth.as_ref().map(|w| w.rate(self.price))
    }
    /// What a deal is worth, or nothing for a plain match.
    pub fn bargain(&self) -> Option<&Worth> {
        self.worth.as_ref().filter(|_| self.deal)
    }
    pub fn saving(&self) -> i64 {
        self.bargain().map_or(0, |w| w.estimate - self.price)
    }
    pub fn is_deal(&self) -> bool {
        self.bargain().is_some()
    }
    // What others ask, for any vehicle that has an estimate.
    pub fn range(&self) -> Option<String> {
        let w = self.worth.as_ref()?;
        Some(format!(
            "Similar vehicles ask {} to {}",
            money(w.low),
            money(w.high)
        ))
    }
    pub fn caution(&self) -> Option<&'static str> {
        (self.deal && self.rating() == Some(Rating::Check))
            .then_some("Far below the usual price. Look for damage or a mistake in the advert.")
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
        if let Some(w) = self.bargain() {
            lines.push(format!(
                "{} below ({:.1}%) its {} estimate from {} similar vehicles",
                money(self.saving()),
                self.discount(),
                money(w.estimate),
                w.similar
            ));
        }
        lines.extend(self.range());
        lines.extend(self.caution().map(str::to_owned));
        lines.push(self.specs());
        lines.extend(self.link().map(str::to_owned));
        lines.retain(|line| !line.is_empty());
        lines.join("\n")
    }
    pub fn webhook(&self, subject: &str) -> Value {
        let event = match (self.simulated, self.is_deal()) {
            (true, _) => "test",
            (_, true) => "deal",
            _ => "match",
        };
        let mut out = json!({"event":event,"title":subject,"message":self.plain(),
            "vehicle":{"title":self.title,"price_nzd":self.price,"url":self.link(),"image":self.image(true),"kilometres":self.kilometres,"transmission":self.transmission,"location":self.location}});
        if let Some(w) = &self.worth {
            out["estimate_nzd"] = json!(w.estimate);
            out["low_nzd"] = json!(w.low);
            out["high_nzd"] = json!(w.high);
            out["rating"] = json!(self.rating());
        }
        if let Some(w) = self.bargain() {
            // Receivers built before the estimates read these names.
            out["median_nzd"] = json!(w.estimate);
            out["comparisons"] = json!(w.similar);
            out["discount_percent"] = json!((self.discount() * 10.).round() / 10.);
        }
        out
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
        deal: false,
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
            "$9,250 below (10.5%) its $88,250 estimate from 12 similar vehicles",
            "Similar vehicles ask $80,000 to $97,400",
            "37,465 km · Automatic · Christchurch City, Canterbury",
            "https://www.trademe.co.nz/a/motors/cars/bmw/i8/search"
        ]
    );
    // A plain match still says what its kind costs.
    assert!(!listing.plain().contains("below"));
    assert!(listing.plain().contains("Similar vehicles ask $80,000"));
    let cheap = Alert {
        price: 9_000,
        ..deal.clone()
    };
    assert!(cheap.plain().contains("Look for damage"));
    let events: Vec<_> = [payload(&[&deal]), payload(&[&listing]), payload(&both)]
        .iter()
        .map(|p| p["event"].clone())
        .collect();
    assert_eq!(events, ["test", "match", "digest"]);
}
