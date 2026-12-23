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

pub fn searched(result: V) {
    update(|a| a.searches.push(result));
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
        // A stage can come back, such as details after the messages.
        let mut stages = std::collections::BTreeMap::<_, u64>::new();
        for ((name, start), end) in a.stages.iter().zip(ends) {
            *stages.entry(*name).or_default() += (end - *start).as_millis() as u64;
        }
        json!({"stages":stages,"saving":a.saving.as_millis() as u64,"searches":a.searches})
    })
}
