# The server, on its own: there is nothing else in the image, not even a shell.
# docker build -f deploy/Dockerfile -t spaceship-server .

# Compiles for the other kind of processor instead of emulating it, which would take very long.
FROM --platform=$BUILDPLATFORM rust:1-alpine AS build
ARG TARGETARCH
WORKDIR /game
COPY . .
ENV RUSTFLAGS="-C linker=rust-lld"
RUN case "$TARGETARCH" in \
        arm64) target=aarch64-unknown-linux-musl ;; \
        amd64) target=x86_64-unknown-linux-musl ;; \
        *) echo "unsupported processor: $TARGETARCH"; exit 1 ;; \
    esac \
    && rustup target add "$target" \
    && cargo build --release --locked -p server --target "$target" \
    && mkdir -p /out/run/spaceship \
    && cp "target/$target/release/spaceship-server" LICENSE.md /out/

FROM scratch
LABEL org.opencontainers.image.source="https://github.com/AndreiGhita2002/spaceship-game"
COPY --from=build --chown=65532:65532 /out/ /
USER 65532:65532
ENTRYPOINT ["/spaceship-server"]
# Only reachable from inside the container. See compose.yaml for how to let people in.
CMD ["--listen", "unix:/run/spaceship/game.sock"]
HEALTHCHECK --interval=30s --timeout=6s --start-period=5s \
    CMD ["/spaceship-server", "--check", "unix:/run/spaceship/game.sock"]
