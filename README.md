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
5. Use **Filters** to narrow the results. Each eligible listing shows its asking price, the model median, the gap and the number of priced listings. Open the title for photos, specifications and history.

Select **Alert ready** on a listing to see that vehicle's alert and active market comparisons together. This works even if the alert is on a later review page. If the inventory changed between reads or the alert is no longer pending, select **Reload data** to check again. Closing the dialog returns you to the listing. Within the same tab, returning from another section keeps your filters and page.

Hover over the price line in **Active market** to preview a listing. On a touchscreen, tap the line or slide along it. Use the arrows to browse listings that share a price. Select **View listing** to open the full details. With a keyboard, focus the line and use the arrow keys, Enter, and Escape.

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

The smoke test prints `Browser to SQLite passed` on success. To deploy local changes, run `docker compose up -d --build`.

For native development, install stable Rust, a C compiler, Chrome or Chromium, and a matching ChromeDriver on your path. Run `cargo test --locked` and `cargo run --release --locked`. Native runs use the host timezone and default to `data/` and `.motorwatch/`. Set `DATA_DIR` and `KEY_DIR` to separate development directories if you also use Docker.

### Deployment checks and maintenance

Compose drops all Linux capabilities and enables `no-new-privileges`. Run `node tests/deployment.mjs` from the repository root with Node.js and Docker Compose installed to verify both settings. The build may download dependencies. Tests use disposable offline containers without host data mounts or published ports. Only the restricted test adds a read-only root filesystem.

The command saves the local image ID, Git revision, lockfile hash, Cargo lockfile and Debian package inventory under `target/review/`. Use a clean checkout for release records. The image ID identifies the tested local build. Record the published registry digest separately if distributing an image.

The GitHub workflow also runs Rust tests, Clippy, formatting and dashboard fixtures in both themes. It adds a Rust dependency list to the inventory and retains the report for 14 days. Review weekly Dependabot proposals individually. Check the inventory and test results before merging. Keep the previous image and matching backup available until the new build is verified.

## Contributing

Include reproduction steps and the expected result in bug reports. For pull requests, describe the change and the checks you ran. Use synthetic listings in tests and remove personal details from screenshots and logs.

## License

The repository does not specify a license for the application. The bundled fonts have separate licenses for [Inter](src/fonts/inter/LICENSE) and [Geist Mono](src/fonts/geist-mono/LICENSE).
