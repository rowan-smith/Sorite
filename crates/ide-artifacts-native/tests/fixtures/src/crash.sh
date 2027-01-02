#!/bin/sh
# Makes crash-linux, crash-linux.core and crash-linux.dmp from crash.c, on
# Linux for x86-64 with gcc, lldb and a kernel whose core_pattern is `core`.
# Nothing of the environment of the one who runs it gets into them.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=/tmp/crash-lab
rm -rf $work && mkdir $work && cd $work
cp "$here/crash.c" shop.c
gcc -O1 -g -gdwarf-5 -nostdlib -static -fomit-frame-pointer \
  -fasynchronous-unwind-tables -fno-stack-protector -fcf-protection=none \
  -ffile-prefix-map=$work=/src/shop -Wl,--build-id=sha1 shop.c -o shop
# 0x31: what the program wrote to, and the first page of each file.
env -i PWD=$work sh -c 'ulimit -c unlimited
  echo 0x31 > /proc/self/coredump_filter; exec ./shop' || true
env -i HOME=$work PATH=/usr/bin:/bin timeout 60 lldb --no-lldbinit -b \
  -o "settings set auto-confirm true" -o run \
  -k "process save-core --plugin-name=minidump --style=stack shop.dmp" \
  -k kill -k quit ./shop </dev/null
cp shop "$here/../crash-linux"
cp core "$here/../crash-linux.core"
cp shop.dmp "$here/../crash-linux.dmp"
rm -rf $work
