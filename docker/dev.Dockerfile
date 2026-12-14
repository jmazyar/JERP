# Build-and-test toolbox: everything needed to compile JERP, inside a
# container, so nothing has to be installed on the host.
#
#   docker build -t jerp-dev -f docker/dev.Dockerfile docker
#   docker run --rm -v "$PWD":/w -v jerp-cargo:/usr/local/cargo/registry jerp-dev cargo test -p jerp-core
FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
        libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add wasm32-unknown-unknown && rustup component add clippy rustfmt
WORKDIR /w
