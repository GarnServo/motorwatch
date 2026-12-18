FROM rust:1-slim-bookworm
WORKDIR /work
COPY Cargo.toml Cargo.lock ./
COPY src src
# Keep the incremental test cache distinct from the production build.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,id=motorwatch-dev,target=/work/target \
    touch src/main.rs && cargo test --locked -j 3
