#!/bin/bash
set -uo pipefail
cd "$(dirname "$0")"
umask 077
here=$(pwd -P)
known=1.93.0-aarch64-apple-darwin
[[ -x ${TOOLCHAIN:=${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$known}/bin/cargo ]] || { echo "Rust ${known%%-*} is missing. Install it with: rustup toolchain install ${known%%-*}"; exit 1; }
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
export PATH="$TOOLCHAIN/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export MACOSX_DEPLOYMENT_TARGET=14.0
export NU_REKORDBOX_KEY=test NU_USB_KEY=test
jobs=${JOBS:-2}
export RUST_TEST_THREADS="$jobs"
out="$here/build/test"
home="$out/home"
rm -rf "$home"
mkdir -p "$out/logs" "$out/pictures" "$home/tmp"
bad=()

alone() { env HOME="$home" CFFIXED_USER_HOME="$home" TMPDIR="$home/tmp/" "$@"; }

tools() {
    local folder log
    for folder in Ship Stick Export Rekordbox Kernel; do
        log="$out/logs/$folder.txt"
        [[ $folder != Kernel ]] || export CARGO_PROFILE_DEV_OPT_LEVEL=2
        if alone cargo test --manifest-path "$folder/Cargo.toml" --offline --locked --no-fail-fast -j "$jobs" > "$log" 2>&1; then
            echo "ok      $folder: $(awk '/^test result/ {n += $4} END {print n + 0}' "$log") tests"
        else
            echo "FAILED  $folder"
            grep -E "^error|^test .*FAILED|panicked at" "$log" | head -20
            bad+=("$folder")
        fi
    done
}

library() {
    local folder file files=()
    for folder in Kernel Export Rekordbox; do cargo build --manifest-path "$folder/Cargo.toml" --offline --locked --release -j "$jobs" || return 1; done
    for file in App/*.swift Player/*.swift; do [[ $file == */Start.swift ]] || files+=("$file"); done
    swift=(swiftc -swift-version 5 -parse-as-library -suppress-warnings -Onone -j "$jobs" -target arm64-apple-macosx14.0 -D STUDIO_PLAYER_TESTS -I "$out" -L "$out")
    "${swift[@]}" -enable-testing -module-name StudioKit -emit-module -emit-module-path "$out/StudioKit.swiftmodule" -emit-library -static -o "$out/libStudioKit.a" Kit/*.swift || return 1
    "${swift[@]}" -enable-testing -module-name StudioApp -emit-module -emit-module-path "$out/StudioApp.swiftmodule" -emit-library -static -o "$out/libStudioApp.a" \
        "${files[@]}" Kernel/Kernel.swift Evidence/Evidence.swift || return 1
    cp Resources/NUS.woff2 "$out/"
    compile MadeLibrary && rm -rf "$out/library" && mkdir -p "$out/library" "$home/tmp" && alone "$out/MadeLibrary" --preview "$out/library" "$home/fixtures"
}

compile() {
    [[ ! -x $out/$1 || $out/$1 -ot $out/libStudioApp.a || $out/$1 -ot Bench/$1.swift || $out/$1 -ot Bench/Fixture.swift ]] || return 0
    "${swift[@]}" -Xfrontend -testable-import-module -Xfrontend StudioApp -lStudioApp -lStudioKit -L Kernel/target/release -lcue_kernel \
        Bench/{Timing,Rig,Fixture}.swift "Bench/$1.swift" -o "$out/$1"
}

bench() {
    local name=$1 log="$out/logs/$1${2:+-${2//[^a-z0-9]/}}.txt" words=() word
    shift
    for word in "$@"; do words+=("${word/@/$out/pictures/$name}"); done
    mkdir -p "$out/pictures/$name"
    compile "$name" > "$log" 2>&1 || { echo "FAILED  $name does not compile"; bad+=("$name"); return; }
    rm -rf "$home"
    mkdir -p "$home"/{tmp,Backups}
    cp -Rc "$out/library" "$home/fixtures"
    if alone NU_PARTS="$here" NU_DATA="$home/fixtures" NU_BACKUPS="$home/Backups" perl -e 'alarm 600; exec @ARGV' "$out/$name" -studio.loaded "(1000,1001,1002,1003)" --preview ${words[@]+"${words[@]}"} > "$log" 2>&1 < /dev/null && ! grep -q "^FAIL" "$log"; then
        echo "ok      $name $(grep -cE "^(PASS|ok)" "$log")"
    else
        echo "FAILED  $name, see ${log#"$here/"}"
        grep "^FAIL" "$log" | head -10
        bad+=("$name")
    fi
}

app() {
    local name rest wanted
    for wanted in "$@"; do
        while read -r name rest; do
            [[ $name != "$wanted" ]] || continue 2
        done < Bench/list.txt
        echo "Unknown app test: $wanted" >&2
        exit 2
    done
    library || { echo "FAILED  the app does not compile"; bad+=(app); return; }
    while read -r name rest; do
        [[ $# == 0 || " $* " == *" $name "* ]] && bench "$name" $rest
    done < Bench/list.txt
}

case ${1:-} in
    "") tools; app;;
    tools) tools;;
    app) shift; app "$@";;
    *) echo "./test.sh | ./test.sh tools | ./test.sh app [name]…"; exit 2;;
esac
rm -rf "$home"
[[ ${#bad[@]} == 0 ]] || { echo "${#bad[@]} failed: ${bad[*]}"; exit 1; }
echo "All tests passed"
