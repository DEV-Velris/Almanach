#!/bin/sh
# Compile almanach.exe (Windows) depuis le VPS. Voir AGENTS.md (section App Rust).
. ~/.cargo/env
export LD_LIBRARY_PATH=$HOME/toolchains/gcclibs/usr/lib/x86_64-linux-gnu   # libisl/libmpc/libmpfr pour cc1 de mingw
export PATH=$HOME/toolchains/mingw/usr/bin:$PATH
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=$HOME/toolchains/hostcc.sh   # build scripts : zig cc (pas de gcc hôte)
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-ar-posix
cd "$(dirname "$0")" && cargo build --release --target x86_64-pc-windows-gnu "$@"
