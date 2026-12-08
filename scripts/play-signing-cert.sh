#!/usr/bin/env bash
set -euo pipefail

readonly EXIT_NOT_PROVISIONED=78

parse_track_version_code() {
    python3 -c '
import json, sys

document = json.load(open(sys.argv[1]))
codes = []
for release in document.get("releases", []):
    for code in release.get("versionCodes", []) or []:
        try:
            codes.append(int(code))
        except (TypeError, ValueError):
            pass

if not codes:
    sys.stderr.write(
        "::error::this track is serving no versionCode, so Play has nothing "
        "processed to read a certificate from.\n"
    )
    raise SystemExit(1)
print(max(codes))
' "$1"
}

parse_certificate() {
    python3 -c '
import json, sys

document = json.load(open(sys.argv[1]))
groups = document.get("generatedApks", [])
hashes = []
for group in groups:
    value = group.get("certificateSha256Hash")
    if value:
        normalized = value.replace(":", "").strip().lower()
        if normalized not in hashes:
            hashes.append(normalized)

if not hashes:
    sys.stderr.write(
        "::error::Play answered 200 but named no certificate, so the response is "
        "not the shape this script expects. The API may have changed.\n"
    )
    raise SystemExit(1)
if len(hashes) > 1:
    sys.stderr.write(
        "::error::Play reports %d distinct signing certificates for this "
        "versionCode: %s. That is what a key migration looks like, and picking "
        "one would hide it. Check App integrity in Play Console before "
        "releasing.\n" % (len(hashes), ", ".join(hashes))
    )
    raise SystemExit(1)
print(hashes[0])
' "$1"
}

if [ "${1:-}" = "--self-test" ]; then
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    failures=0
    case_() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1 (wanted '$3', got '$2')"
            failures=$((failures + 1))
        fi
    }

    one='{"generatedApks":[{"certificateSha256Hash":"AA:BB:CC"}]}'
    printf '%s' "$one" > "$tmp/one.json"
    case_ "one certificate, normalized to lowercase unseparated" \
        "$(parse_certificate "$tmp/one.json" 2>/dev/null)" "aabbcc"

    dup='{"generatedApks":[{"certificateSha256Hash":"aabbcc"},{"certificateSha256Hash":"AA:BB:CC"}]}'
    printf '%s' "$dup" > "$tmp/dup.json"
    case_ "the same certificate twice is one certificate" \
        "$(parse_certificate "$tmp/dup.json" 2>/dev/null)" "aabbcc"

    two='{"generatedApks":[{"certificateSha256Hash":"aabbcc"},{"certificateSha256Hash":"ddeeff"}]}'
    printf '%s' "$two" > "$tmp/two.json"
    parse_certificate "$tmp/two.json" >/dev/null 2>&1 && rc=0 || rc=$?
    case_ "two different certificates is a finding, not a pick" "$rc" "1"

    printf '%s' '{"generatedApks":[]}' > "$tmp/none.json"
    parse_certificate "$tmp/none.json" >/dev/null 2>&1 && rc=0 || rc=$?
    case_ "no certificate is a finding, not an empty answer" "$rc" "1"

    printf '%s' '{"kind":"something#else"}' > "$tmp/other.json"
    parse_certificate "$tmp/other.json" >/dev/null 2>&1 && rc=0 || rc=$?
    case_ "a body that is not this API is a finding" "$rc" "1"

    printf '%s' '{"releases":[{"versionCodes":["290"]},{"versionCodes":["291","289"]}]}' \
        > "$tmp/track.json"
    case_ "the highest versionCode across every release on the track" \
        "$(parse_track_version_code "$tmp/track.json" 2>/dev/null)" "291"

    printf '%s' '{"releases":[{"versionCodes":["7"]}]}' > "$tmp/track1.json"
    case_ "one release, one code" \
        "$(parse_track_version_code "$tmp/track1.json" 2>/dev/null)" "7"

    printf '%s' '{"releases":[]}' > "$tmp/track0.json"
    parse_track_version_code "$tmp/track0.json" >/dev/null 2>&1 && rc=0 || rc=$?
    case_ "an empty track is a finding, not a versionCode" "$rc" "1"

    printf '%s' '{"releases":[{"status":"draft"}]}' > "$tmp/trackd.json"
    parse_track_version_code "$tmp/trackd.json" >/dev/null 2>&1 && rc=0 || rc=$?
    case_ "a release naming no versionCode is a finding" "$rc" "1"

    if [ "$failures" -gt 0 ]; then
        echo "play-signing-cert self-test failed"
        exit 1
    fi
    echo "play-signing-cert self-test clean"
    exit 0
fi

PACKAGE="${1:?usage: play-signing-cert.sh <package-name> (--track <track>|<version-code>)}"
if [ "${2:-}" = "--track" ]; then
    TRACK="${3:?--track needs a track name}"
    VERSION_CODE=""
else
    TRACK=""
    VERSION_CODE="${2:?missing version code, or pass --track <track>}"
fi

if [ -z "${PLAY_SERVICE_ACCOUNT_JSON:-}" ]; then
    echo "::warning::PLAY_SERVICE_ACCOUNT_JSON is empty, so the play pin cannot be checked against Play." >&2
    exit "$EXIT_NOT_PROVISIONED"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
printf '%s' "$PLAY_SERVICE_ACCOUNT_JSON" > "$work/sa.json"

field() {
    local source="$1" key="$2" hint="$3"
    python3 -c '
import json, sys
try:
    document = json.load(open(sys.argv[1]) if sys.argv[3] == "file" else sys.stdin)
except json.JSONDecodeError:
    sys.exit(2)
try:
    sys.stdout.write(str(document[sys.argv[2]]))
except (KeyError, TypeError):
    sys.exit(3)
' "$source" "$key" "$([ -f "$source" ] && echo file || echo stdin)" 2>/dev/null && return 0
    echo "::error::could not read '$key'. $hint" >&2
    exit 1
}

client_email="$(field "$work/sa.json" client_email "The service account JSON looks wrong: it should be the key file downloaded from Google Cloud, stored whole.")"
field "$work/sa.json" private_key "The service account JSON has no private key, so it is probably the wrong file." > "$work/key.pem"

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

now="$(date +%s)"
header='{"alg":"RS256","typ":"JWT"}'
claims="$(printf '{"iss":"%s","scope":"https://www.googleapis.com/auth/androidpublisher","aud":"https://oauth2.googleapis.com/token","iat":%s,"exp":%s}' \
    "$client_email" "$now" "$((now + 3600))")"

signing_input="$(printf '%s' "$header" | b64url).$(printf '%s' "$claims" | b64url)"
signature="$(printf '%s' "$signing_input" | openssl dgst -sha256 -sign "$work/key.pem" | b64url)"

token_response="$(curl -sS --fail-with-body -X POST https://oauth2.googleapis.com/token \
    --data-urlencode "grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer" \
    --data-urlencode "assertion=${signing_input}.${signature}")" || {
    echo "::error::could not exchange the service account key for a token. Check the key is current and the account is not disabled." >&2
    exit 1
}
access_token="$(printf '%s' "$token_response" | field - access_token "Google accepted the request but returned no token, which usually means the Play Developer API is not enabled for this project.")"

api="https://androidpublisher.googleapis.com/androidpublisher/v3/applications/${PACKAGE}"

if [ -n "$TRACK" ]; then
    edit_body="$work/edit.json"
    edit_status="$(curl -sS -H "Authorization: Bearer $access_token" \
        -X POST "$api/edits" -o "$edit_body" -w '%{http_code}')" || {
        echo "::error::could not reach the Play API to open an edit." >&2
        exit 1
    }
    case "$edit_status" in
    200 | 201) ;;
    *)
        echo "::warning::Play refused to open an edit for ${PACKAGE} (HTTP ${edit_status}), so the play pin was not checked." >&2
        echo "::warning::$(head -c 400 "$edit_body")" >&2
        exit "$EXIT_NOT_PROVISIONED"
        ;;
    esac
    edit_id="$(field "$edit_body" id "Play opened an edit but named no id.")"
    trap 'curl -sS -H "Authorization: Bearer $access_token" -X DELETE "$api/edits/$edit_id" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

    track_body="$work/track.json"
    track_status="$(curl -sS -H "Authorization: Bearer $access_token" \
        "$api/edits/${edit_id}/tracks/${TRACK}" -o "$track_body" -w '%{http_code}')" || {
        echo "::error::could not reach the Play API to read the ${TRACK} track." >&2
        exit 1
    }
    if [ "$track_status" != "200" ]; then
        echo "::warning::Play has no ${TRACK} track for ${PACKAGE} (HTTP ${track_status}), so there is no processed bundle to read a certificate from." >&2
        echo "::warning::$(head -c 400 "$track_body")" >&2
        exit "$EXIT_NOT_PROVISIONED"
    fi
    if ! VERSION_CODE="$(parse_track_version_code "$track_body")"; then
        echo "::warning::the ${TRACK} track is serving nothing, so the play pin was not checked. That is expected before the first release." >&2
        exit "$EXIT_NOT_PROVISIONED"
    fi
    echo "the ${TRACK} track is serving versionCode ${VERSION_CODE}" >&2
fi

body="$work/generated.json"
status="$(curl -sS -H "Authorization: Bearer $access_token" \
    "${api}/generatedApks/${VERSION_CODE}" -o "$body" -w '%{http_code}')" || {
    echo "::error::could not reach the Play API. Check network access from this runner." >&2
    exit 1
}

case "$status" in
200) ;;
403 | 404)
    echo "::warning::Play has nothing to report for ${PACKAGE} versionCode ${VERSION_CODE} (HTTP ${status})." >&2
    echo "::warning::$(head -c 400 "$body")" >&2
    echo "::warning::Play generates these asynchronously, so a bundle uploaded moments ago may not be ready. It also 404s when ${client_email} cannot see this app." >&2
    exit "$EXIT_NOT_PROVISIONED"
    ;;
*)
    echo "::error::Play answered HTTP ${status} asking for the app signing certificate." >&2
    echo "::error::$(head -c 400 "$body")" >&2
    exit 1
    ;;
esac

parse_certificate "$body"
