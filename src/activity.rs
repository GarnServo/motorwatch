//! Live progress and stage timings for the single running job.
use super::*;
use std::time::Instant;

#[derive(Default)]
struct Activity {
    message: String,
    done: usize,
    total: usize,
    stages: Vec<(&'static str, Instant)>,
    saving: Duration,
    searches: Vec<V>,
}

static CURRENT: Mutex<Option<Activity>> = Mutex::new(None);

#[derive(Serialize)]
pub struct Progress {
    pub progress: String,
    done: usize,
    total: usize,
}

fn update<T>(change: impl FnOnce(&mut Activity) -> T) -> T {
    change(CURRENT.lock().unwrap().get_or_insert_default())
}

pub fn begin(message: &str) {
    *CURRENT.lock().unwrap() = Some(Activity {
        message: message.into(),
        ..Default::default()
    });
}

pub fn stage(name: &'static str) {
    update(|a| {
        a.stages.push((name, Instant::now()));
        (a.done, a.total) = (0, 0);
    });
}

pub fn report(message: String, done: usize, total: usize) {
    update(|a| (a.message, a.done, a.total) = (message, done, total));
}

pub fn saved(elapsed: Duration) {
    update(|a| a.saving += elapsed);
}

pub fn searched(name: &str, model: &str, pages: u64, vehicles: usize, elapsed: Duration) {
    update(|a| {
        a.searches.push(json!({
            "name":name,"model":model,"pages":pages,"vehicles":vehicles,
            "ms":elapsed.as_millis() as u64
        }));
    });
}

pub fn progress() -> Progress {
    update(|a| Progress {
        progress: a.message.clone(),
        done: a.done,
        total: a.total,
    })
}

pub fn timings() -> V {
    update(|a| {
        let ends = a
            .stages
            .iter()
            .skip(1)
            .map(|(_, at)| *at)
            .chain([Instant::now()]);
        let stages: serde_json::Map<_, _> = a
            .stages
            .iter()
            .zip(ends)
            .map(|((name, start), end)| {
                ((*name).to_owned(), json!((end - *start).as_millis() as u64))
            })
            .collect();
        json!({"stages":stages,"saving":a.saving.as_millis() as u64,"searches":a.searches})
    })
}
