#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
repo="https://github.com/scruple-money/scruple.git"

toml_rev="$(sed -n 's|^scruple = {.*git = "'"$repo"'".*rev = "\([0-9a-f]\{40\}\)".*|\1|p' "$root/Cargo.toml")"
lock_rev="$(sed -n 's|^source = "git+'"$repo"'?rev=[0-9a-f]*#\([0-9a-f]\{40\}\)"|\1|p' "$root/Cargo.lock")"
docker_rev="$(sed -n 's|^ARG SCRUPLE_REV=\([0-9a-f]\{40\}\)$|\1|p' "$root/docker/node.Dockerfile")"
docker_repo="$(grep -c -- "--git $repo --rev \${SCRUPLE_REV}" "$root/docker/node.Dockerfile" || true)"

status=0
if [ -z "$toml_rev" ]; then echo "Cargo.toml: no scruple dependency pinned by rev at $repo"; status=1; fi
if [ -z "$lock_rev" ]; then echo "Cargo.lock: no scruple source at $repo"; status=1; fi
if [ -z "$docker_rev" ]; then echo "docker/node.Dockerfile: no ARG SCRUPLE_REV with a full sha"; status=1; fi
if [ "$docker_repo" != "1" ]; then echo "docker/node.Dockerfile: cargo install must use $repo with SCRUPLE_REV"; status=1; fi
if [ "$status" -ne 0 ]; then exit 1; fi

if [ "$toml_rev" != "$lock_rev" ] || [ "$toml_rev" != "$docker_rev" ]; then
  echo "scruple rev mismatch"
  echo "  Cargo.toml:           $toml_rev"
  echo "  Cargo.lock:           $lock_rev"
  echo "  docker/node.Dockerfile: $docker_rev"
  exit 1
fi
echo "scruple rev $toml_rev agrees in Cargo.toml, Cargo.lock and docker/node.Dockerfile"
