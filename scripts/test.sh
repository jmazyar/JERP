#!/usr/bin/env bash
# ─────────────────────────────────────────────────────────────────────────────
#  JERP · run the essential tests (docs/TESTING.md) on this computer.
#
#  Needs only Docker and python3: Rust, PostgreSQL and the browser run in
#  containers, so nothing is installed on the computer itself.
#
#    scripts/test.sh quick     lints + engine tests                 (~5 min)
#    scripts/test.sh server    company server: multi-user, outages, backups
#    scripts/test.sh browser   the web app in a real browser (Chromium)
#    scripts/test.sh scale     load test (50 people) and upgrade from the published release
#    scripts/test.sh full      all of the above, as CI does         (~30 min)
#    scripts/test.sh soak      long random testing (PROPTEST_CASES=2000)
#    scripts/test.sh bench     a large company under load: memory, latency,
#                              lock waits, startup time (not in "full")
#        sizes: BENCH_EMPLOYEES=10000 BENCH_INVOICES=100000
#               BENCH_STOCK_MOVES=1000000 BENCH_AUDIT=200000
#               BENCH_USERS=50 BENCH_SECONDS=60 BENCH_MEMORY_LIMIT=8g
#    scripts/test.sh screenshots  retake the guides' pictures (docs/screenshots/)
#
#  Run "quick" before every commit, "full" before a release.
#  JERP_TEST_PICTURES=<folder> keeps the browser test's pictures.
#  Leaves half of the computer free: the tests use half of Docker's processors
#  and at most half of its memory per container. To change that:
#    JERP_TEST_CPUS=2 JERP_TEST_MEMORY=4g scripts/test.sh quick
#
#  Uses port 18080 (JERP_TEST_PORT) and the Docker project "jerp-test".
# ─────────────────────────────────────────────────────────────────────────────
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
PORT=${JERP_TEST_PORT:-18080}
PROJECT=jerp-test
WORK=$(mktemp -d)
# On any exit (a failed start, Ctrl-C), stop the test server too.
trap '[ -f "$WORK/test.env" ] && stop; rm -rf "$WORK"' EXIT
FAILED=()

say() { printf '\n\033[1m── %s\033[0m\n' "$*"; }
step() { # step "name" command...: run, remember failures, go on
  local name=$1; shift
  say "$name"
  if "$@"; then echo "✓ $name"; else echo "✗ $name"; FAILED+=("$name"); fi
}

# ── Limits, so that the tests never take the whole computer ─────────────────
read -r ALL_CPUS ALL_MEMORY < <(docker info --format '{{.NCPU}} {{.MemTotal}}')
CPUS=${JERP_TEST_CPUS:-$(( ALL_CPUS > 1 ? ALL_CPUS / 2 : 1 ))}
MEMORY=${JERP_TEST_MEMORY:-$(( ALL_MEMORY / 2 / 1048576 ))m}
# Compilers at the same time: each needs a processor and up to 2 GB. This is
# the only limit that also holds while Docker builds an image.
JOBS=$(( CPUS > 1 ? CPUS - 1 : 1 ))
export JERP_BUILD_JOBS=$JOBS
echo "Limits: $CPUS processors, $MEMORY memory per container, $JOBS compilers at a time"
limited() { docker run --rm --cpus "$CPUS" --memory "$MEMORY" --memory-swap "$MEMORY" "$@"; }

# ── The build container (Rust, WebAssembly, desktop libraries) ──────────────
dev() {
  docker image inspect jerp-dev >/dev/null 2>&1 || docker build -q -t jerp-dev -f docker/dev.Dockerfile docker >/dev/null
  # Without incremental builds: they would add gigabytes to target/ every time.
  limited -e PROPTEST_CASES -e CARGO_BUILD_JOBS="$JOBS" -e RUST_TEST_THREADS="$JOBS" -e CARGO_INCREMENTAL=0 -v "$ROOT":/w -v jerp-cargo:/usr/local/cargo/registry jerp-dev \
    sh -c "$*; rc=\$?; chown -R $(id -u):$(id -g) /w/target /w/Cargo.lock 2>/dev/null; exit \$rc"
}

quick() {
  step "Documentation links" python3 -I "$ROOT/.github/scripts/wiki.py" --check
  step "Lints: engine, server, desktop app" dev "cargo clippy --workspace --exclude jerp-ui --all-targets -- -D warnings"
  step "Lints: user interface (WebAssembly)" dev "cargo clippy -p jerp-ui --target wasm32-unknown-unknown -- -D warnings"
  step "Engine unit tests" dev "cargo test -p jerp-core --lib"
  step "Business scenarios" dev "cargo test -p jerp-core --test scenarios"
  step "Robustness" dev "cargo test -p jerp-core --test robustness"
  step "Properties" dev "cargo test -p jerp-core --test properties"
  step "Server, desktop and interface unit tests" dev "cargo test -p jerp-server -p jerp -p jerp-ui"
  step "Speed with 100,000 invoices (release)" dev "cargo test --release -p jerp-core --lib -- --ignored"
}

soak() {
  export PROPTEST_CASES=${PROPTEST_CASES:-2000}
  step "Robustness, $PROPTEST_CASES cases each" dev "cargo test --release -p jerp-core --test robustness"
  step "Properties, $PROPTEST_CASES cases each" dev "cargo test --release -p jerp-core --test properties"
}

# ── A company server with demo data, in Docker ──────────────────────────────
stack() { docker compose -p "$PROJECT" --env-file "$WORK/test.env" "$@"; }
prepare() { # prepare [session minutes]: settings and backup folder
  printf 'POSTGRES_PASSWORD=jerp-test-db\nJERP_MODE=development\nJERP_START=demo\nJERP_PORT=%s\nJERP_SESSION_MINUTES=%s\n' "$PORT" "${1:-480}" > "$WORK/test.env"
  # The server (user 10001) writes its backups here.
  docker run --rm -v "$ROOT":/w jerp-dev sh -c "mkdir -p /w/backups && chown 10001 /w/backups" 2>/dev/null \
    || docker run --rm -v "$ROOT":/w debian:bookworm-slim sh -c "mkdir -p /w/backups && chown 10001 /w/backups"
  stack down -v >/dev/null 2>&1 || true
}
up() { # up [options]: start the database and the server, with the limits
  stack up -d "$@" --wait db app
  docker update --cpus "$CPUS" --memory "$MEMORY" --memory-swap "$MEMORY" $(stack ps -q db app) >/dev/null
}
start() { prepare "$@"; up --build; }
stop() { stack down -v >/dev/null 2>&1 || true; }

server() {
  start 0.5
  step "Multi-user server" env RESTART_CMD="docker compose -p $PROJECT --env-file $WORK/test.env restart app" \
    DB_STOP_CMD="docker compose -p $PROJECT --env-file $WORK/test.env stop db" \
    DB_START_CMD="docker compose -p $PROJECT --env-file $WORK/test.env start db" \
    PSQL_CMD="docker compose -p $PROJECT --env-file $WORK/test.env exec -T db psql -q -U jerp -d jerp" \
    SECOND_SERVER_CMD="timeout 60 docker compose -p $PROJECT --env-file $WORK/test.env run --rm --no-deps app" \
    IDLE_SECONDS=30 python3 server/tests/multi_user.py "http://localhost:$PORT"
  stop
}

browser() {
  start
  # JERP_TEST_PICTURES=<folder> keeps the pictures that the browser test takes.
  local pictures=${JERP_TEST_PICTURES:-$WORK/pictures}
  mkdir -p "$pictures"
  step "Real browser" limited --network "${PROJECT}_default" -v "$ROOT/server/tests:/tests:ro" -v "$pictures:/out" \
    mcr.microsoft.com/playwright/python:v1.49.1-noble \
    sh -c "{ pip install -q --break-system-packages playwright==1.49.1 >/tmp/pip.log 2>&1 || { cat /tmp/pip.log; exit 1; }; } && python3 /tests/browser.py http://app:8080; rc=\$?; cp /tmp/*.png /out/ 2>/dev/null; chown -R $(id -u):$(id -g) /out; exit \$rc"
  step "Compressed web files" sh -c "curl -sf -o /dev/null -D - -H 'accept-encoding: gzip' http://localhost:$PORT/ | grep -qi 'content-encoding: gzip'"
  stop
}

screenshots() {
  start
  # The browser runs as root in its container: hand the pictures back afterwards.
  step "Screenshots" limited --network "${PROJECT}_default" -v "$ROOT/server/tests:/tests:ro" \
    -v "$ROOT/docs/screenshots:/out" mcr.microsoft.com/playwright/python:v1.49.1-noble \
    sh -c "{ pip install -q --break-system-packages playwright==1.49.1 >/tmp/pip.log 2>&1 || { cat /tmp/pip.log; exit 1; }; } && python3 /tests/screenshots.py http://app:8080 /out; rc=\$?; chown -R $(id -u):$(id -g) /out; exit \$rc"
  stop
}

scale() {
  # The one published release ("latest"; there are no versions), from its source.
  local last=
  git fetch -q --force origin 'refs/tags/latest:refs/tags/latest' 2>/dev/null || true
  git rev-parse -q --verify refs/tags/latest >/dev/null && last=latest
  if [ -n "$last" ]; then
    prepare
    mkdir "$WORK/old" && git archive "$last" | tar -x -C "$WORK/old"
    # Releases from before this limit existed do not know it: add it.
    grep -q BUILD_JOBS "$WORK/old/docker/server.Dockerfile" \
      || sed -i.bak "s|^WORKDIR /src\$|&\nENV CARGO_BUILD_JOBS=$JOBS|" "$WORK/old/docker/server.Dockerfile"
    docker build -q --build-arg BUILD_JOBS="$JOBS" -t jerp-server:upgrade-from -f "$WORK/old/docker/server.Dockerfile" "$WORK/old" >/dev/null
    JERP_IMAGE=jerp-server:upgrade-from up --no-build
    step "Upgrade from the published release (before)" sh -c "cd server/tests && python3 upgrade.py before http://localhost:$PORT"
    stack rm -sf app >/dev/null
    up
    step "Upgrade from the published release (after)" sh -c "cd server/tests && python3 upgrade.py after http://localhost:$PORT"
    stop
    docker image rm jerp-server:upgrade-from >/dev/null 2>&1 || true
  else
    say "No release yet: skipping the upgrade test"
  fi
  start
  step "Load test (50 people, 20,000 more invoices)" sh -c "cd server/tests && python3 load.py http://localhost:$PORT --users 50 --seconds 30 --invoices 20000"
  stop
}

# A large company: 10,000 employees, 100,000 invoices, a million stock
# movements and a long audit history, used by 50 people. Prints what it
# measured; smaller sizes for a quick try, e.g. BENCH_STOCK_MOVES=10000.
bench() {
  prepare
  echo "JERP_MAX_REQUEST_MB=${BENCH_MAX_REQUEST_MB:-4096}" >> "$WORK/test.env"
  up --build
  local compose="docker compose -p $PROJECT --env-file $WORK/test.env"
  # A cap, so that running out of memory stops the server, not this computer.
  local mem=${BENCH_MEMORY_LIMIT:-8g}
  docker update --memory "$mem" --memory-swap "$mem" "$($compose ps -q app)" >/dev/null
  step "Benchmark" env \
    PSQL_CMD="$compose exec -T db psql -q -U jerp -d jerp" \
    STARTUP_CMD="$compose restart app" \
    MEMORY_CMD="docker stats --no-stream --format '{{.MemUsage}}' \$($compose ps -q app)" \
    sh -c "cd server/tests && python3 load.py http://localhost:$PORT --users ${BENCH_USERS:-50} --seconds ${BENCH_SECONDS:-60} \
      --employees ${BENCH_EMPLOYEES:-10000} --invoices ${BENCH_INVOICES:-100000} \
      --stock-moves ${BENCH_STOCK_MOVES:-1000000} --audit ${BENCH_AUDIT:-200000}"
  stop
}

case "${1:-quick}" in
  quick) quick ;;
  server) server ;;
  browser) browser ;;
  scale) scale ;;
  soak) soak ;;
  screenshots) screenshots ;;
  bench) bench ;;
  full) quick; server; browser; scale ;;
  *) sed -n '2,28p' "$0"; exit 2 ;;
esac

say "Summary"
if [ ${#FAILED[@]} -eq 0 ]; then
  echo "All tests passed."
else
  printf '✗ %s\n' "${FAILED[@]}"
  exit 1
fi
