# syntax=docker/dockerfile:1

# =============================================================================
# RustDeck — Multi-Stage Production Dockerfile
# Stage 1: Frontend Builder (React 19 + TypeScript + Vite + Tailwind CSS)
# Builds the static SPA bundle into /web/dist for embedding via rust-embed.
# =============================================================================
FROM node:22-slim AS frontend

WORKDIR /web

# Cache npm dependencies first (stashed outside /web so a host web/node_modules
# directory cannot overwrite Linux native binaries during COPY web/)
COPY web/package.json web/package-lock.json ./
RUN npm ci \
    && mkdir -p /opt/web-deps \
    && mv node_modules /opt/web-deps/node_modules

# Copy frontend sources and build production bundle to /web/dist
COPY web/ ./
RUN rm -rf node_modules dist \
    && mv /opt/web-deps/node_modules ./node_modules \
    && npm run build

# =============================================================================
# Stage 2: Rust Builder (Rust edition = "2024" requires Rust >= 1.88)
# rust:1-bookworm ships with latest stable Rust and gcc/libc6-dev for bundled SQLite.
# =============================================================================
FROM rust:1-bookworm AS builder

WORKDIR /build

# Cache Cargo dependencies first using stub lib/bin targets
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src \
    && echo 'pub fn _dummy() {}' > src/lib.rs \
    && echo 'fn main() {}' > src/main.rs \
    && cargo build --release \
    && rm -rf src \
        target/release/rustdeck* \
        target/release/deps/*rustdeck* \
        target/release/.fingerprint/rustdeck*

# Copy real Rust sources & built Web Console bundle (embedded via rust-embed)
COPY src ./src
COPY --from=frontend /web/dist ./web/dist

RUN cargo build --release \
    && strip /build/target/release/rustdeck

# =============================================================================
# Stage 3: Minimal Runtime
# =============================================================================
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /app /data

WORKDIR /app

COPY --from=builder /build/target/release/rustdeck /usr/local/bin/rustdeck

ENV RUSTDESK_API_ADDR=0.0.0.0:21114 \
    RUSTDESK_API_DB=/data/rustdesk.db

EXPOSE 21114
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:21114/healthz || exit 1

ENTRYPOINT ["/usr/local/bin/rustdeck"]
