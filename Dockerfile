# syntax=docker/dockerfile:1

# =============================================================================
# RustDeck — Multi-Stage Production Dockerfile
# Stage 1: Frontend Builder (React 19 + TypeScript + Vite 8 + Tailwind CSS)
# Builds the static SPA bundle into /web/dist for embedding via rust-embed.
# =============================================================================
FROM node:22-slim AS frontend

WORKDIR /web

COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm \
    npm ci

COPY web/ ./
RUN npm run build

# =============================================================================
# Stage 2: Rust Builder (SeaORM 2.0 + Rust edition = "2024" requires Rust >= 1.94)
# rust:1-bookworm ships with latest stable Rust and gcc/libc6-dev for bundled SQLite.
# =============================================================================
FROM rust:1-bookworm AS builder

ARG TARGETARCH
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY --from=frontend /web/dist ./web/dist

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=rustdeck-target-${TARGETARCH},target=/build/target \
    cargo build --release --locked \
    && cp /build/target/release/rustdeck /usr/local/bin/rustdeck \
    && chmod 0755 /usr/local/bin/rustdeck \
    && /usr/local/bin/rustdeck --help | grep -q "healthcheck"

# =============================================================================
# Stage 3: Minimal Non-Root Runtime (UID/GID 10001 default; override via Docker
# `user: "568:568"` on TrueNAS SCALE or `RUSTDESK_UID`/`RUSTDESK_GID` in Compose)
# =============================================================================
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 rustdeck \
    && useradd --uid 10001 --gid 10001 --home-dir /app --shell /usr/sbin/nologin --no-create-home rustdeck \
    && mkdir -p /app /data \
    && chown -R 10001:10001 /app /data

WORKDIR /app

COPY --from=builder /usr/local/bin/rustdeck /usr/local/bin/rustdeck

ENV RUSTDESK_API_ADDR=0.0.0.0:21114 \
    RUSTDESK_API_DB=/data/rustdesk.db \
    RUSTDESK_RENDEZVOUS_KEY_FILE=/data/id_ed25519

USER 10001:10001

EXPOSE 21114 21115/tcp 21116/tcp 21116/udp 21117/tcp
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/rustdeck", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/rustdeck"]
