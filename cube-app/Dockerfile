FROM rust:1.95.0-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml build.rs ./
COPY src/ src/
COPY frontend/ frontend/
COPY migrations/ migrations/
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 /data
COPY --from=build /src/target/release/wrid /usr/local/bin/wrid
ENV WRID_PORT=13000 WRID_DB_PATH=/data/wrid.sqlite3
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/wrid"]
