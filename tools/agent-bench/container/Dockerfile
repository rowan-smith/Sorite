# The disposable container of one benchmark trial (P4H-018). Built and
# started by a person; Sorite does not use it.
#
#   docker build --tag sorite-agent-bench:1 tools/agent-bench/container
#
# Tools are pinned, so that both arms and every repetition have the same.
# There are no tasks, hidden checks or solutions in here: bench.py mounts
# the workspace of one trial and nothing else of this repository. The
# agent's client is not in here either: it is installed at a pinned version
# in an image of its own that starts FROM this one, after its use is
# approved.
FROM ubuntu:24.04@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09

# A certificate of a proxy between this machine and the network, if any:
#   --secret id=ca,src=FILE
ENV DEBIAN_FRONTEND=noninteractive
# What an agent finds on an ordinary machine, what the tasks' own tests
# need, and the libraries of Sorite's window (started on a hidden display).
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl file git jq patch ripgrep \
        python3 python3-pytest python3-urllib3 python3-idna python3-certifi python3-charset-normalizer \
        xvfb xauth libgl1 libgl1-mesa-dri libegl1 libx11-6 libxcursor1 libxi6 libxkbcommon-x11-0 libxrandr2 \
    && rm -rf /var/lib/apt/lists/*

ARG RUST=1.97.0
ARG RUSTUP=1.28.2
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN --mount=type=secret,id=ca,target=/run/ca.pem,required=false \
    [ -s /run/ca.pem ] && export SSL_CERT_FILE=/run/ca.pem CURL_CA_BUNDLE=/run/ca.pem; \
    set -eu; host="$(uname -m)-unknown-linux-gnu"; url="https://static.rust-lang.org/rustup/archive/$RUSTUP/$host/rustup-init"; \
    curl -fsSLO "$url"; curl -fsSL "$url.sha256" | sed 's|[^ ]*$|rustup-init|' | sha256sum -c -; \
    chmod +x rustup-init; ./rustup-init -y --no-modify-path --profile minimal \
        --default-toolchain "$RUST" --component clippy --component rustfmt --component rust-analyzer --component rust-src; \
    rm rustup-init

# The crates of the task's project (corpus entry rust-medium), since a
# trial builds without a network.
ARG RIPGREP=3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f
RUN --mount=type=secret,id=ca,target=/run/ca.pem,required=false \
    [ -s /run/ca.pem ] && export SSL_CERT_FILE=/run/ca.pem CARGO_HTTP_CAINFO=/run/ca.pem; \
    set -eu; mkdir /tmp/p; cd /tmp/p; \
    curl -fsSL "https://codeload.github.com/BurntSushi/ripgrep/tar.gz/$RIPGREP" ${SSL_CERT_FILE:+--cacert "$SSL_CERT_FILE"} | tar xz --strip-components 1; \
    cargo fetch --locked; cd /; rm -rf /tmp/p; chmod -R a+rwX /opt/cargo

# Not the administrator, with a home of its own.
RUN useradd --create-home --uid 1500 agent && mkdir /trial && chown agent /trial
USER agent
WORKDIR /trial
ENV CARGO_NET_OFFLINE=true PYTHONDONTWRITEBYTECODE=1
