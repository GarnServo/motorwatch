"""
TradeMe Scraper — Flask UI
Run with: python app.py
Then open http://localhost:5000
"""

import atexit
import json
import logging
import os
import sqlite3
import subprocess
import sys
import threading
import uuid
from datetime import datetime
from pathlib import Path
from urllib.parse import urlencode

from apscheduler.schedulers.background import BackgroundScheduler
from apscheduler.triggers.cron import CronTrigger
from flask import Flask, jsonify, render_template, request

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s [%(levelname)s] %(message)s",
    datefmt="%Y-%m-%d %H:%M:%S",
    stream=sys.stdout,
)
log = logging.getLogger("trademe")
# Quiet down the noisy per-request access log line APScheduler's executor emits —
# our own job start/finish lines already cover that.
logging.getLogger("apscheduler.executors.default").setLevel(logging.WARNING)

app = Flask(__name__)

BASE_DIR = Path(__file__).parent
# All runtime data (db + editable JSON config) lives under DATA_DIR so it can be
# bind-mounted as a single directory in Docker. Defaults to BASE_DIR for running
# the app directly on your machine without Docker.
DATA_DIR = Path(os.environ.get("DATA_DIR", BASE_DIR))
DB_PATH = DATA_DIR / "trademe_cars.db"
SCRAPER_FILTERS_PATH = DATA_DIR / "scraper_filters.json"
MAILER_FILTERS_PATH  = DATA_DIR / "mailer_filters.json"
SCHEDULE_PATH        = DATA_DIR / "schedule_config.json"
EMAIL_CONFIG_PATH    = DATA_DIR / "email_config.json"
ENV_PATH             = DATA_DIR / ".env"

DEFAULT_EMAIL_CONFIG = {
    "provider":   "gmail",
    "smtp_host":  "smtp.gmail.com",
    "smtp_port":  465,
    "smtp_user":  "",
    "email_from": "",
    "email_to":   "",
}

jobs = {}  # job_id -> {"output": str, "done": bool, "ok": bool}
last_scheduled_run = {}  # "scraper"/"mailer" -> {"time", "ok", "output"}

scheduler = BackgroundScheduler(timezone="Pacific/Auckland")


# ── Helpers ───────────────────────────────────────────────────────────────────

def get_db():
    con = sqlite3.connect(DB_PATH)
    con.row_factory = sqlite3.Row
    return con


def load_json(path):
    if path.exists():
        return json.loads(path.read_text())
    return []


def save_json(path, data):
    path.write_text(json.dumps(data, indent=2))


def load_schedule() -> dict:
    if SCHEDULE_PATH.exists():
        return json.loads(SCHEDULE_PATH.read_text())
    return {
        "scraper": {"enabled": False, "hour": 8, "minute": 0,  "filter_names": []},
        "mailer":  {"enabled": False, "hour": 8, "minute": 30, "filter_names": []},
    }


def load_email_config() -> dict:
    if EMAIL_CONFIG_PATH.exists():
        return {**DEFAULT_EMAIL_CONFIG, **json.loads(EMAIL_CONFIG_PATH.read_text())}
    return dict(DEFAULT_EMAIL_CONFIG)


def read_env_var(key: str) -> str | None:
    """Read a single KEY=VALUE out of data/.env. Kept separate from JSON config
    so the SMTP password never ends up in a file we'd otherwise treat as safe
    to display back in the UI wholesale."""
    if not ENV_PATH.exists():
        return None
    for line in ENV_PATH.read_text().splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or "=" not in stripped:
            continue
        k, _, v = stripped.partition("=")
        if k.strip() == key:
            return v.strip()
    return None


def write_env_var(key: str, value: str):
    """Set (or add) a single KEY=VALUE in data/.env, leaving any other lines alone."""
    lines = []
    found = False
    if ENV_PATH.exists():
        for line in ENV_PATH.read_text().splitlines():
            stripped = line.strip()
            if stripped and not stripped.startswith("#") and "=" in stripped:
                k, _, _ = stripped.partition("=")
                if k.strip() == key:
                    lines.append(f"{key}={value}")
                    found = True
                    continue
            lines.append(line)
    if not found:
        lines.append(f"{key}={value}")
    ENV_PATH.write_text("\n".join(lines) + "\n")


def apply_schedule(config: dict):
    """Remove existing scheduled jobs and re-add from config."""
    for type_ in ["scraper", "mailer"]:
        job_id = f"scheduled_{type_}"
        if scheduler.get_job(job_id):
            scheduler.remove_job(job_id)
        cfg = config.get(type_, {})
        if cfg.get("enabled"):
            scheduler.add_job(
                run_scheduled,
                CronTrigger(hour=cfg["hour"], minute=cfg["minute"]),
                args=[type_, cfg.get("filter_names", [])],
                id=job_id,
                replace_existing=True,
                # APScheduler's default grace period is 1 second — if the container
                # was mid-restart (rebuild, host asleep, etc.) at the scheduled time,
                # the run is silently skipped rather than fired late. Give it a few
                # hours of slack so a brief restart around the scheduled time still
                # results in the job running once the app is back up.
                misfire_grace_time=3 * 60 * 60,
            )


def run_subprocess(job_id: str, cmd: list, label: str):
    log.info(f"[{label}] starting — {' '.join(cmd[1:])}")
    try:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            cwd=str(BASE_DIR),
        )
        output = ""
        for line in proc.stdout:
            output += line
            jobs[job_id]["output"] = output
            stripped = line.rstrip()
            if stripped:
                log.info(f"[{label}] {stripped}")
        proc.wait()
        jobs[job_id]["done"] = True
        jobs[job_id]["ok"] = proc.returncode == 0
        if jobs[job_id]["ok"]:
            log.info(f"[{label}] finished OK")
        else:
            log.warning(f"[{label}] finished with exit code {proc.returncode}")
    except Exception as e:
        jobs[job_id]["output"] += f"\nError: {e}"
        jobs[job_id]["done"] = True
        jobs[job_id]["ok"] = False
        log.error(f"[{label}] crashed: {e}")


def run_scheduled(type_: str, filter_names: list):
    """Called by APScheduler — runs scraper or mailer and records the result."""
    cmd = [sys.executable, str(BASE_DIR / f"{type_}.py")]
    if filter_names:
        cmd += ["--filters", ",".join(filter_names)]
    job_id = str(uuid.uuid4())
    jobs[job_id] = {"output": "", "done": False, "ok": False}
    log.info(f"[{type_}] scheduled run triggered (filters: {', '.join(filter_names) if filter_names else 'all'})")
    run_subprocess(job_id, cmd, label=f"{type_}/scheduled")  # blocks in scheduler thread — that's fine
    last_scheduled_run[type_] = {
        "time": datetime.now().strftime("%Y-%m-%d %H:%M"),
        "ok":   jobs[job_id]["ok"],
        "output": jobs[job_id]["output"][-600:],  # keep last 600 chars
    }


def next_run_str(type_: str) -> str | None:
    job = scheduler.get_job(f"scheduled_{type_}")
    if job and job.next_run_time:
        return job.next_run_time.strftime("%Y-%m-%d %H:%M")
    return None


def get_distinct_makes() -> list[str]:
    """Distinct makes already in the DB, used to power the make filter's suggestions."""
    try:
        con = get_db()
        rows = con.execute(
            "SELECT DISTINCT make FROM listings WHERE make IS NOT NULL AND make != '' ORDER BY make"
        ).fetchall()
        con.close()
        return [r[0] for r in rows]
    except Exception:
        return []


def add_num_filter(where: list, params: list, raw: str, column: str, op: str):
    """Append a numeric WHERE clause if `raw` parses cleanly; silently skip otherwise
    (a listing filter that can't be parsed should be ignored, not error the page)."""
    if not raw:
        return
    try:
        value = float(raw) if "." in raw else int(raw)
    except ValueError:
        return
    where.append(f"{column} {op} ?")
    params.append(value)


# ── Routes ────────────────────────────────────────────────────────────────────

@app.route("/")
def index():
    try:
        con = get_db()
        total = con.execute("SELECT COUNT(*) FROM listings").fetchone()[0]
        today = con.execute(
            "SELECT COUNT(*) FROM listings WHERE date_scraped >= date('now')"
        ).fetchone()[0]
        week = con.execute(
            "SELECT COUNT(*) FROM listings WHERE date_scraped >= date('now', '-7 days')"
        ).fetchone()[0]
        con.close()
    except Exception:
        total = today = week = 0

    scraper_config = load_json(SCRAPER_FILTERS_PATH) or {"max_pages": 10, "filter_sets": []}
    scraper_names  = [f.get("name") or f"Filter {i+1}" for i, f in enumerate(scraper_config.get("filter_sets", []))]
    mailer_filters = load_json(MAILER_FILTERS_PATH) or []
    mailer_names   = [f.get("name") or f"Filter {i+1}" for i, f in enumerate(mailer_filters)]
    schedule       = load_schedule()

    return render_template(
        "index.html",
        total=total, today=today, week=week,
        scraper_names=scraper_names,
        mailer_names=mailer_names,
        schedule=schedule,
        scraper_next=next_run_str("scraper"),
        mailer_next=next_run_str("mailer"),
        scraper_last=last_scheduled_run.get("scraper"),
        mailer_last=last_scheduled_run.get("mailer"),
    )


@app.route("/listings")
def listings():
    page = max(1, int(request.args.get("page", 1)))
    per_page = 50
    offset = (page - 1) * per_page

    filters = {
        "q":         request.args.get("q", "").strip(),
        "make":      request.args.get("make", "").strip(),
        "model":     request.args.get("model", "").strip(),
        "price_min": request.args.get("price_min", "").strip(),
        "price_max": request.args.get("price_max", "").strip(),
        "kms_min":   request.args.get("kms_min", "").strip(),
        "kms_max":   request.args.get("kms_max", "").strip(),
        "year_min":  request.args.get("year_min", "").strip(),
        "year_max":  request.args.get("year_max", "").strip(),
        "listed_as": request.args.get("listed_as", "").strip(),
        "region_id": request.args.get("region_id", "").strip(),
        "date_from": request.args.get("date_from", "").strip(),
        "date_to":   request.args.get("date_to", "").strip(),
    }
    filters_active = any(filters.values())

    where: list = []
    params: list = []

    if filters["q"]:
        where.append("title LIKE ?")
        params.append(f"%{filters['q']}%")
    if filters["make"]:
        where.append("make LIKE ?")
        params.append(f"%{filters['make']}%")
    if filters["model"]:
        where.append("model LIKE ?")
        params.append(f"%{filters['model']}%")
    add_num_filter(where, params, filters["price_min"], "price", ">=")
    add_num_filter(where, params, filters["price_max"], "price", "<=")
    add_num_filter(where, params, filters["kms_min"], "kilometres", ">=")
    add_num_filter(where, params, filters["kms_max"], "kilometres", "<=")
    add_num_filter(where, params, filters["year_min"], "year", ">=")
    add_num_filter(where, params, filters["year_max"], "year", "<=")
    add_num_filter(where, params, filters["region_id"], "region_id", "=")
    if filters["listed_as"] in ("classifieds", "auctions"):
        where.append("listed_as = ?")
        params.append(filters["listed_as"])
    if filters["date_from"]:
        where.append("date_scraped >= ?")
        params.append(filters["date_from"])
    if filters["date_to"]:
        where.append("date_scraped <= ?")
        params.append(filters["date_to"] + " 23:59:59")

    where_sql = ("WHERE " + " AND ".join(where)) if where else ""

    try:
        con = get_db()
        total = con.execute(f"SELECT COUNT(*) FROM listings {where_sql}", params).fetchone()[0]
        rows = con.execute(
            f"""
            SELECT listing_id, title, price, kilometres, year, make, model,
                   url, date_scraped, listed_as, region_id
            FROM listings
            {where_sql}
            ORDER BY date_scraped DESC
            LIMIT ? OFFSET ?
            """,
            params + [per_page, offset],
        ).fetchall()
        makes = get_distinct_makes()
        con.close()
    except Exception:
        total, rows, makes = 0, [], []

    pages = max(1, (total + per_page - 1) // per_page)
    filter_qs = urlencode({k: v for k, v in filters.items() if v})

    return render_template(
        "listings.html",
        rows=rows, page=page, pages=pages, total=total,
        filters=filters, filters_active=filters_active,
        makes=makes, filter_qs=filter_qs,
    )


@app.route("/filters")
def filters():
    scraper_config = load_json(SCRAPER_FILTERS_PATH) or {"max_pages": 10, "filter_sets": []}
    return render_template(
        "filters.html",
        scraper_config=scraper_config,
        mailer_filters=load_json(MAILER_FILTERS_PATH),
    )


@app.route("/filters/scraper", methods=["POST"])
def save_scraper_filters():
    save_json(SCRAPER_FILTERS_PATH, request.get_json())
    return jsonify({"ok": True})


@app.route("/filters/mailer", methods=["POST"])
def save_mailer_filters():
    save_json(MAILER_FILTERS_PATH, request.get_json())
    return jsonify({"ok": True})


@app.route("/settings")
def settings():
    return render_template(
        "settings.html",
        email_config=load_email_config(),
        smtp_pass_set=bool(read_env_var("SMTP_PASS")),
    )


@app.route("/settings/email", methods=["POST"])
def save_email_settings():
    body = request.get_json() or {}

    config = {
        "provider":   body.get("provider", "gmail"),
        "smtp_host":  (body.get("smtp_host") or "").strip(),
        "smtp_port":  int(body.get("smtp_port") or 465),
        "smtp_user":  (body.get("smtp_user") or "").strip(),
        "email_from": (body.get("email_from") or "").strip(),
        "email_to":   (body.get("email_to") or "").strip(),
    }
    save_json(EMAIL_CONFIG_PATH, config)

    # Only touch the password if the user actually typed a new one — an empty
    # field means "leave it as-is", not "clear it".
    smtp_pass = body.get("smtp_pass")
    if smtp_pass:
        write_env_var("SMTP_PASS", smtp_pass)
        log.info("SMTP password updated via Settings page")

    log.info(f"Email settings updated (provider={config['provider']}, host={config['smtp_host']})")
    return jsonify({"ok": True})


@app.route("/schedule", methods=["POST"])
def save_schedule():
    config = request.get_json()
    save_json(SCHEDULE_PATH, config)
    apply_schedule(config)
    log.info(
        "Schedule updated — "
        f"scraper: {'enabled' if config.get('scraper', {}).get('enabled') else 'disabled'} "
        f"({next_run_str('scraper') or 'n/a'}), "
        f"mailer: {'enabled' if config.get('mailer', {}).get('enabled') else 'disabled'} "
        f"({next_run_str('mailer') or 'n/a'})"
    )
    return jsonify({
        "ok": True,
        "scraper_next": next_run_str("scraper"),
        "mailer_next":  next_run_str("mailer"),
    })


@app.route("/run/scraper", methods=["POST"])
def run_scraper():
    body = request.get_json() or {}
    selected = body.get("filter_names", [])
    cmd = [sys.executable, str(BASE_DIR / "scraper.py")]
    if selected:
        cmd += ["--filters", ",".join(selected)]
    job_id = str(uuid.uuid4())
    jobs[job_id] = {"output": "Starting scraper...\n", "done": False, "ok": False}
    log.info(f"[scraper] manual run triggered (filters: {', '.join(selected) if selected else 'all'})")
    t = threading.Thread(target=run_subprocess, args=(job_id, cmd, "scraper/manual"))
    t.daemon = True
    t.start()
    return jsonify({"job_id": job_id})


@app.route("/run/mailer", methods=["POST"])
def run_mailer():
    body = request.get_json() or {}
    selected = body.get("filter_names", [])
    cmd = [sys.executable, str(BASE_DIR / "mailer.py")]
    if selected:
        cmd += ["--filters", ",".join(selected)]
    job_id = str(uuid.uuid4())
    jobs[job_id] = {"output": "Starting mailer...\n", "done": False, "ok": False}
    log.info(f"[mailer] manual run triggered (filters: {', '.join(selected) if selected else 'all'})")
    t = threading.Thread(target=run_subprocess, args=(job_id, cmd, "mailer/manual"))
    t.daemon = True
    t.start()
    return jsonify({"job_id": job_id})


@app.route("/run/status/<job_id>")
def job_status(job_id):
    job = jobs.get(job_id)
    if not job:
        return jsonify({"error": "not found"}), 404
    return jsonify(job)


if __name__ == "__main__":
    from waitress import serve
    scheduler.start()
    apply_schedule(load_schedule())
    atexit.register(lambda: scheduler.shutdown(wait=False))
    log.info(
        f"TradeMe Scraper UI running at http://localhost:5000 — "
        f"next scraper run: {next_run_str('scraper') or 'not scheduled'}, "
        f"next mailer run: {next_run_str('mailer') or 'not scheduled'}"
    )
    serve(app, host="0.0.0.0", port=5000, threads=4)
