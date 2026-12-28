#!/bin/sh
# Builds the APK and copies it to dist/.
#
#   ./build.sh             release APK, plus tests and lint
#   ./build.sh debug       debug APK only
#   ./build.sh install     release APK, then installs it over adb
#
# Needs Rust from rustup, a JDK (17 or newer), and the Android SDK in ANDROID_HOME.
# Set JADEW_KEYSTORE, JADEW_KEYSTORE_PASSWORD and JADEW_KEY_ALIAS to sign with your own key.
# Set ABIS=arm64-v8a to build for one kind of processor only, which is faster.
set -eu
cd "$(dirname "$0")"

mode=${1:-release}
case $mode in
    release | install) type=release tasks=":app:lintRelease :app:assembleRelease" ;;
    debug) type=debug tasks=":app:assembleDebug" ;;
    *) sed -n '2,10s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac

if [ -z "${ANDROID_HOME:-}" ] && [ ! -f local.properties ]; then
    for dir in "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk" "$HOME/Library/Android/sdk"; do
        if [ -n "$dir" ] && [ -d "$dir" ]; then ANDROID_HOME=$dir; break; fi
    done
    [ -n "${ANDROID_HOME:-}" ] || { echo "Android SDK not found. Set ANDROID_HOME." >&2; exit 1; }
    export ANDROID_HOME
fi

[ -n "${JADEW_KEYSTORE:-}" ] || export JADEW_DEBUG_SIGN=1

[ "$type" = debug ] || (cd rust && cargo test --locked)
# shellcheck disable=SC2086
./gradlew $tasks ${ABIS:+"-Pabis=$ABIS"}

mkdir -p dist
apk=dist/jade-wallet-$(sed -n "s/^ *versionName = '\(.*\)'$/\1/p" app/build.gradle)-android.apk
[ "$type" = release ] || apk=dist/jade-wallet-debug.apk
cp "app/build/outputs/apk/$type/app-$type.apk" "$apk"
echo "Built $apk"

[ "$mode" != install ] || adb install -r "$apk"
