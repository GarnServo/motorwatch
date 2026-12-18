# Motorwatch

Motorwatch tracks vehicles on Trade Me Motors and sends a digest when asking prices fall below the median for similar vehicles. It runs on your computer with a Rust server, SQLite, and a browser interface.

[Quick start](#quick-start) · [First search](#run-your-first-search) · [Deal alerts](#set-up-deal-alerts) · [Local data](#local-data-and-backups) · [Development](#development)

## Features

- Track active, expired, and relisted vehicles. Bookmark listings for later.
- Filter by model, location, price, and vehicle specifications such as transmission and body style.
- Compare asking prices in NZD against the active market for each model.
- Schedule each search and alert rule separately. Receive digests of up to 500 vehicles per channel by email, Discord, or an HTTPS webhook.

## Quick start

Install Docker with the Compose plugin and start Docker. Clone the repository or extract the source archive, then open a terminal in the project root.

If the `data` directory already exists, skip the first command.

```sh
mkdir data
docker compose up -d --build
```

Open [Motorwatch at 127.0.0.1:5000](http://127.0.0.1:5000). The first build compiles the server and installs Chromium. The **Listings** page starts empty.

> [!IMPORTANT]
> Motorwatch has no login. Keep the port bound to localhost. Searches contact Trade Me, and the browser loads vehicle photos from Trade Me.

## Run your first search

1. Open **Searches** and select **New search**.
2. Name the search `Manual MX-5s`. Enter `mazda` for **Make** and `mx-5` for **Models**. Use the names from the Trade Me search URL.
3. Under **Vehicle specifications**, set **Transmission** to `Manual`. Select **Save changes**.
4. Open **Listings** and select **Run search**. Check **Activity** for the result.
5. Open a listing to see its photo, specifications, and price comparison. Use **Filters** to narrow the results.

Leave the search price ceiling blank if you want to compare cheap cars against the wider market. Set your budget on the alert rule instead.

## Set up deal alerts

1. Open **Settings → Notifications** and enable a delivery channel. **Send test** sends a simulated deal to the saved destination.
2. Under **Deal alerts**, select **New rule**. Set the make, model, maximum price, and minimum discount.
3. If you only want manual vehicles, set **Transmission** to `Manual` on the rule. This keeps automatic vehicles out of the comparison even if another search collects them.
4. Save the rule. Review the queue and select **Send alerts** for immediate delivery.

### Schedule searches and digests

Open **Settings → Schedule**. Searches collect listings. Alert rules evaluate the listings already in the database. For example, you can check the full market each morning and watch cheaper cars throughout the day.

| Search or rule | Frequency | Delivery |
| --- | --- | --- |
| Search for all MX-5s | Daily at 08:00 | — |
| Search for MX-5s under $10,000 | Every 15 minutes | — |
| Alert at 10% below median | Daily at 08:00 | Email |
| Alert under $10,000 and 25% below median | Every 15 minutes | Discord |

Choose channels on each alert rule and select **Save schedule**. Inactive channels stay unavailable until you enable them in **Notifications**. Turn off every channel on a rule to mute it.

Docker uses Auckland time. Intervals start at midnight, and searches run before digests due in the same minute. Keep Motorwatch running for scheduled jobs. **Manual only** turns off automatic runs for that row.

### Delivery formats

| Channel | What you receive |
| --- | --- |
| Email | HTML with a plain-text alternative. Use an SMTP preset or a custom server with TLS. |
| Discord | An embed with prices and listing links. Large digests include the full list as a text attachment. |
| HTTPS webhook | JSON with an `event` of `test`, `deal`, or `digest`. A digest contains a `deals` array. |

Each channel receives a listing once at a given price, even when several rules match. If delivery fails, the next run retries deals that still qualify. Check **Activity** for errors.

## How price comparisons work

**Listings** groups active, priced vehicles by make and model and excludes known auctions. Specification filters change the comparison group. Price and location filters narrow the rows you see.

**Deal alerts** exclude the vehicle under review. The rule compares other active listings of the same make, model, and sale type within the selected year and mileage limits. At least two comparisons must qualify. A vehicle missing a required specification cannot match that filter.

Motorwatch can reuse vehicle details for seven days when price and mileage stay unchanged. Only a verified search can close missing listings within its coverage. A closed listing may have sold or moved outside the search. Motorwatch estimates relistings from plate, photo, price, and mileage matches.

## Local data and backups

| Location | Contents |
| --- | --- |
| `data/motorwatch.db` | Listings, search history, and delivery records |
| `data/searches.json`, `data/alerts.json`, `data/schedule.json` | Searches, alert rules, and schedules |
| `data/notifications.enc` | Encrypted notification settings |
| `motorwatch-key` Docker volume | Encryption key |
| Browser local storage | Bookmarks and page size |

**Back up the data directory and the key volume before removing volumes or changing the Compose project name.** Stop Motorwatch with `docker compose stop` before copying the database. Store the key backup separately. Start the service again with `docker compose start`.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| The page fails to load | Run `docker compose ps` and `docker compose logs motorwatch`. Check whether another service uses port 5000. |
| SQLite reports a read-only database | Check that the container user (UID 1000) can write to both the database and its parent directory. SQLite creates files beside the database. |
| A cheap listing has no alert | Check the lookback period, required specifications, minimum comparisons, and enabled channels. |
| A missing listing stays active | Check **Activity** for incomplete searches. Increase the page limit in **Searches** if the results exceed it. |

## Development

The Docker build runs the Rust tests. To test Chromium and SQLite with a local fixture and no mounted user data, run the following commands.

```sh
docker build -t motorwatch-check .
docker run --rm --init motorwatch-check --smoke
```

The smoke test prints `Browser to SQLite passed` on success. To deploy local changes, run `docker compose up -d --build`.

For native development, install stable Rust, a C compiler, Chrome or Chromium, and a matching ChromeDriver on your path. Run `cargo test --locked` and `cargo run --release --locked`. Native runs use the host timezone and default to `data/` and `.motorwatch/`. Set `DATA_DIR` and `KEY_DIR` to separate development directories if you also use Docker.

## Contributing

Include reproduction steps and the expected result in bug reports. For pull requests, describe the change and the checks you ran. Use synthetic listings in tests and remove personal details from screenshots and logs.

## License

The repository does not specify a license for the application. The bundled fonts have separate licenses for [Inter](src/fonts/inter/LICENSE) and [Geist Mono](src/fonts/geist-mono/LICENSE).
