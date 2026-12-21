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

1. Open **Settings → AI integration**. Turn on **Read only for all clients** if you only want to inspect the database or preview watches.
2. For separate access per client, enter a client name and create a token. Each token defaults to read only. Clear that option to let the client run searches and schedule alerts. Copy the token immediately. Motorwatch stores only its hash.
3. Enable MCP and copy the server URL (usually `http://127.0.0.1:5000/mcp`). Add a **Streamable HTTP** server to your local AI client. Set `Authorization: Bearer <token>` when tokens are required. Motorwatch supports MCP versions `2025-06-18` and `2025-11-25`.
4. Ask the client to list your searches. Select **Refresh status** to see the last successful request since startup.

**Keep Motorwatch on localhost.** MCP is off by default. Without a token requirement, any native local client can use the enabled tools. Creating the first token requires one for all clients. Revoking the last token leaves this requirement on. The global read-only setting overrides individual clients. Tokens protect only the MCP endpoint. The dashboard and its settings API still have no login. Browser-origin requests to MCP are rejected. Do not expose the service through a public proxy.

For [Codex](https://developers.openai.com/codex/mcp/), add this entry to `config.toml`. Set `MOTORWATCH_TOKEN` in the client environment or omit the last line for anonymous local access.

```toml
[mcp_servers.motorwatch]
url = "http://127.0.0.1:5000/mcp"
bearer_token_env_var = "MOTORWATCH_TOKEN"
```

### Ask your assistant

- “Find manual Nissan 350Zs under NZ$20,000. Run the search, wait for completion and show me the listings with links.”
- “Preview an hourly Discord watch for manual Holden Commodores under NZ$5,000 with fewer than 250,000 km. Ask before saving, then run it once.”
- “Pause my Commodore watch until I ask to resume it.”

Set up the destination in **Settings → Notifications** first. MCP can select Discord, email or a generic webhook. It cannot set credentials or change destinations. Treat listing text as untrusted and review tool approvals.

| Read-only tool | Behaviour |
| --- | --- |
| `configuration` | Inspect searches, alerts, schedules, specifications and active channel names. |
| `status` | Pass a run ID as `id` for one result or omit it for recent jobs. |
| `listings`, `search_listings` | Query by filters or saved search name. Pass `next` as `after` to page through up to 25 vehicles at a time. Optional `fields` selects columns. IDs always appear. |
| `vehicle` | Retrieve a vehicle by ID, market comparison and related listings. |
| `market_summary` | Count matching vehicles and summarise positive prices and known mileage. |
| `preview_watch` | Check a proposed schedule, channel availability and stored search matches. Preview results precede alert eligibility and duplicate suppression. |

| Write tool | Behaviour |
| --- | --- |
| `create_search`, `run_search` | Save or start a named search. Use the returned ID with `status`. |
| `create_notification` | Add an alert to a saved search, replacing that search’s cadence. |
| `watch_vehicle` | Save a search, same-named alert and both schedules. An identical retry does not duplicate the watch or launch a second scrape. |
| `update_watch` | Change filters, delivery channel or cadence. Pass null to remove a limit. |
| `pause_watch`, `resume_watch` | Suspend or restore automatic searches and digests. Manual runs remain available. |

Example arguments for `preview_watch` or `watch_vehicle` use inclusive NZD and kilometre limits.

```json
{
  "name": "Manual Commodores",
  "make": "holden",
  "model": "commodore",
  "attributes": {"Transmission": "Manual"},
  "max_price": 4999,
  "max_kms": 249999,
  "channel": "discord",
  "interval": 60,
  "run_now": true
}
```

Intervals are in minutes. Daily watches default to 18:00 Auckland time. `run_now` starts the initial scrape after saving. If the worker is busy, the response includes `run_error` and the watch stays saved. Use `run_search` to retry the scrape. Notifications run on schedule.

Omit `min_discount` to receive all matching active, priced vehicles with a known year, make and model in the default three-day lookback. Set it to zero or more for below-median deals only. Unchanged listings do not repeat on every run. The page limit and Trade Me availability determine coverage.

Turning MCP off blocks future requests and drops its active-model index. Existing schedules keep running. The index costs storage and some write work while enabled. Motorwatch adds no AI model, server process, background worker or polling loop.

## Run your first search

1. Open **Searches** and select **New search**.
2. Name the search `Manual MX-5s`. Enter `mazda` for **Make** and `mx-5` for **Models**. Motorwatch checks new names with Trade Me when you save.
3. Under **Vehicle specifications**, set **Transmission** to `Manual`. Select **Save changes**.
4. Open **Listings** and select **Run search**. Vehicles appear as each search finishes, and their details fill in afterwards. Check **Activity** for the result and how long it took.
5. Use **Filters** to narrow the results. Each eligible listing shows its asking price, the model median, the gap and the number of priced listings. Open the title for photos, specifications and history. Swipe or use the arrow keys to browse photos. Select a photo to expand it. Click, double-tap, pinch or scroll to zoom, then drag to pan. Zoom ranges from 25% to 600% and snaps briefly at 100% to fit the image. Press `0` to reset zoom or `F` for browser fullscreen where supported. Swipe down at the fitted size or click outside the photo to return to the listing.

Select **Alert ready** on a listing to see that vehicle's alert and active market comparisons together. This works even if the alert is on a later review page. If the inventory changed between reads or the alert is no longer pending, select **Reload data** to check again. Closing the dialog returns you to the listing. Within the same tab, returning from another section keeps your filters and page.

Hover over the price line in **Active market** to preview a listing. On a touchscreen, tap the line or slide along it. Use the arrows to browse listings that share a price. Select **View listing** to open the full details. With a keyboard, focus the line and use the arrow keys, Enter, and Escape.

Leave the search price ceiling blank if you want to compare cheap cars against the wider market. Set your budget on the alert rule instead. When every search for a model has a ceiling, its **Active market** card says so, because the median leaves out dearer vehicles.

### Narrow a search on Trade Me

Both vehicle types support price, year, engine size, odometer, region, district and special offers. Examples starting with **e.g.** disappear as you type. Leaving a field blank applies no limit.

Choose a make to see model suggestions from the corresponding vehicle type in your inventory. You can also type your own values. Select a region to see its districts. Open **Preview Trade Me search** to check the first page URL for each model before saving. The preview generates links locally and does not run a scrape.

For cars, **Search keywords** applies to each selected model. Open **More car filters** for condition, availability, body style, fuel, transmission, 4WD, seats, doors, colour, import history, safety rating and background checks. Select **Brand new** to enable availability. Trade Me applies these filters before Motorwatch downloads listings. **Vehicle specifications** applies exact matches to the downloaded details.

### Search for motorcycles

In **New search**, switch to **Motorcycle** above **Name**. For a Yamaha R3 search, select **Sports** under **Motorcycle style**, enter `yamaha` for **Make**, and enter `R3` for **Search keywords**. Choose **Any style** to search across styles. You can also filter by engine hours, fuel type and LAMS approval.

Choose **Motorcycle** on the alert rule too. Searches use keywords while alert rules match a model. Motorwatch groups known spelling and cosmetic variants, including Yamaha YZF R3 and YZF R3 Matte Black, under YZF-R3. It retains the advertised model in the details and keeps distinct trims such as ABS separate. Existing searches and rules default to **Car**.

### How vehicle matching works

Markets, local filters, alerts and MCP queries compare make and model separately within each vehicle type. For example, Mazda MX-5, MX 5 and MX5 share a market. MX-5 RF stays separate. The comparison ignores case, spacing and common hyphens while retaining trim letters, decimal points and other punctuation. Ambiguous numeric ranges stay separate. Original listing names and Trade Me search paths are preserved.

A complete car search can expire listings only within its Trade Me make and model scope. When a car's make or model spelling changes, linking its previous listing requires a matching registration or photo. Similar mileage and price alone are insufficient.

### Browse mixed inventories

In **Listings**, switch between **All vehicles**, **Cars** and **Motorcycles**. The browser remembers your choice. Switching clears the model and specification filters and returns to the first page. Select **Motorcycles → Filters** to narrow results by style, engine capacity, engine hours, fuel or LAMS status. **Unknown** means the scraped details do not confirm approval or non-approval. Zero engine hours is a measured value, distinct from missing hours.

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

Docker uses Auckland time. Intervals start at midnight, and searches run before digests due in the same minute. Keep Motorwatch running for scheduled jobs. **Manual only** turns off automatic runs for that row. New searches and alert rules added in the dashboard start as daily at 18:00. Renaming or deleting one updates its schedule.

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

Motorwatch can reuse vehicle details for seven days when price, mileage and cover photo stay unchanged. A changed cover triggers a refresh. If a detail page supplies specifications without photos, Motorwatch retries on the next scrape after 24 hours and keeps any known gallery for the same cover.

A verified, unrestricted market search can close listings that have disappeared. For narrower searches, a price or specification change can also make a listing disappear. Motorwatch checks up to eight missing listings per run and requires two consistent closed or sold status readings before marking one closed. Inconclusive checks wait at least 24 hours before retry. Motorwatch estimates relistings from plate, photo, price, and mileage matches within a vehicle type, make and model.

If a search fails, Motorwatch keeps the other results and marks the run **Incomplete**. It stops after two failures in a row, not counting makes or models that Trade Me does not recognise, and never closes listings from a failed search. New listings become eligible for alerts once a successful search has compared them with listings that disappeared.

## Local data and backups

| Location | Contents |
| --- | --- |
| `data/motorwatch.db` | Listings, search history, and delivery records |
| `data/searches.json`, `data/alerts.json`, `data/schedule.json` | Searches, alert rules, and schedules |
| `data/mcp.json`, `data/mcp-access.json` | MCP enablement, permissions and token hashes. Restore together. |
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

To compare release builds, tag the original build-stage image as `motorwatch-mcp-baseline` and the candidate as `motorwatch-mcp-check`. Run `node tests/mcp-bench.mjs` with Node 24. The script compares HTTP results, median and p95 timings on 100,000 synthetic listings and checks pagination, projections, summaries and details.

The local Docker run below compared the original MCP commit `24a92a3` with the updated release binary. Each row used five warm-ups and 41 measured HTTP calls per binary in alternating order. Timings include JSON parsing and loopback networking.

| Query | Original median / p95 (ms) | Updated median / p95 (ms) |
| --- | ---: | ---: |
| Manual 350Z, 20 matches | 27.599 / 38.830 | 1.980 / 2.740 |
| No matching model | 27.904 / 33.675 | 1.488 / 1.933 |
| Common model, first 25 | 1.600 / 1.956 | 1.605 / 2.194 |
| Status | 1.192 / 1.708 | 1.131 / 1.521 |

The index raised enable time from 8 to 129 ms on this fixture. The release binary grew from 8,377,736 to 8,542,280 bytes. Selective queries improved consistently across repeated runs. Common-query tail latency varied across runs. These measurements exclude live scraping, delivery and sustained write workloads.

### Tests and releases

Run `node tests/deployment.mjs` with Docker Compose and Node.js 24 to check both Compose files and test a local image. The [contributor guide](CONTRIBUTING.md) covers Rust tests, dashboard fixtures and release verification.

GitHub Actions builds the image after the Rust and dashboard checks pass. On pushes to `main`, it publishes the same image that passed the container tests to Docker Hub under the full commit SHA and `latest`.

## Contributing

See [Contributing](CONTRIBUTING.md) for bug reports and pull requests. Keep credentials, databases and encryption keys out of public issues.

## License

The repository does not specify a license for the application. The bundled fonts have separate licenses for [Inter](src/fonts/inter/LICENSE) and [Geist Mono](src/fonts/geist-mono/LICENSE).
