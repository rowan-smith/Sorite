#!/bin/sh
# Builds the programs of tests/layout.rs, in this folder. Needs clang, lld,
# dsymutil, g++ and rustc.
set -eu
opt="-g -fPIC -fno-rtti -ffile-prefix-map=$PWD=/src"
tmp=$(mktemp -d)
elf="-shared -nostdlib -fuse-ld=lld"
clang++ $opt $elf --target=x86_64-linux-gnu layout.cpp -o ../layout-cpp-x64.so
clang++ $opt $elf --target=i686-linux-gnu layout.cpp -o ../layout-cpp-x86.so
clang++ $opt $elf --target=x86_64-linux-gnu -gz=zlib layout.cpp -o ../layout-cpp-gz.so
clang++ $opt $elf --target=x86_64-linux-gnu -gsplit-dwarf layout.cpp -o ../layout-cpp-split.so
rm -f ../*.dwo *.dwo
# The old way to write where bits are.
g++ $opt -gdwarf-3 -gstrict-dwarf -shared -nostdlib layout.cpp -o ../layout-gcc-dwarf3.so
clang++ -c -g -fno-rtti "-ffile-prefix-map=$PWD=/src" --target=x86_64-pc-windows-gnu layout.cpp -o "$tmp/w.o"
ld.lld -m i386pep -shared -e all "$tmp/w.o" -o ../layout-cpp-windows.dll
mac="arm64-apple-macosx11.0"
clang++ -c $opt --target=$mac layout.cpp -o "$tmp/m.o"
(cd "$tmp" && ${LD64:-ld64.lld} -dylib -arch arm64 -platform_version macos 11.0 11.0 m.o -o m.dylib &&
    ${DSYMUTIL:-dsymutil} --flat m.dylib -o m.dwarf)
cp "$tmp/m.dwarf" ../layout-cpp-macos.dwarf
cp "$tmp/m.dylib" ../layout-cpp-macos.dylib
rustc --edition 2024 -g --crate-type lib --emit=obj -C panic=abort -C codegen-units=1 \
    --remap-path-prefix "$PWD=/src" layout.rs -o "$tmp/r.o"
ld.lld -shared --gc-sections "$tmp/r.o" -o ../layout-rust-x64.so
rm -r "$tmp"
