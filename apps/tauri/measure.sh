#!/bin/bash
# In container: cold-ish start time and RSS (app + WebKit helper processes) under Xvfb.
export HOME=/tmp/home; mkdir -p $HOME
Xvfb :9 -screen 0 1280x800x24 >/dev/null 2>&1 & sleep 1; export DISPLAY=:9
eval "$(dbus-launch --sh-syntax)"; openbox >/dev/null 2>&1 &
export WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1
rss(){ ps -eo rss,comm | awk '/dsd-toolbox|WebKit/ {s+=$1} END{printf "%.0f MB\n", s/1024}'; }
for n in 1 2 3; do
  S=$(date +%s.%N)
  DSDTB_DEMO=/testdata/test-stereo-dsd64-1khz.dsf:/testdata/test-stereo-dsd64-440hz.dsf /work/src-tauri/target/release/dsd-toolbox-tauri >/dev/null 2>&1 & AP=$!
  while ! xdotool search --name "DSD Toolbox" >/dev/null 2>&1; do sleep 0.02; done
  echo "start run $n: $(echo "$(date +%s.%N) - $S" | bc) s to window"
  sleep 3
  if [ $n = 3 ]; then echo "idle RSS: $(rss)"; xdotool mousemove 282 477 click 1; sleep 1.5; echo "converting RSS: $(rss)"; fi
  kill $AP; sleep 1; pkill -f WebKit 2>/dev/null
done
