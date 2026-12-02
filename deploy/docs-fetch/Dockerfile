# The docs fetcher's image: the MCP project's fetch server, mcp-server-fetch, from the wheels requirements.txt pins
# by hash. docker build -t l8s-docs-fetch deploy/docs-fetch
# requirements.txt comes from: echo mcp-server-fetch==VERSION | uv pip compile - --universal --python-version 3.13
#   --generate-hashes --no-header --no-annotate -o requirements.txt
# Wheels only, chosen for the target's platform, so --platform linux/amd64,linux/arm64 builds both on either.
FROM --platform=$BUILDPLATFORM docker.io/library/python:3.13-slim-trixie@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7 AS build
ARG TARGETARCH
COPY requirements.txt /
RUN case $TARGETARCH in amd64) arch=x86_64 ;; arm64) arch=aarch64 ;; esac; \
    pip install --no-cache-dir --no-compile --disable-pip-version-check --root-user-action=ignore \
      --require-hashes --only-binary=:all: --target /app \
      --python-version 3.13 --implementation cp --abi cp313 --abi abi3 --abi none \
      --platform "manylinux_2_17_$arch" --platform "manylinux_2_28_$arch" --platform "manylinux_2_34_$arch" \
      -r /requirements.txt

FROM gcr.io/distroless/python3-debian13:nonroot@sha256:72de1dda9d4c52c370e2ef2d93c28e3e1a8193c92058b7dfa42bace38a83d114
COPY --from=build /app /app
ENV PYTHONPATH=/app PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
ENTRYPOINT ["python3", "-m", "mcp_server_fetch"]
