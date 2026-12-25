#!/bin/sh
# Writes pictures into the log of a workflow, as "picture NAME BASE64".
set -eu
small=$(mktemp -d)/picture.jpg
for picture in "$@"; do
  sips -s format jpeg -s formatOptions 60 "$picture" --out "$small" > /dev/null
  echo "picture $(basename "$picture" .png) $(base64 < "$small" | tr -d '\n')"
done
