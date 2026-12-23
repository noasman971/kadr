# Lists what Android itself shows: words | description | bounds
export MSYS_NO_PATHCONV=1
ADB="$LOCALAPPDATA/Android/Sdk/platform-tools/adb.exe"
SERIAL="${KADR_SERIAL:-emulator-5566}"
case "$SERIAL" in emulator-5554) echo "not the owner's emulator"; exit 1 ;; emulator-*) ;; *) echo "emulators only"; exit 1 ;; esac
"$ADB" -s "$SERIAL" shell uiautomator dump /sdcard/ui.xml >/dev/null
"$ADB" -s "$SERIAL" shell cat /sdcard/ui.xml | python -c "
import sys,re
for m in re.finditer(r'<node [^>]*>',sys.stdin.read()):
    n=m.group(0); g=lambda k: re.search(k+'=\"([^\"]*)\"',n).group(1)
    if g('text') or g('content-desc'): print(g('text')[:40],'|',g('content-desc')[:90],'|',g('bounds'),g('clickable'),g('checked'))
"
