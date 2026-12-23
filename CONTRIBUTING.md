# Contributing to Motorwatch

For a bug report, include the image digest or Git commit, operating system, installation method, steps to reproduce, and expected and actual results. Use synthetic listings. Remove delivery addresses, webhook URLs, credentials and personal details from logs and screenshots. Never attach the database or key volume.

For a pull request, explain the user-visible change and list the checks you ran. Add a regression test for a bug fix. Use local fixtures so the tests work without Trade Me, notification accounts or production data.

## Run the checks

You need only Docker with Compose. Run these commands from the repository root.

```sh
docker compose -f tests/compose.yml run --rm --build fast
docker compose -f tests/compose.yml run --rm --build e2e
docker compose -f tests/compose.yml run --rm --build e2e-firefox
```

Compose 2.38 cannot build the `e2e` services this way. There, run `docker compose -f tests/compose.yml build e2e` first and leave out `--build`.

`fast` checks formatting, lint, JavaScript syntax and the Rust tests. It also fails when a route, page, assistant tool, channel or search option has no scenario. `e2e` runs the real server and Chromium against a fake Trade Me and a fake webhook receiver, without a network. It uses the dashboard as a person would, checks accessibility and page widths, and runs the dashboard fixture in light and dark themes. Add `--grep S-04` to run one scenario. A full run takes about four minutes after the build and uses at most 2 GB of memory. `e2e-firefox` repeats the dashboard scenarios in Firefox. CI runs it on `main` only.

A full `e2e` run prints the coverage of each source file and compares it with the floors in `tests/coverage.json`. New files need 90%. The floors sit about three points below the lowest measured value, because timing changes the result slightly. The figures leave out the dashboard fixture, so `gallery.js` and `markets.js` are tested more than they show.

To check that Trade Me has not changed its pages, run `docker compose -f tests/compose.yml run --rm --build live`. It reads one page of real results and their listings. Run it by hand only.

The Rust tests live beside the application code in `src/`.

With Node.js 24 and a Chromium browser, you can also run the dashboard fixture directly with `node tests/dashboard.mjs google-chrome`. Replace `google-chrome` with the browser executable on your system.

### Container

With Docker and Compose running, use `node tests/deployment.mjs`. The script validates both Compose files, builds the working tree and runs the image offline with disposable storage. It checks Chromium, SQLite, HTTP headers, static assets and recovery under both standard and read-only filesystem settings.

The published image has no shell and no package manager. The checks run in a copy that adds a shell to the same layers. To look inside a running container, use `docker logs` and `docker cp`.

## How releases work

[Motorwatch CI](.github/workflows/checks.yml) checks each pull request, push to `main` and manual run. Pull requests test GitHub's merge commit. Pushes test the pushed commit. A branch without a pull request is not checked, so open a draft or start a run by hand. The container job runs after the fast checks and the end-to-end scenarios pass, and repeats the scenarios against the image it built.

Only a push to the upstream `main` branch can publish. The job checks that the tested commit still heads the branch and pushes the tested image under its full Git commit SHA and `latest`. Maintainers configure `DOCKERHUB_USERNAME` and `DOCKERHUB_TOKEN` in GitHub Actions secrets. Manual runs only verify the code.

The workflow retains the Rust dependency list and tested image inventory for 14 days. The image ID in the inventory identifies the local build. Use the registry digest from the push log to pin an exact Docker Hub image.
