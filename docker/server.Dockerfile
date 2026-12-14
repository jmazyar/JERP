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
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    trunk build --release --public-url / \
 && find dist -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.svg' -o -name '*.json' \) \
      -exec gzip -k -9 {} + \
 && cargo build --release -p jerp-server \
 && cp target/release/jerp-server /jerp-server

# ── Run: a small image with only the server and the web files ───────────────
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --home /app jerp
COPY --from=build /jerp-server /app/jerp-server
COPY --from=build /src/dist /app/web
ENV JERP_WEB_DIR=/app/web JERP_LISTEN=0.0.0.0:8080
USER jerp
EXPOSE 8080
CMD ["/app/jerp-server"]
