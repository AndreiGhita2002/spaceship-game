#!/bin/sh
# Switches to the newest server, if there is one. Everyone playing is disconnected and the world
# starts again when that happens.
set -eu
cd "$(dirname "$0")"
# launchd doesn't know about these.
PATH="$HOME/.orbstack/bin:/usr/local/bin:/opt/homebrew/bin:$PATH"
docker compose pull --quiet game
docker compose up --detach game
# Old versions of this image only.
docker image prune --force --filter \
    "label=org.opencontainers.image.source=https://github.com/AndreiGhita2002/spaceship-game" >/dev/null
