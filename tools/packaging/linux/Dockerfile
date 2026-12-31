# Where Sorite's Linux programs are built for old systems (P4H-019, ADR
# 0120): AlmaLinux 9, built from the sources of RHEL 9, with glibc 2.34 and
# security updates until 2032. An evaluation; no workflow uses it yet.
#
#   docker build --tag sorite-linux-build:9 tools/packaging/linux
#   python3 tools/packaging/linux/build.py --out DIR
#
# The packages come from the system's current repositories, so that the
# compiler and the C library get their security updates. What was installed
# is written to /packages.txt; a rebuild of a release needs the image of
# that release, not a new one from this file.
FROM almalinux:9@sha256:02df05719ef287ebd0df0a1eedb9172a00bd70703aed7b25660e426b8e0d6047

# A certificate of a proxy between this machine and the network, if any:
#   --secret id=ca,src=FILE
RUN --mount=type=secret,id=ca,target=/run/ca.pem,required=false \
    if [ -s /run/ca.pem ]; then echo sslcacert=/run/ca.pem >> /etc/dnf/dnf.conf; fi; \
    sed -i -e 's|^mirrorlist=|#mirrorlist=|' -e 's|^# *baseurl=|baseurl=|' /etc/yum.repos.d/almalinux*.repo; \
    dnf -y --setopt=install_weak_deps=False install gcc gcc-c++ make perl-interpreter git-core python3.12 binutils file diffutils \
    && dnf clean all && sed -i '/sslcacert/d' /etc/dnf/dnf.conf && rpm -qa | sort > /packages.txt \
    && ln -s /usr/bin/python3.12 /usr/local/bin/python3  # the tools need 3.11, the system has 3.9

ARG RUST=1.97.0
ARG RUSTUP=1.28.2
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/usr/local/bin:/usr/bin:/usr/sbin
RUN --mount=type=secret,id=ca,target=/run/ca.pem,required=false \
    [ -s /run/ca.pem ] && export SSL_CERT_FILE=/run/ca.pem CURL_CA_BUNDLE=/run/ca.pem; \
    set -eu; host="$(uname -m)-unknown-linux-gnu"; url="https://static.rust-lang.org/rustup/archive/$RUSTUP/$host/rustup-init"; \
    curl -fsSLO "$url"; curl -fsSL "$url.sha256" | sed 's|[^ ]*$|rustup-init|' | sha256sum -c -; \
    chmod +x rustup-init; ./rustup-init -y --no-modify-path --profile minimal --default-toolchain "$RUST"; \
    rm rustup-init; chmod -R a+rwX /opt/cargo
WORKDIR /sorite
