#!/usr/bin/env bash
set -euo pipefail

track_failure_reason() {
    local status="$1" track="$2" version_code="${3:-<version-code>}" mode="${4:-upload}"
    case "$status" in
        401) echo "Play refused the service account. Its key may have been rotated or revoked." ;;
        403) echo "the service account may not release to the '$track' track. Grant it release permission in the Play Console." ;;
        404) echo "there is no '$track' track on this app. Create it in the Play Console, or publish to one that exists." ;;
        5??)
            if [ "$mode" = "assign" ]; then
                echo "Play answered $status, which is its own server error rather than anything about this build or this bundle. Nothing changed. Dispatch this again: assigning a track is idempotent, and versionCode $version_code is untouched."
            else
                echo "Play answered $status, which is its own server error rather than anything about this build. Nothing was published, and versionCode $version_code is not in Play: every change here happens inside an edit, and this exits before the commit, so the edit is abandoned and the uploaded bundle goes with it. Re-run this release. The versionCode is free, because Play never took it."
            fi
            ;;
        *)   echo "Play answered $status." ;;
    esac
}

valid_version_code() {
    [[ "$1" =~ ^[1-9][0-9]*$ ]]
}

valid_rollout_fraction() {
    [[ "$1" =~ ^0?\.[0-9]*[1-9][0-9]*$ ]] || [[ "$1" == "1" ]] || [[ "$1" == "1.0" ]]
}

max_served_version_code() {
    python3 -c '
import json, sys
try:
    tracks = json.load(open(sys.argv[1])).get("tracks", [])
    codes = [
        int(code)
        for entry in tracks
        if entry.get("track") == sys.argv[2]
        for release in entry.get("releases") or []
        for code in release.get("versionCodes") or []
    ]
except Exception:
    print(0)
    sys.exit(0)
print(max(codes, default=0))
' "$1" "$2"
}

has_bundle_version_code() {
    python3 -c '
import json, sys
try:
    bundles = json.load(open(sys.argv[1])).get("bundles", [])
except Exception:
    sys.exit(1)
sys.exit(0 if any(int(b.get("versionCode", -1)) == int(sys.argv[2]) for b in bundles) else 1)
' "$1" "$2"
}

if [ "${1:-}" = "--self-test" ]; then
    fail=0
    cases=0
    passed() {
        cases=$((cases + 1))
        echo "  ok   $*"
    }
    accepts() {
        if valid_version_code "$1"; then
            passed "${2:-$1} is taken as a versionCode"
        else
            echo "  FAIL ${2:-$1} should be a valid versionCode and was refused"
            fail=1
        fi
    }
    refuses() {
        if valid_version_code "$1"; then
            echo "  FAIL ${2:-$1} should be refused and was taken"
            fail=1
        else
            passed "${2:-$1} is refused"
        fi
    }
    accepts 634 "the stranded 2026.8 beta bundle"
    accepts 1 "the first build"
    refuses "" "an empty argument"
    refuses abc "a word"
    refuses 0 "zero, which Play never issues"
    refuses 0634 "a misread with a leading zero"
    refuses -1 "a negative number"
    refuses "63 4" "two numbers with a space"
    refuses "634;rm -rf /" "a number with a command after it"
    takes() {
        if valid_rollout_fraction "$1"; then
            passed "${2:-$1} is taken as a fraction"
        else
            echo "  FAIL ${2:-$1} should be a valid fraction and was refused"
            fail=1
        fi
    }
    rejects() {
        if valid_rollout_fraction "$1"; then
            echo "  FAIL ${2:-$1} should be refused and was taken"
            fail=1
        else
            passed "${2:-$1} is rejected"
        fi
    }
    takes 0.1 "a tenth, the production default"
    takes .5 "a half, written without the zero"
    takes 1 "everyone"
    takes 1.0 "everyone, written as a decimal"
    rejects "10%" "a percentage"
    rejects "0,1" "a decimal comma"
    rejects "ten percent" "words"
    rejects 0 "nobody, which is a release nobody gets"
    rejects "0.0" "nobody, written as a decimal"
    rejects 2 "more than everyone"
    rejects "" "an empty fraction, which is the caller's default and never this"
    check() {
        local status="$1" must_say="$2"
        local said
        said="$(track_failure_reason "$status" "beta")"
        if [[ "$said" != *"$must_say"* ]]; then
            echo "  FAIL $status: expected to mention '$must_say', said: $said"
            fail=1
        else
            passed "$status names its own repair"
        fi
    }
    check 401 "rotated or revoked"
    check 403 "release permission"
    check 404 "no 'beta' track"
    check 500 "its own server error"
    check 503 "Nothing was published"
    check 500 "Re-run this release"
    check 503 "The versionCode is free"
    served_fixture="$(mktemp)"
    cat > "$served_fixture" <<'JSON'
{"tracks": [
  {"track": "internal", "releases": [
    {"versionCodes": ["729"], "status": "completed"},
    {"versionCodes": ["730"], "status": "completed"}
  ]},
  {"track": "alpha", "releases": [{"versionCodes": ["500"], "status": "completed"}]},
  {"track": "production", "releases": [{"status": "completed"}]}
]}
JSON
    serves() {
        local track="$1" want="$2" why="$3" got
        got="$(max_served_version_code "$served_fixture" "$track")"
        if [ "$got" = "$want" ]; then
            passed "$why"
        else
            echo "  FAIL $track: expected served $want, got $got"
            fail=1
        fi
    }
    serves internal 730 "the highest code on the track wins, not the first"
    serves alpha 500 "another track's codes do not leak in"
    serves beta 0 "a track with no release serves zero"
    serves production 0 "a release with no versionCodes serves zero"
    printf 'not json' > "$served_fixture"
    serves internal 0 "an unreadable answer serves zero, so the guard stands down"
    printf '{"tracks": [{"track": "internal", "releases": {"versionCodes": ["730"]}}]}' > "$served_fixture"
    serves internal 0 "releases as an object rather than a list serves zero"
    printf '{"tracks": [{"track": "internal", "releases": [{"versionCodes": [null]}]}]}' > "$served_fixture"
    serves internal 0 "a null versionCode serves zero rather than raising"
    rm -f "$served_fixture"

    bundles_fixture="$(mktemp)"
    holds() {
        local code="$1" want="$2" why="$3" got
        if has_bundle_version_code "$bundles_fixture" "$code"; then got=yes; else got=no; fi
        if [ "$got" = "$want" ]; then
            passed "$why"
        else
            echo "  FAIL versionCode $code: expected held $want, got $got"
            fail=1
        fi
    }
    printf '{"bundles": [{"versionCode": 1622}, {"versionCode": 1621}]}' > "$bundles_fixture"
    holds 1622 yes "a versionCode Play already holds is found, so a re-run skips"
    holds 1700 no "a new versionCode is not held, so the upload runs"
    printf '{}' > "$bundles_fixture"
    holds 1622 no "no bundles list means not held"
    printf 'not json' > "$bundles_fixture"
    holds 1622 no "an unreadable answer is not held, so the guard stands down"
    rm -f "$bundles_fixture"

    for wrong in "already uploaded" "retry that alone" "Do not rebuild" "--assign"; do
        if [[ "$(track_failure_reason 500 beta 634)" == *"$wrong"* ]]; then
            echo "  FAIL 500 still says $wrong"
            fail=1
        else
            passed "500 no longer says $wrong"
        fi
    done
    assign_says() {
        local must_say="$1" said
        said="$(track_failure_reason 500 beta 634 assign)"
        if [[ "$said" != *"$must_say"* ]]; then
            echo "  FAIL assign mode: expected '$must_say', said: $said"
            fail=1
        else
            passed "assign mode says $must_say"
        fi
    }
    assign_refuses() {
        local wrong="$1" said
        said="$(track_failure_reason 500 beta 634 assign)"
        if [[ "$said" == *"$wrong"* ]]; then
            echo "  FAIL assign mode still says $wrong"
            fail=1
        else
            passed "assign mode does not say $wrong"
        fi
    }
    assign_says "Nothing changed"
    assign_says "Dispatch this again"
    assign_says "634 is untouched"
    assign_refuses "Re-run this release"
    assign_refuses "Nothing was published"
    assign_refuses "is not in Play"
    assign_refuses "The versionCode is free"

    for mode in upload assign; do
        if [[ "$(track_failure_reason 500 beta 634 "$mode")" == *"**"* ]]; then
            echo "  FAIL $mode mode carries markdown into an annotation"
            fail=1
        else
            passed "$mode mode has no markdown"
        fi
    done

    if [[ "$(track_failure_reason 500 beta 634)" != *"634"* ]]; then
        echo "  FAIL 500 does not carry the versionCode it was given"
        fail=1
    else
        passed "500 carries the versionCode"
    fi
    check 418 "Play answered 418"
    refused="$(mktemp -d)"
    cat > "$refused/curl" <<'FAKE'
#!/usr/bin/env bash
out=""
previous=""
for argument in "$@"; do
    [ "$previous" = "-o" ] && out="$argument"
    previous="$argument"
done
case "$*" in
    *oauth2.googleapis.com/token*) printf '{"access_token": "fake"}' ;;
    *"/edits -o "*)
        printf '{"error": {"code": 403, "message": "The caller does not have permission", "status": "PERMISSION_DENIED"}}' > "$out"
        printf 403
        ;;
    *) echo "fake curl: no answer for $*" >&2; exit 7 ;;
esac
FAKE
    chmod +x "$refused/curl"
    openssl genrsa -out "$refused/key.pem" 2048 2>/dev/null
    account="$(python3 -c 'import json, sys; print(json.dumps({"client_email": "ci@example.iam.gserviceaccount.com", "private_key": open(sys.argv[1]).read()}))' "$refused/key.pem")"
    : > "$refused/app.aab"
    refusal_status=0
    refusal_log="$(PATH="$refused:$PATH" PLAY_SERVICE_ACCOUNT_JSON="$account" bash "$0" \
        --built-version-code 1323 "$refused/app.aab" app.whelk.Whelk internal 2>&1)" || refusal_status=$?
    if [ "$refusal_status" -eq 0 ]; then
        echo "  FAIL a 403 on the edit exited 0, so a green release would hide it: $refusal_log"
        fail=1
    elif [[ "$refusal_log" != *"::error::Play refused to open an edit for app.whelk.Whelk (HTTP 403)"* ]] \
        || [[ "$refusal_log" != *"The caller does not have permission"* ]] \
        || [[ "$refusal_log" == *"::warning::"* ]]; then
        echo "  FAIL a 403 on the edit exited $refusal_status without the refusal as an error: $refusal_log"
        fail=1
    else
        passed "a 403 on the edit exits $refusal_status with Play's refusal as an error"
    fi
    rm -rf "$refused"
    if [ "$fail" -ne 0 ]; then
        echo "play-upload: self-test failed"
        exit 1
    fi
    echo "play-upload self-test clean ($cases cases)"
    exit 0
fi

BUILT_VERSION_CODE=""
if [ "${1:-}" = "--built-version-code" ]; then
    BUILT_VERSION_CODE="${2:?usage: play-upload.sh --built-version-code <n> <aab-path> <package-name> <track> [notes]}"
    if ! valid_version_code "$BUILT_VERSION_CODE"; then
        echo "::error::'$BUILT_VERSION_CODE' is not a versionCode. Pass the commit count the build stamped, as digits." >&2
        exit 1
    fi
    shift 2
fi

ASSIGN_VERSION_CODE=""
if [ "${1:-}" = "--assign" ]; then
    ASSIGN_VERSION_CODE="${2:?usage: play-upload.sh --assign <version-code> <package-name> <track> [notes]}"
    if ! valid_version_code "$ASSIGN_VERSION_CODE"; then
        echo "::error::'$ASSIGN_VERSION_CODE' is not a versionCode. Pass the number Play reported, as digits: the upload step logs it as 'uploaded versionCode N'." >&2
        exit 1
    fi
    AAB=""
    PACKAGE="${3:?missing package name}"
    TRACK="${4:?missing track (internal, alpha, beta, production)}"
    NOTES="${5:-}"
else
    AAB="${1:?usage: play-upload.sh <aab-path> <package-name> <track> [notes]}"
    PACKAGE="${2:?missing package name}"
    TRACK="${3:?missing track (internal, alpha, beta, production)}"
    NOTES="${4:-}"
fi
if [ -z "${ROLLOUT_FRACTION+set}" ]; then
    case "$TRACK" in
        production) ROLLOUT_FRACTION="0.1" ;;
        *) ROLLOUT_FRACTION="" ;;
    esac
elif [ -n "$ROLLOUT_FRACTION" ] && ! valid_rollout_fraction "$ROLLOUT_FRACTION"; then
    echo "::error::'$ROLLOUT_FRACTION' is not a rollout fraction. Give a fraction of one, such as 0.1 for a tenth, or 1 for everyone. Leave it unset for this track's default." >&2
    exit 1
fi
if [ -z "$ASSIGN_VERSION_CODE" ] && [ ! -f "$AAB" ]; then
    echo "::error::no bundle at $AAB. Build it with :app:bundlePlayRelease first." >&2
    exit 1
fi

if [ -z "${PLAY_SERVICE_ACCOUNT_JSON:-}" ]; then
    echo "::error::PLAY_SERVICE_ACCOUNT_JSON is empty. Create a service account with 'Release to testing tracks' on $PACKAGE and store its JSON key as a repository secret." >&2
    exit 1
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

api="https://androidpublisher.googleapis.com/androidpublisher/v3/applications/$PACKAGE"
auth=(-H "Authorization: Bearer $access_token")

edit_body="$work/edit.json"
edit_status="$(curl -sS "${auth[@]}" -X POST "$api/edits" -o "$edit_body" -w '%{http_code}')" || {
    echo "::error::could not reach the Play API to open an edit. Check network access from this runner." >&2
    exit 1
}

case "$edit_status" in
200 | 201) ;;
403 | 404)
    echo "::error::Play refused to open an edit for $PACKAGE (HTTP $edit_status), so nothing was uploaded. Google's reply follows, and it names which of the causes below applies." >&2
    reason="$(python3 -c '
import json, sys
try:
    error = json.load(open(sys.argv[1]))["error"]
except Exception:
    sys.exit(1)
print(error.get("message", ""))
for detail in error.get("details", []):
    reason = detail.get("reason") or detail.get("@type", "")
    if reason:
        print(f"  detail: {reason}")
' "$edit_body" 2>/dev/null)" || reason=""
    if [ -n "$reason" ]; then
        printf '::error::%s\n' "$reason" >&2
    else
        echo "::error::$(head -c 600 "$edit_body")" >&2
    fi
    if printf '%s' "$reason" | grep -q "SERVICE_DISABLED\|has not been used in project"; then
        echo "::error::Nothing in Play Console will fix this. The service account and the app are not the problem: the Google Play Android Developer API is switched off on the Google CLOUD project that issued this key. Open the console URL in Google's message above, enable that API on the project number it names, wait a minute for it to take, and re-run. Granting Play permissions and uploading a bundle by hand cannot change this outcome." >&2
    else
        echo "::error::Two causes remain, in the order worth checking. 1: no app exists at this id. Play binds a package name from the FIRST bundle, and that upload must be done by hand in Play Console once; until then the API can see nothing at $PACKAGE, whatever permissions are granted. 2: the app exists and $client_email has no access to it, which is granted per app under Users and permissions, not only at account level." >&2
    fi
    exit 1
    ;;
*)
    echo "::error::Play refused to open an edit for $PACKAGE (HTTP $edit_status). The response follows." >&2
    cat "$edit_body" >&2
    exit 1
    ;;
esac

edit_id="$(field "$edit_body" id "Play opened an edit and reported no id, so there is nothing to upload into.")"

# Play rejects a versionCode it has ever held, even one no track still serves
# (an earlier run uploaded the bundle but did not commit it). A nightly re-run
# at the same commit then fails at the upload for a state that is already fine.
# If Play already holds this versionCode, skip rather than fail. A transient
# error on this read leaves bundles_status not 200, so the normal flow runs and
# a real failure still fails hard.
if [ -n "$BUILT_VERSION_CODE" ] && [ -z "$ASSIGN_VERSION_CODE" ]; then
    bundles_body="$work/bundles.json"
    bundles_status="$(curl -sS "${auth[@]}" -o "$bundles_body" -w '%{http_code}' \
        "$api/edits/$edit_id/bundles" 2>/dev/null || echo 000)"
    if [ "$bundles_status" = "200" ] && has_bundle_version_code "$bundles_body" "$BUILT_VERSION_CODE"; then
        echo "Play already holds versionCode $BUILT_VERSION_CODE for $PACKAGE, so this build is uploaded. A re-run at the same commit is not a failure. Skipping the upload."
        exit 78
    fi
fi

tracks_body="$work/tracks.json"
tracks_status="$(curl -sS "${auth[@]}" -o "$tracks_body" -w '%{http_code}' \
    "$api/edits/$edit_id/tracks" 2>/dev/null || echo 000)"
if [ "$tracks_status" = "200" ]; then
    available="$(python3 -c '
import json, sys
try:
    tracks = json.load(open(sys.argv[1])).get("tracks", [])
except Exception:
    sys.exit(0)
print(" ".join(sorted(t.get("track", "") for t in tracks if t.get("track"))))
' "$tracks_body" 2>/dev/null)"
    if [ -n "$available" ] && ! printf '%s\n' $available | grep -qxF "$TRACK"; then
        echo "::warning::no release is on a '$TRACK' track yet. Tracks carrying releases: $available. Play decides, so this continues." >&2
        if [ "$TRACK" = "beta" ]; then
            echo "::warning::'beta' is Open testing, which Play offers only once an app has production access. If this fails, publish to 'alpha' (closed testing) until then." >&2
        fi
    fi
    if [ -n "$BUILT_VERSION_CODE" ] && [ -z "$ASSIGN_VERSION_CODE" ]; then
        served="$(max_served_version_code "$tracks_body" "$TRACK")"
        if [ "$served" -eq "$BUILT_VERSION_CODE" ]; then
            echo "the $TRACK track already serves versionCode $served, which is this exact build, so the commit is already published there. Nothing to upload, and nothing was lost."
            exit 0
        fi
    fi
fi

if [ -n "$ASSIGN_VERSION_CODE" ]; then
    version_code="$ASSIGN_VERSION_CODE"
    echo "assigning versionCode $version_code, which Play should already hold"
else
    upload_response="$(curl -sS --fail-with-body "${auth[@]}" \
        -H "Content-Type: application/octet-stream" \
        --data-binary "@$AAB" \
        -X POST "https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications/$PACKAGE/edits/$edit_id/bundles?uploadType=media")" || {
        echo "::error::the bundle was refused. If this is the app's first ever upload, Google requires it to be done by hand in Play Console once; the API cannot do it." >&2
        exit 1
    }
    version_code="$(printf '%s' "$upload_response" | field - versionCode "The bundle uploaded but Play reported no versionCode, so there is nothing to put on a track.")"
    echo "uploaded versionCode $version_code"
fi

track_body="$(python3 -c '
import json, sys
version_code, notes, fraction = int(sys.argv[1]), sys.argv[2], sys.argv[3]
if fraction:
    release = {
        "versionCodes": [version_code],
        "status": "inProgress",
        "userFraction": float(fraction),
    }
else:
    release = {"versionCodes": [version_code], "status": "completed"}
if notes:
    release["releaseNotes"] = [{"language": "en-US", "text": notes[:500]}]
print(json.dumps({"releases": [release]}))
' "$version_code" "$NOTES" "$ROLLOUT_FRACTION")"

track_answer="$(mktemp)"
track_status="$(curl -sS "${auth[@]}" \
    -H "Content-Type: application/json" \
    --data "$track_body" \
    -o "$track_answer" -w '%{http_code}' \
    -X PATCH "$api/edits/$edit_id/tracks/$TRACK")"
if [ "$track_status" -lt 200 ] || [ "$track_status" -ge 300 ]; then
    why="$(track_failure_reason "$track_status" "$TRACK" "$version_code" \
        "$([ -n "$ASSIGN_VERSION_CODE" ] && echo assign || echo upload)")"
    echo "::error::could not assign versionCode $version_code to the '$TRACK' track: $why" >&2
    echo "Play said:" >&2
    cat "$track_answer" >&2
    rm -f "$track_answer"
    exit 1
fi
rm -f "$track_answer"

if [ -n "$ASSIGN_VERSION_CODE" ]; then
    commit_hint="Check that versionCode $version_code is a bundle this app holds, and that it is not already live on a track that outranks '$TRACK'."
else
    commit_hint="A versionCode that Play has already seen is the usual cause."
fi
curl -sS --fail-with-body "${auth[@]}" -X POST "$api/edits/$edit_id:commit" > /dev/null || {
    echo "::error::the edit could not be committed, so nothing was published. $commit_hint" >&2
    exit 1
}

if [ -n "$ROLLOUT_FRACTION" ]; then
    echo "published versionCode $version_code to the $TRACK track at $ROLLOUT_FRACTION of users"
    echo "raise it, or halt it, in Play Console: this release is not on everyone yet"
else
    echo "published versionCode $version_code to the $TRACK track"
fi
