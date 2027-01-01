#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
here=$(pwd -P)
root=$here resources=Resources edition=
kit=(Kit/*.swift)
known=1.93.0-aarch64-apple-darwin
cargo=$HOME/.cargo rust=${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$known
secret=() third=THIRD-PARTY.md
[[ -x ${TOOLCHAIN:=$rust}/bin/cargo ]] || { echo "Rust ${known%%-*} is missing. Install it with: rustup toolchain install ${known%%-*}"; exit 1; }
mkdir -p "${CARGO_HOME:=$cargo}"
export CARGO_HOME="$(cd "$CARGO_HOME" && pwd -P)" TOOLCHAIN="$(cd "$TOOLCHAIN" && pwd -P)"
export RESOURCES="$(cd "$resources" && pwd -P)"
export PATH="$TOOLCHAIN/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export MACOSX_DEPLOYMENT_TARGET=14.0
out="$here/build/ship"
final="$out/NU CRATE.app"
jobs=${JOBS:-2}
[[ ${DEMUCS:-0} == 0 ]] || { echo "Demucs is a separate download. Use DEMUCS=0."; exit 1; }
engine=${ENGINE:-Export}
tools="$out/target/tools/release/ship-tools"
crates=(Ship Kernel "$engine" Rekordbox)
if [[ ${1:-} == fetch ]]; then
    for folder in "${crates[@]}" Stick; do cargo fetch --manifest-path "$folder/Cargo.toml" --locked --target aarch64-apple-darwin; done
    exit
fi
mkdir -p "$out/kit"

tool() { cargo build --quiet --manifest-path Ship/Cargo.toml --offline --locked --release -j "$jobs" --target-dir "$out/target/tools"; }

look() {
    local app=$1 bad=0 file need
    while IFS= read -r file; do
        [[ $(/usr/bin/file -b "$file") == *Mach-O* ]] || continue
        [[ " $(/usr/bin/lipo -archs "$file") " == *" arm64 "* ]] || { echo "Not for Apple silicon: ${file#"$app/"}"; bad=1; }
        need=$(/usr/bin/vtool -show-build "$file" 2>/dev/null | /usr/bin/awk '/minos/ {print $2; exit}')
        [[ -z $need || ${need%%.*} -le 14 ]] || { echo "Needs macOS $need: ${file#"$app/"}"; bad=1; }
        if /usr/bin/otool -L "$file" | /usr/bin/tail -n +2 | /usr/bin/awk '{print $1}' | grep -vE '^(/usr/lib/|/System/|@)' | grep -v "^${file##*/}$"; then echo "Links outside the app: ${file#"$app/"}"; bad=1; fi
    done < <(/usr/bin/find "$app" -type f)
    /usr/bin/codesign --verify --deep --strict "$app" || bad=1
    "$tools" check "$app" ${secret[@]+"${secret[@]}"} || bad=1
    [[ $bad == 0 ]] || return 1
    printf 'Clean %s\n' "$app"
}

if [[ ${1:-} == check ]]; then tool; look "${2:-$final}"; exit; fi

notarize() {
    local version zip answer="" id=${2:-}
    look "$final"
    version=$(/usr/bin/plutil -extract CFBundleShortVersionString raw "$final/Contents/Info.plist")
    zip="$out/NU-CRATE-$version.zip"
    rm -f "$zip" "$out/upload.zip"
    if [[ -z $id ]]; then
        /usr/bin/ditto -c -k --keepParent "$final" "$out/upload.zip"
        /usr/bin/xcrun notarytool submit "$out/upload.zip" --keychain-profile "$1" --output-format json > "$out/notary.json"
        rm -f "$out/upload.zip"
        id=$(/usr/bin/plutil -extract id raw "$out/notary.json")
        echo "Uploaded $id"
    fi
    for _ in {1..20}; do
        /usr/bin/xcrun notarytool wait "$id" --keychain-profile "$1" --timeout 10m --output-format json > "$out/notary.json" || true
        answer=$(/usr/bin/plutil -extract status raw "$out/notary.json" 2>/dev/null || true)
        [[ $answer == Accepted || $answer == Invalid || $answer == Rejected ]] && break
        sleep 15
    done
    if [[ $answer != Accepted ]]; then
        echo "Apple did not accept the app: ${answer:-no answer}"
        /usr/bin/xcrun notarytool log "$id" --keychain-profile "$1" || true
        return 1
    fi
    /usr/bin/xcrun stapler staple "$final"
    /usr/bin/xcrun stapler validate "$final"
    /usr/bin/codesign --verify --deep --strict "$final"
    /usr/sbin/spctl --assess --type execute --verbose "$final"
    /usr/bin/ditto -c -k --keepParent "$final" "$zip"
    if [[ -n $(/usr/bin/plutil -extract NUReleases raw "$final/Contents/Info.plist") ]]; then "$tools" seal "$out/latest.json" "$zip"; fi
    printf 'Notarized %s\n' "$zip"
}
if [[ ${1:-} == notarize ]]; then
    [[ -n ${2:-} ]] || { echo "Usage: ./ship.sh notarize KEYCHAIN-PROFILE [SUBMISSION-ID]"; exit 2; }
    tool; notarize "$2" "${3:-}"; exit
fi

tool
facts() {
    local folder=$1 name=$2 feature=$3
    cargo metadata --manifest-path "$folder/Cargo.toml" --offline --locked --format-version 1 --filter-platform aarch64-apple-darwin ${feature:+--features="$feature"} > "$out/$name.json"
}
metas=("$out/kernel.json" "$out/export.json" "$out/rekordbox.json")
if [[ ${1:-} == licenses ]]; then
    facts Kernel kernel "$edition"
    facts "$engine" export "$edition"
    facts Rekordbox rekordbox "$edition"
    "$tools" notices "$out/licenses.json" Ship/extra.json "${metas[@]}"
    "$tools" table "$out/licenses.json" "$third"
    exit
fi
part() {
    local folder=$1 name=$2 feature=$3
    CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$root=nucrate"$'\x1f'"--remap-path-prefix=$CARGO_HOME=cargo"$'\x1f'"--remap-path-prefix=$TOOLCHAIN=rust" \
        cargo build --manifest-path "$folder/Cargo.toml" --offline --locked --release -j "$jobs" --target-dir "$out/target/$name" ${feature:+--features "$feature"}
    facts "$@"
}
part Kernel kernel "$edition"
part "$engine" export "$edition"
part Rekordbox rekordbox "$edition"
closed=${ANALYZER:-}
[[ -z $closed ]] || metas+=("$closed/licenses.json")

swift=(swiftc -swift-version 5 -parse-as-library -j "$jobs" -O -whole-module-optimization -num-threads "$jobs" -target arm64-apple-macosx14.0
       -D STUDIO_RELEASE -file-prefix-map "$root=nucrate")
"${swift[@]}" -emit-module -emit-module-path "$out/kit/StudioKit.swiftmodule" -module-name StudioKit -emit-library -static -o "$out/kit/libStudioKit.a" \
    "${kit[@]}"
"${swift[@]}" -module-name NUCrate -I "$out/kit" -L "$out/kit" -lStudioKit -L "$out/target/kernel/release" -lcue_kernel \
    "$here"/App/*.swift Player/*.swift Kernel/Kernel.swift Evidence/Evidence.swift -o "$out/NUCrate"

stage=$(mktemp -d "$out/package.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/NU CRATE.app"
contents="$app/Contents"
studio="$contents/Resources/Studio"
mkdir -p "$contents"/{MacOS,Helpers} "$studio"/{Profiles/Keyboard,Licenses}
cp "$out/NUCrate" "$contents/MacOS/"
cp Ship/Info.plist "$contents/"
/usr/bin/plutil -replace CFBundleShortVersionString -string "${VERSION:-$(date +%F)}" "$contents/Info.plist"
if [[ -n ${BUILD:-} ]]; then /usr/bin/plutil -replace CFBundleVersion -string "$BUILD" "$contents/Info.plist"; fi
cp "$resources"/{NUS.woff2,OFL.txt} Ship/{AppIcon.icns,Assets.car} "$contents/Resources/"
/usr/bin/plutil -replace CFBundleIconName -string AppIcon "$contents/Info.plist"
cp -R Controllers "$studio/"
cp Profiles/*.json "$studio/Profiles/"
cp Profiles/Keyboard/{rekordbox.json,ZK_Split_Qwerty.mappings} "$studio/Profiles/Keyboard/"
if [[ -n $closed ]]; then
    [[ -x $closed/studio_engine && -d $closed/models ]] || { echo "Incomplete analysis engine"; exit 1; }
    if [[ -n $(/usr/bin/find "$closed/models" -type l -print -quit) ]]; then echo "Linked analysis models are not allowed"; exit 1; fi
    if grep -q 'Demucs, the HTDemucs model' "$closed/LICENSES.txt"; then echo "Update the Demucs code notice in the engine"; exit 1; fi
    mkdir "$studio/Analyse"
    cp "$closed"/{engine.json,ship.sb,LICENSES.txt} ENGINE-TERMS.md "$studio/Analyse/"
    cp -R "$closed/models" "$studio/Analyse/models"
    cp "$closed/studio_engine" "$contents/Helpers/"
fi
if [[ -n $(/usr/bin/find "$studio" -iname '*.th' -print -quit) ]]; then
    echo "The engine folder contains model weights for download. Remove them before building."
    exit 1
fi
"$tools" notices "$studio/Licenses/Licenses.json" Ship/extra.json "${metas[@]}"
"$tools" table "$studio/Licenses/Licenses.json" "$out/${third##*/}"
if [[ -z $closed ]]; then
    cmp -s "$out/${third##*/}" "$third" || { echo "$third is out of date. Renew it with: ./ship.sh licenses"; exit 1; }
fi
for name in studio_tempo studio_review studio_analyse studio_stems studio_output; do cp "$out/target/kernel/release/$name" "$contents/Helpers/"; done
cp "$out/target/export/release/nu-studio-export" "$out/target/rekordbox/release/studio_library" "$contents/Helpers/"

/usr/bin/strip -x "$contents/MacOS/NUCrate" "$contents"/Helpers/*
for place in "$root" "$CARGO_HOME" "$HOME"; do "$tools" hide "$place" "$contents/MacOS/NUCrate" "$contents"/Helpers/*; done
/usr/bin/find "$app" -name .DS_Store -delete
/usr/bin/xattr -cr "$app"
chmod -R go+rX "$app"

pin=${IDENTITY:--}
seal() { /usr/bin/codesign --force --sign "$pin" ${STAMP:---timestamp=none} --options runtime "$@"; }
for helper in "$contents"/Helpers/*; do
    name=${helper##*/}
    seal --identifier "app.nucrate.${name//_/-}" "$helper"
done
seal --identifier app.nucrate --entitlements Ship/app.entitlements "$app"
/usr/bin/codesign --verify --deep --strict "$app"

mkdir -p "$stage/home"
env -i HOME="$stage/home" CFFIXED_USER_HOME="$stage/home" NU_DATA="$stage/fixtures" NU_BACKUPS="$stage/backups" NU_PARTS="$studio" PATH=/usr/bin:/bin "$app/Contents/MacOS/NUCrate" --check-studio --preview
look "$app"
"$tools" latest "$app" "$stage/latest.json"
rm -rf "$final"
rm -f "$out/latest.json"
mv "$app" "$final"
mv "$stage/latest.json" "$out/latest.json"
printf 'Release information at %s\n' "$out/latest.json"
