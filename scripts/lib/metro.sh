# shellcheck shell=bash
# Sourced by the Expo compare scripts. start_metro APP OUT starts Metro for APP on a free port, logs to OUT/metro.log,
# waits up to 60s for /status, stops it on exit, and sets METRO_URL.
start_metro() {
  local app=$1 out=$2 port
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  METRO_URL=http://localhost:$port
  (cd "$app" && CI=1 EXPO_OFFLINE=1 EXPO_NO_TELEMETRY=1 exec node node_modules/expo/bin/cli start --port "$port") >"$out/metro.log" 2>&1 &
  metro=$!
  trap 'kill "$metro" 2>/dev/null || true' EXIT
  for _ in $(seq 60); do
    curl -fsS "$METRO_URL/status" >/dev/null 2>&1 && break
    sleep 1
  done
  curl -fsS "$METRO_URL/status" >/dev/null
}
