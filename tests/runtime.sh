#!/bin/bash
# Run only in the disposable test container created by deployment.mjs.
set -euo pipefail
test "$(id -u)" != 0
test "$DATA_DIR" = /data
test "$KEY_DIR" = /keys
test ! -e /data/notifications.enc
test ! -e /keys/master.key
work=$(mktemp -d)
grep -Eq '^CapEff:[[:space:]]+0+$' /proc/self/status
grep -Eq '^CapBnd:[[:space:]]+0+$' /proc/self/status
grep -Eq '^NoNewPrivs:[[:space:]]+1$' /proc/self/status

check_response() {
    local route=$1 cache=$2
    exec 3<>/dev/tcp/127.0.0.1/5000
    printf 'GET %s HTTP/1.1\r\nHost: 127.0.0.1:5000\r\nConnection: close\r\n\r\n' "$route" >&3
    tr -d '\r' <&3 | sed '/^$/,$d' > "$work/headers"
    exec 3>&-
    grep -Eq '^HTTP/[^ ]+ 200 ' "$work/headers"
    grep -ixq 'X-Content-Type-Options: nosniff' "$work/headers"
    grep -ixq 'X-Frame-Options: DENY' "$work/headers"
    grep -ixq "Cache-Control: $cache" "$work/headers"
    echo "$route headers passed"
}

check_assets() {
    local route etag module
    exec 3<>/dev/tcp/127.0.0.1/5000
    printf 'GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n' >&3
    route=$(grep -oE '/assets/[[:xdigit:]]+/app.js' <&3)
    exec 3>&-
    exec 3<>/dev/tcp/127.0.0.1/5000
    printf 'GET %s HTTP/1.1\r\nHost: localhost\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n' "$route" >&3
    cat <&3 > "$work/asset"
    exec 3>&-
    sed '/^\r$/,$d' "$work/asset" | tr -d '\r' > "$work/asset.headers"
    grep -ixq 'Cache-Control: public, max-age=31536000, immutable' "$work/asset.headers"
    grep -ixq 'Content-Encoding: gzip' "$work/asset.headers"
    grep -ixq 'Vary: Accept-Encoding' "$work/asset.headers"
    sed '1,/^\r$/d' "$work/asset" | gzip -t
    for module in state api view alerts dialogs gallery filters jobs listings markets navigation settings ai; do
        check_response "${route%/*}/ui/$module.js" 'public, max-age=31536000, immutable'
        grep -iq '^Content-Type: text/javascript' "$work/headers"
    done
    etag=$(awk 'tolower($1)=="etag:" {print $2}' "$work/asset.headers")
    exec 3<>/dev/tcp/127.0.0.1/5000
    printf 'GET %s HTTP/1.1\r\nHost: localhost\r\nIf-None-Match: %s\r\nConnection: close\r\n\r\n' "$route" "$etag" >&3
    grep -Eq '^HTTP/[^ ]+ 304 ' <&3
    exec 3>&-
    echo 'Versioned gzip and conditional revalidation passed'
}

check_startup() {
    motors &
    local pid=$!
    for attempt in {1..100}; do
        kill -0 "$pid"
        if (echo > /dev/tcp/127.0.0.1/5000) 2>/dev/null; then break; fi
        sleep 0.1
    done
    check_response / no-store
    check_response /api/settings no-store
    check_response /api/dashboard no-store
    check_response /app.js no-cache
    check_response /app.css no-cache
    check_response /ui/state.js no-cache
    check_assets
    test "$(stat -c '%a:%s' "$KEY_DIR/master.key")" = 600:32
    kill "$pid"
    wait "$pid" || test "$?" = 143
}

check_startup
mkdir "$work/data" "$work/keys" "$work/empty"
cp -a /data/. "$work/data/"
cp -a /keys/. "$work/keys/"
export DATA_DIR="$work/data" KEY_DIR="$work/empty"
status=0
timeout 5 motors > "$work/status" 2>&1 || status=$?
test "$status" = 1
grep -q 'Restore the Motorwatch key volume' "$work/status"
test ! -e "$KEY_DIR/master.key"
export KEY_DIR="$work/keys"
check_startup
cmp /keys/master.key "$KEY_DIR/master.key"
cmp /data/notifications.enc "$DATA_DIR/notifications.enc"
echo "$1 recovery passed"
