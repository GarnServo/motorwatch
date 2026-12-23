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

# Chromium's package also installs graphics drivers and a compiler for them. A
# browser that only reads text never opens these, so keep only what it links to,
# the certificate modules that it opens by name, its fonts and every licence.
FROM runtime AS browser
USER root
RUN set -eu; mkdir -p /out/usr/bin /out/usr/local/bin /out/home; \
 cp -a /usr/bin/tini /out/usr/bin/; cp -a /usr/local/bin/chromedriver /out/usr/local/bin/; \
 for file in /usr/lib/chromium/chromium-headless-shell /usr/local/bin/chromedriver /usr/bin/tini \
  /usr/lib/*-linux-gnu/libsoftokn3.so /usr/lib/*-linux-gnu/libfreebl*3.so /usr/lib/*-linux-gnu/libnssckbi.so; do \
  echo "$file"; ldd "$file"; done > /links; \
 if grep 'not found' /links; then exit 1; fi; \
 grep -oE '/(usr/)?lib/[^ ]+-linux-gnu/[^ ]+' /links | sed 's|^/lib/|/usr/lib/|' | sort -u \
  | grep -vE '/(libc|libm|libdl|libpthread|librt|libresolv)\.so' \
  | while read -r file; do mkdir -p "/out${file%/*}"; cp -L "$file" "/out$file"; done; \
 cp -a /usr/lib/chromium /out/usr/lib/; rm -f /out/usr/lib/chromium/libvk* /out/usr/lib/chromium/libVk* /out/usr/lib/chromium/libvulkan*; \
 mkdir -p /out/etc /out/usr/share; cp -a /etc/fonts /out/etc/; cp -a /usr/share/fonts /usr/share/fontconfig /out/usr/share/; \
 for file in /usr/share/doc/*/copyright; do name=${file%/copyright}; install -D -m 0644 "$file" "/out/usr/share/licenses/${name##*/}"; done; \
 cp -a /home/motors /out/home/; install -d -o motors -g motors -m 0700 /out/data /out/keys

# A base with glibc, certificates and time zones, but no shell or packages.
FROM gcr.io/distroless/cc-debian12
COPY --from=browser /out/ /
COPY --from=build /motors /usr/local/bin/
ENV MALLOC_ARENA_MAX=2 MALLOC_TRIM_THRESHOLD_=131072 \
    KEY_DIR=/keys DATA_DIR=/data CONTAINER_BROWSER=1 HOME=/home/motors \
    TZ=Pacific/Auckland BIND=0.0.0.0:5000
EXPOSE 5000
USER 1000:1000
# Collects the browser's leftover processes and passes on a stop.
ENTRYPOINT ["tini", "--", "motors"]
