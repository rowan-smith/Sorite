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
  docker image rm shop-web:1.4 shop-api:1.4 shop-db:16 shop-api:1.3
  exit
fi
# With a number it ends with it; without one it waits to be stopped.
cat > "$work/app.c" <<'C'
#include <signal.h>
#include <stdlib.h>
#include <unistd.h>
static void end(int s) { (void)s; _exit(0); }
int main(int n, char **a) {
  if (n > 1) return atoi(a[1]);
  signal(SIGTERM, end);
  for (;;) pause();
}
C
cc -static -o "$work/root/app" "$work/app.c"
for image in shop-api:1.3 shop-api:1.4 shop-web:1.4 shop-db:16; do
  tar -C "$work/root" -c app | docker image import --message "$image" - "$image"
done
docker compose -f "$work/compose.yaml" up --detach
