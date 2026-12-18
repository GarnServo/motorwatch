# Motorwatch performance verification

Branch `perf/motorwatch-runtime` starts at `295ad09`. The comparison uses the previous runtime audit and isolated Linux Docker fixtures with Chromium 156, SQLite and the release Rust executable. The 250,000-row dashboard fixture has 20 models, three specification fields, all vehicles active and no external photos. No production database, credentials, provider endpoints or Trade Me traffic were used.

## Dashboard and alert review

The after columns are two runs of the packaged Chromium benchmark. Search, refresh and pagination use medians of five operations including layout. The previous refresh median used three operations. First load measures through dashboard render, excluding later paint. The baseline browser grew from 100,000 to 250,000 rows. Both new browsers opened directly at 250,000.

| Measurement | Before | After A | After B |
|---|---:|---:|---:|
| Listing responses | 253 | 1 | 1 |
| Listing body | 149.70 MB | 87,947 B | 87,947 B |
| First dashboard at 250k | 4,785 ms | 860 ms | 980 ms |
| Repeated refresh | 4,244 ms | 42 ms | 47 ms |
| Broad search | 655 ms | 64 ms | 65 ms |
| Narrow search | 81 ms | 72 ms | 65 ms |
| Page change | 65 ms | 32 ms | 14 ms |
| Delta sort | 605 ms | 96 ms | 89 ms |
| First filter dialog | 123 ms | 23 ms | 21 ms |
| Detail dialog | unmeasured | 15 ms | 17 ms |
| Preview 9,999 pending vehicles | 1,617 ms | 1,386 ms | 1,469 ms |
| Review render and layout | 2,073 ms | 10 ms | 12 ms |
| Review DOM elements | 60,172 | 467 | 467 |
| Health during four previews | 2,450–2,570 ms | 2–11 ms | 2–7 ms |

Each run compared 3,000 visible IDs, deltas and medians against an independent calculation across five keys, two directions and three positions. It checked 1,109 combined filter matches, saved and empty states, stale search cancellation, detail and filter dialogs, review navigation and ten bursts of four previews with rule changes between bursts. New page latency varied, reaching 63 ms. Cold preview computation still takes around 1.4 seconds.

A dedicated worker reads a consistent SQLite snapshot, retains a search projection and applies a filter mask to cached sort order. Random page access slices that order. The browser gets one page of records, fetches history on demand and renders up to 50 alerts at a time. Exact market statistics are retained. Chart marks use 1,025 horizontal positions, so close prices may share a dot. The preview worker shares results for up to 30 seconds, invalidated by database or settings changes. All pending IDs are still transferred for badges. Preview memory and the search index grow with history. Workers drop their caches after two minutes without requests.

## Soak and idle

| Measurement | Earlier soak | New soak |
|---|---:|---:|
| Rows | 50,000 | 250,000 |
| Chromium elapsed | 723 s | 3,602 s |
| Completed cycles / errors | 210 / 0 | 1,352 / 0 |
| Refresh median / p95 | 691 / 1,184 ms | 20 / 66 ms |
| Combined interaction median / p95 | 166 / 266 ms | 136 / 172 ms |
| Final Rust RSS / high water | 6.72 / 9.24 MiB | 74.13 / 77.39 MiB |

Each cycle refreshed, searched, paged and opened the filter dialog. The soak ran on the dashboard build before the final scraper-only confirmation guard. Both packaged benchmarks include that guard. Soak lengths and row counts differ. A separate 250k browser check after explicit GC went from 121,852,996 to 854,427 JS heap bytes. Server memory increases even at equal scale because the server now retains the index.

| Chromium seconds | Cycles | JS bytes | Rust RSS KiB | Container bytes |
|---:|---:|---:|---:|---:|
| 0 | 0 | 766,847 | 78,728 | 246,595,584 |
| 275 | 103 | 990,840 | 75,580 | 224,133,120 |
| 3,520 | 1,321 | 1,160,597 | 75,892 | 420,950,016 |
| 3,602 | 1,352 | 1,093,925 | 75,908 | 391,573,504 |

Whole-container memory grew by 138.3 MiB from first to last sample. It includes Chromium native allocations and file cache. Stable Rust RSS and small post-GC JS heap do not establish that all native allocations are bounded. An overnight run with browser process breakdown is the next diagnostic. After preview bursts the server retained about 60 MiB at idle versus roughly 143 MiB previously.

A separate inactive server accumulated 0.91 ms of CPU over 785 container-clock seconds with no additional read or write calls. The previous 720-second sample used 1.88 ms. The visible browser made 13 health requests and no other requests over 733 browser seconds. The DOM stayed at 493 elements. Host, container and browser clocks differed.

## Scrape, match and notify

| Local fixture | Before | After |
|---|---:|---:|
| Missing delayed fields at 650 and 1,000 ms | 2 | 0 |
| Incorrect closures during transient zero count | 1 | 0 |
| Eight cold details | 5.12 s | 5.52 s |
| Eight cached details | 1.25 s | 1.02 s |
| One price changed | 1.65 s | 2.25 s |
| Reconcile 4,000 per side, one model | 2,001 ms | 13.2 ms |
| Mileage comparison, 20,000 rows | 832 ms | 56.1 ms |
| 131,072 / 131,073 price boundary | 125 / 448 ms | 119 / 137 ms |
| 10,000 vehicles across three local routes | 360 ms | 310 ms |

The stricter scraper waits for stable fields, overlaps up to three detail tabs and checks empty searches twice. Partial and contradictory coverage preserved both active vehicles. Confirmed empty coverage closed both without deleting history. Slower cold and changed-detail passes are the cost of waiting for hydration. A bounded readiness check cannot guarantee detection of arbitrarily late changes.

Digests now split at 500 vehicles per channel. A 10,000-vehicle fixture produced 60 batches across three channels. The failure test accepted 500 vehicles, failed the next batch and retried only the remaining vehicle. A provider accepting a message immediately before a crash or lost acknowledgement can still result in a duplicate. Live delivery, remote response time and provider limits were not tested.

## Reproduction

Use PowerShell 7, Node 20+ and Docker Desktop with Linux containers from this worktree. The tests seed temporary containers without production mounts. The benchmark switch runs the browser checks instead of the soak.

```powershell
docker build -f tests/Check.Dockerfile .
./tests/Test-MotorwatchPerformance.ps1 -Strict
./tests/Measure-MotorwatchSoak.ps1 -Benchmark
./tests/Measure-MotorwatchSoak.ps1 -Rows 250000 -Minutes 60
```

Rust formatting, cargo check, Clippy with warnings denied, 23 release tests, six fixture tests and JavaScript syntax checks passed. Incremental debug recompilation after touching embedded assets took 0.95 s plus 0.08 s for tests. Release tests and build remain mandatory in the production Dockerfile and took about 26 s of compilation versus 28.6 s previously. The health response includes queue length and oldest scheduled wait in seconds. No pending schedule is dropped to meet a latency target.
