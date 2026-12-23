# Built by tests/compose.yml, which supplies the "runtime" and "shipped" images.
FROM node:24-bookworm-slim AS node

FROM rust:1-slim-bookworm AS tools
RUN rustup component add rustfmt clippy llvm-tools \
 && mkdir /llvm && cp -L "$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-profdata "$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-cov "$(rustc --print sysroot)"/lib/libLLVM* /llvm/ \
 && apt-get update && apt-get install -y --no-install-recommends libstdc++6 && rm -rf /var/lib/apt/lists/*
COPY --from=node /usr/local/bin/node /usr/local/bin/
ENV CARGO_TARGET_DIR=/target TZ=Pacific/Auckland
WORKDIR /work
COPY Cargo.toml Cargo.lock ./
# Fetch dependencies now, because the tests run without a network.
RUN mkdir src && touch src/main.rs && cargo fetch --locked

FROM tools AS debug
COPY src src
# Cached binaries can be newer than copied sources.
RUN --mount=type=cache,id=motorwatch-tests,target=/target,sharing=locked \
    touch src/main.rs && cargo rustc --frozen -- -C instrument-coverage -C llvm-args=-runtime-counter-relocation \
 && cp /target/debug/motors /motors

FROM node:24-bookworm-slim AS packages
WORKDIR /packages
COPY tests/package.json tests/package-lock.json ./
RUN npm ci --ignore-scripts

FROM runtime AS e2e
COPY --from=node /usr/local/bin/node /usr/local/bin/
COPY --from=packages /packages/node_modules /work/node_modules
COPY --from=debug /llvm /llvm
COPY --from=debug /motors /usr/local/bin/

# Playwright controls only its own build of Firefox.
FROM e2e AS e2e-firefox
USER root
ENV PLAYWRIGHT_BROWSERS_PATH=/browsers TEST_BROWSER=firefox
RUN node /work/node_modules/playwright-core/cli.js install --with-deps firefox
USER motors

# The shipped image has no shell. These tools exist only in the test copies.
FROM runtime AS toolbox
USER root
RUN set -eu; mkdir -p /tools/usr/bin /tools/etc/ssl /tools/usr/lib/ssl; \
 for name in bash awk cat cmp cp grep gzip head id mkdir mktemp openssl rm sed sleep stat test timeout tr; do \
  file=$(readlink -f "/usr/bin/$name" || true); [ -f "$file" ] || file=$(readlink -f "/bin/$name"); \
  cp "$file" "/tools/usr/bin/$name"; ldd "$file"; done | grep -oE '/(usr/)?lib/[^ ]+-linux-gnu/[^ ]+' | sort -u \
  | grep -vE '/(libc|libm|libdl|libpthread|librt|libresolv)\.so' \
  | while read -r file; do to="/tools/usr${file#/usr}"; mkdir -p "${to%/*}"; cp -L "$file" "$to"; done; \
 cp /etc/ssl/openssl.cnf /tools/etc/ssl/; cp /etc/ssl/openssl.cnf /tools/usr/lib/ssl/

FROM shipped AS shipped-tools
COPY --from=toolbox /tools/ /
COPY --from=toolbox /usr/bin/dash /bin/sh

FROM shipped-tools AS e2e-image
COPY --from=node /usr/local/bin/node /usr/local/bin/
COPY --from=packages /packages/node_modules /work/node_modules
