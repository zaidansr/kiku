from pathlib import Path
import json
import shutil

root = Path(__file__).resolve().parent
assets = root.parent / "docs/app"
for dest in [root / "apple", root / "android/app/src/main/assets"]:
    dest.mkdir(parents=True,exist_ok=True)
    text=(assets/"credits.txt").read_text(encoding="utf8").split("Offline use:")[0]
    for name in ("BSD","AUTHORS","COPYING","Meanings.md"):
        text += "\n"+(assets/"dictionary"/name).read_text(encoding="utf8")
    (dest/"credits.txt").write_text(text,encoding="utf8")

