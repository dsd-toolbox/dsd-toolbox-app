#!/bin/bash
# Runs inside the build container (workspace mounted at /work): starts the app under Xvfb, clicks Start on
# Convert for the two demo files, and screenshots every page in light and dark.
set -e
BIN=/work/target/release/dsd-toolbox-tauri
OUT=/work/out/shots; mkdir -p $OUT
export HOME=/tmp/home; mkdir -p $HOME
for mode in light dark; do
  Xvfb :9 -screen 0 1280x800x24 >/dev/null 2>&1 & XP=$!
  export DISPLAY=:9; sleep 1
  eval "$(dbus-launch --sh-syntax)"
  openbox >/dev/null 2>&1 & OB=$!
  if [ $mode = dark ]; then export GTK_THEME=Adwaita:dark; else export GTK_THEME=Adwaita; fi
  export WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1
  DSDTB_DEMO=/work/testdata/test-stereo-dsd64-1khz.dsf:/work/testdata/test-stereo-dsd64-440hz.dsf $BIN >/tmp/app-$mode.log 2>&1 & AP=$!
  sleep 5
  WID=$(xdotool search --name "DSD Toolbox" | head -1)
  xdotool windowmove $WID 0 0 windowsize $WID 1100 720; sleep 1
  xdotool windowfocus $WID
  xdotool mousemove 80 169 click 1; sleep 1
  import -window root -crop 1100x720+0+0 $OUT/convert-queued-$mode.png
  [ -n "$START_XY" ] && { xdotool mousemove $START_XY click 1; sleep 1.5; import -window root -crop 1100x720+0+0 $OUT/convert-running-$mode.png; sleep 8; }
  for pair in "disc 130" "convert 169" "upsample 208" "results 247" "measure 286"; do
    set -- $pair
    xdotool mousemove 80 $2 click 1; sleep 1
    import -window root -crop 1100x720+0+0 $OUT/$1-$mode.png
  done
  kill $AP $OB $XP $DBUS_SESSION_BUS_PID 2>/dev/null || true; sleep 1
  ls /home/aclater 2>/dev/null >/dev/null || true
  ls "$HOME/Music/DSD Toolbox" 2>/dev/null || true
done
