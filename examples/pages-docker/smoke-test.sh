#!/bin/sh
# Smoke test for the pages-docker example.
#
# From the repository root, with Docker and curl installed:
#
#   sh examples/pages-docker/smoke-test.sh
#
# It builds the image from the example's Dockerfile, starts a container on a free
# loopback port and checks `/`, `/about` and `/live`. The container that it started
# is removed when the script ends, also when a check fails. The exit status is 0 only
# when every check passed.

set -eu

image=rustjx-pages-docker-smoke
# Every container that this script starts carries a label with a value that is unique
# to this run. The cleanup removes the containers with that label and nothing else, so
# it cannot touch an unrelated container, and it still finds the container when the
# script is interrupted before `docker run` has returned its ID.
run_id="$$-$(date +%s)"
container=""

for tool in docker curl; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "smoke test: $tool is required but was not found" >&2
    exit 2
  }
done

[ -f examples/pages-docker/Dockerfile ] || {
  echo "smoke test: run this script from the repository root" >&2
  exit 2
}

cleanup() {
  for id in $(docker ps -aq --filter "label=rustjx-smoke-run=$run_id" 2>/dev/null); do
    docker rm -f "$id" >/dev/null 2>&1 || true
  done
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Every failure goes through here, in the main shell, so that it ends the script.
# Do not call it inside `$(...)`, because that would only end the command substitution.
fail() {
  echo "FAIL: $*" >&2
  if [ -n "$container" ]; then
    echo "--- container logs" >&2
    docker logs "$container" >&2 2>&1 || true
  fi
  exit 1
}

fetch() {
  curl -fsS --max-time 10 "http://127.0.0.1:$port$1"
}

expect_contains() {
  body=$(fetch "$1") || fail "GET $1 did not return a successful response"
  case $body in
    *"$2"*) echo "ok   $1 contains '$2'" ;;
    *) fail "GET $1 does not contain '$2'" ;;
  esac
}

# Reads the timestamp of `/live` into `stamp`. A failed request or a page without a
# timestamp fails the test.
live_stamp() {
  body=$(fetch /live) || fail "GET /live did not return a successful response"
  stamp=$(printf '%s' "$body" | grep -oE '[0-9]+ ms since epoch' | head -n 1)
  [ -n "$stamp" ] || fail "GET /live has no timestamp"
}

# The same value for `RUSTJX_PUBLIC_URL` at build and run time keeps the embedded
# static HTML valid, so the image is built with the default of the Dockerfile.
docker build -f examples/pages-docker/Dockerfile -t "$image" .

started=$(docker run -d --label "rustjx-smoke-run=$run_id" -p 127.0.0.1::3000 "$image") || fail "could not start the container"
case $started in
  '' | *[!0-9a-f]*) fail "docker run did not return a container ID" ;;
esac
container=$started

port=$(docker port "$container" 3000/tcp | head -n 1 | sed 's/.*://')
[ -n "$port" ] || fail "could not find the published port of the container"

attempt=0
until curl -fsS --max-time 2 "http://127.0.0.1:$port/" >/dev/null 2>&1; do
  attempt=$((attempt + 1))
  [ "$attempt" -lt 60 ] || fail "the server did not answer on port $port within 60 seconds"
  [ "$(docker inspect -f '{{.State.Running}}' "$container" 2>/dev/null)" = "true" ] || fail "the container stopped"
  sleep 1
done

expect_contains / 'RustJX without Bun'
expect_contains /about '<h1>About</h1>'
expect_contains /live '<h1>Live SSR</h1>'

# `/live` is rendered on every request, so the timestamp changes.
live_stamp
first=$stamp
sleep 1
live_stamp
second=$stamp
[ "$first" != "$second" ] || fail "GET /live returned the same timestamp twice ($first)"
echo "ok   /live timestamp changes ($first, $second)"

echo "smoke test passed"
