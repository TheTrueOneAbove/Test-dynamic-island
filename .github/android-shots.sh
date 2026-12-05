#!/usr/bin/env bash
# Installs the app, opens it in both looks, scrolls through it and saves screenshots.
set -x
mkdir -p shots
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
PKG=com.dynamicisland.companion
adb logcat -c
shot() { sleep "${2:-2}"; adb exec-out screencap -p > "shots/$1.png"; }
for look in frosted oled; do
  adb shell am force-stop $PKG
  adb shell am start -n $PKG/.MainActivity --es look $look
  shot "${look}_0" 4
  for i in 1 2 3 4 5 6 7; do
    adb shell input swipe 540 1800 540 500 400
    shot "${look}_$i" 1.5
  done
done
# The island itself: grant the overlay, switch it on via the app's toggle, then try pull-to-ask.
adb shell appops set $PKG SYSTEM_ALERT_WINDOW allow
adb shell am force-stop $PKG
adb shell am start -n $PKG/.MainActivity --es look frosted
sleep 3
adb shell input tap 960 330
sleep 3
adb shell input keyevent KEYCODE_HOME
shot island_home 3
adb shell input swipe 540 40 540 260 900
shot island_ask 2
adb shell input text "timer%s5%sminutes"
shot island_typed 1
adb shell input keyevent KEYCODE_ENTER
shot island_timer 3
adb logcat -d > shots/logcat.txt
if grep -q "FATAL EXCEPTION" shots/logcat.txt; then grep -A30 "FATAL EXCEPTION" shots/logcat.txt > shots/CRASH.txt; fi
exit 0
