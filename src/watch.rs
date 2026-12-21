//! A watch is a same-named search, alert and two schedule rows.
//! Use the dashboard's native documents so all edits remain visible there.
use super::*;

const JOURNAL: &str = "watch-rollback.json";
const PARTS: [Section; 3] = [Section::Searches, Section::Schedule, Section::Alerts];

pub fn recover() -> Result<()> {
    if !path(JOURNAL).try_exists()? {
        return Ok(());
    }
    let before = config(JOURNAL)?;
    for part in PARTS {
        let file = part.file();
        let value = before.get(file).context("Incomplete watch rollback")?;
        let tmp = path(&format!("{file}.restore"));
        fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
        fs::rename(tmp, path(file))?;
    }
    fs::remove_file(path(JOURNAL))?;
    Ok(())
}

pub fn commit(before: &Settings, next: &Settings) -> Result<()> {
    ensure!(
        !path(JOURNAL).try_exists()?,
        "Unfinished settings recovery. Restart Motorwatch."
    );
    let mut backup = json!({});
    for part in PARTS {
        backup[part.file()] = before.section(part).clone();
        if before.section(part) != next.section(part) {
            check_edit_size(next.section(part))?;
        }
    }
    let tmp = path("watch-rollback.tmp");
    fs::write(&tmp, serde_json::to_vec(&backup)?)?;
    fs::rename(tmp, path(JOURNAL))?;
    let save = || -> Result<()> {
        for part in PARTS {
            if before.section(part) != next.section(part) {
                persist(next, part)?;
            }
        }
        fs::remove_file(path(JOURNAL))?;
        Ok(())
    };
    if let Err(err) = save() {
        recover().context("Watch rollback failed. Repair storage and restart Motorwatch")?;
        return Err(err);
    }
    browse::EPOCH.fetch_add(1, Ordering::Release);
    Ok(())
}

pub fn saved(name: &str) -> Result<V> {
    let cfg = config(Section::Searches.file())?;
    cfg["filter_sets"]
        .as_array()
        .and_then(|a| a.iter().find(|r| r["name"] == name))
        .cloned()
        .context("Unknown search")
}

fn row<'a>(plan: &'a mut V, job: &str, name: &str) -> Result<&'a mut V> {
    plan[job]["rows"]
        .as_array_mut()
        .and_then(|rows| rows.iter_mut().find(|r| r["name"] == name))
        .context("Missing schedule row")
}

fn pause(plan: &mut V, name: &str, paused: bool) -> Result<()> {
    for job in ["scraper", "mailer"] {
        let r = row(plan, job, name)?;
        if paused && r["interval"] != 0 {
            r["resume_interval"] = r["interval"].take();
            r["interval"] = json!(0);
        } else if !paused && r["interval"] == 0 {
            let old = r
                .as_object_mut()
                .unwrap()
                .remove("resume_interval")
                .context("Manual schedule. Set an interval with update_watch")?;
            r["interval"] = old;
        }
    }
    Ok(())
}

fn validate(s: &Settings) -> Result<()> {
    for rules in [&s.searches["filter_sets"], &s.alerts] {
        validate_filters(&serde_json::from_value::<Vec<Filter>>(rules.clone())?)?;
    }
    let plan: schedule::Plan = serde_json::from_value(s.schedule.clone())?;
    plan.scraper.validate_edit()?;
    plan.mailer.validate_edit()
}

fn route(s: &mut Settings, name: &str, args: &V, update: bool) -> Result<()> {
    let searches = s.searches["filter_sets"]
        .as_array()
        .context("Invalid searches")?;
    let alerts = s.alerts.as_array().context("Invalid alerts")?;
    for (job, rules) in [("scraper", searches), ("mailer", alerts)] {
        let mut r = if update {
            row(&mut s.schedule, job, name)?.clone()
        } else {
            json!({"name":name,"hour":18,"minute":0})
        };
        for field in ["hour", "minute", "interval"] {
            if let Some(value) = args.get(field) {
                r[field] = value.clone();
            }
        }
        if args.get("interval").is_some() {
            r.as_object_mut().unwrap().remove("resume_interval");
        }
        if job == "mailer"
            && let Some(k) = args["channel"].as_str()
        {
            r["channels"] = json!([k]);
        }
        schedule_row(&mut s.schedule[job], rules, r)?;
    }
    Ok(())
}

fn apply(s: &mut Settings, tool: &str, args: &V) -> Result<()> {
    let name = args["name"].as_str().context("Missing name")?;
    if matches!(tool, "pause_watch" | "resume_watch") {
        ensure!(
            s.alerts
                .as_array()
                .is_some_and(|rules| rules.iter().any(|v| v["name"] == name))
                && s.searches["filter_sets"]
                    .as_array()
                    .is_some_and(|rules| rules.iter().any(|v| v["name"] == name)),
            "Unknown watch"
        );
        return pause(&mut s.schedule, name, tool == "pause_watch");
    }
    let update = tool == "update_watch";
    let searches = s.searches["filter_sets"]
        .as_array_mut()
        .context("Invalid searches")?;
    let index = searches.iter().position(|r| r["name"] == name);
    let mut rule = if update || tool == "create_notification" {
        searches[index.context("Unknown search")?].clone()
    } else {
        json!({"name":name})
    };
    let mut alert = if update {
        s.alerts
            .as_array()
            .and_then(|a| a.iter().find(|v| v["name"] == name))
            .context("Unknown watch")?
            .clone()
    } else {
        rule.clone()
    };
    for (key, value) in args.as_object().unwrap() {
        if matches!(
            key.as_str(),
            "channel" | "interval" | "hour" | "minute" | "min_discount" | "run_now" | "name"
        ) {
            continue;
        }
        for target in [&mut rule, &mut alert] {
            if value.is_null() {
                target.as_object_mut().context("Invalid rule")?.remove(key);
            } else {
                target[key] = value.clone();
            }
        }
    }
    if let Some(i) = index {
        ensure!(
            update || searches[i] == rule,
            "Search already exists with different filters. Use update_watch or another name."
        );
        searches[i] = rule.clone();
    } else {
        searches.push(rule.clone());
    }
    let alerts = s.alerts.as_array_mut().context("Invalid alerts")?;
    let pos = alerts.iter().position(|r| r["name"] == name);
    let mut rule = alert;
    if !update || args.get("min_discount").is_some() {
        rule["all_matches"] = json!(args["min_discount"].is_null());
        rule["min_discount"] = args["min_discount"].clone();
    }
    if let Some(i) = pos {
        ensure!(
            update || (tool == "watch_vehicle" && alerts[i] == rule && index.is_some()),
            "Alert already exists. Use update_watch."
        );
        alerts[i] = rule;
    } else {
        alerts.push(rule);
    }
    if update
        && ["interval", "hour", "minute", "channel"]
            .iter()
            .all(|&key| args.get(key).is_none())
    {
        return Ok(());
    }
    let existing = pos.is_some() && !update;
    let old = existing.then(|| s.schedule.clone());
    route(s, name, args, update)?;
    if let Some(mut previous) = old {
        for job in ["scraper", "mailer"] {
            ensure!(
                row(&mut previous, job, name)? == row(&mut s.schedule, job, name)?,
                "Watch has a different schedule. Use update_watch."
            );
        }
        s.schedule = previous;
    }
    Ok(())
}

pub fn change(tool: &str, args: &V) -> Result<V> {
    let _guard = CONFIG.write().unwrap();
    ensure!(
        !path(JOURNAL).try_exists()?,
        "Unfinished watch recovery. Restart Motorwatch."
    );
    let before = load()?;
    let mut next = before.clone();
    apply(&mut next, tool, args)?;
    validate(&next)?;
    let name = args["name"].as_str().unwrap();
    let changed = PARTS.iter().any(|&p| before.section(p) != next.section(p));
    let mut result = json!({"name":name,"changed":changed,"search":next.searches["filter_sets"].as_array().unwrap().iter().find(|r|r["name"]==name),
        "alert":next.alerts.as_array().unwrap().iter().find(|r|r["name"]==name)});
    for job in ["scraper", "mailer"] {
        result[job] = row(&mut next.schedule, job, name)?.clone();
    }
    if tool == "preview_watch" {
        let channels = serde_json::to_value(notify::public()?)?;
        let k = args["channel"].as_str().context("Missing channel")?;
        result["channel_ready"] =
            json!(channels[k]["enabled"] == true && channels[k]["configured"] == true);
        result["saved"] = json!(false);
        return Ok(result);
    }
    if changed {
        if let Some(k) = args["channel"].as_str() {
            let channels = serde_json::to_value(notify::public()?)?;
            ensure!(
                channels[k]["enabled"] == true && channels[k]["configured"] == true,
                "Set up and enable {k} in Notifications first"
            );
        }
        commit(&before, &next)?;
    }
    result["saved"] = json!(true);
    drop(_guard);
    if changed && args["run_now"] == true {
        match start(JobKind::Scraper, vec![name.into()], None) {
            Ok(run) => result["run"] = json!(run),
            Err(e) => result["run_error"] = json!(e.to_string()),
        }
    }
    Ok(result)
}
