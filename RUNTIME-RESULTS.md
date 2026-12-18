# Short runtime and idle verification

Measured against audit branch commit `61264b1`. The tests ran in isolated Linux containers using 25,000 synthetic vehicles, 20 models, three specification fields and no remote photos. No production mounts, real notifications, host cache operations or deployment were involved.

## Backend

| Metric | Before | After |
|---|---:|---:|
| Seeded idle Rust anonymous RSS | 616 KiB | 624 KiB |
| CPU over 65 seconds of idle | 0.103 ms | 0.053 ms |
| Process read / write calls during idle | 0 / 0 | 0 / 0 |
| Anonymous RSS after 100 warm pages | 9,160 KiB | 7,376 KiB |
| Anonymous RSS after three run-only changes | 9,580 KiB | 7,376 KiB |
| Anonymous RSS after 130 seconds without browsing | 5,100 KiB | 2,360 KiB |
| Total Rust RSS at the same point | 9,836 KiB | 7,696 KiB |
| Rust logical reads per browse after a history-only insert | 7,147,520 B | 114,688 B |
| Rust CPU per browse after a history-only insert, mean of three | 89.47 ms | 1.74 ms |
| Median request after a history-only insert including Docker invocation | 233 ms | 165 ms |
| Cold page including Docker invocation | 244 ms | 276 ms |
| 100 warm pages without client revision hints | 401 ms | 571 ms |

Server times include Docker exec and a shell opening a fresh connection. The warm client did not supply chart revisions. Those timings varied across runs and include regressions. This server profile preceded the final Linux socket change. The Chromium comparison below covers the final application with persistent connections. Logical reads measure process rchar, not physical disk traffic. The 130-second sample follows the existing 120-second cache expiry. Neither short idle window establishes indefinite memory stability.

The listing projection stores IDs and searchable text in one buffer. SQLite change counters update in the same transaction as listing and delivery writes, including external SQLite writes. Run history no longer invalidates the index. Receipts invalidate the preview only. Search settings invalidate both. The schema adds a one-row metadata table and six triggers at startup. These add work to writes. No user records are migrated or deleted.

## Chromium

| Measurement | Before | After |
|---|---:|---:|
| First render through dashboard measure | 126 ms | 134 ms |
| 40 refresh, search, page and filter cycles | 5.538 s | 2.340 s |
| Whole-container CPU over those cycles | 7.485 s | 4.680 s |
| Renderer anonymous memory before forced GC | 82 MiB | 64 MiB |
| Renderer anonymous memory after forced GC | 38 MiB | 38 MiB |
| JS heap after forced GC | 915 KiB | 959 KiB |
| DOM nodes before forced GC | 6,064 | 2,411 |
| DOM nodes and listeners after forced GC | 1,914 and 17 | 1,914 and 17 |
| 40 additional filter opens | 489 ms | 91 ms |
| Requests for a 17-character burst | 17 | 1 |
| Burst to correct result | 25 ms | 7 ms |

The comparison uses the same cold-start warm-up and the same 40-cycle workload. A second optimized run with five extra warm-ups took 2.396 s. Initial load fluctuated between 110 and 134 ms. These are short local measurements. The renderer used less transient memory, with unchanged post-collection anonymous memory and a slightly larger retained JS heap. The test forces collection for measurement only.

The listing panel can render while previews load. Badge updates follow the current page. Revision hints let the client reuse chart geometry and the pending ID list when unchanged. The initial preview still sends the entire ID list. The UI reuses unchanged rows and filters, resets unsaved controls and combines input events within one animation frame. On Linux the listener enables TCP_NODELAY. Immediately before that socket change, repeated small browse responses took 43–49 ms. A diagnostic pass afterward measured 1–4 ms.

## Jobs and functional checks

- Alert matching groups equivalent normalized vehicles within one evaluation. Each delivery job reuses its HTTP agent and SMTP transport across batches. Channel order, per-batch recording and retry boundaries remain unchanged.
- The eight-car fixture completed in 5.46 s cold, 1.00 s cached and 2.26 s with one changed listing. Delayed fields, incomplete and contradictory coverage, transient zero results and confirmed empty searches passed. No scrape wait was shortened.
- Delivery with an imposed 50 ms per webhook took 2.34 s for 10,000 vehicles versus 2.32 s in the audit. That test is dominated by sequential provider response time. Email verification covered MIME construction. Live SMTP, TLS reuse and delivery were not exercised.
- 24 release tests, six strict fixture tests, formatting, cargo check, Clippy with warnings denied and two Edge dashboard modes passed. New checks cover transactional rollback, market invalidation, Unicode search, late badges, chart reuse, sorting with compact responses, and filter reset and focus. Short tests replace the large soak for this pass.

## Repeat

```powershell
./tests/Measure-MotorwatchSoak.ps1 -Quick
./tests/Measure-MotorwatchSoak.ps1 -Server -Rows 25000
./tests/Test-MotorwatchPerformance.ps1 -Quick -Strict
./tests/Test-MotorwatchPerformance.ps1 -Quick -Profile
node tests/dashboard.mjs
```

After deployment, compare the same server PID with `./tests/Get-MotorwatchIdle.ps1`. Docker totals include filesystem cache and can remain high even after the application releases memory.
