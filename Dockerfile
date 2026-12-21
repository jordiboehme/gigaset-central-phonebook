# Build stage: runs on the machine that builds and compiles for the target.
# So no emulation is needed. The linker comes with Rust, clang compiles the
# encryption library.
FROM --platform=$BUILDPLATFORM rust:1.100.0-slim AS builder

RUN apt-get update && apt-get install --yes --no-install-recommends clang llvm

ARG TARGETARCH
WORKDIR /src
COPY . .
# The encryption library only needs the headers of the compiler. It knows that
# for all platforms but x86_64.
ENV TARGET_CC=clang TARGET_AR=llvm-ar RUSTFLAGS="-Clinker=rust-lld"
ENV CFLAGS_x86_64_unknown_linux_musl="-ffreestanding -nostdlibinc -DRING_CORE_NOSTDLIBINC=1"
RUN case "$TARGETARCH" in \
        amd64) target=x86_64-unknown-linux-musl ;; \
        arm64) target=aarch64-unknown-linux-musl ;; \
        arm) target=armv7-unknown-linux-musleabihf ;; \
        *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$target" \
    && cargo build --release --locked --target "$target" \
    && cp "target/$target/release/phonebook" /phonebook

# Final stage: only the program, no shell and no package manager.
# It runs as root like the images before 2.0.0, because the data directories
# of existing installations belong to root.
FROM gcr.io/distroless/static-debian13

COPY --from=builder /phonebook /usr/local/bin/phonebook

# The data is in /app/data
WORKDIR /app

EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=10s --start-period=5s \
    CMD ["/usr/local/bin/phonebook", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/phonebook"]
