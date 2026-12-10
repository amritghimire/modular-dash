#!/bin/sh
set -eu
[ $# -eq 2 ] || { echo "usage: verify-pruning <archive-id> <downloaded.zip>" >&2; exit 2; }
id=$1 zip=$2
[ -f "$zip" ] || { echo "No file at $zip" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

hash() { if command -v shasum >/dev/null; then shasum -a 256 | cut -d' ' -f1; else sha256sum | cut -d' ' -f1; fi; }
field() {
    if command -v plutil >/dev/null; then plutil -extract "$1" raw -o - "$work/manifest.json"
    else python3 -Ic 'import json,sys;v=json.load(open(sys.argv[1]))
for k in sys.argv[2].split("."):v=v[int(k)] if isinstance(v,list) else v[k]
print(v)' "$work/manifest.json" "$1"; fi
}

unzip -p "$zip" manifest.json > "$work/manifest.json" || { echo "Not a pruning archive: manifest.json missing." >&2; exit 1; }
[ "$(field format)" = nepalglance-pruning ] || { echo "Not a pruning archive." >&2; exit 1; }
[ "$(field id)" = "$id" ] || { echo "This file belongs to archive $(field id), not $id." >&2; exit 1; }
members=$(unzip -Z1 "$zip" | wc -l | tr -d ' ')
i=0
while table=$(field "members.$i.table" 2>/dev/null) && [ -n "$table" ]; do
    unzip -p "$zip" "$table.copy.gz" | gunzip > "$work/member" || { echo "$table: cannot read." >&2; exit 1; }
    [ "$(wc -c < "$work/member" | tr -d ' ')" = "$(field "members.$i.bytes")" ] || { echo "$table: size differs." >&2; exit 1; }
    [ "$(hash < "$work/member")" = "$(field "members.$i.sha256")" ] || { echo "$table: checksum failed." >&2; exit 1; }
    echo "ok  $table  $(field "members.$i.count") rows"
    i=$((i + 1))
done
[ "$i" -gt 0 ] && [ "$members" -eq $((i + 1)) ] || { echo "Unexpected archive members." >&2; exit 1; }

echo
echo "Archive is intact. Paste this code in Settings:"
{ printf 'nepalglance-pruning-verify:%s\n' "$id"; cat "$zip"; } | hash
