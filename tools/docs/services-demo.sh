#!/bin/sh
# What the screenshots of guides/docker.md show: a small Compose project in
# a real engine, one container that is unhealthy and one that has ended.
# Needs a C compiler, and nothing from a registry.
#
#   tools/docs/services-demo.sh up|down
set -eu
export DOCKER_HOST="${DOCKER_HOST:-unix:///run/docker.sock}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/root"
cat > "$work/compose.yaml" <<'YAML'
name: shop
x-app: &app
  network_mode: none
services:
  web: { <<: *app, image: "shop-web:1.4", command: ["/app"] }
  api:
    <<: *app
    image: shop-api:1.4
    command: ["/app"]
    environment:
      DATABASE_URL: "postgres://shop:kiwi-42@db/shop"
      LOG_LEVEL: info
    ports: ["127.0.0.1:8080:8080"]
    network_mode: bridge
    healthcheck: { test: ["CMD", "/app", "1"], interval: 1s, retries: 1 }
  db:
    <<: *app
    image: shop-db:16
    command: ["/app"]
    volumes: ["data:/data"]
    healthcheck: { test: ["CMD", "/app", "0"], interval: 1s, retries: 1 }
  migrate: { <<: *app, image: "shop-api:1.4", command: ["/app", "0"] }
volumes:
  data:
YAML
if [ "$1" = down ]; then
  docker compose -f "$work/compose.yaml" down --volumes
  docker image rm shop-web:1.4 shop-api:1.4 shop-db:16 shop-api:1.3 ghcr.io/ana/shop-web:1.4
  # Made by the scene that builds one.
  docker image rm shop:latest || true
  exit
fi
# With a number it ends with it; without one it writes a few lines and
# works a little until it is stopped.
cat > "$work/app.c" <<'C'
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
static void end(int s) { (void)s; _exit(0); }
int main(int n, char **a) {
  if (n > 1) return atoi(a[1]);
  signal(SIGTERM, end);
  puts("listening on 0.0.0.0:8080");
  puts("GET /prices 200 4 ms");
  puts("GET /orders/17 200 11 ms");
  fflush(stdout);
  usleep(20000);  /* Docker notes the time of each output on its own. */
  fputs("GET /stock 502: no answer from the warehouse\n", stderr);
  usleep(20000);
  puts("GET /prices 200 3 ms");
  fflush(stdout);
  /* A little work that comes and goes, and memory that grows to 24 MiB. */
  static char kept[24 << 20];
  size_t used = 0;
  for (unsigned round = getpid();; round++) {
    volatile unsigned n = (round / 20 % 5) * 1500000u;
    while (n) n--;
    if (used < sizeof kept) memset(kept + used, 1, 65536), used += 65536;
    usleep(50000);
  }
}
C
cc -static -o "$work/root/app" "$work/app.c"
# A shell for the terminal, with the libraries it needs.
for tool in sh ls; do
  for file in "/bin/$tool" $(ldd "/bin/$tool" | grep -o '/[^ ]*'); do
    mkdir -p "$work/root$(dirname "$file")"
    cp -L "$file" "$work/root$file"
  done
done
for image in shop-api:1.3 shop-api:1.4 shop-web:1.4 shop-db:16; do
  tar -C "$work/root" -c . | docker image import --message "$image" - "$image"
done
# A name of a registry; nothing is ever sent there.
docker image tag shop-web:1.4 ghcr.io/ana/shop-web:1.4
docker compose -f "$work/compose.yaml" up --detach
