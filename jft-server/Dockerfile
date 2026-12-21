# syntax=docker/dockerfile:1
# Build context: this directory (jft-server/).
#
# Debian 13 (trixie) on both stages: its postgresql-client-17 matches the
# PostgreSQL 17 server of the compose files, and pg_dump must be at least the
# server's major version.

FROM rust:1-slim-trixie AS builder
RUN apt-get update \
  && apt-get install -y --no-install-recommends build-essential cmake perl pkg-config \
  && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
# Dependencies first, in a layer of their own that a source change keeps.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
  && cargo build --release --locked \
  && rm -rf src
COPY migrations/ migrations/
COPY src/ src/
ARG JFT_GIT_COMMIT=""
ENV JFT_GIT_COMMIT=${JFT_GIT_COMMIT}
RUN touch src/main.rs src/lib.rs \
  && cargo build --release --locked \
  && cp target/release/jft-server /jft-server

FROM debian:trixie-slim
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates postgresql-client-17 \
  && rm -rf /var/lib/apt/lists/* \
  && groupadd --system --gid 10001 jft \
  && useradd --system --uid 10001 --gid jft --home-dir /var/lib/jft --create-home --shell /usr/sbin/nologin jft \
  && mkdir -p /var/lib/jft/backups \
  && chown -R jft:jft /var/lib/jft
COPY --from=builder /jft-server /usr/local/bin/jft-server
ENV JFT_LISTEN_ADDR=0.0.0.0:8080 \
  JFT_BACKUP_DIR=/var/lib/jft/backups \
  JFT_PG_DUMP=/usr/lib/postgresql/17/bin/pg_dump \
  JFT_PG_RESTORE=/usr/lib/postgresql/17/bin/pg_restore
WORKDIR /var/lib/jft
USER 10001:10001
EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=5s --start-period=30s --retries=5 \
  CMD ["jft-server", "healthcheck", "--url", "http://127.0.0.1:8080/api/v1/ready"]
ENTRYPOINT ["jft-server"]
CMD ["serve"]
