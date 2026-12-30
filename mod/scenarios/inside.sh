#!/bin/bash
# Runs one session in the container that run.py starts. Everything it changes is in /work, which is thrown away.
# /src/game, /src/prefix, /src/build and /src/replay are read-only; the results go to /out.
export HOME=/work WINEPREFIX=/work/prefix WINEDEBUG=-all DISPLAY=:99
# Without the override, Wine would load its own dinput8.dll. winedbg would keep a crashed game open.
export WINEDLLOVERRIDES="dinput8=n,b;winedbg=d"
export THROSE_SCENARIO_OUT='Z:\out'
set -e
cp -r --no-preserve=ownership,mode /src/prefix /work/prefix
mkdir -p /work/game/throse /work/game/replay
cd /work/game
for f in /src/game/*; do
    # The files of the user must not have an influence: scores, replays, and other tools that are loaded with the game.
    case "$(basename "$f" | tr '[:upper:]' '[:lower:]')" in
        thbgm.dat) ln -s "$f" . ;;
        th11.exe|th11.dat|th11.cfg) cp --no-preserve=ownership,mode "$f" . ;;
    esac
done
cp /src/build/dinput8.dll .
cp /src/build/throse.dll throse/
# Optional. Without a token it sends nothing, but the game has to start and end with it as well.
if [ -f /src/build/throse-sender.exe ]; then cp /src/build/throse-sender.exe throse/; fi
if [ -d /src/replay ]; then cp /src/replay/* replay/; fi
set +e

Xvfb :99 -screen 0 1024x768x24 >/dev/null 2>&1 &
sleep 1
openbox --sm-disable >/dev/null 2>&1 &
pulseaudio -D --exit-idle-time=-1 --disallow-exit 2>/dev/null
( while sleep 5; do
    ffmpeg -loglevel error -y -f x11grab -video_size 1024x768 -i :99 -frames:v 1 /out/screen.jpg </dev/null
done ) &

timeout --kill-after=10s "$LIMIT" wine /src/build/scenario/scenario_launch.exe th11.exe 'Z:\src\build\scenario\scenario_driver.dll'
code=$?
if [ $code = 124 ] || [ $code = 137 ]; then echo "timeout"; fi
sleep 1
cp -r replay /out/replay
# The folder in which the loader and the recorder keep their files.
for d in /work/prefix/drive_c/users/*/AppData/Local/throse; do if [ -d "$d" ]; then cp -r "$d" /out/throse; fi; done
timeout 10 wineserver -k
exit 0
