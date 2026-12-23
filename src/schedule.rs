use super::*;
use chrono::NaiveDateTime;
use std::collections::{BTreeMap, VecDeque};

// Watches to check in one job. Their matches go out as soon as they are known.
struct Due {
    check: Vec<String>,
    slot: Slot,
}
impl Due {
    fn new(watches: &[&watch::Watch], at: NaiveDateTime) -> Self {
        let ids =
            |list: &mut dyn Iterator<Item = &&watch::Watch>| list.map(|w| w.id.clone()).collect();
        Self {
            check: ids(&mut watches.iter()),
            slot: Slot {
                stamp: at.format("%Y-%m-%d-%H%M").to_string(),
                send: ids(&mut watches.iter().filter(|w| w.sends())),
            },
        }
    }
}

fn due(watches: &[watch::Watch], now: NaiveDateTime) -> Option<Due> {
    let minute = now.hour() * 60 + now.minute();
    let due: Vec<_> = watches.iter().filter(|w| w.due(minute)).collect();
    (!due.is_empty()).then(|| Due::new(&due, now))
}

// Daily checks whose time passed while the app or the computer was off. A watch
// that has never been checked did not miss anything. Each job keeps the slot of
// the time it missed, so it can only run once.
fn missed(watches: &[watch::Watch], checks: &[watch::Check], now: NaiveDateTime) -> Vec<Due> {
    let mut late = BTreeMap::<_, Vec<_>>::new();
    for w in watches {
        let Some(at) = w.last_due(now) else { continue };
        let checked = checks.iter().find(|c| c.watch == w.id);
        if checked.is_some_and(|c| c.checked < at.format("%Y-%m-%dT%H:%M:%S").to_string()) {
            late.entry(at).or_default().push(w);
        }
    }
    late.into_iter().map(|(at, w)| Due::new(&w, at)).collect()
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
    let mut last: Option<NaiveDateTime> = None;
    let mut asleep = false;
    loop {
        let now = Local::now().naive_local();
        let now = now
            .with_second(0)
            .and_then(|t| t.with_nanosecond(0))
            .unwrap_or(now);
        if last != Some(now) {
            // Catch up a minute after a gap, when the network is back.
            let awake = std::mem::replace(
                &mut asleep,
                last.is_none_or(|t| now - t > chrono::Duration::minutes(2)),
            );
            last = Some(now);
            match jobs(now, awake) {
                Ok(jobs) => {
                    pending.extend(jobs.into_iter().map(|j| (j, std::time::Instant::now())))
                }
                Err(e) => eprintln!("Schedule: {e}"),
            }
        }
        while !*BUSY.lock().unwrap() {
            let Some((job, since)) = pending.pop_front() else {
                break;
            };
            if let Err(e) = start(JobKind::Scraper, job.check.clone(), Some(job.slot.clone())) {
                eprintln!("{e}");
                pending.push_front((job, since));
                break;
            }
        }
        *BACKLOG.lock().unwrap() = (pending.len(), pending.front().map(|v| v.1));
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
fn jobs(now: NaiveDateTime, catch_up: bool) -> Result<Vec<Due>> {
    let _guard = CONFIG.read().unwrap();
    let watches = watch::book()?.watches;
    let mut jobs = if catch_up {
        missed(&watches, &watch::checks(&db()?)?, now)
    } else {
        vec![]
    };
    jobs.extend(due(&watches, now));
    Ok(jobs)
}

#[cfg(test)]
fn sample() -> Vec<watch::Watch> {
    serde_json::from_value(json!([
    {"id":"a","name":"wide","hour":8,"interval":1440,"alert":{"mode":"all","channels":["email"]}},
    {"id":"b","name":"quiet","interval":15},
    {"id":"c","name":"off","interval":0,"alert":{"mode":"all","channels":["email"]}},
    {"id":"d","name":"paused","interval":1440,"hour":8,"paused":true},
    {"id":"e","name":"later","interval":1440,"hour":9}
    ]))
    .unwrap()
}
#[cfg(test)]
fn plain(d: Due) -> (String, String, String) {
    (d.slot.stamp, d.check.concat(), d.slot.send.concat())
}
#[cfg(test)]
fn at(time: &str) -> NaiveDateTime {
    format!("2026-12-23T{time}:00").parse().unwrap()
}
#[test]
fn a_check_reports_only_the_watches_that_send() {
    let due = |time| due(&sample(), at(time)).map(plain);
    let job = |stamp: &str, check: &str, send: &str| {
        Some((format!("2026-12-23-{stamp}"), check.into(), send.into()))
    };
    assert_eq!(due("08:00"), job("0800", "ab", "a"));
    assert_eq!(due("08:15"), job("0815", "b", ""));
    assert_eq!(due("08:16"), None);
}
#[test]
fn only_missed_daily_checks_are_caught_up() {
    let missed = |time, checked: &[(&str, &str)]| {
        let checks: Vec<_> = checked
            .iter()
            .map(|(id, at)| watch::Check::at(id, at))
            .collect();
        missed(&sample(), &checks, at(time))
            .into_iter()
            .map(plain)
            .collect::<Vec<_>>()
    };
    let job =
        |stamp: &str, id: &str, send: &str| (stamp.to_owned(), id.to_owned(), send.to_owned());
    let old = "2026-12-20T18:00:00";
    let all = ["a", "b", "c", "d", "e"].map(|id| (id, old));
    assert_eq!(
        missed("08:30", &all),
        [
            job("2026-12-22-0900", "e", ""),
            job("2026-12-23-0800", "a", "a")
        ]
    );
    // Checked on time, checked by hand since, or never checked.
    assert!(
        missed(
            "08:30",
            &[("a", "2026-12-23T08:00:03"), ("e", "2026-12-22T12:00:00")]
        )
        .is_empty()
    );
    assert!(missed("08:30", &[]).is_empty());
}
