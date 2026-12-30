# JERP company server: the web app plus its API, data in PostgreSQL.
# Built by docker-compose.yml (docker compose up --build).

# ── Build: the web app (WebAssembly) and the server ─────────────────────────
FROM rust:1-bookworm AS build
ARG TARGETARCH
RUN rustup target add wasm32-unknown-unknown \
 && arch=$([ "$TARGETARCH" = "arm64" ] && echo aarch64 || echo x86_64) \
 && curl -fsSL "https://github.com/trunk-rs/trunk/releases/latest/download/trunk-${arch}-unknown-linux-gnu.tar.gz" \
    | tar -xz -C /usr/local/bin trunk
WORKDIR /src
# Compilers at the same time (empty: one per processor), for small computers.
ARG BUILD_JOBS=
# release (what is shipped), or ci: the same code compiled quicker, for tests.
ARG CARGO_PROFILE=release
# The build date the app shows (the release workflow sets it; there are no
# version numbers). Empty: "development build".
ARG JERP_BUILD=
COPY . .
# The web app is told that a company server sent it (meta jerp-server): if the
# server cannot be reached it then says so instead of opening a local company.
# The target cache is shared with other builds (for example an older JERP
# built for the upgrade test), and cargo decides by file times what is fresh:
# make this source newer than anything cached, so JERP's own crates are always
# rebuilt from it (dependencies stay cached).
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    --mount=type=cache,target=/root/.cache/trunk \
    if [ -n "$BUILD_JOBS" ]; then export CARGO_BUILD_JOBS="$BUILD_JOBS"; fi \
 && find core ui server -name '*.rs' -exec touch {} + \
 && trunk build --release --cargo-profile "$CARGO_PROFILE" --public-url / \
 && sed -i 's|<head>|<head><meta name="jerp-server" content="1">|' dist/index.html \
 && grep -q jerp-server dist/index.html \
 && find dist -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.svg' -o -name '*.json' \) \
      -exec gzip -k -9 {} + \
 && cargo build --profile "$CARGO_PROFILE" -p jerp-server \
 && cp "target/$CARGO_PROFILE/jerp-server" /jerp-server

# ── Run: a small image with only the server and the web files ───────────────
# The server runs as user "jerp" with the fixed id 10001: the backup folder
# mounted at /app/backups must be writable for it (sudo chown 10001 backups;
# the backup service of docker-compose.yml does this by itself).
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /app jerp \
 && mkdir -p /app/backups && chown jerp:jerp /app/backups && chmod 0750 /app/backups
COPY --from=build /jerp-server /app/jerp-server
COPY --from=build /src/dist /app/web
ENV JERP_WEB_DIR=/app/web JERP_LISTEN=0.0.0.0:8080 JERP_BACKUP_DIR=/app/backups
USER jerp
EXPOSE 8080
CMD ["/app/jerp-server"]
