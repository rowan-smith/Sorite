#!/usr/bin/env bash
# Ask the schedulers themselves when schedules run, and compare Sorite.
#
#   tools/cron/compare.sh FOLDER [COUNT] [SEED]
#
# Writes FOLDER/runs.txt, one line each: engine|zone|start|schedule|next
# runs, or E when it is refused. extensions/productivity/cron-studio/tests/
# runs.txt is a part of such a file. Needs Go, .NET 11, Java, Python 3 and
# dpkg-deb. It downloads into FOLDER and its tools' own caches, so run it
# by hand; no test and no CI job does.
#
# cronie 1.7.1 comes from Ubuntu. Its cronnext differs from its crond for
# day fields that start with */ ; such lines are expected to differ.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$(mkdir -p "$1" && cd "$1" && pwd)
count=${2:-2000} seed=${3:-1}
maven=https://repo1.maven.org/maven2
mkdir -p "$work"/{go,net,java,cronie}

cp "$here/robfig.go" "$work/go/main.go"
if [ ! -x "$work/robfig" ]; then
  (cd "$work/go" && go mod init compare && go get github.com/robfig/cron/v3@v3.0.1 && go build -o ../robfig .)
fi
cp "$here/net.cs" "$work/net/Program.cs"
cat > "$work/net/net.csproj" <<'X'
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net11.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>enable</Nullable>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="NCrontab" Version="3.4.0" />
    <PackageReference Include="Quartz" Version="4.11.0" />
  </ItemGroup>
</Project>
X
dotnet build -v q -o "$work/net/out" "$work/net" > /dev/null
get() { [ -s "$2" ] || curl -fsS -o "$2" "$1"; }
get $maven/org/quartz-scheduler/quartz/2.5.1/quartz-2.5.1.jar "$work/java/quartz.jar"
get $maven/org/slf4j/slf4j-api/2.0.17/slf4j-api-2.0.17.jar "$work/java/slf4j.jar"
if [ ! -d "$work/cronie/usr" ]; then
  (cd "$work" && apt-get download cronie=1.7.1-1 && dpkg-deb -x cronie_1.7.1-1_*.deb cronie)
fi

out=$work/runs.txt
: > "$out"
ask() { # ENGINE ZONE START FILE PROGRAM...: a line of the file each
  local engine=$1 zone=$2 start=$3 file=$4
  shift 4
  "$@" "$zone" "$start" < "$file" 2> /dev/null |
    sed "s#^#$engine|$zone|$start|#; s#\t *#|#; s# *\$##" >> "$out"
}
robfig=("$work/robfig")
azure=(dotnet "$work/net/out/net.dll" ncrontab)
quartz=(java -cp "$work/java/quartz.jar:$work/java/slf4j.jar" "$here/Q.java")
cronie=(python3 "$here/cronie.py" "$work/cronie/usr/bin/cronnext")

cd "$work"
for dialect in kubernetes crontab azure; do
  { python3 "$here/corpus.py" $dialect "$count" "$seed"; cat "$here/probe.txt"; } > $dialect.txt
done
sed -i '/^@every/d; /^@reboot/d' crontab.txt
{ python3 "$here/corpus.py" quartz "$count" "$seed"; cat "$here/probe-quartz.txt"; } > quartz.txt
start=2027-01-01T00:00:00Z
ask kubernetes UTC $start kubernetes.txt "${robfig[@]}"
ask azure UTC $start azure.txt "${azure[@]}"
ask quartz UTC $start quartz.txt "${quartz[@]}"
ask crontab UTC $start crontab.txt "${cronie[@]}"
# The days on which the clocks of New York change.
{ head -n $((count / 4)) kubernetes.txt; cat "$here/clock.txt"; } > clock.txt
{ head -n $((count / 4)) quartz.txt; cat "$here/clock-quartz.txt"; } > clock-quartz.txt
for start in 2027-03-13T12:00:00Z 2027-11-06T12:00:00Z; do
  ask kubernetes America/New_York $start clock.txt "${robfig[@]}"
  ask quartz America/New_York $start clock-quartz.txt "${quartz[@]}"
done

cd "$here/../.."
CRON_RUNS=$out cargo test -q -p ide-cron -- --ignored --nocapture a_given_file > "$work/differences.txt" 2>&1
grep " differ$" "$work/differences.txt"
echo "$work/differences.txt"
