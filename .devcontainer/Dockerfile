# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# Rust with git, curl and a user of its own, for amd64 and arm64.
FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

# As that user, so rustup's files stay writable for it.
USER vscode
RUN rustup target add wasm32-unknown-unknown
