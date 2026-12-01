# syntax=docker/dockerfile:1.7
# SaveSync server image: Rust server + web console, ~50 MB, runs as PUID/PGID.

# ---- web console (Svelte) -------------------------------------------------------------
FROM node:22-alpine AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
# The translations, shared with the desktop app.
COPY crates/savesync-core/locales /src/crates/savesync-core/locales
RUN npm run build

# ---- server + CLI agent (static musl binaries) -------------------------------------------
FROM rust:1-alpine AS build
RUN apk add --no-cache build-base
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p savesync-server -p savesync-agent \
 && mkdir -p /out \
 && cp target/release/savesync-server target/release/savesync /out/

# `docker build --target binaries --output type=local,dest=build/bin .` exports the binaries
# (the Steam Deck plugin ships the `savesync` agent from here).
FROM scratch AS binaries
COPY --from=build /out/ /

# ---- runtime ------------------------------------------------------------------------------
FROM alpine:3.22
LABEL org.opencontainers.image.title="SaveSync" \
      org.opencontainers.image.description="Self-hosted cloud saves with checkpoints for Steam, Switch emulators, recomps, RetroArch and every launcher" \
      org.opencontainers.image.source="https://github.com/savesync-app/savesync" \
      org.opencontainers.image.licenses="MIT"
RUN apk add --no-cache ca-certificates tzdata su-exec
COPY --from=build /out/savesync-server /usr/local/bin/savesync-server
COPY --from=build /out/savesync /usr/local/bin/savesync
COPY --from=web /src/web/dist /app/web
COPY docker/entrypoint.sh /entrypoint.sh
ENV SAVESYNC_DATA=/data \
    SAVESYNC_WEB=/app/web \
    SAVESYNC_PORT=7283
EXPOSE 7283
VOLUME /data
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s \
  CMD wget -qO- http://127.0.0.1:7283/api/info >/dev/null || exit 1
ENTRYPOINT ["/entrypoint.sh"]
CMD ["savesync-server"]
