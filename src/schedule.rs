use super::*;
use std::collections::VecDeque;

// What to run in one minute. Digests follow the searches they report on.
fn due(watches: &[watch::Watch], minute: u32) -> Vec<(JobKind, Vec<String>)> {
    let due: Vec<_> = watches.iter().filter(|w| w.due(minute)).collect();
    let ids = |list: &[&watch::Watch]| list.iter().map(|w| w.id.clone()).collect::<Vec<_>>();
    let sending: Vec<_> = due.iter().copied().filter(|w| w.sends()).collect();
    [
        (JobKind::Scraper, ids(&due)),
        (JobKind::Mailer, ids(&sending)),
    ]
    .into_iter()
    .filter(|(_, ids)| !ids.is_empty())
    .collect()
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
            match watch::book() {
                Ok(book) => {
                    for (job, ids) in due(&book.watches, now.hour() * 60 + now.minute()) {
                        let slot = format!("{stamp}-{}", job.label());
                        pending.push_back((job, ids, slot, std::time::Instant::now()))
                    }
                }
                Err(e) => eprintln!("Schedule: {e}"),
            }
        }
        while !*BUSY.lock().unwrap() {
            let Some((job, ids, slot, _)) = pending.front() else {
                break;
            };
            if let Err(e) = start(*job, ids.clone(), Some(slot.clone())) {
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
fn digests_follow_the_searches_that_ran() {
    let watches: Vec<watch::Watch> = serde_json::from_value(json!([
    {"id":"a","name":"wide","hour":8,"interval":1440,"alert":{"mode":"all","channels":["email"]}},
    {"id":"b","name":"quiet","interval":15},
    {"id":"c","name":"off","interval":0,"alert":{"mode":"all","channels":["email"]}},
    {"id":"d","name":"paused","interval":15,"paused":true}
    ]))
    .unwrap();
    let due = |minute| {
        due(&watches, minute)
            .into_iter()
            .map(|(job, ids)| (job.label(), ids.concat()))
            .collect::<Vec<_>>()
    };
    let pair = |job, ids: &str| (job, ids.to_owned());
    assert_eq!(due(480), [pair("scraper", "ab"), pair("mailer", "a")]);
    assert_eq!(due(495), [pair("scraper", "b")]);
    assert!(due(496).is_empty());
}
