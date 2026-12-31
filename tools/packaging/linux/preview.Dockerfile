# Where the preview host is built (P4H-019, ADR 0120). It needs WebKitGTK
# with the 4.1 interface, which RHEL 9 does not have. Ubuntu 22.04 is the
# oldest supported system that has it, with glibc 2.35.
#
#   docker build --tag sorite-linux-preview-build:22.04 \
#       --file tools/packaging/linux/preview.Dockerfile tools/packaging/linux
FROM ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f

ENV DEBIAN_FRONTEND=noninteractive
# The tools of the build need Python 3.11, the system has 3.10.
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git libwebkit2gtk-4.1-dev pkg-config python3.11 \
    && rm -rf /var/lib/apt/lists/* && dpkg-query -W > /packages.txt \
    && ln -s /usr/bin/python3.11 /usr/local/bin/python3

ARG RUST=1.97.0
ARG RUSTUP=1.28.2
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
RUN --mount=type=secret,id=ca,target=/run/ca.pem,required=false \
    [ -s /run/ca.pem ] && export SSL_CERT_FILE=/run/ca.pem CURL_CA_BUNDLE=/run/ca.pem; \
    set -eu; host="$(uname -m)-unknown-linux-gnu"; url="https://static.rust-lang.org/rustup/archive/$RUSTUP/$host/rustup-init"; \
    curl -fsSLO "$url"; curl -fsSL "$url.sha256" | sed 's|[^ ]*$|rustup-init|' | sha256sum -c -; \
    chmod +x rustup-init; ./rustup-init -y --no-modify-path --profile minimal --default-toolchain "$RUST"; \
    rm rustup-init; chmod -R a+rwX /opt/cargo
WORKDIR /sorite
