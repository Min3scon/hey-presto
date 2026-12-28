#!/bin/bash
# Words and memory on this Mac with the plain speech model, with what the package ships, and with files packed on this Mac.
set -uo pipefail
plain=$1
app="dist/Hey Presto.app"
sysctl -n machdep.cpu.brand_string; uname -m; sw_vers -productVersion
sysctl hw.optional.arm.FEAT_SME hw.optional.avx2_0 hw.optional.avx512f 2>/dev/null

say -o a.wav --data-format=LEI16@16000 "[[slnc 12000]] Open text edit. [[slnc 1500]] Close every tab except the crazy uncle one. [[slnc 1500]] Turn the volume down to thirty. [[slnc 1500]] Search YouTube for running shoes and put on the newest video. [[slnc 1500]] Can you make a shopping list in Notes with eggs, milk and bread? [[slnc 1500]] Move this window to the left and open the calculator on the right. [[slnc 1500]] What is the weather going to be like in Manchester tomorrow afternoon? [[slnc 1500]] I want you to write a note about my run this morning and say that it was six miles along the river with two friends and that the wind was behind us on the way home and then put the note in the folder called training and send a copy of it to my coach with a short message that says I am ready for the race on Saturday morning [[slnc 1500]] Scroll down. [[slnc 9000]] Stop."
say -v Daniel -o b.wav --data-format=LEI16@16000 "[[slnc 1000]] Draw a house with a red door. [[slnc 1500]] Reply to the last email and say I'll be there at half past seven. [[slnc 1500]] Which of these is the cheapest? [[slnc 1500]] Put the brightness up a bit. [[slnc 1500]] Go back to the page I was reading before lunch." || true

cp -R "$app" plain.app; rm plain.app/Contents/Resources/speech/{*.onnx,*.bin}; cp "$plain"/{encoder.int8.onnx,decoder.int8.onnx,joiner.int8.onnx,tokens.txt} plain.app/Contents/Resources/speech/
cp -R "$app" here.app; rm -r here.app/Contents/Resources/speech
time "$app/Contents/MacOS/Hey Presto" pack "$plain" here.app/Contents/Resources/speech; cp assets/bpe.vocab here.app/Contents/Resources/speech/
cp -R "$app" shipped.app
for a in shipped here; do echo "$a"; (cd $a.app/Contents/Resources/speech; shasum -a 256 * | cut -c1-16,65-; ls -l | awk '{print $5, $9}'); done

for a in plain shipped here; do
  echo "== $a"
  for w in a b; do
    /usr/bin/time -l "$a.app/Contents/MacOS/Hey Presto" hear $w.wav > $a-$w.txt 2> $a-$w.time &
    if [ $w = a ]; then
      for t in 10 12 40 20; do
        sleep $t; pid=$(pgrep -f "^$a.app/Contents/MacOS" | head -1); [ -n "$pid" ] || break
        echo "$(date +%T) $(sudo footprint "$pid" 2>/dev/null | grep -m1 -i "footprint:") | $(ps -o rss= -p "$pid" | awk '{print "rss " int($1/1000) " MB"}')"
      done
    fi
    wait
    grep -E "real|maximum resident|peak memory" $a-$w.time
    sed 's/^ *[0-9]* ms//' $a-$w.txt > $a-$w.words
  done
done
cat plain-a.txt plain-b.txt
for a in shipped here; do for w in a b; do cmp -s plain-$w.words $a-$w.words && echo "$a $w: same words as the plain model" || { echo "$a $w: DIFFERENT"; diff plain-$w.words $a-$w.words; }; done; done

# The first phrase after a quiet spell, during which something else takes nearly all the memory and the file cache is emptied.
say -o c.wav --data-format=LEI16@16000 "[[slnc 8000]] Close every tab except the crazy uncle one. [[slnc 2000]] Close every tab except the crazy uncle one. [[slnc 75000]] Close every tab except the crazy uncle one. [[slnc 3000]]"
for a in plain shipped; do
  PRESTO_TRACE=1 "$a.app/Contents/MacOS/Hey Presto" hear c.wav > $a-c.txt 2>&1 &
  sleep 30; pid=$(pgrep -f "^$a.app/Contents/MacOS" | head -1)
  echo "== $a before: $(sudo footprint "$pid" | grep -m1 -i "footprint:") | rss $(ps -o rss= -p "$pid")"
  (memory_pressure -l critical -s 25 > /dev/null 2>&1 & p=$!; sleep 30; kill $p 2> /dev/null); sudo purge
  echo "   after:  $(sudo footprint "$pid" | grep -m1 -i "footprint:") | rss $(ps -o rss= -p "$pid")"
  wait; grep "^read" $a-c.txt
done
