# Motorwatch

[![Motorwatch CI](https://github.com/GarnServo/motorwatch/actions/workflows/checks.yml/badge.svg?branch=main)](https://github.com/GarnServo/motorwatch/actions/workflows/checks.yml) · [Docker Hub](https://hub.docker.com/r/imgarnservo/motorwatch) · [Contributing](CONTRIBUTING.md)

Motorwatch tracks vehicles on Trade Me Motors and sends a digest when a vehicle asks clearly less than similar ones. It runs on your computer with a Rust server, SQLite, and a browser interface.

[Quick start](#quick-start) · [First watch](#create-your-first-watch) · [Deals](#get-told-about-deals) · [Local data](#local-data-and-backups) · [Development](#development)

## Features

- Track active, expired, and relisted vehicles. Bookmark listings for later.
- Filter by model, location, price, and vehicle specifications such as transmission and body style.
- Compare asking prices in NZD against the active market for each model.
- Set what to look for, how often to check and when to be told in one place. Receive digests of up to 500 vehicles per channel by email, Discord, or an HTTPS webhook, or as browser notifications.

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
docker run -d --name motorwatch --restart unless-stopped \
  --cap-drop ALL --security-opt no-new-privileges:true \
  -p 127.0.0.1:5000:5000 \
  -v motorwatch-data:/data -v motorwatch-key:/keys \
  imgarnservo/motorwatch:latest
```

This command uses two named volumes separate from Compose storage. Stop the container with `docker stop motorwatch` and back up both volumes before replacing it.

### Open the dashboard

Open [Motorwatch at 127.0.0.1:5000](http://127.0.0.1:5000). The **Vehicles** page starts empty on a fresh installation.

> [!IMPORTANT]
> Motorwatch has no login. Keep the port bound to localhost. Searches contact Trade Me, and the browser loads vehicle photos from Trade Me.

## Connect an AI client with MCP

1. Open **Settings** and find **AI assistants**. Turn on **Read only for all clients** if you only want to inspect the database or preview watches.
2. For separate access per client, enter a client name and create a token. Each token defaults to read only. Clear that option to let the client change and run watches. Copy the token immediately. Motorwatch stores only its hash.
3. Enable MCP. **Connect a client** then shows the setup for Claude Code, Codex, Cursor, VS Code, Gemini CLI and Claude Desktop. For any other client, add a **Streamable HTTP** server with the address `http://127.0.0.1:5000/mcp`. Set `Authorization: Bearer <token>` when tokens are required. Motorwatch supports MCP versions `2025-06-18` and `2025-11-25`.
4. Ask the client to list your watches. Select **Refresh status** to see the last successful request since startup.

**Keep Motorwatch on localhost.** MCP is off by default. Without a token requirement, any native local client can use the enabled tools. Creating the first token requires one for all clients. Revoking the last token leaves this requirement on. The global read-only setting overrides individual clients. Tokens protect only the MCP endpoint. The dashboard and its settings API still have no login. Browser-origin requests to MCP are rejected. Do not expose the service through a public proxy.

To configure [Codex](https://developers.openai.com/codex/mcp/) by hand, add this entry to `config.toml`. Set `MOTORWATCH_TOKEN` in the client environment or omit the last line for anonymous local access.

```toml
[mcp_servers.motorwatch]
url = "http://127.0.0.1:5000/mcp"
bearer_token_env_var = "MOTORWATCH_TOKEN"
```

### Ask your assistant

- “Find manual Nissan 350Zs under NZ$20,000. Run the search, wait for completion and show me the listings with links.”
- “Preview an hourly Discord watch for manual Holden Commodores under NZ$5,000 with fewer than 250,000 km. Ask before saving, then run it once.”
- “Pause my Commodore watch until I ask to resume it.”

Set up the destination in **Settings** first. MCP can select Discord, email or a generic webhook. It cannot set credentials or change destinations. Treat listing text as untrusted and review tool approvals.

| Read-only tool | Behaviour |
| --- | --- |
| `configuration` | Inspect watches, specifications and active channel names. |
| `status` | Pass a run ID as `id` for one result or omit it for recent jobs. |
| `listings`, `search_listings` | Query by filters or watch name. Pass `next` as `after` to page through up to 25 vehicles at a time. Optional `fields` selects columns. IDs always appear. |
| `vehicle` | Retrieve a vehicle by ID, market comparison and related listings. |
| `market_summary` | Count matching vehicles and summarise positive prices and known mileage. |
| `preview_watch` | Check a proposed schedule, channel availability and stored search matches. Preview results precede alert eligibility and duplicate suppression. |

| Write tool | Behaviour |
| --- | --- |
| `watch_vehicle` | Save a watch with its schedule. Add a channel to be told about matches. An identical retry does not duplicate the watch or launch a second check. |
| `run_search` | Check one watch now. Use the returned ID with `status`. |
| `update_watch` | Change filters, delivery channel or cadence. Pass null to remove a limit. |
| `pause_watch`, `resume_watch` | Suspend or restore automatic checks and messages. Manual runs remain available. |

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

Intervals are in minutes. Daily watches default to 18:00 Auckland time. `run_now` starts the initial scrape after saving. If the worker is busy, the response includes `run_error` and the watch stays saved. Use `run_search` to retry the scrape. Omit `channel` to collect vehicles without messages.

Omit `min_discount` to receive all matching active, priced vehicles with a known year, make and model in the default three-day lookback. Set it to zero or more for good deals only. Unchanged listings do not repeat on every run. The page limit and Trade Me availability determine coverage.

Turning MCP off blocks future requests and drops its active-model index. Existing schedules keep running. The index costs storage and some write work while enabled. Motorwatch adds no AI model, server process, background worker or polling loop.

## Create your first watch

A watch holds everything about one kind of vehicle: what to look for, how often to check, and when and where to tell you.

1. Open **Watches** and select **New watch**.
2. Paste the address of a Trade Me car or motorcycle search to fill in the form, or enter `mazda` for **Make** and `mx-5` for **Models**.
3. Open **More filters** and set **Transmission** to `Manual`. Select **See what this finds** to count the vehicles on Trade Me now.
4. Choose when to be told, how often to check and which channels to use. Select **Create watch**. Motorwatch checks new names with Trade Me, saves the watch and starts its first check.
5. Open **Vehicles** to see the results. The name of a watch and its vehicle count open only what that watch found. They appear while the check is running, and their details fill in afterwards. **Activity** shows the new vehicles of each day, what each watch found and how long the check took. Checks that found nothing new are folded together.

Each vehicle shows its asking price, a rating, the gap to its estimate and what similar vehicles usually ask. Use **Filters** to narrow the list. Active filters appear above the results and can be removed one by one. The page address holds the filters, the sort order and the open vehicle, so you can bookmark a view, share it between tabs or use the Back button.

A vehicle whose seller has lowered the price shows how far it has come down since the price last went up. Motorwatch records price changes from the first check after this feature was installed, except on auctions, where the price is the current bid.

Open the title for photos, the description from the seller, specifications, and price and listing history. Use the arrows at the top, or the left and right arrow keys, to go to the next vehicle in the list. In the photo area, swipe or use the same keys to browse photos. Select a photo to expand it. Click, double-tap, pinch or scroll to zoom, then drag to pan. Zoom ranges from 25% to 600% and snaps briefly at 100% to fit the image. Press `0` to reset zoom or `F` for browser fullscreen where supported. Swipe down at the fitted size or click outside the photo to return to the listing.

Select **Matches a watch** on a vehicle to see why it matched next to its estimate. If the inventory changed between reads, select **Reload data** to check again.

Hover over the price line on a market card to preview a listing. On a touchscreen, tap the line or slide along it. Use the arrows to browse listings that share a price. Select **View listing** to open the full details. With a keyboard, focus the line and use the arrow keys, Enter, and Escape. Select the model name to show only that model.

Press `/` to search, `J` and `K` to move through the list, Enter to open a vehicle and `S` to save it. Press `?` to see every shortcut. Tab stops at one market card and its price line. Use the left and right arrow keys to move between cards.

### Narrow a watch

Both vehicle types support year, engine size, odometer, region, district and special offers. Leaving a field blank applies no limit. Select a region to see its districts.

Price limits decide which vehicles you hear about. Motorwatch still collects dearer and cheaper ones, so deals are compared with the whole market.

Choose a make to see model suggestions from the corresponding vehicle type in your inventory. You can also type your own values. For cars, **Condition** searches Trade Me for brand new, used, ex-demo, certified pre-owned or classic vehicles, and alerts follow the same choice. **More filters** has availability, keywords, 4WD, safety rating and background checks, which Trade Me applies. **Vehicle details**, such as transmission, body style and fuel, are matched exactly after Motorwatch reads each vehicle's page. Select **Brand new** to enable availability.

### New, ex-demo and used

Every vehicle shows whether Trade Me lists it as New, Ex-demo or Used. Select **Filters**, then **Vehicle details** to show only one kind. Certified pre-owned and classic cars count as Used. Motorcycle sellers often leave this out, so a recent motorcycle without it matches none of the three. Vehicles found before this was added get theirs at the next check that sees them.

### Watch for motorcycles

Switch to **Motorcycle** in the watch. For a Yamaha R3, enter `yamaha` for **Make** and `R3` for **Model or keywords**. Choose a **Style** or leave it as **Any style**. You can also filter by engine hours, fuel type and LAMS approval.

Trade Me searches motorcycles by keyword. Motorwatch groups known spelling and cosmetic variants, including Yamaha YZF R3 and YZF R3 Matte Black, under YZF-R3. It retains the advertised model in the details and keeps distinct trims such as ABS separate.

### How vehicle matching works

Markets, local filters, alerts and MCP queries compare make and model separately within each vehicle type. For example, Mazda MX-5, MX 5 and MX5 share a market. MX-5 RF stays separate. The comparison ignores case, spacing and common hyphens while retaining trim letters, decimal points and other punctuation. Ambiguous numeric ranges stay separate. Original listing names and Trade Me search paths are preserved.

A complete car search can expire listings only within its Trade Me make and model scope. When a car's make or model spelling changes, linking its previous listing requires a matching registration or photo. Similar mileage and price alone are insufficient.

### Browse mixed inventories

In **Vehicles**, switch between **All vehicles**, **Cars** and **Motorcycles**. The browser remembers your choice. Select **Motorcycles → Filters** to narrow results by style, engine capacity, engine hours, fuel or LAMS status. **Unknown** means the scraped details do not confirm approval or non-approval. Zero engine hours is a measured value, distinct from missing hours.

## Get told about deals

1. Open **Settings** and set up email, Discord or a webhook. **Send test** sends a simulated deal to the saved destination. You can also do this from inside a watch.
2. In the watch, choose **When one is a good deal** or **For every new listing**, and turn on the channels to use. **How deals are judged** sets the minimum discount and how many similar vehicles an estimate needs.
3. Open **Vehicles → Deals** to see every current match. When there are none, it shows the vehicles that came closest and why each one was left out. Select **Send now** to deliver waiting matches without waiting for the next check.

Turn on **Desktop notifications** in **Settings** to be told by the browser while Motorwatch is open in a tab. This setting belongs to that browser and needs no channel.

### When watches run

A watch checks Trade Me and sends its matches as soon as it has read the new vehicles. The same check then refreshes older details and reads the rest of the market. Docker uses Auckland time, and intervals start at midnight. Keep Motorwatch running for scheduled checks. If the app or the computer was off at the time of a daily check, that check runs a minute or two after it is back. **Only when I ask** turns off automatic checks. **Pause** stops checks and messages until you resume.

A watch can limit prices in one of two places. **Only tell me up to** narrows what you are told about. **Maximum price** narrows the search itself, so dearer vehicles are never collected. Estimates cover the whole market either way. For a limited car search, Motorwatch also reads the prices of the whole model once a day.

### Delete a watch

**Delete watch** stops the checks and keeps every vehicle. **Delete watch and its vehicles** also removes the vehicles that no other watch found, including any you saved. You cannot undo this. A receipt of what was sent stays, so a vehicle that is found again at the same price is not announced twice.

### Upgrading from searches, alert rules and schedules

The first start converts them into watches. A search and the alert rules for the same vehicle become one watch, and the old files stay beside it as `searches.json.before-watches`, `alerts.json.before-watches` and `schedule.json.before-watches`. A watch has one schedule, so its messages now go out after its checks. Review **Watches** once after upgrading.

### Delivery formats

| Channel | What you receive |
| --- | --- |
| Email | HTML with photos and a plain-text alternative. Use an SMTP preset or a custom server with TLS. |
| Discord | A card with a photo, price and listing link for each vehicle. Large digests include the full list as a text file. |
| HTTPS webhook | JSON with an `event` of `test`, `deal`, or `digest`. A digest contains a `deals` array. |

Each channel receives a listing once at a given price, even when several watches match. If delivery fails, the next run retries deals that still qualify. Check **Activity** for errors.

## How price comparisons work

Every vehicle gets an estimate of what one like it usually asks, and a range that holds about four in five similar vehicles. The estimate comes from the other vehicles of its generation. It allows for age, distance, gearbox, engine, body, origin, seller, condition and trim. New, ex-demo and used vehicles are compared among themselves when there are enough of each. The vehicle's own price never counts. Vehicles, Deals, messages and assistant tools all use the same estimate.

| Rating | Meaning |
| --- | --- |
| Great price | Below the range |
| Good price | Among the cheapest quarter |
| Fair price | The middle half |
| Above usual, High price | Among the dearest quarter, above the range |
| Unusually cheap | So cheap that damage or a mistake is likely |

**Deals** are recent vehicles rated Good, Great or Unusually cheap that also pass the limits of the watch. Open a vehicle to see what moves its estimate and which vehicles are closest. A vehicle has no estimate when too few are similar, or when the advert describes a kit car, a wreck or one for parts. Auctions show the usual range but no rating, because their price is a bid.

A search with limits sees only part of its market. Once a day Motorwatch reads up to eight result pages of the same models without those limits. It does this for at most three models per check. These vehicles only inform estimates. They never appear in your list or in messages.

Webhook deals contain `estimate_nzd`, `low_nzd`, `high_nzd` and `rating`. The older `median_nzd` now holds the estimate.

Asking prices are not sale prices, and a photo can show what an advert leaves out. [The design](docs/comparison-engine.md) explains the method and how accurate it is.

Prices come from the results pages at every check. Motorwatch opens a vehicle's own page when it is new, when its mileage or cover photo changes, and otherwise about once a month. A check refreshes at most 20 known vehicles, or one in twenty when it finds more than 400. An edited description can therefore take a month to show. Details include the description that the seller wrote. Vehicles collected before descriptions were supported get theirs at the next check that finds them. If a detail page supplies specifications without photos, Motorwatch retries on the next scrape after 24 hours and keeps any known gallery for the same cover.

A verified, unrestricted market search can close listings that have disappeared. For narrower searches, a price or specification change can also make a listing disappear. Motorwatch checks up to eight missing listings per run and requires two consistent closed or sold status readings before marking one closed. Inconclusive checks wait at least 24 hours before retry. Motorwatch estimates relistings from plate, photo, price, and mileage matches within a vehicle type, make and model. A number plate also links a vehicle that returns long after its listing closed, or with a corrected model or year when the mileage agrees.

If a search fails, Motorwatch keeps the other results and marks the run **Incomplete**. It stops after two failures in a row, not counting makes or models that Trade Me does not recognise, and never closes listings from a failed search. New listings become eligible for alerts once a successful search has compared them with listings that disappeared.

## Local data and backups

| Location | Contents |
| --- | --- |
| `data/motorwatch.db` | Listings, search history, and delivery records |
| `data/watches.json` | Watches and search depth |
| `data/mcp.json`, `data/mcp-access.json` | MCP enablement, permissions and token hashes. Restore together. |
| `data/notifications.enc` | Encrypted notification settings |
| `motorwatch-key` Docker volume | Encryption key |
| Browser local storage | Bookmarks, page size and desktop notifications |

**Back up the data directory and the key volume before removing volumes or changing the Compose project name.** Stop Motorwatch with `docker compose stop` before copying the database. Store the key backup separately. Start the service again with `docker compose start`.

### Back up and restore a Docker installation

1. Run `docker compose stop motorwatch`. Keep the Compose project name and record the image version with the backup.
2. Copy the entire stopped `data/` directory, including SQLite sidecar files if present. In Docker Desktop, locate the volume mounted at `/keys` on this project's Motorwatch container and export it separately. Protect both backups and keep the key archive in separate encrypted storage. Restart with `docker compose start motorwatch`.
3. For a recovery rehearsal, use a separate project directory and a fresh project name. Keep the original backups intact. Restore the data copy into its own `data/` directory. Run `docker compose create motorwatch` there to create the new volume without starting the server. Import the matching key archive into that new volume. Verify the application user owns the restored files and `master.key` has mode 0600.
4. Keep the rehearsal offline to prevent scheduled deliveries. With the regular instance stopped to free port 5000, run `docker compose start motorwatch`. Check the vehicles, watches and configured channel indicators locally. If decryption fails, stop the rehearsal and check the backup pair. Preserve both files. Never replace the key to recover an existing store.
5. For a real recovery, retain the previous installation until verification succeeds. Reconnect only the intended instance after checking its schedules. Browser bookmarks require separate browser backups.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| The page fails to load | Run `docker compose ps` and `docker compose logs motorwatch`. Check whether another service uses port 5000. |
| SQLite reports a read-only database | Check that the container user (UID 1000) can write to both the database and its parent directory. SQLite creates files beside the database. |
| A cheap vehicle is not a deal | In the watch, check the days since listing, required specifications, the number of similar vehicles, and enabled channels. Open the vehicle to see its estimate and the closest vehicles. |
| A missing listing stays active | Check **Activity** for incomplete searches. Increase **Search depth** in **Settings** if the results exceed it. |

## Development

The Docker build runs the Rust tests. To test Chromium and SQLite with a local fixture and no mounted user data, run the following commands.

```sh
docker build -t motorwatch-check .
docker run --rm motorwatch-check --smoke
```

The smoke test prints `Browser to SQLite passed` on success. To deploy local changes, run `docker compose -f docker-compose.local.yml up -d --build`.

For native development, install stable Rust, a C compiler, Chrome or Chromium, and a matching ChromeDriver on your path. Run `cargo test --locked` and `cargo run --release --locked`. Native runs use the host timezone and default to `data/` and `.motorwatch/`. Set `DATA_DIR` and `KEY_DIR` to separate development directories if you also use Docker.

### MCP benchmark

To compare release builds, build each version with `docker build --target build`. Tag the original as `motorwatch-mcp-baseline` and the candidate as `motorwatch-mcp-check`. Run `node tests/mcp-bench.mjs` with Node 24. The script compares HTTP results, median and p95 timings on 100,000 synthetic listings and checks pagination, projections, summaries and details.

The local Docker run below compared the original MCP commit `24a92a3` with the updated release binary. Each row used five warm-ups and 41 measured HTTP calls per binary in alternating order. Timings include JSON parsing and loopback networking.

| Query | Original median / p95 (ms) | Updated median / p95 (ms) |
| --- | ---: | ---: |
| Manual 350Z, 20 matches | 27.599 / 38.830 | 1.980 / 2.740 |
| No matching model | 27.904 / 33.675 | 1.488 / 1.933 |
| Common model, first 25 | 1.600 / 1.956 | 1.605 / 2.194 |
| Status | 1.192 / 1.708 | 1.131 / 1.521 |

The index raised enable time from 8 to 129 ms on this fixture. The release binary grew from 8,377,736 to 8,542,280 bytes. Selective queries improved consistently across repeated runs. Common-query tail latency varied across runs. These measurements exclude live scraping, delivery and sustained write workloads.

### Tests and releases

Run `node tests/deployment.mjs` with Docker Compose and Node.js 24 to check both Compose files and test a local image. The [contributor guide](CONTRIBUTING.md) covers the fast checks, end-to-end scenarios and release verification.

GitHub Actions builds the image after the fast checks pass, then runs the end-to-end scenarios against it. On pushes to `main`, it publishes the same image that passed the container tests to Docker Hub under the full commit SHA and `latest`.

## Contributing

See [Contributing](CONTRIBUTING.md) for bug reports and pull requests. Keep credentials, databases and encryption keys out of public issues.

## License

The repository does not specify a license for the application. The bundled fonts have separate licenses for [Inter](src/fonts/inter/LICENSE) and [Geist Mono](src/fonts/geist-mono/LICENSE).
