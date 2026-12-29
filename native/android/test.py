import re, subprocess, time, xml.etree.ElementTree as ET
def adb(*args):
    return subprocess.check_output(['adb',*args],text=True)
def inspect():
    adb("shell","uiautomator","dump","/sdcard/kotobar.xml")
    return ET.fromstring(adb("exec-out","cat","/sdcard/kotobar.xml"))
def tap(label):
    for node in inspect().iter("node"):
        if node.get("text","").lower() == label.lower():
            x,y,r,b = map(int,re.findall(r'\d+',node.get("bounds")))
            adb("shell","input","tap",str((x+r)//2),str((y+b)//2))
            time.sleep(.5)
            return
    raise AssertionError(label)
adb("shell","am","start","-W","app.kotobar/.MainActivity")
time.sleep(2)
tap("Read")
tap("Try an example")
time.sleep(2)
screen=ET.tostring(inspect(),encoding="unicode")
if "nihongo" not in screen:
    adb("shell","input","swipe","550","1350","550","450","400")
    screen=ET.tostring(inspect(),encoding="unicode")
assert "nihongo" in screen, screen[-1500:]
print("PASS Android Japanese reader")
tap("Saved")
tap("Review")
tap("Record")
tap("Listen")
print("PASS Android navigation")
