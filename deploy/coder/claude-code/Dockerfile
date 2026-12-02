FROM docker.io/library/debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates curl git procps python3 \
  && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL -o /tmp/claude.tgz https://registry.npmjs.org/@anthropic-ai/claude-code-linux-x64/-/claude-code-linux-x64-2.1.334.tgz \
  && echo "7c9da03e96071b6ae1e235cd284e38ac88560270ad0edc3aeaf53eeb2e124511  /tmp/claude.tgz" | sha256sum -c - \
  && tar -xzf /tmp/claude.tgz -C /usr/local/bin --strip-components=1 package/claude \
  && rm /tmp/claude.tgz
RUN useradd --uid 1000 --user-group --create-home --shell /bin/bash coder
USER 1000:1000
WORKDIR /home/coder
