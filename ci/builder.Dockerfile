# Debian 13 slim, 2026-12-18 filesystem, official multi-platform OCI index.
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979

ENV RUNFOB_SNAPSHOT=20261220T000000Z \
    DEBIAN_FRONTEND=noninteractive \
    LC_ALL=C \
    TZ=UTC

# The slim base has the Debian signing keyring but lacks TLS roots. Bootstrap
# HTTPS using the ca-certificates package hash from the same Debian snapshot.
ADD --checksum=sha256:c10585ac22c7f617a73d394eea29ba71d0356f350ae973b19043d1b017f80f54 \
    https://snapshot.debian.org/archive/debian/20261220T000000Z/pool/main/c/ca-certificates/ca-certificates_20250419+deb13u1_all.deb /tmp/ca.deb

RUN set -eu; \
    test "$(dpkg --print-architecture)" = amd64; \
    dpkg-deb --extract /tmp/ca.deb /tmp/runfob-ca; \
    cat /tmp/runfob-ca/usr/share/ca-certificates/mozilla/*.crt >/tmp/roots.pem; \
    rm -f /etc/apt/sources.list.d/debian.sources; \
    opts='signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no'; \
    printf '%s\n' \
        "deb [$opts] https://snapshot.debian.org/archive/debian/$RUNFOB_SNAPSHOT/ trixie main" \
        "deb [$opts] https://snapshot.debian.org/archive/debian-security/$RUNFOB_SNAPSHOT/ trixie-security main" \
        >/etc/apt/sources.list; \
    apt-get -o Acquire::https::CAInfo=/tmp/roots.pem -o Acquire::Retries=4 \
        -o APT::Update::Error-Mode=any update; \
    apt-get -o Acquire::https::CAInfo=/tmp/roots.pem -o Acquire::Retries=4 \
        install -y --no-install-recommends \
        arch-test bash binutils ca-certificates coreutils cpio cryptsetup-bin curl \
        debian-archive-keyring diffutils dosfstools dpkg file findutils gpg grep gzip \
        initramfs-tools-core libdistro-info-perl libdpkg-perl mmdebstrap mount mtools \
        python3 python3-pefile squashfs-tools systemd-ukify tar util-linux xz-utils zstd; \
    for tool in mmdebstrap setpriv unshare mksquashfs unsquashfs veritysetup \
        mkfs.vfat fsck.vfat mcopy ukify readelf unmkinitramfs; do \
        command -v "$tool" >/dev/null; \
    done; \
    python3 -I -c 'import pefile'; \
    test -x /usr/lib/apt/apt-helper; \
    test -s /etc/ssl/certs/ca-certificates.crt; \
    rm -r /tmp/ca.deb /tmp/runfob-ca /tmp/roots.pem /var/lib/apt/lists/*; \
    chmod 1777 /var/tmp

# Keep large chroots and overlay lower layers off Docker's writable image layer.
ENV TMPDIR=/var/tmp SOURCE_DATE_EPOCH=1797724800
VOLUME ["/var/tmp"]
ENTRYPOINT ["bash", "/src/ci/build-images.sh"]
