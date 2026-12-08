#!/usr/bin/env bash
set -euo pipefail

R2_PUT_RETRIES="${R2_PUT_RETRIES:-4}"
R2_PUT_BACKOFF_SECONDS="${R2_PUT_BACKOFF_SECONDS:-2}"

r2_put_retry() {
    local attempt=1 output status delay
    while :; do
        if output="$("$@" 2>&1)"; then
            status=0
        else
            status=$?
        fi
        if [ "$status" -eq 0 ]; then
            [ -n "$output" ] && printf '%s\n' "$output"
            return 0
        fi
        if [ "$attempt" -lt "$R2_PUT_RETRIES" ] \
            && printf '%s' "$output" \
            | grep -Eq '([^0-9]|^)50[0-9]([^0-9]|$)|Bad Gateway|Service Unavailable|Gateway Time-?out|Internal Server Error'; then
            delay=$((R2_PUT_BACKOFF_SECONDS * attempt))
            echo "::notice::the R2 upload got a 5xx on attempt $attempt of $R2_PUT_RETRIES; retrying in ${delay}s." >&2
            [ "$delay" -gt 0 ] && sleep "$delay"
            attempt=$((attempt + 1))
            continue
        fi
        [ -n "$output" ] && printf '%s\n' "$output" >&2
        return "$status"
    done
}

r2_retry_self_test() {
    local dir calls failures=0 result
    dir="$(mktemp -d)"
    calls="$dir/calls"

    cat > "$dir/flaky" <<'EOF'
#!/bin/sh
echo call >> "$R2_SELFTEST_CALLS"
n=$(wc -l < "$R2_SELFTEST_CALLS" | tr -d ' ')
if [ "$n" -le "$R2_SELFTEST_FAIL_TIMES" ]; then
    echo "502 Bad Gateway" >&2
    exit 1
fi
echo ok
EOF
    cat > "$dir/forbidden" <<'EOF'
#!/bin/sh
echo call >> "$R2_SELFTEST_CALLS"
echo "403 Forbidden" >&2
exit 1
EOF
    chmod +x "$dir/flaky" "$dir/forbidden"

    check() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }

    : > "$calls"
    if R2_PUT_BACKOFF_SECONDS=0 R2_SELFTEST_CALLS="$calls" R2_SELFTEST_FAIL_TIMES=2 \
        r2_put_retry "$dir/flaky" >/dev/null 2>&1; then result=ok; else result=fail; fi
    check "a 5xx retries until the upload succeeds" "$result" "ok"
    check "two 5xx responses mean a third, winning attempt" \
        "$(wc -l < "$calls" | tr -d ' ')" "3"

    : > "$calls"
    if R2_PUT_BACKOFF_SECONDS=0 R2_PUT_RETRIES=3 R2_SELFTEST_CALLS="$calls" R2_SELFTEST_FAIL_TIMES=99 \
        r2_put_retry "$dir/flaky" >/dev/null 2>&1; then result=ok; else result=fail; fi
    check "a persistent 5xx fails after the retry budget" "$result" "fail"
    check "a persistent 5xx runs exactly the retry budget" \
        "$(wc -l < "$calls" | tr -d ' ')" "3"

    : > "$calls"
    if R2_PUT_BACKOFF_SECONDS=0 R2_SELFTEST_CALLS="$calls" \
        r2_put_retry "$dir/forbidden" >/dev/null 2>&1; then result=ok; else result=fail; fi
    check "a 4xx fails without a retry" "$result" "fail"
    check "a 4xx runs exactly once" "$(wc -l < "$calls" | tr -d ' ')" "1"

    rm -rf "$dir"
    if [ "$failures" -eq 0 ]; then
        echo "r2-retry self-test clean"
        return 0
    fi
    echo "r2-retry self-test failed"
    return 1
}

if [ "${BASH_SOURCE[0]}" = "${0}" ] && [ "${1:-}" = "--self-test" ]; then
    r2_retry_self_test
    exit $?
fi
