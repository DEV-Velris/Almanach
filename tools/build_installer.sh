#!/bin/sh
# Empaquette l'exe et le zip du mod DÉJÀ construits dans un installeur (ne recompile rien : on distribue ce qui a été testé).
#   app/build.sh && python3 -I tools/build_zip.py && tools/build_installer.sh
# Sortie : app/target/installer/Almanach-Setup.exe. NSIS 3 : `makensis` dans le PATH, ou NSIS_ROOT = paquets Debian
# `nsis` et `nsis-common` extraits (défaut : ~/toolchains/nsis/root, sans droits administrateur).
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
exe="$root/app/target/x86_64-pc-windows-gnu/release/almanach.exe"
zip="$root/mod/FS25_Almanach.zip"
out="$root/app/target/installer/Almanach-Setup.exe"
for f in "$exe" "$zip"; do
    [ -f "$f" ] || { echo "manquant : $f" >&2; exit 1; }
done
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/app/Cargo.toml" | head -n 1)
makensis=$(command -v makensis || true)
if [ -z "$makensis" ]; then
    nsis=${NSIS_ROOT:-$HOME/toolchains/nsis/root}
    makensis="$nsis/usr/bin/makensis"
    export NSISDIR="$nsis/usr/share/nsis" NSISCONFDIR="$nsis/etc"
fi
mkdir -p "$(dirname "$out")"
"$makensis" -V2 -INPUTCHARSET UTF8 "-DVERSION=$version" "-DEXE=$exe" "-DMODZIP=$zip" \
    "-DICON=$root/app/assets/icon/almanach.ico" "-DOUTFILE=$out" "$root/installer/almanach.nsi"
ls -l "$out"
sha256sum "$exe" "$zip" "$out"
