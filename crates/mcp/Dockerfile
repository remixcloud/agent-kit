# syntax=docker/dockerfile:1
# The remote MCP server. The build context is the agent kit:
#
#   docker build -f agent-kit/crates/mcp/Dockerfile -t remixcloud-mcp agent-kit
#
# The builder and the runtime share Debian 13, so the binary finds the glibc it was linked against.

FROM rust:1-trixie AS builder
WORKDIR /build
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --release --locked -p remix-mcp \
    && cp target/release/remix-mcp /remix-mcp

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=builder /remix-mcp /usr/local/bin/remix-mcp
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/remix-mcp"]
