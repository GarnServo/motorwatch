# Contributing to Motorwatch

For a bug report, include the image digest or Git commit, operating system, installation method, steps to reproduce, and expected and actual results. Use synthetic listings. Remove delivery addresses, webhook URLs, credentials and personal details from logs and screenshots. Never attach the database or key volume.

For a pull request, explain the user-visible change and list the checks you ran. Add a regression test for a bug fix. Use local fixtures so the tests work without Trade Me, notification accounts or production data.

## Run the checks

Run these commands from the repository root with stable Rust and a C compiler.

```sh
rustup component add rustfmt clippy
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --release
```

The Rust tests live beside the application code in `src/`. Cargo discovers integration tests directly under `tests/`. Keep the Rust snippets used by the PowerShell performance scripts in `tests/profiling/`. Those scripts supply the surrounding application code.

### Dashboard

Use Node.js 24 and a Chromium browser. Replace `google-chrome` with the browser executable on your system. The fixture runs a temporary local server and opens a fresh browser profile.

```sh
node tests/dashboard.mjs google-chrome
TEST_DARK=1 node tests/dashboard.mjs google-chrome
```

In PowerShell, set `$env:TEST_DARK = '1'` before the second run and remove it afterwards with `Remove-Item Env:TEST_DARK`.

### Container

With Docker and Compose running, use `node tests/deployment.mjs`. The script validates both Compose files, builds the working tree and runs the image offline with disposable storage. It checks Chromium, SQLite, HTTP headers, static assets and recovery under both standard and read-only filesystem settings.

## How releases work

[Motorwatch CI](.github/workflows/checks.yml) checks each push, pull request and manual run. Pull requests test GitHub's merge commit. Pushes test the pushed commit. The container job runs after both Rust and dashboard checks pass.

Only a push to the upstream `main` branch can publish. The job checks that the tested commit still heads the branch and pushes the tested image under its full Git commit SHA and `latest`. Maintainers configure `DOCKERHUB_USERNAME` and `DOCKERHUB_TOKEN` in GitHub Actions secrets. Manual runs only verify the code.

The workflow retains the Rust dependency list and tested image inventory for 14 days. The image ID in the inventory identifies the local build. Use the registry digest from the push log to pin an exact Docker Hub image.
