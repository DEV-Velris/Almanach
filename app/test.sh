#!/bin/sh
# Tests sur le VPS (hôte Linux). ALMANACH_TEST_DATA = dossier de JSON réels (optionnel).
. ~/.cargo/env
export LD_LIBRARY_PATH=$HOME/toolchains/gcclibs/usr/lib/x86_64-linux-gnu
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=$HOME/toolchains/hostcc.sh
export CC_x86_64_unknown_linux_gnu=$HOME/toolchains/hostcc_c.sh AR_x86_64_unknown_linux_gnu=$HOME/toolchains/hostar.sh
cd "$(dirname "$0")" && cargo test --release "$@"
