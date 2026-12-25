# The image Tickbox's releases are built in: a copy of Olo's own release
# image (tools/release-image/Dockerfile in benmyles/olo). Fedora 44 is the
# oldest Fedora an Olo release is for, so Tickbox links that Fedora's
# libraries and glibc, as Olo's programs do.
#
# What differs from Olo's: it builds for either architecture. Olo's
# downloads the x86_64 rustup-init by its pinned hash; this installs
# Fedora's own rustup package, signed by Fedora, for the machine it runs
# on, and the toolchain the Olo release pins (TOOLCHAIN, from its
# rust-toolchain.toml). The AppImage runtime Olo's release packs is left
# out: Tickbox has no use for it. Keep the package list as Olo's.
FROM registry.fedoraproject.org/fedora:44
RUN dnf -y install gcc gcc-c++ clang clang-libs clang-devel llvm-devel mold nasm pkgconf-pkg-config make perl m4 git git-lfs \
      'pkgconfig(wayland-server)' 'pkgconfig(xkbcommon)' 'pkgconfig(libinput)' 'pkgconfig(libudev)' 'pkgconfig(gbm)' 'pkgconfig(egl)' \
      'pkgconfig(libdrm)' 'pkgconfig(libseat)' 'pkgconfig(pixman-1)' 'pkgconfig(libdisplay-info)' 'pkgconfig(freetype2)' \
      'pkgconfig(harfbuzz)' 'pkgconfig(fontconfig)' 'pkgconfig(zlib)' 'pkgconfig(liblzma)' 'pkgconfig(bzip2)' \
      'pkgconfig(libpipewire-0.3)' 'pkgconfig(libspa-0.2)' elfutils-libelf-devel pam-devel \
      zig zstd xz binutils findutils which file diffutils python3 cmake openssl-devel sqlite-devel \
      rustup \
    && dnf clean all
ARG UID=1000
ARG GID=1000
RUN groupadd -g $GID builder && useradd -m -u $UID -g $GID builder
USER builder
ENV PATH=/home/builder/.cargo/bin:$PATH
ARG TOOLCHAIN
RUN test -n "$TOOLCHAIN" \
    && rustup-init -y --profile minimal --default-toolchain "$TOOLCHAIN" \
    && rustup component add --toolchain "$TOOLCHAIN" rustfmt clippy rust-src \
    && rustup target add --toolchain "$TOOLCHAIN" x86_64-unknown-linux-musl aarch64-unknown-linux-musl
