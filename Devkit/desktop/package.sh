#!/usr/bin/env bash
set -euo pipefail
unset CDPATH
cd "$(dirname "$0")"

features=capture
[[ "${LOOM_HOST_CAPTURE:-1}" == 0 ]] && features=desktop
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
destination=dist/LoomDesktop

case "$(uname -s)" in
    Darwin) export LOOM_PORTABLE=1; name=libloom_gpui.dylib; link=(-- -C "link-arg=-Wl,-install_name,@rpath/$name"); swift=() ;;
    Linux) name=libloom_gpui.so; link=(-- -C "link-arg=-Wl,-soname,$name"); swift=(--static-swift-stdlib -Xlinker --no-export-dynamic) ;;
    *) name=loom_gpui.dll; link=(-- -C "link-arg=-MANIFEST:EMBED,ID=2" -C "link-arg=-MANIFESTUAC:NO" -C "link-arg=-MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df'"); swift=() ;;
esac
if [[ "$name" == *.so ]] && pkg-config --atleast-version=1.0 libpipewire-0.3; then
    features+=,pipewire-camera
fi
if [[ "$name" == *.so && "$(getconf GNU_LIBC_VERSION | cut -d. -f2)" -ge 36 ]]; then
    swift+=(-Xswiftc -use-ld=lld -Xlinker -z -Xlinker nostart-stop-gc -Xlinker -z -Xlinker pack-relative-relocs)
fi

build_library() (
    cd ../gpui
    cargo rustc --release --locked --lib --crate-type cdylib --features "$features" \
        --message-format=json-render-diagnostics "$@" ${link[@]+"${link[@]}"} |
        python3 ../desktop/package-library.py "$name"
)

library=$(build_library)
avx2=
if [[ "$(uname -sm)" == "Linux x86_64" && "${LOOM_HOST_AVX2:-1}" != 0 ]]; then
    avx2=$(RUSTFLAGS="${RUSTFLAGS:-} -C target-cpu=x86-64-v3" \
        build_library --target x86_64-unknown-linux-gnu --target-dir "$library/x86-64-v3")
fi
if [[ "$name" == *.dll ]]; then
    library=$(cygpath -m "$library")
    cp "$library/loom_gpui.dll.lib" "$library/loom_gpui.lib"
fi
export LOOM_HOST_LIBRARY="$library"

swift build -c release ${swift[@]+"${swift[@]}"} ${LOOM_SWIFT_FLAGS:-}
products=$(swift build -c release --show-bin-path ${swift[@]+"${swift[@]}"} ${LOOM_SWIFT_FLAGS:-})
[[ "$name" == *.dll ]] && products=$(cygpath -u "$products")

# Build the complete replacement on the same filesystem before touching dist.
mkdir -p dist
stage=$(mktemp -d "dist/.LoomDesktop.XXXXXX")
out="$stage/LoomDesktop"
artifacts=(LoomDesktop)
[[ "$name" == *.dll ]] || artifacts+=(LoomDesktop.tar.gz)
publishing=0
published=0
cleanup() {
    local status=$? artifact
    trap - EXIT
    trap '' INT TERM
    if (( publishing && !published )); then
        for artifact in "${artifacts[@]}"; do
            # A missing staged artifact was already moved into dist.
            if [[ ! -e "$stage/$artifact" && ! -L "$stage/$artifact" ]]; then
                if ! mv "dist/$artifact" "$stage/$artifact"; then
                    echo "Packaging rollback failed; recovery files remain in $stage" >&2
                    exit 1
                fi
            fi
            if [[ -e "$stage/previous/$artifact" || -L "$stage/previous/$artifact" ]]; then
                if [[ -e "dist/$artifact" || -L "dist/$artifact" ]] ||
                    ! mv "$stage/previous/$artifact" "dist/$artifact"; then
                    echo "Packaging rollback failed; recovery files remain in $stage" >&2
                    exit 1
                fi
            fi
        done
    fi
    rm -rf "$stage"
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -p "$out"
cp "$library/$name" "$out/"
if [[ -n "$avx2" ]]; then
    mkdir -p "$out/glibc-hwcaps/x86-64-v3"
    cp "$avx2/$name" "$out/glibc-hwcaps/x86-64-v3/"
fi
cp -R demo fixtures README.md "$out/"
cp ../gpui/fonts/license.txt "$out/IBM-Plex-license.txt"
cp ../gpui/unicode-license.txt "$out/Unicode-license.txt"
[[ "$name" != *.dll ]] || cp ../gpui/fonts/flags-license.txt "$out/Flags-license.txt"
[[ "$name" == *.dylib ]] || cp ../gpui/symbols/license.txt "$out/Phosphor-license.txt"
for bundle in "$products"/Loom_*.bundle "$products"/Loom_*.resources; do
    [[ -e "$bundle" ]] && cp -R "$bundle" "$out/"
done
[[ -d assets ]] && cp -R assets "$out/"
[[ "$name" == *.dylib ]] || cp -R zoneinfo "$out/"

if [[ "$name" == *.dll ]]; then
    cp "$products/LoomDesktop.exe" windows/LoomDesktop.exe.manifest "$out/"
    runtime=$(dirname "$(cygpath -u "$(where.exe swiftCore.dll | head -1 | tr -d '\r')")")
    cp "$runtime"/*.dll "$out/"
    for file in vcruntime140.dll vcruntime140_1.dll msvcp140.dll; do
        cp "$(cygpath -u "$SYSTEMROOT")/System32/$file" "$out/"
    done
    if [[ -n "${FFMPEG_BIN:-}" ]]; then
        media=$(cygpath -u "$FFMPEG_BIN")
        cp "$media/ffmpeg.exe" "$media"/*.dll "$out/"
        cp "$media/../LICENSE" "$out/FFmpeg-license.txt"
    fi
else
    cp "$products/LoomDesktop" "$out/"
    if [[ "$name" == *.so ]] && pkg-config --atleast-version=2.40 webkit2gtk-4.1; then
        (root="$PWD/$out/webkit" && cd ../webkit && cargo install --path . --locked --no-track --root "$root")
        mv "$out/webkit/bin/loom-webkit" "$out/"
        rm -r "$out/webkit"
    fi
    tar -czf "$out.tar.gz" -C "$stage" LoomDesktop
fi
mkdir "$stage/previous"
publishing=1
for artifact in "${artifacts[@]}"; do
    if [[ -e "dist/$artifact" || -L "dist/$artifact" ]]; then
        mv "dist/$artifact" "$stage/previous/"
    fi
done
for artifact in "${artifacts[@]}"; do
    mv "$stage/$artifact" "dist/$artifact"
done
published=1
echo "$destination"
