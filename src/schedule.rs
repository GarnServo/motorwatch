use super::*;
use std::collections::VecDeque;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Plan {
    pub scraper: Job,
    pub mailer: Job,
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Job {
    enabled: Option<bool>,
    hour: Option<u32>,
    minute: Option<u32>,
    filter_names: Option<Vec<String>>,
    rows: Option<Vec<Row>>,
}
#[derive(Deserialize)]
struct Row {
    name: String,
    hour: u32,
    minute: u32,
    interval: u32,
    #[serde(default)]
    channels: Vec<String>,
}
impl Job {
    pub fn validate_edit(&self) -> Result<()> {
        if self.rows.is_none() {
            ensure!(
                self.enabled.is_some()
                    && self.hour.is_some_and(|hour| hour < 24)
                    && self.minute.is_some_and(|minute| minute < 60)
                    && self.filter_names.is_some(),
                "Invalid time"
            );
        }
        self.validate()
    }
    pub fn permits(&self, name: &str, k: &str) -> bool {
        self.rows
            .iter()
            .flatten()
            .find(|r| r.name == name)
            .is_none_or(|r| r.channels.iter().any(|v| v == k))
    }
    pub fn validate(&self) -> Result<()> {
        let mut names = std::collections::HashSet::new();
        for r in self.rows.iter().flatten() {
            ensure!(
                names.insert(&r.name)
                    && !r.name.is_empty()
                    && r.hour < 24
                    && r.minute < 60
                    && matches!(r.interval, 0 | 15 | 30 | 60 | 120 | 240 | 360 | 720 | 1440)
                    && r.channels
                        .iter()
                        .all(|v| notify::CHANNELS.contains(&v.as_str())),
                "Invalid schedule or channel"
            );
        }
        Ok(())
    }
    fn due(&self, m: u32) -> Option<Vec<String>> {
        if let Some(rows) = &self.rows {
            let names: Vec<_> = rows
                .iter()
                .filter(|r| match r.interval {
                    0 => false,
                    1440 => m == r.hour * 60 + r.minute,
                    n => m.is_multiple_of(n),
                })
                .map(|r| r.name.clone())
                .collect();
            return (!names.is_empty()).then_some(names);
        }
        (self.enabled.unwrap_or(false)
            && m == self.hour.unwrap_or(0) * 60 + self.minute.unwrap_or(0))
        .then(|| self.filter_names.clone().unwrap_or_default())
    }
}
pub fn load() -> Result<Plan> {
    let cfg = config(settings::file("schedule")?)?;
    Ok(if cfg.is_null() {
        Plan::default()
    } else {
        serde_json::from_value(cfg)?
    })
}
static BACKLOG: Mutex<(usize, Option<std::time::Instant>)> = Mutex::new((0, None));
#[derive(Serialize)]
pub struct Backlog {
    count: usize,
    oldest_seconds: Option<u64>,
}
pub fn backlog() -> Backlog {
    let (count, since) = *BACKLOG.lock().unwrap();
    Backlog {
        count,
        oldest_seconds: since.map(|t| t.elapsed().as_secs()),
    }
}
pub fn worker() {
    let mut pending = VecDeque::new();
    let mut last = String::new();
    loop {
        let now = Local::now();
        let stamp = now.format("%Y-%m-%d-%H%M").to_string();
        if stamp != last {
            last = stamp.clone();
            let _guard = CONFIG.read().unwrap();
            match load() {
                Ok(plan) => {
                    for (job, s) in [
                        (JobKind::Scraper, plan.scraper),
                        (JobKind::Mailer, plan.mailer),
                    ] {
                        if let Some(names) = s.due(now.hour() * 60 + now.minute()) {
                            let label = job.label();
                            let slot = if s.rows.is_none() {
                                format!("{}-{label}", now.date_naive())
                            } else {
                                format!("{stamp}-{label}")
                            };
                            pending.push_back((job, names, slot, std::time::Instant::now()))
                        }
                    }
                }
                Err(e) => eprintln!("Schedule: {e}"),
            }
        }
        while !*BUSY.lock().unwrap() {
            let Some((job, names, slot, _)) = pending.front() else {
                break;
            };
            if let Err(e) = start(*job, names.clone(), Some(slot.clone())) {
                eprintln!("{e}");
                break;
            }
            pending.pop_front();
        }
        *BACKLOG.lock().unwrap() = (pending.len(), pending.front().map(|v| v.3));
        let wait = 60 - Local::now().second();
        thread::sleep(Duration::from_secs(
            if pending.is_empty() {
                wait
            } else {
                wait.min(5)
            }
            .into(),
        ));
    }
}
#[test]
fn mixed_cadences_and_routes() {
    let j: Job = serde_json::from_value(json!({"rows":[
    {"name":"wide","hour":8,"minute":0,"interval":1440,"channels":["email"]},
    {"name":"cheap","hour":0,"minute":0,"interval":15,"channels":["discord"]},
    {"name":"off","hour":0,"minute":0,"interval":0,"channels":[]}
    ]}))
    .unwrap();
    assert!(j.validate().is_ok());
    assert_eq!(j.due(480).unwrap(), ["wide", "cheap"]);
    assert_eq!(j.due(495).unwrap(), ["cheap"]);
    assert!(j.due(496).is_none());
    assert!(
        !j.permits("wide", "discord")
            && j.permits("cheap", "discord")
            && !j.permits("off", "email")
    );
}
