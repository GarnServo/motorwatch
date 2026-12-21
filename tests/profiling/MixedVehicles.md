# Mixed car and motorcycle inventories

The `feature/motorcycle-experience` comparison used the published `4f833f8` image and a local release build. Each ran in a disposable Docker container with its own copy of the same SQLite fixture. The fixture contains 80,000 cars, 20,000 motorcycles and 500 model markets. All listings are active. Images, live scraping and notifications are outside the timed path.

| Operation | Published | Feature |
|---|---:|---:|
| Chromium, switch to motorcycles | 133.3 ms | 80.4 ms |
| Chromium, switch to cars | 178.7 ms | 69.6 ms |
| Chromium, return to all vehicles | 135.0 ms | 85.0 ms |
| Browse API, first request | 226.25 ms | 179.24 ms |
| Browse API, motorcycles | 14.12 ms | 3.97 ms |
| Browse API, cars | 23.98 ms | 5.29 ms |
| Browse API, all vehicles | 27.52 ms | 4.75 ms |
| Browse API, next motorcycle page | 2.67 ms | 2.40 ms |
| Browse API, exact 321 cc specification | 14.92 ms | 11.51 ms |
| Browse API, clear specifications | 26.93 ms | 20.15 ms |

Chromium measures the median of nine switches after one warm-up cycle. It opens the published Filters dialog or clicks the new selector and waits for the expected listing count, market count, table rows and two animation frames. There is no simulated thinking time. API measurements include reading a 20-row response over localhost. The first request is a single sample after server readiness, excluding database migration. Other API entries show the median of 15 requests per operation across the same switch sequence.

The new client remembers one chart revision per type. The median decoded motorcycle switch response fell from 100,269 to 12,440 bytes. The next motorcycle page grew from 10,494 to 12,426 bytes because rows carry additional details. The fixture repeats specifications within each vehicle type. Cold load results can vary with unique plates, different specifications and host load.

Reproduce from the project root using Node 24 and Docker. The script creates and removes its own synthetic data.

```sh
docker build -t motorwatch:moto-phases .
node tests/profiling/MixedVehicles.mjs imgarnservo/motorwatch:4f833f88eebe671f85888336bf0d3ec733947e18 motorwatch:moto-phases
```

## Shared vehicle matching

The baseline is a local release build of main at `a9a7417`. The candidate uses the shared car and motorcycle matcher. Both already cache chart revisions by vehicle type. Use the single-image mode of the harness in this branch for **both** builds. The original two-image mode simulates a legacy client without that cache for the first image.

```sh
# Build the baseline tag from a checkout of a9a7417 and the candidate from this branch.
docker build -t motorwatch:shared-base /path/to/baseline
docker build -t motorwatch:shared-candidate .
for tag in base candidate candidate base base candidate; do
  node tests/profiling/MixedVehicles.mjs "motorwatch:shared-$tag"
done
```

Each run used the same 100,000-row fixture design described above. The table reports medians of three runs in milliseconds. Each run measured one first request, 15 requests per warm API operation and nine timed Chromium switches per vehicle selection. The first request excludes migration. The synthetic fixture has consistent spellings and measures the cost of building and browsing the inventory. It does not measure the prevalence of spelling variants.

| Operation | Main (ms) | Shared matcher (ms) |
|---|---:|---:|
| First browse | 455.28 | 202.31 |
| Warm car browse | 5.80 | 4.60 |
| Warm motorcycle browse | 4.54 | 3.89 |
| Warm all vehicles | 5.92 | 4.66 |
| Exact 321 cc | 12.28 | 11.38 |
| Clear specifications | 26.71 | 20.52 |
| Chromium switch to cars | 66.8 | 69.0 |
| Chromium switch to motorcycles | 82.9 | 82.2 |
| Chromium return to all | 102.2 | 86.7 |

The first-request ranges were 416–525 ms on main and 194–202 ms on the candidate. The browse index now normalises raw names in Rust, avoiding repeated SQLite string replacements on the full scan. Indexed SQL comparisons still use generated columns. Warm timings varied with host load. In particular, the car switch ranged from 50–68 ms and 62–83 ms respectively, so the small difference in medians is inconclusive.

### Snapshot compatibility

A separate disposable container used a listings-only copy of the live Docker database with the original SQLite user version. The baseline initialised the database, then the candidate upgraded it and restarted. SQLite integrity checks passed and all original fields matched the source in both directions after each run. The 68 car and 67 motorcycle listings retained the same seven car and 19 motorcycle markets, including counts, priced counts, medians and price ranges. The snapshot already used consistent car model spellings. Regression tests supply mixed spellings and conflicting trims.

With all car listings included, the local text queries `mx5`, `mx-5` and `mx 5` returned 4, 40 and 0 results on main, then 40 each after migration and restart. The median of 30 alternating vehicle-type requests was 2.78 ms on main, 2.78 ms after upgrade and 3.07 ms after restart. No live database, credentials or listing data are included in this benchmark report.
