# Benchmark image: the harness, its servers, and the oha load generator.
# Build from the repository root: docker build -f benchmarks/Dockerfile -t tetsu-bench .
FROM rust:1.100.1-slim-bookworm@sha256:47145dcd375f5f2a29b245a79009b5a341c6001cf42e9bff5f5e5ab9f4abf16a AS build
RUN apt-get update && apt-get install -y --no-install-recommends make && rm -rf /var/lib/apt/lists/*
RUN cargo install --locked --version 1.16.0 oha
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p tetsu-bench

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
LABEL org.opencontainers.image.source=https://github.com/heavymedl-labs/tetsu
RUN apt-get update && apt-get install -y --no-install-recommends jq && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/cargo/bin/oha /usr/local/bin/oha
COPY --from=build /src/target/release/tetsu-bench /usr/local/bin/tetsu-bench
COPY benchmarks/run.sh /usr/local/bin/run-benchmarks
WORKDIR /work
ENTRYPOINT ["run-benchmarks"]
