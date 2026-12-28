#!/bin/sh
# Builds libjadewallet.so for Android. Gradle runs this; you normally do not.
#
#   build.sh <ndk folder> <min sdk> <output folder> <abi>...
set -eu
[ $# -ge 4 ] || { sed -n '2,4s/^# \{0,1\}//p' "$0" >&2; exit 2; }
ndk=$1 api=$2 out=$3
shift 3
cd "$(dirname "$0")"

# Gradle may run without the shell profile that adds Cargo.
PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"
export PATH
command -v cargo > /dev/null || { echo "Cargo not found. Install Rust with https://rustup.rs" >&2; exit 1; }

tools=$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)
[ -x "$tools/llvm-ar" ] || { echo "No Android NDK in $ndk" >&2; exit 1; }

# The library must not depend on where it was built.
root=$(cd ../.. && pwd)
RUSTFLAGS="--remap-path-prefix=$root=/build --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
# With the rust-src component, paths of the standard library are local ones too.
commit=$(rustc -vV | sed -n 's/^commit-hash: //p')
RUSTFLAGS="$RUSTFLAGS --remap-path-prefix=$(rustc --print sysroot)/lib/rustlib/src/rust=/rustc/$commit"
RUSTFLAGS="$RUSTFLAGS -C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,--build-id=none"
CFLAGS="-ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/cargo -ffile-prefix-map=$root=/build"
export RUSTFLAGS

target_of() {
    case $1 in
        arm64-v8a) echo aarch64-linux-android ;;
        armeabi-v7a) echo armv7-linux-androideabi ;;
        x86_64) echo x86_64-linux-android ;;
        *) echo "Unknown ABI $1" >&2; return 1 ;;
    esac
}

# One Cargo call for all, so that they share the processor cores.
targets=
for abi in "$@"; do
    target=$(target_of "$abi")
    targets="$targets --target $target"
    name=$(echo "$target" | tr - _)
    # The compiler has another name for 32-bit ARM.
    cc=$tools/$(echo "$target" | sed s/^armv7-/armv7a-/)$api-clang
    export "CC_$name=$cc" "AR_$name=$tools/llvm-ar" "CFLAGS_$name=$CFLAGS"
    export "CARGO_TARGET_$(echo "$name" | tr '[:lower:]' '[:upper:]')_LINKER=$cc"
done
# shellcheck disable=SC2086
cargo build --release --locked $targets

for abi in "$@"; do
    mkdir -p "$out/$abi"
    cp "${CARGO_TARGET_DIR:-target}/$(target_of "$abi")/release/libjadewallet.so" "$out/$abi/"
done
