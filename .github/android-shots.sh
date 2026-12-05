#!/usr/bin/env bash
# Installs the app, opens it in both looks, scrolls through it, then drives the island itself.
set -x
mkdir -p shots
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
PKG=com.dynamicisland.companion
SIZE=$(adb shell wm size | tail -1 | grep -o '[0-9]*x[0-9]*'); W=${SIZE%x*}; H=${SIZE#*x}
echo "screen $W x $H"
adb logcat -c
shot() { sleep "${2:-2}"; adb exec-out screencap -p > "shots/$1.png"; }
for look in frosted oled; do
  adb shell am force-stop $PKG
  adb shell am start -n $PKG/.MainActivity --es look $look
  shot "${look}_0" 6
  for i in 1 2 3 4 5 6 7 8; do
    adb shell input swipe $((W/2)) $((H*3/4)) $((W/2)) $((H/4)) 500
    shot "${look}_$i" 1.5
  done
done
# The island: grant the overlay, switch it on (debug-only extra), then pull it down to ask.
adb shell appops set $PKG SYSTEM_ALERT_WINDOW allow
adb shell am force-stop $PKG
adb shell am start -n $PKG/.MainActivity --es look frosted --ez enable true
shot app_enabled 4
adb shell input keyevent KEYCODE_HOME
shot island_home 3
# The Quick Settings "Ask Claude" tile opens the question box; type a local command and a question.
adb shell cmd statusbar add-tile $PKG/.AskTile
adb shell cmd statusbar click-tile $PKG/.AskTile
shot island_ask 3
adb shell input text "timer%s5%sminutes"
shot island_typed 1.5
adb shell input keyevent KEYCODE_ENTER
shot island_reply 1.5
shot island_timer 6
adb logcat -d > shots/logcat.txt
if grep -q "FATAL EXCEPTION" shots/logcat.txt; then grep -A30 "FATAL EXCEPTION" shots/logcat.txt > shots/CRASH.txt; fi
exit 0
