#!/usr/bin/env bash
# Compile le coeur Rust pour Android et génère les bindings Kotlin.
# Pré-requis : rustup target add aarch64-linux-android armv7-linux-androideabi
#              cargo install cargo-ndk   +   ANDROID_NDK_HOME défini
set -euo pipefail
cd "$(dirname "$0")/.."

cargo ndk -t arm64-v8a -t armeabi-v7a -o android/app/src/main/jniLibs build --release -p neobelieve-ffi

# les bindings se génèrent depuis la lib hôte (la release Android est strippée)
cargo build -p neobelieve-ffi
cargo run -q -p neobelieve-ffi --features cli --bin uniffi-bindgen -- generate \
  --library target/debug/libneobelieve_ffi.so \
  --language kotlin --no-format \
  --out-dir android/app/src/main/java

echo "OK -> ouvre le dossier android/ dans Android Studio et lance l'app."
