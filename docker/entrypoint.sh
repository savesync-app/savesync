#!/bin/sh
# Runs SaveSync as PUID:PGID so the files in your data folder belong to you, not root.
set -e
PUID="${PUID:-1000}"
PGID="${PGID:-1000}"
DATA="${SAVESYNC_DATA:-/data}"

if [ "$(id -u)" = "0" ]; then
  mkdir -p "$DATA"
  # Fix ownership once (e.g. a folder Docker created as root), not on every start.
  if [ "$(stat -c %u "$DATA")" != "$PUID" ] || [ "$(stat -c %g "$DATA")" != "$PGID" ]; then
    echo "savesync: giving $DATA to $PUID:$PGID"
    chown -R "$PUID:$PGID" "$DATA"
  fi
  exec su-exec "$PUID:$PGID" "$@"
fi
exec "$@"
