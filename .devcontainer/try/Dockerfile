# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# The published image has no shell, which a dev container needs.
FROM ghcr.io/fwilhe2/grind-web-server:dev AS grind

# Not older than the Debian the binary was built on (deploy/Dockerfile).
FROM mcr.microsoft.com/devcontainers/base:bookworm

COPY --from=grind /usr/bin/grind /usr/bin/grind
COPY --from=grind /usr/share/grind/web /usr/share/grind/web

# What has `scripts/run.sh serve` take this binary and build nothing.
ENV GRIND=/usr/bin/grind
