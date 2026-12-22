FROM rust:1-slim-bookworm AS build
WORKDIR /work
COPY Cargo.toml Cargo.lock ./
COPY src src
# Cached binaries can be newer than copied include_str! assets.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/work/target,sharing=locked \
    touch src/main.rs && cargo test --locked --release -j 3 \
    && cargo build --frozen --release && cp target/release/motors /motors

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends chromium-headless-shell ca-certificates tzdata fonts-liberation tini \
 && cd /tmp && apt-get download chromium-driver="$(dpkg-query -W -f='${Version}' chromium-headless-shell)" \
 && dpkg-deb -x chromium-driver*.deb /tmp/driver && cp /tmp/driver/usr/bin/chromedriver /usr/local/bin/ \
 && rm -rf /tmp/driver /tmp/chromium-driver*.deb /var/lib/apt/lists/*

RUN useradd --create-home --uid 1000 --user-group motors \
 && install -d -o motors -g motors -m 0700 /data /keys
ENV MALLOC_ARENA_MAX=2 MALLOC_TRIM_THRESHOLD_=131072 \
    KEY_DIR=/keys DATA_DIR=/data CONTAINER_BROWSER=1 \
    TZ=Pacific/Auckland BIND=0.0.0.0:5000
EXPOSE 5000
USER motors

FROM runtime
COPY --from=build /motors /usr/local/bin/
# Collects the browser's leftover processes and passes on a stop.
ENTRYPOINT ["tini", "--", "motors"]
