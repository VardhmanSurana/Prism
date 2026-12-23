# ─────────────────────────────────────────────────────────────────────────────
# Prism Relay — reverse-tunnel image
#
# The relay is a deliberately dumb forwarder: it never decrypts a frame,
# never stores media, and keeps no state beyond the live WebSocket tunnels.
# It therefore needs no database and no persistent volume.
#
#   docker build -t prism-relay .
#   docker run -d --name prism-relay \
#     -e PRISM_RELAY_TOKEN="$(openssl rand -hex 32)" \
#     -p 8270:8270 prism-relay
#
# Terminate TLS in front of it (Caddy, nginx, a cloud load balancer). The
# home server dials out over wss://, so no inbound port is opened on the
# user's home network.
# ─────────────────────────────────────────────────────────────────────────────

FROM rust:1.80-slim-bookworm AS builder

WORKDIR /build

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    build-essential \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/

RUN cargo build --release --bin prism-relay


FROM debian:bookworm-slim AS runtime

LABEL org.opencontainers.image.title="Prism Relay" \
      org.opencontainers.image.description="End-to-end encrypted reverse tunnel for Prism self-hosted servers" \
      org.opencontainers.image.source="https://github.com/VardhmanSurana/Prism"

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /build/target/release/prism-relay /app/prism-relay

ENV PRISM_RELAY_PORT=8270 \
    RUST_LOG=prism_relay=info

EXPOSE 8270

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD curl -f http://localhost:${PRISM_RELAY_PORT}/health || exit 1

ENTRYPOINT ["/app/prism-relay"]
