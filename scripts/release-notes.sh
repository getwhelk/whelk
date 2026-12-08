#!/usr/bin/env bash
set -euo pipefail

since=""
since_time=""
plain=""
by_line=""
while [ $# -gt 0 ]; do
  case "$1" in
    --since-time) since_time="${2:?--since-time needs a git date, e.g. \"30 hours ago\"}"; shift 2 ;;
    --plain)      plain=1; shift ;;
    --by-line)    by_line=1; shift ;;
    -*)           echo "release-notes.sh: unknown option $1" >&2; exit 2 ;;
    *)            since="$1"; shift ;;
  esac
done

if [ -n "$since_time" ] && [ -n "$since" ]; then
  echo "release-notes.sh: give a ref or --since-time, not both." >&2
  exit 2
fi

if [ -z "$since_time" ] && [ -z "$since" ]; then
  since="$(git describe --tags --abbrev=0 --match 'v*' 2>/dev/null || true)"
  if [ -n "$since" ] && [ "$(git rev-parse "${since}^{commit}")" = "$(git rev-parse 'HEAD^{commit}')" ]; then
    since="$(git describe --tags --abbrev=0 --match 'v*' HEAD~1 2>/dev/null || true)"
  fi
fi

window=""
if [ -n "$since_time" ]; then
  range="HEAD"
  window="$since_time"
  header="Changes since ${since_time}"
elif [ -n "$since" ]; then
  range="${since}..HEAD"
  header="Changes since ${since}"
else
  range="HEAD"
  header="Changes"
fi

if [ -n "$window" ]; then
  subjects="$(git log --no-merges --since="$window" --pretty=format:'%s' "$range" 2>/dev/null | awk 'NF && !seen[$0]++')"
  if [ -z "$subjects" ]; then
    subjects="$(git log --no-merges -n 10 --pretty=format:'%s' 2>/dev/null | awk 'NF && !seen[$0]++')"
  fi
else
  subjects="$(git log --no-merges --pretty=format:'%s' "$range" 2>/dev/null | awk 'NF && !seen[$0]++')"
fi

if [ -z "$subjects" ]; then
  if [ -n "$plain" ]; then
    echo "- No changes since ${since:-the beginning}."
  else
    echo "_No changes since ${since:-the beginning}._"
  fi
  exit 0
fi

if [ -n "$plain" ]; then
  printf '%s\n' "$subjects" | sed 's/^/- /'
  exit 0
fi

if [ -n "$by_line" ]; then
  tmp_paths="$(mktemp)"
  tmp_rows="$(mktemp)"
  trap 'rm -f "$tmp_paths" "$tmp_rows"' EXIT

  by_line_log="$(git log --no-merges --format='%H%x09%s' $range ${window:+--since="$window"} 2>/dev/null)"
  if [ -n "$window" ] && [ -z "$by_line_log" ]; then
    by_line_log="$(git log --no-merges -n 10 --format='%H%x09%s' 2>/dev/null)"
  fi

  printf '%s\n' "$by_line_log" \
    | while IFS="$(printf '\t')" read -r sha subject; do
        [ -z "$sha" ] && continue
        git show --name-only --format= "$sha" > "$tmp_paths"
        ranked="$(python3 "$(dirname "$0")/release-lines.py" --paths "$tmp_paths" 2>/dev/null || true)"
        [ -z "$ranked" ] && ranked="$(printf '99\tEverything else')"
        printf '%s\t%s\n' "$ranked" "$subject" >> "$tmp_rows"
      done

  if [ -s "$tmp_rows" ]; then
    printf '## %s\n' "$header"
    sort -s -n -k1,1 "$tmp_rows" | awk -F"$(printf '\t')" '
      { if ($2 != last) { printf "\n### %s\n", $2; last = $2 }
        k = $2 SUBSEP $3
        if (!(k in dupe)) { dupe[k] = 1; printf "- %s\n", $3 } }
    '
    exit 0
  fi
fi

printf '## %s\n' "$header"

printf '%s\n' "$subjects" | awk '
  {
    low = tolower($0)
    if (low ~ /^(fix|bug)([ :(]|$)/)                         b = "fix"
    else if (low ~ /^(feat|add|ship)([ :(]|$)/)              b = "feat"
    else if (low ~ /^(chore|docs|ci|refactor|test|bump)([ :(]|$)/)  b = "chore"
    else                                                     b = "other"
    buf[b] = buf[b] "- " $0 "\n"
  }
  END {
    order[1]="feat";  title["feat"]="Features"
    order[2]="fix";   title["fix"]="Fixes"
    order[3]="other"; title["other"]="Everything else"
    order[4]="chore"; title["chore"]="Chores / docs / CI"
    for (i = 1; i <= 4; i++) {
      k = order[i]
      if (buf[k] != "") printf "\n### %s\n%s", title[k], buf[k]
    }
  }
'
