"""Builds mod/FS25_FarmExport.zip from mod/FS25_FarmExport/ (files at the zip root, as FS25 expects).

Run: python3 -I tools/build_zip.py
Checks that modDesc.xml names an icon that exists in the folder (the game refuses the mod otherwise:
"Missing icon filename in mod ...") and that the version matches FarmExport.VERSION.
"""
import os, re, sys, zipfile

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "mod")
src = os.path.join(root, "FS25_FarmExport")
desc = open(os.path.join(src, "modDesc.xml"), encoding="utf-8").read()
lua = open(os.path.join(src, "FarmExport.lua"), encoding="utf-8").read()

icon = re.search(r"<iconFilename>([^<]+)</iconFilename>", desc)
ver = re.search(r"<version>([^<]+)</version>", desc)
lver = re.search(r'FarmExport\.VERSION\s*=\s*"([^"]+)"', lua)
if not icon or not os.path.isfile(os.path.join(src, icon.group(1))):
    sys.exit("modDesc.xml: iconFilename missing or file not found")
if not ver or not lver or ver.group(1) != lver.group(1):
    sys.exit("version mismatch modDesc=%s lua=%s" % (ver and ver.group(1), lver and lver.group(1)))

out = os.path.join(root, "FS25_FarmExport.zip")
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for name in sorted(os.listdir(src)):
        z.write(os.path.join(src, name), name)
with zipfile.ZipFile(out) as z:
    assert z.testzip() is None
    print(out, [(i.filename, i.file_size) for i in z.infolist()], "version", ver.group(1))
