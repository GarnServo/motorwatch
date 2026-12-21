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
