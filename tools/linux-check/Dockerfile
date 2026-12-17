FROM rust:1-trixie
ARG BINARYEN=version_134.a
ARG BINARYEN_SHA256=1d36402f83ccef82f7d53ed5cc4a1f55b73b4e9e141e469397cdcdc33d46f6dd
RUN apt-get update && apt-get install -y --no-install-recommends clang && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL "https://github.com/WebAssembly/binaryen/releases/download/${BINARYEN}/binaryen-${BINARYEN}-x86_64-linux.tar.gz" -o /tmp/binaryen.tar.gz \
 && echo "${BINARYEN_SHA256}  /tmp/binaryen.tar.gz" | sha256sum --check \
 && tar -xzf /tmp/binaryen.tar.gz -C /opt && rm /tmp/binaryen.tar.gz
ENV PATH="/opt/binaryen-${BINARYEN}/bin:${PATH}"
ARG TOOLCHAIN
RUN rustup toolchain install "${TOOLCHAIN}" --profile minimal --component rust-src,rustfmt,clippy --target wasm32-unknown-unknown
RUN git config --system --add safe.directory '*'
WORKDIR /work
