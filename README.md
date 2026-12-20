# Motorwatch

[![Motorwatch CI](https://github.com/GarnServo/motorwatch/actions/workflows/checks.yml/badge.svg?branch=main)](https://github.com/GarnServo/motorwatch/actions/workflows/checks.yml) · [Docker Hub](https://hub.docker.com/r/imgarnservo/motorwatch) · [Contributing](CONTRIBUTING.md)

Motorwatch tracks vehicles on Trade Me Motors and sends a digest when asking prices fall below the median for similar vehicles. It runs on your computer with a Rust server, SQLite, and a browser interface.

[Quick start](#quick-start) · [First search](#run-your-first-search) · [Deal alerts](#set-up-deal-alerts) · [Local data](#local-data-and-backups) · [Development](#development)

## Features

- Track active, expired, and relisted vehicles. Bookmark listings for later.
- Filter by model, location, price, and vehicle specifications such as transmission and body style.
- Compare asking prices in NZD against the active market for each model.
- Schedule each search and alert rule separately. Receive digests of up to 500 vehicles per channel by email, Discord, or an HTTPS webhook.

## Quick start

Start Docker and choose one of the following options. The [public image](https://hub.docker.com/r/imgarnservo/motorwatch) includes Chromium and the compiled server. Build locally to run changes from your checkout.

### Use the public image with Compose

Save [docker-compose.yml](docker-compose.yml) in a dedicated folder and open a terminal there. You only need this file. Create `data` if it does not exist. On Linux, make sure UID 1000 can write to it.

```sh
mkdir data
docker compose up -d --pull always
```

Run the second command again to update. To stay on a tested release, replace `latest` in the Compose file with the full commit SHA from a successful publication.

### Build locally with Compose

Clone the repository or extract the source archive. From the project root, create `data` if needed and start [docker-compose.local.yml](docker-compose.local.yml).

```sh
mkdir data
docker compose -f docker-compose.local.yml up -d --build
```

Repeat the second command after editing the source. Use `docker compose -f docker-compose.local.yml` in place of `docker compose` for the maintenance commands below. Both files share the same data and key when run from the same directory with the same Compose project name.

### Run with Docker alone

For the public image, run the following command. For a local build, first run `docker build -t motorwatch:local .` from the project root, then replace `imgarnservo/motorwatch:latest` with `motorwatch:local`.

```sh
docker run -d --name motorwatch --init --restart unless-stopped \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --shm-size 256m --tmpfs /tmp:size=256m,mode=1777 \
  -p 127.0.0.1:5000:5000 \
  -v motorwatch-data:/data -v motorwatch-key:/keys \
  imgarnservo/motorwatch:latest
```

This command uses two named volumes separate from Compose storage. Stop the container with `docker stop motorwatch` and back up both volumes before replacing it.

### Open the dashboard

Open [Motorwatch at 127.0.0.1:5000](http://127.0.0.1:5000). The **Listings** page starts empty on a fresh installation.

> [!IMPORTANT]
> Motorwatch has no login. Keep the port bound to localhost. Searches contact Trade Me, and the browser loads vehicle photos from Trade Me.

## Connect an AI client with MCP

Open **Settings → Notifications → AI access (MCP)** and enable the switch. Add the displayed URL (normally `http://127.0.0.1:5000/mcp`) as a **Streamable HTTP** server in a local MCP client. Use a native client that supports protocol version `2025-06-18`. Browser-origin requests are rejected.

**Keep Motorwatch on localhost.** The endpoint is off by default and has no login. Any local client with access can read stored listings, create and run searches, and schedule notifications. Review tool approvals and treat listing text as untrusted. Switching MCP off blocks future calls. Existing searches and schedules keep running until you change them in the dashboard.

Try asking your AI to do either of the following.

- “Find manual Nissan 350Zs under NZ$20,000. Run the search, wait for completion and show me the listings with links.”
- “Check Trade Me hourly for manual Holden Commodores under NZ$5,000 with fewer than 250,000 km. Notify me on Discord about every match.”

Set up and enable the destination in **Notifications** first. MCP can select Discord, email or a generic webhook. It cannot set credentials or change destinations.

The client translates your prompt into tool calls. Motorwatch runs no AI model and adds no listener, worker or polling loop. Calls use the existing server and SQLite database. Scrapes and scheduled deliveries cost the same work as dashboard jobs. The page limit and Trade Me availability still determine coverage.

| Tool | Behaviour |
| --- | --- |
| `configuration` | Inspect saved searches, alert rules, schedule, supported specifications and active channel names. |
| `create_search` | Save a new named search. Prices and kilometres are inclusive, so use `max_price: 4999`, `max_kms: 249999` and `attributes: {"Transmission":"Manual"}` for the Commodore example. |
| `run_search` and `status` | Start one named search, then check its run ID and result. |
| `listings` and `vehicle` | Query stored data with the same filters, pass `next` as `after` for another page of up to 25 vehicles, or get details by ID. |
| `create_notification` | Copy a saved search to a new alert of the same name. Set its channel and both schedules with `interval` in minutes. This replaces that search’s previous cadence. |

Omit `min_discount` to receive all matching active, priced vehicles with a known year, make and model in the default three-day lookback. Set it to zero or more for below-median deals only. Both modes use the same delivery receipts, so unchanged listings do not repeat on every run. Edit or remove rules in the dashboard.

## Run your first search

1. Open **Searches** and select **New search**.
2. Name the search `Manual MX-5s`. Enter `mazda` for **Make** and `mx-5` for **Models**. Use the names from the Trade Me search URL.
3. Under **Vehicle specifications**, set **Transmission** to `Manual`. Select **Save changes**.
4. Open **Listings** and select **Run search**. Check **Activity** for the result.
5. Use **Filters** to narrow the results. Each eligible listing shows its asking price, the model median, the gap and the number of priced listings. Open the title for photos, specifications and history.

Select **Alert ready** on a listing to see that vehicle's alert and active market comparisons together. This works even if the alert is on a later review page. If the inventory changed between reads or the alert is no longer pending, select **Reload data** to check again. Closing the dialog returns you to the listing. Within the same tab, returning from another section keeps your filters and page.

Hover over the price line in **Active market** to preview a listing. On a touchscreen, tap the line or slide along it. Use the arrows to browse listings that share a price. Select **View listing** to open the full details. With a keyboard, focus the line and use the arrow keys, Enter, and Escape.

Leave the search price ceiling blank if you want to compare cheap cars against the wider market. Set your budget on the alert rule instead.

### Search for motorcycles

In **New search**, switch to **Motorcycle** above **Name**. For a Yamaha R3 search, enter `sports` for **Category**, `yamaha` for **Make**, and `R3` for **Search keywords**. Category and make come from the Trade Me URL. Keywords go into `search_string`. You can limit engine size in cc, set the latest year, enter region and district IDs, and select LAMS approval.

Choose **Motorcycle** on the alert rule too. Alerts use the exact model shown in the listing and compare motorcycles separately from cars. Existing searches and rules default to **Car**.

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

For example, a $10,000 listing alongside $12,000 and $16,000 listings has an active model median of $12,000. If both other cars qualify for the rule, the alert median is $14,000. When several rules match, the review names the rule supplying the displayed comparison. A channel can receive a different comparison if its first eligible rule differs. Sending rechecks eligibility and previous deliveries.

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

### Back up and restore a Docker installation

1. Run `docker compose stop motorwatch`. Keep the Compose project name and record the image version with the backup.
2. Copy the entire stopped `data/` directory, including SQLite sidecar files if present. In Docker Desktop, locate the volume mounted at `/keys` on this project's Motorwatch container and export it separately. Protect both backups and keep the key archive in separate encrypted storage. Restart with `docker compose start motorwatch`.
3. For a recovery rehearsal, use a separate project directory and a fresh project name. Keep the original backups intact. Restore the data copy into its own `data/` directory. Run `docker compose create motorwatch` there to create the new volume without starting the server. Import the matching key archive into that new volume. Verify the application user owns the restored files and `master.key` has mode 0600.
4. Keep the rehearsal offline to prevent scheduled deliveries. With the regular instance stopped to free port 5000, run `docker compose start motorwatch`. Check the listings, saved searches and configured channel indicators locally. If decryption fails, stop the rehearsal and check the backup pair. Preserve both files. Never replace the key to recover an existing store.
5. For a real recovery, retain the previous installation until verification succeeds. Reconnect only the intended instance after checking its schedules. Browser bookmarks require separate browser backups.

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

The smoke test prints `Browser to SQLite passed` on success. To deploy local changes, run `docker compose -f docker-compose.local.yml up -d --build`.

For native development, install stable Rust, a C compiler, Chrome or Chromium, and a matching ChromeDriver on your path. Run `cargo test --locked` and `cargo run --release --locked`. Native runs use the host timezone and default to `data/` and `.motorwatch/`. Set `DATA_DIR` and `KEY_DIR` to separate development directories if you also use Docker.

### MCP smoke test

Run `docker build --target build -t motorwatch-mcp-check .` followed by `node tests/mcp.mjs`. The test starts and stops an isolated container with a dummy Discord destination and an ephemeral localhost port.

### Tests and releases

Run `node tests/deployment.mjs` with Docker Compose and Node.js 24 to check both Compose files and test a local image. The [contributor guide](CONTRIBUTING.md) covers Rust tests, dashboard fixtures and release verification.

GitHub Actions builds the image after the Rust and dashboard checks pass. On pushes to `main`, it publishes the same image that passed the container tests to Docker Hub under the full commit SHA and `latest`.

## Contributing

See [Contributing](CONTRIBUTING.md) for bug reports and pull requests. Keep credentials, databases and encryption keys out of public issues.

## License

The repository does not specify a license for the application. The bundled fonts have separate licenses for [Inter](src/fonts/inter/LICENSE) and [Geist Mono](src/fonts/geist-mono/LICENSE).
