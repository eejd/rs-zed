#!/usr/bin/env bash
# Runs a binary with an isolated HOME behind a refusing logging proxy and reports every destination it tried.
# Positive control: pass a settings file that re-enables upstream defaults; expect api.zed.dev.
# usage: run.sh <label> <zed-binary> <seconds> [settings-json-file]
set -u
label=$1; bin=$2; secs=$3; settings=${4:-}
here=$(cd "$(dirname "$0")" && pwd); base=${OUT:-/tmp/fork-net-capture}/$label; rm -rf "$base"; mkdir -p "$base/home/.config/zed" "$base/proj"
echo 'print("hello")' > "$base/proj/a.py"; echo '<html></html>' > "$base/proj/index.html"
[[ -n "$settings" ]] && cp "$settings" "$base/home/.config/zed/settings.json"
port=$((18000 + RANDOM % 1000))
python3 "$here/proxy.py" "$base/proxy.jsonl" $port & ppid=$!
sleep 1
HOME="$base/home" HTTP_PROXY=http://127.0.0.1:$port HTTPS_PROXY=http://127.0.0.1:$port ALL_PROXY=http://127.0.0.1:$port \
  http_proxy=http://127.0.0.1:$port https_proxy=http://127.0.0.1:$port NO_PROXY= no_proxy= \
  "$bin" "$base/proj" > "$base/zed.log" 2>&1 & zpid=$!
end=$((SECONDS + secs)); : > "$base/sockets.txt"
while (( SECONDS < end )); do
  lsof -nP -a -p $zpid -i 2>/dev/null | awk 'NR>1{print $8" "$9" "$10}' >> "$base/sockets.txt"
  sleep 2
done
kill $zpid 2>/dev/null; sleep 2; kill -9 $zpid 2>/dev/null; kill $ppid 2>/dev/null
echo "== $label proxy destinations"; [[ -f "$base/proxy.jsonl" ]] && python3 -c "
import json,collections
c=collections.Counter()
for l in open('$base/proxy.jsonl'):
    r=json.loads(l); c[(r.get('method'),r.get('target'))]+=1
for k,v in sorted(c.items(), key=lambda x:-x[1]): print(v,k)
" || echo "(none)"
echo "== $label non-loopback sockets seen"; sort -u "$base/sockets.txt" | rg -v '127.0.0.1|\[::1\]|^ *$|\*:' || echo "(none)"
