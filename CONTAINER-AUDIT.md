# Motorwatch container and interaction audit

The local baseline is merge `6c05ca2`. The diagnostic branch changes tests and documentation only. All data are synthetic. The browser and server share a Linux Docker cgroup in the dashboard stress tests. A normal Compose deployment runs the dashboard browser on the user's machine and starts Chromium inside the service for scrapes. These are materially different memory budgets.

## Live service after manual scrape and send

The running local service showed 91.91 MiB in Docker stats and zero CPU at the first observation. It had no surviving Chromium or ChromeDriver processes. Both temporary filesystems were empty. The server had 12 threads, 9,700 KiB resident, 2,720 KiB anonymous and 6,980 KiB file-backed. Its resident high-water mark was also 9,700 KiB. The database, shared file and WAL together occupied about 240 KiB.

The first cgroup snapshot counted 105.4 MiB total, 94.9 MiB in file pages and 88.2 MiB in active file pages. The file pages were clean. No OOM events were recorded. Docker stats and cgroup counters were sampled at different instants. The diagnostic shell adds a small amount of memory. Do not add process file RSS to cgroup file usage, because they overlap.

The large idle figure is primarily Linux filesystem cache. The Chromium and driver executables were resident in the host page cache according to fincore. That observation cannot assign specific files to a particular container because Docker image layers are shared. Clean pages can be reclaimed as memory demand rises. A fixed Docker reading immediately after jobs is not guaranteed. The process measurements do not support a stuck browser or a 91 MiB application heap.

Across repeated read-only measurements spanning 69 seconds, Rust stayed at 2,720 KiB anonymous, 9,700 KiB resident, 12 threads and zero browser processes. Docker still showed 92.56 MiB. The running service was neither restarted nor subjected to an artificial workload. No credentials, settings, data, notifications or resource limits were changed. The local main branch advanced separately to dab72da during the investigation. The actual deployed binary revision was not independently verified.

For future checks, run `./tests/Get-MotorwatchIdle.ps1` at startup, after a job and after at least 130 seconds without browsing. Pass `-Container` for a custom name. Compare the same PID and dataset across repeated cycles. Investigate rising anonymous memory after the cache timeout, surviving browser processes or increasingly many threads. Avoid host-wide cache drops, forced restarts and a hard memory limit based on the start-up reading. Those can slow scrapes or kill active jobs.

## What grew

The previous 138.3 MiB increase came from two whole-cgroup samples without process or cache breakdowns. Those historical bytes cannot be individually attributed. In the new accelerated run, renderer anonymous memory grew while the server stayed within about 1 MiB of its warmed footprint. A separate run without a dashboard browser reproduced the index footprint and avoided the browser spike. The 250k synthetic index is much larger than the live installation.

The paced replay used the earlier UI at bdfa92a and the same 2.5-second interval. It was stopped on request. Through the last captured checkpoint at 556 cycles, the renderer grew from 26 to 76 MiB and returned to 44 MiB after collection. The server went from 71 to 72 MiB, file memory from 84 to 50 MiB and total memory from 247 to 229 MiB after collection. The original end-of-hour growth was not reproduced at this checkpoint. The accelerated runs below isolate how large transient changes arise.

| Accelerated 250k test | Total MiB | Anonymous MiB | File MiB | Rust anonymous MiB |
|---|---:|---:|---:|---:|
| Loaded, after forced GC | 247 | 149 | 85 | 71 |
| 450 cycles, before GC | 350 | 288 | 50 | 72 |
| 450 cycles, after GC | 240 | 177 | 50 | 72 |
| 1,352 cycles, before GC | 449 | 368 | 69 | 72 |
| 1,352 cycles, after GC | 290 | 209 | 69 | 72 |
| Another 15 seconds at rest | 280 | 203 | 65 | 72 |

At the last collection the container released 159 MiB with unchanged file memory. Separate process samples around that collection showed renderer RssAnon dropping from 233,208 to 94,200 KiB. The Rust process remained at 73,424 KiB. Chromium's measured JS heap fell from 8,923 to 1,064 KiB. JavaScript alone cannot account for the change. The DOM returned to 1,914 nodes, 17 listeners and one document after each batch. The warm filter sheet remains attached when closed. The data support temporary allocations and native renderer memory retention. They do not identify a particular Chromium allocator or prove indefinite stability.

A second accelerated run directly measured renderer RssAnon at 25 MiB initially and 238 MiB after 1,352 cycles. Collection reduced it to 82 MiB. After additional controls, memory pressure and navigation to a blank page, closing the WebDriver session reduced the total from 357 to 219 MiB while Rust held at 72 MiB. That 138 MiB drop includes the browser's base footprint and should not be equated with the original growth. File pages alone varied from 212 to 137 MiB in this repeat.

### Controls

- On the warm dashboard, 200 API-only cycles raised total usage from 280 to 325 MiB, then back to 280 after GC. Two hundred full refreshes peaked at a sampled 363 MiB and settled at 294. Two hundred search and page cycles reached 388 and settled at 288.
- Opening and closing the filter sheet 200 times in a tight loop raised the DOM counter to 103,475 nodes and listeners to 1,013. Both returned to the warm counts after collection. This burst exaggerates normal user input. It demonstrates allocation churn from rebuilding the form.
- In a separate alternating control, two 100-cycle batches with the normal charts used roughly 15–16 renderer CPU seconds each. Omitting the SVG dots took about 11 seconds. Omitting market cards took 7–9. Normal runs took 15.9–16.2 seconds elapsed versus 13.4–13.7 without charts. Removing dots did not eliminate the retained memory. The controls modify only the browser fixture. Retain chart semantics when optimizing.
- Cgroup file pages fluctuate with cache pressure. Shared memory is included in file accounting. Process RssAnon is diagnostic and can double-count shared pages. Measurements use binary MiB, cgroup v2 memory.current and memory.stat, process status, CPU counters and Chrome DevTools heap and DOM counters. The snapshots are sequential. Some trials shared host resources with other fixtures.

## Server and jobs

| Probe | Observed behavior |
|---|---|
| Seeded idle, no browser | Over 65 seconds, 0.077 ms CPU across Rust threads, unchanged process read/write counters, 620 KiB anonymous RSS. Total fell from 91 to 73 MiB as file cache changed. |
| First browse | About 1.18 seconds including Docker command overhead. Rust RSS reached 76.6 MiB. |
| 100 identical warm pages | 483 ms combined including shell overhead, one additional byte read according to process rchar. |
| Three unrelated run-history writes | The next browse after each took 1.05–1.08 seconds. About 69.9 MiB of logical reads each time. Only the first required substantial physical reads. |
| After 130 seconds without browsing | Rust RSS fell from 76.3 to 34.5 MiB. The cgroup still counted 79.3 MiB of file pages. Dropping the index did not immediately return every heap page to the OS. |
| Scrape, eight cars | Cold 5.49 s, cached 1.03 s, one change 2.27 s. Detail hydration used 4.40 s cold. The three-pass container peaked at 163 MiB and used about 2.34 CPU seconds. After process exit, 45.6 MiB was file cache. |
| Alert matching, 100k | Default 362 ms, attributes 800 ms, mileage 388 ms. Queueing 35,080 matches took 496 ms. With 90% older rows, 3,507 matches took 120 ms. The full matching fixture peaked at 142 MiB. |
| Delivery | 10,000 vehicles in 60 batches took 329 ms locally. The isolated fixture peaked at 19.9 MiB. Email was MIME formatting only. Webhooks used loopback. |

With an imposed 50 ms delay on each of 40 webhook responses for 10,000 vehicles, elapsed time rose to 2.315 s. Sequential channel and batch dispatch accounts for almost the entire increase. src/notify.rs constructs an SMTP transport per batch and uses single-request webhook calls. Real provider connection and TLS times remain unmeasured.

No live Trade Me requests, SMTP logins, provider deliveries, production volumes or production credentials were used. The job probes run the actual Rust routines in separate test processes with in-memory databases. They exclude production disk sync, third-party latency and a simultaneously resident live dashboard index. The isolated test containers use Docker defaults for temporary files. Compose uses a 256 MiB tmpfs and 256 MiB shared memory, so the test peaks are not deployment limits.

## Browser and UX

Two merged 250k runs loaded in 987–1,026 ms and transferred 87,947 bytes for the listing response. Warm refresh medians were 71–73 ms. A cold 9,999-match preview took 1.53–2.13 seconds, while 50 visible reviews took 6–15 ms to render. Health calls during four concurrent previews returned in 2–10 ms. Each run verified 3,000 IDs and comparisons, filter counts, review navigation, bookmarks, empty state and dialog behavior.

An 18-character query produced 18 resource entries at every tested interval. From the final key to the expected result and two animation frames took 39 ms at 100 ms spacing, 95 ms at 20 ms and 160 ms back-to-back. Canceled requests may still occupy the dedicated browse worker. Two main-thread tasks exceeded 50 ms. With 10, 50 and 100 visible rows, the DOM held 807, 1,727 and 2,877 elements. The corresponding single samples took 80, 113 and 77 ms. Do not infer a linear time cost from those three samples.

The Edge suite passed at 320, 390, 480, 809, 810 and 1,280 px, including keyboard focus, mobile popovers, schedule alignment, reduced motion, dark mode and fallback positioning. A synthetic 100-card layout took 20.9 ms with all cards visible versus 6.2 ms with containment. First-image high priority did not help in the local fixture (27.6 vs 24.7 ms). No real photos or device network were measured.

## Priorities

| Priority | Impact / risk | Evidence and next test |
|---|---|---|
| 1 | High / medium | In src/browse.rs, database-wide data_version and the shared configuration epoch invalidate the whole listing projection. Track listing and search changes separately from runs, alerts and sent history. Preserve external-write detection. Require zero listing rescans after a test-email run and accurate updates after scrape and spec changes. |
| 2 | High / medium | In src/app.js, loadDashboard waits for preview before fetching the visible page. Let listings render independently and version the badges. A 50-item review page still included all 9,774 IDs and about 100,550 JSON characters. Send only visible badge membership and count summaries. Test races with rule edits and notifications. |
| 3 | High / medium | Reuse market paths and unchanged filter controls across refreshes. Cache geometry by model and price distribution. Retain exact median, counts and focus. Compare renderer CPU and post-GC slopes under identical pacing. Avoid production GC timers. |
| 4 | Medium / low | Coalesce rapid search input, skip obsolete queued work and keep the final result responsive. Test keyboard navigation, paste, IME composition and stale responses. |
| 5 | Medium / medium | Profile normalized attribute reuse and repeated eligibility evaluation in src/filters.rs. Verify identical candidates and medians. Reuse delivery transports within a job where supported, retaining per-batch acknowledgements and retry semantics. |
| 6 | Medium / high | Scrape readiness dominates cold work. Test explicit page readiness signals before reducing waits. Keep the delayed-field and double-empty coverage checks. The single job slot can delay scheduled mail behind scraping. Measure queue age before changing concurrency. |
| 7 | Low / low | Keep the minute idle cadence. The scheduler polls at most every five seconds with pending work. Collect live queue age and separate anonymous and file memory before changing limits or allocator settings. |

## Reproduction

Run from the audit branch with PowerShell 7, Docker Desktop in Linux mode and Node 20+. Run modes separately for cleaner CPU measurements. Replay is optional and takes roughly an hour. The replay reconstructs the historical UI from the local merge parent inside a temporary image. It does not check out another revision.

```powershell
./tests/Measure-MotorwatchSoak.ps1 -Replay
./tests/Measure-MotorwatchSoak.ps1 -Profile
./tests/Measure-MotorwatchSoak.ps1 -Charts
./tests/Measure-MotorwatchSoak.ps1 -Server
./tests/Measure-MotorwatchSoak.ps1 -Benchmark
./tests/Test-MotorwatchPerformance.ps1 -Profile
$env:BENCHMARK='1'
node tests/dashboard.mjs
```

Profile logs report cgroup totals and process anonymous memory rounded to MiB, JS and embedder heap in KiB, process CPU in ticks and elapsed times in ms. Server logs use bytes for cgroup memory and I/O, KiB for RSS and summed scheduler runtime in ns as the last field. Fixture resource lines use bytes and CPU microseconds.
