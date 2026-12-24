# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The two images of grind for the browser (deploy/README.md says which one you want):
#
#   docker build -f deploy/Dockerfile --target static -t grind-web-static:local .
#   docker build -f deploy/Dockerfile --target server -t grind-web-server:local .
#
# `static` is the page and a static file server: documents stay on the device of whoever opens
# them. `server` is the page with `grind serve` behind it, which keeps the documents in a
# directory, and git, which keeps their versions. Both are distroless: no shell, no package
# manager, no root.
#
# The context is the repository root: the page and the binary are built from one tree, which
# is what keeps them the same build.

# The Debian release both images run on, so nothing asks for a newer glibc than they have.
FROM docker.io/rust:1-bookworm AS page

WORKDIR /src

# The Rust the checkout names, before anything is asked of it.
COPY rust-toolchain.toml .
RUN rustup target add wasm32-unknown-unknown

# Cargo.lock alone decides which wasm-bindgen-cli this needs, so it arrives on its
# own: compiling the tool then lands in a layer that only a dependency change
# invalidates, rather than one that any edit to any source file rebuilds from
# scratch. That layer is the expensive one, and it is what the workflow's
# `cache-from: type=gha` is there to hit.
COPY Cargo.lock .
RUN version="$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock \
        | sed -n 's/^version = "\(.*\)"/\1/p' | head -n1)" \
    && cargo install wasm-bindgen-cli --version "$version" --locked

COPY . .
RUN ./ui_web/build.sh release

FROM docker.io/joseluisq/static-web-server:2.44.4 AS static

COPY --from=page /src/ui_web/dist /public
COPY deploy/static/static-web-server.toml /etc/static-web-server.toml

ENV SERVER_CONFIG_FILE=/etc/static-web-server.toml
USER 65532:65532
EXPOSE 8080

FROM page AS grind
RUN cargo build --release --locked -p grind-cli

# git, for the versions of the documents: the one binary that has every command `grind serve`
# runs, the libraries it needs beyond the C library's, and their licences. The store is mounted,
# and a volume's root may belong to somebody else, which git refuses until told otherwise.
RUN lib="/usr/lib/$(gcc -dumpmachine)" \
    && mkdir -p "/root-fs$lib" /root-fs/usr/bin /root-fs/usr/share/doc /root-fs/etc /documents \
    && cp /usr/bin/git /root-fs/usr/bin/ \
    && cp -L "$lib/libpcre2-8.so.0" "$lib/libz.so.1" "/root-fs$lib/" \
    && for package in git libpcre2-8-0 zlib1g; do \
        mkdir "/root-fs/usr/share/doc/$package" \
        && cp "/usr/share/doc/$package/copyright" "/root-fs/usr/share/doc/$package/"; \
    done \
    && printf '[safe]\n\tdirectory = *\n' > /root-fs/etc/gitconfig

FROM gcr.io/distroless/cc-debian12:nonroot AS server

COPY --from=grind /root-fs/ /
COPY --from=grind /src/target/release/grind /usr/bin/grind
# Where `grind serve` looks for the page when it is given no --page.
COPY --from=page /src/ui_web/dist /usr/share/grind/web
# So that a volume Docker makes for it belongs to the user below.
COPY --from=grind --chown=65532:65532 /documents /documents

USER 65532:65532
VOLUME /documents
ENTRYPOINT ["/usr/bin/grind"]
CMD ["serve", "/documents", "--port", "8080", "--history"]
